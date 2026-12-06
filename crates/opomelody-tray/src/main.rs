//! `opomelody-tray`: one tray icon per connected pair of supported earbuds.
//!
//! The program stays running without any icon. It watches BlueZ and, when supported
//! earbuds connect, opens an OPO session and shows an icon; the icon goes away when they
//! disconnect.

mod case_cache;
mod tray;
mod worker;

use std::collections::{HashMap, HashSet};
use std::pin::Pin;
use std::time::Duration;

use anyhow::{Context, Result};
use bluer::{Adapter, AdapterEvent, Address, DeviceEvent, DeviceProperty};
use futures_util::stream::{SelectAll, Stream, StreamExt};
use opomelody::find_devices_on;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::interval;

/// Safety net: full rescan even without any BlueZ event.
const RESCAN: Duration = Duration::from_secs(60);

type ConnectionEvents = SelectAll<Pin<Box<dyn Stream<Item = Address> + Send>>>;

struct Supervisor {
    adapter: Adapter,
    /// One worker (session + icon) per connected supported device.
    workers: HashMap<Address, JoinHandle<()>>,
    /// Devices whose connection changes are already watched.
    watched: HashSet<Address>,
    connection_events: ConnectionEvents,
    quit: mpsc::UnboundedSender<()>,
}

impl Supervisor {
    /// Starts or stops workers so that exactly the connected supported devices have one.
    async fn reconcile(&mut self) {
        let devices = match find_devices_on(&self.adapter).await {
            Ok(d) => d,
            Err(e) => {
                log::warn!("cannot list Bluetooth devices: {e}");
                return;
            }
        };
        for d in &devices {
            if !self.watched.contains(&d.address) {
                match self.watch(d.address).await {
                    Ok(()) => {
                        self.watched.insert(d.address);
                    }
                    Err(e) => log::warn!("cannot watch {}: {e}", d.name),
                }
            }
        }
        self.workers.retain(|_, w| !w.is_finished());
        let wanted: HashSet<Address> =
            devices.iter().filter(|d| d.connected && d.model.is_supported()).map(|d| d.address).collect();
        self.workers.retain(|addr, w| {
            let keep = wanted.contains(addr);
            if !keep {
                log::info!("{addr}: disconnected, removing its icon");
                w.abort();
            }
            keep
        });
        for d in devices.into_iter().filter(|d| wanted.contains(&d.address)) {
            if !self.workers.contains_key(&d.address) {
                log::info!("{} ({}): connected", d.name, d.address);
                self.workers.insert(d.address, tokio::spawn(worker::run(d, self.quit.clone())));
            }
        }
    }

    /// Adds the device's connection changes to the watched events.
    async fn watch(&mut self, address: Address) -> bluer::Result<()> {
        let events = self.adapter.device(address)?.events().await?;
        let connection_changes = events.filter_map(move |e| async move {
            matches!(e, DeviceEvent::PropertyChanged(DeviceProperty::Connected(_))).then_some(address)
        });
        self.connection_events.push(Box::pin(connection_changes));
        Ok(())
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    env_logger::Builder::new().filter_level(log::LevelFilter::Info).parse_default_env().init();

    let session = bluer::Session::new().await.context("cannot reach BlueZ")?;
    let adapter = session.default_adapter().await.context("no Bluetooth adapter")?;
    let mut adapter_events = Box::pin(adapter.events().await?);
    let (quit, mut quit_requested) = mpsc::unbounded_channel();
    let mut supervisor = Supervisor {
        adapter,
        workers: HashMap::new(),
        watched: HashSet::new(),
        connection_events: SelectAll::new(),
        quit,
    };
    let mut rescan = interval(RESCAN);
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;

    log::info!("watching Bluetooth devices");
    loop {
        // The first tick is immediate: initial scan.
        tokio::select! {
            _ = rescan.tick() => {}
            Some(event) = adapter_events.next() => {
                log::debug!("adapter event: {event:?}");
                // BlueZ may drop and recreate a device object when it disconnects: watch the
                // new object once it is back.
                if let AdapterEvent::DeviceRemoved(address) = event {
                    supervisor.watched.remove(&address);
                }
            }
            Some(address) = supervisor.connection_events.next() => log::debug!("{address}: connection changed"),
            _ = quit_requested.recv() => break,
            _ = terminate.recv() => break,
            _ = interrupt.recv() => break,
        }
        supervisor.reconcile().await;
    }

    log::info!("quitting");
    for (_, worker) in supervisor.workers.drain() {
        worker.abort();
        let _ = worker.await;
    }
    // Let the tray services process their shutdown request.
    tokio::time::sleep(Duration::from_millis(200)).await;
    Ok(())
}
