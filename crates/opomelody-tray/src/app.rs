//! Watches BlueZ and keeps one worker per connected device that a driver supports.

use std::collections::{HashMap, HashSet};
use std::pin::Pin;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use bluer::{Adapter, AdapterEvent, Address, DeviceEvent, DeviceProperty};
use futures_util::stream::{SelectAll, Stream, StreamExt};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::driver::{Device, Driver};
use crate::worker;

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

/// A running worker, stopped (and its icon removed) when dropped.
struct Worker(JoinHandle<()>);

impl Drop for Worker {
    fn drop(&mut self) {
        self.0.abort();
    }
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
        let (quit, mut quit_requested) = mpsc::unbounded_channel();
        let program = Program { name: self.name, quit };
        let mut terminate = signal(SignalKind::terminate())?;
        let mut interrupt = signal(SignalKind::interrupt())?;
        tokio::select! {
            result = watch_adapter(&self.drivers, &program) => return result,
            _ = quit_requested.recv() => {}
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        log::info!("quitting");
        // Let the workers stop and the tray services process their shutdown request.
        tokio::time::sleep(Duration::from_millis(200)).await;
        Ok(())
    }
}

/// Follows the Bluetooth adapter, which goes away when the Bluetooth service restarts, when a
/// USB adapter is unplugged, or on some machines during suspend.
async fn watch_adapter(drivers: &[DriverEntry], program: &Program) -> Result<()> {
    let session = bluer::Session::new().await.context("cannot reach BlueZ")?;
    let mut session_events = Box::pin(session.events().await?);
    loop {
        match session.default_adapter().await {
            // Returns when the adapter is removed, or only loses a D-Bus interface: look again.
            Ok(adapter) => watch_devices(adapter, drivers, program).await?,
            Err(e) => {
                log::warn!("no Bluetooth adapter ({e}): waiting for one");
                if session_events.next().await.is_none() {
                    bail!("connection to BlueZ lost");
                }
            }
        }
    }
}

/// Runs until BlueZ stops reporting the adapter's events.
async fn watch_devices(adapter: Adapter, drivers: &[DriverEntry], program: &Program) -> Result<()> {
    let mut adapter_events = Box::pin(adapter.events().await?);
    let mut supervisor = Supervisor {
        adapter,
        drivers,
        workers: HashMap::new(),
        watched: HashSet::new(),
        connection_events: SelectAll::new(),
        program,
    };
    log::info!("watching Bluetooth devices");
    loop {
        supervisor.reconcile().await;
        tokio::select! {
            event = adapter_events.next() => {
                let Some(event) = event else { return Ok(()) };
                log::debug!("adapter event: {event:?}");
                // BlueZ may drop and recreate a device object when it disconnects: watch the
                // new object once it is back.
                if let AdapterEvent::DeviceRemoved(address) = event {
                    supervisor.watched.remove(&address);
                }
            }
            Some(address) = supervisor.connection_events.next() => log::debug!("{address}: connection changed"),
        }
    }
}

struct Supervisor<'a> {
    adapter: Adapter,
    drivers: &'a [DriverEntry],
    /// One worker (connection + icon) per connected supported device.
    workers: HashMap<Address, Worker>,
    /// Devices whose connection changes are already watched.
    watched: HashSet<Address>,
    connection_events: ConnectionEvents,
    program: &'a Program,
}

impl Supervisor<'_> {
    /// Starts or stops workers so that exactly the connected supported devices have one.
    async fn reconcile(&mut self) {
        let addresses = match self.adapter.device_addresses().await {
            Ok(a) => a,
            Err(e) => {
                log::warn!("cannot list Bluetooth devices: {e}");
                return;
            }
        };
        let mut connected = Vec::new();
        for address in addresses {
            match self.examine(address).await {
                Ok(found) => connected.extend(found),
                // Removed in the meantime.
                Err(e) => log::debug!("{address}: {e}"),
            }
        }
        self.workers.retain(|address, _| {
            let keep = connected.iter().any(|(d, _)| d.address == *address);
            if !keep {
                log::info!("{address}: disconnected, removing its icon");
            }
            keep
        });
        for (device, start) in connected {
            if !self.workers.contains_key(&device.address) {
                log::info!("{} ({}): connected", device.name, device.address);
                self.workers.insert(device.address, Worker(start(device, self.program.clone())));
            }
        }
    }

    /// Watches a device if a driver supports it. Returns it, with the function that starts its
    /// worker, if it is connected.
    async fn examine(
        &mut self,
        address: Address,
    ) -> bluer::Result<Option<(Device, fn(Device, Program) -> JoinHandle<()>)>> {
        let bluez = self.adapter.device(address)?;
        let mut device = Device {
            address,
            name: bluez.name().await?.unwrap_or_default(),
            uuids: bluez.uuids().await?.unwrap_or_default(),
            connected: false,
        };
        let Some(driver) = self.drivers.iter().find(|d| (d.supports)(&device)) else {
            return Ok(None);
        };
        if !self.watched.contains(&address) {
            self.watch(&bluez).await?;
            self.watched.insert(address);
        }
        // Read once watched: no change can be missed.
        device.connected = bluez.is_connected().await?;
        Ok(device.connected.then_some((device, driver.start)))
    }

    /// Adds the device's connection changes to the watched events.
    async fn watch(&mut self, device: &bluer::Device) -> bluer::Result<()> {
        let address = device.address();
        let events = device.events().await?;
        let connection_changes = events.filter_map(move |e| async move {
            matches!(e, DeviceEvent::PropertyChanged(DeviceProperty::Connected(_))).then_some(address)
        });
        self.connection_events.push(Box::pin(connection_changes));
        Ok(())
    }
}
