//! One worker per connected device: keeps the driver's connection open, shows the icon,
//! passes it the menu choices and follows the changes reported by the earbuds.

use std::time::Duration;

use anyhow::{Context, Result};
use ksni::{Handle, TrayMethods};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep};

use crate::app::Program;
use crate::case_cache;
use crate::driver::{Device, Driver, View};
use crate::icon::{Icon, Request};

/// Delay before reconnecting after a failure (the earbuds may still be setting up their
/// profiles right after the Bluetooth connection).
const RECONNECT_DELAY: Duration = Duration::from_secs(5);
/// After a command, time during which the settings are not read again: the earbuds may still
/// answer with the previous values.
const SETTLE_TIME: Duration = Duration::from_secs(2);

/// Removes the icon when the worker stops (including when it is aborted).
struct IconGuard<C: Clone + Send + 'static>(Handle<Icon<C>>);

impl<C: Clone + Send + 'static> Drop for IconGuard<C> {
    fn drop(&mut self) {
        // Sends the request now; the tray service closes on its own.
        drop(self.0.shutdown());
    }
}

/// Runs until aborted by the supervisor (device disconnected or program quitting).
pub(crate) async fn run<D: Driver>(device: Device, program: Program) {
    loop {
        if let Err(e) = serve::<D>(&device, &program).await {
            log::warn!("{}: {e:#}; retrying in {} s", device.name, RECONNECT_DELAY.as_secs());
        }
        sleep(RECONNECT_DELAY).await;
    }
}

async fn serve<D: Driver>(device: &Device, program: &Program) -> Result<()> {
    let mut driver = D::connect(device).await?;

    let (requests_tx, mut requests) = mpsc::unbounded_channel();
    let tray = Icon::new(device, driver.view(), requests_tx, program.clone());
    let icon = IconGuard(tray.spawn().await.context("cannot show the tray icon")?);
    log::info!("{}: icon shown", device.name);
    // Saves the case level if the earbuds report it.
    let view = driver.view();
    show(&icon.0, view).await;

    let mut last_command: Option<Instant> = None;
    loop {
        tokio::select! {
            Some(request) = requests.recv() => match request {
                Request::Command(command) => {
                    log::info!("{}: {command:?}", device.name);
                    driver.perform(command).await?;
                    last_command = Some(Instant::now());
                }
                // The shown values are those just written.
                Request::Refresh if last_command.is_some_and(|t| t.elapsed() < SETTLE_TIME) => {}
                Request::Refresh => {
                    log::debug!("{}: reading the settings", device.name);
                    driver.refresh().await?;
                }
            },
            changed = driver.changed() => changed?,
        }
        let view = driver.view();
        show(&icon.0, view).await;
    }
}

/// Shows a view, then saves the case level if the earbuds reported a new one.
async fn show<C: Clone + Send + 'static>(icon: &Handle<Icon<C>>, view: View<C>) {
    let noted = icon.update(|t| t.set_view(view)).await;
    if let Some(Some((path, percent))) = noted {
        match case_cache::save(&path, percent) {
            Ok(()) => log::debug!("case level {percent}% saved"),
            Err(e) => log::warn!("cannot save the case level to {}: {e}", path.display()),
        }
    }
}
