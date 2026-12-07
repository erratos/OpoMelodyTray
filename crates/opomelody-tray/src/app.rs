//! Watches BlueZ and keeps one worker per connected device that a driver supports.

use std::collections::{HashMap, HashSet};
use std::pin::Pin;
use std::time::Duration;

use anyhow::{Context, Result};
use bluer::{Adapter, AdapterEvent, Address, DeviceEvent, DeviceProperty};
use futures_util::stream::{SelectAll, Stream, StreamExt};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::interval;

use crate::driver::{Device, Driver};
use crate::worker;

/// Safety net: full rescan even without any BlueZ event.
const RESCAN: Duration = Duration::from_secs(60);

type ConnectionEvents = SelectAll<Pin<Box<dyn Stream<Item = Address> + Send>>>;

/// What every worker needs to know about the program.
#[derive(Clone)]
pub(crate) struct Program {
    pub name: &'static str,
    pub quit: mpsc::UnboundedSender<()>,
}

/// A [`Driver`], with its type erased.
struct DriverEntry {
    supports: fn(&Device) -> bool,
    start: fn(Device, Program) -> JoinHandle<()>,
}

/// The tray program: stays running without any icon until supported earbuds connect.
pub struct App {
    name: &'static str,
    drivers: Vec<DriverEntry>,
}

impl App {
    /// `name` is shown in the "Quit" menu entry.
    pub fn new(name: &'static str) -> Self {
        App { name, drivers: Vec::new() }
    }

    /// Adds a driver. The first one that supports a device handles it.
    pub fn driver<D: Driver>(mut self) -> Self {
        self.drivers.push(DriverEntry {
            supports: D::supports,
            start: |device, program| tokio::spawn(worker::run::<D>(device, program)),
        });
        self
    }

    /// Runs until "Quit" is chosen in a menu, or SIGTERM or SIGINT is received.
    pub async fn run(self) -> Result<()> {
        let session = bluer::Session::new().await.context("cannot reach BlueZ")?;
        let adapter = session.default_adapter().await.context("no Bluetooth adapter")?;
        let mut adapter_events = Box::pin(adapter.events().await?);
        let (quit, mut quit_requested) = mpsc::unbounded_channel();
        let mut supervisor = Supervisor {
            adapter,
            drivers: self.drivers,
            workers: HashMap::new(),
            watched: HashSet::new(),
            connection_events: SelectAll::new(),
            program: Program { name: self.name, quit },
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
}

struct Supervisor {
    adapter: Adapter,
    drivers: Vec<DriverEntry>,
    /// One worker (connection + icon) per connected supported device.
    workers: HashMap<Address, JoinHandle<()>>,
    /// Devices whose connection changes are already watched.
    watched: HashSet<Address>,
    connection_events: ConnectionEvents,
    program: Program,
}

impl Supervisor {
    /// Starts or stops workers so that exactly the connected supported devices have one.
    async fn reconcile(&mut self) {
        let devices = match self.supported_devices().await {
            Ok(d) => d,
            Err(e) => {
                log::warn!("cannot list Bluetooth devices: {e}");
                return;
            }
        };
        for (d, _) in &devices {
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
            devices.iter().filter(|(d, _)| d.connected).map(|(d, _)| d.address).collect();
        self.workers.retain(|addr, w| {
            let keep = wanted.contains(addr);
            if !keep {
                log::info!("{addr}: disconnected, removing its icon");
                w.abort();
            }
            keep
        });
        for (d, start) in devices.into_iter().filter(|(d, _)| d.connected) {
            if !self.workers.contains_key(&d.address) {
                log::info!("{} ({}): connected", d.name, d.address);
                self.workers.insert(d.address, start(d, self.program.clone()));
            }
        }
    }

    /// Devices known to BlueZ that a driver supports, with the function that starts its worker.
    async fn supported_devices(&self) -> bluer::Result<Vec<(Device, fn(Device, Program) -> JoinHandle<()>)>> {
        let mut found = Vec::new();
        for address in self.adapter.device_addresses().await? {
            let device = self.describe(address).await?;
            if let Some(driver) = self.drivers.iter().find(|d| (d.supports)(&device)) {
                found.push((device, driver.start));
            }
        }
        Ok(found)
    }

    async fn describe(&self, address: Address) -> bluer::Result<Device> {
        let device = self.adapter.device(address)?;
        Ok(Device {
            address,
            name: device.name().await?.unwrap_or_default(),
            uuids: device.uuids().await?.unwrap_or_default(),
            connected: device.is_connected().await?,
        })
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
