//! One worker per connected device: keeps an OPO session open, shows the icon, applies the
//! menu actions and follows the earbuds' notifications.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use ksni::{Handle, TrayMethods};
use opomelody::{AncMode, DeviceInfo, EqPreset, Session, Settings, Toggle};
use tokio::sync::{broadcast, mpsc};
use tokio::time::{MissedTickBehavior, interval, sleep};

use crate::case_cache;
use crate::tray::BudsTray;

/// Delay before reconnecting after a failure (the earbuds may still be setting up their
/// profiles right after the Bluetooth connection).
const RECONNECT_DELAY: Duration = Duration::from_secs(5);
/// Full re-read, to follow changes that send no notification (made from the phone, for example).
const REFRESH: Duration = Duration::from_secs(300);

/// Requests from the menu.
#[derive(Debug, Clone, Copy)]
pub enum Action {
    Toggle(Toggle, bool),
    Anc(AncMode),
    Eq(EqPreset),
    BassLevel(i8),
    Find(bool),
    Refresh,
}

/// Removes the icon when the worker stops (including when it is aborted).
struct IconGuard(Handle<BudsTray>);

impl Drop for IconGuard {
    fn drop(&mut self) {
        // Sends the request now; the tray service closes on its own.
        drop(self.0.shutdown());
    }
}

/// Runs until aborted by the supervisor (device disconnected or program quitting).
pub async fn run(device: DeviceInfo, quit: mpsc::UnboundedSender<()>) {
    loop {
        if let Err(e) = serve(&device, &quit).await {
            log::warn!("{}: {e:#}; retrying in {} s", device.name, RECONNECT_DELAY.as_secs());
        }
        sleep(RECONNECT_DELAY).await;
    }
}

async fn serve(device: &DeviceInfo, quit: &mpsc::UnboundedSender<()>) -> Result<()> {
    let Some(channel) = device.model.rfcomm_channel() else {
        bail!("model not supported");
    };
    let mut session = Session::connect(device.address, channel).await.context("cannot open a session")?;
    let mut closed = Box::pin(session.closed());
    let mut events = session.notifications();
    let settings = session.read_settings().await.context("cannot read the settings")?;
    log::info!("{}: {settings:?}", device.name);

    let (actions_tx, mut actions) = mpsc::unbounded_channel();
    let tray = BudsTray::new(device, settings, actions_tx, quit.clone());
    let icon = IconGuard(tray.spawn().await.context("cannot show the tray icon")?);
    log::info!("{}: icon shown", device.name);
    show(&icon.0, |_| {}).await; // saves the case level if the earbuds are in the open case

    let mut refresh = interval(REFRESH);
    refresh.set_missed_tick_behavior(MissedTickBehavior::Delay);
    refresh.tick().await; // the first tick is immediate: settings were just read

    loop {
        tokio::select! {
            () = &mut closed => bail!("connection closed"),
            Some(action) = actions.recv() => perform(&mut session, &icon.0, action).await?,
            event = events.recv() => match event {
                Ok(n) => {
                    log::debug!("{}: {n:?}", device.name);
                    show(&icon.0, |s| s.apply(&n)).await;
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => bail!("connection closed"),
            },
            _ = refresh.tick() => {
                let s = session.read_settings().await?;
                show(&icon.0, |current| *current = s).await;
            }
        }
    }
}

/// Applies a menu action. A rejected command is logged and the settings re-read; a lost
/// connection is returned as an error (the worker reconnects).
async fn perform(session: &mut Session, icon: &Handle<BudsTray>, action: Action) -> Result<()> {
    log::info!("action: {action:?}");
    let result = match action {
        Action::Toggle(t, on) => session.set_toggle(t, on).await,
        Action::Anc(mode) => session.set_anc(mode).await,
        Action::Eq(preset) => session.set_eq(preset).await,
        Action::BassLevel(level) => session.set_bass_level(level).await,
        Action::Find(ring) => session.find(ring).await,
        Action::Refresh => Ok(()),
    };
    match result {
        // Accepted: show the new value at once. Notifications and the next re-read confirm it.
        Ok(()) => {
            icon.update(|t| match action {
                Action::Toggle(toggle, on) => t.settings.set_toggle(toggle, on),
                Action::Anc(mode) => {
                    if let Some(state) = mode.expected_state() {
                        t.settings.anc = Some(state);
                    }
                }
                Action::Eq(preset) => t.settings.eq = Some(preset),
                Action::BassLevel(level) => t.settings.bass_level = Some(level),
                Action::Find(ring) => t.ringing = ring,
                Action::Refresh => {}
            })
            .await;
            if matches!(action, Action::Refresh) {
                let s = session.read_settings().await?;
                show(icon, |current| *current = s).await;
            }
            Ok(())
        }
        Err(
            e @ (opomelody::Error::Rejected { .. }
            | opomelody::Error::Unsupported(_)
            | opomelody::Error::Protocol(_)),
        ) => {
            log::warn!("{action:?} refused: {e}");
            let s = session.read_settings().await?;
            show(icon, |current| *current = s).await;
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

/// Changes the shown settings, then saves the case level if the earbuds reported a new one.
async fn show(icon: &Handle<BudsTray>, change: impl FnOnce(&mut Settings) + Send) {
    let noted = icon
        .update(|t| {
            change(&mut t.settings);
            t.note_case()
        })
        .await;
    if let Some(Some((path, percent))) = noted {
        match case_cache::save(&path, percent) {
            Ok(()) => log::debug!("case level {percent}% saved"),
            Err(e) => log::warn!("cannot save the case level to {}: {e}", path.display()),
        }
    }
}
