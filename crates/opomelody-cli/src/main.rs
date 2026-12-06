//! `opomelody`: control OnePlus Buds from the command line (unofficial).

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand, ValueEnum};
use opomelody::buds4::Level;
use opomelody::{AncMode, DeviceInfo, EqPreset, Notification, Session, Settings, Toggle, find_devices};
use tokio::sync::broadcast;
use tokio::time::{sleep, timeout};

/// Settle time before re-reading a setting that sends no notification.
const SETTLE: Duration = Duration::from_millis(1200);

#[derive(Parser)]
#[command(version, about = "Control OnePlus Buds over Bluetooth (unofficial, not affiliated with OnePlus)")]
struct Cli {
    /// Bluetooth address of the earbuds (default: the connected supported earbuds)
    #[arg(short, long, global = true)]
    device: Option<String>,
    /// Show the frames exchanged with the earbuds
    #[arg(short, long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List earbuds known to BlueZ that speak the OPO protocol
    Devices,
    /// Show battery and every setting
    Status,
    /// Game mode (low latency)
    Game { state: Switch },
    /// Noise control
    Anc { mode: AncArg },
    /// 3D audio
    Spatial { state: Switch },
    /// BassWave bass enhancement
    Basswave { state: Switch },
    /// BassWave level, from -5 to 5
    BasswaveLevel {
        #[arg(allow_negative_numbers = true, value_parser = clap::value_parser!(i8).range(-5..=5))]
        level: i8,
    },
    /// Golden Sound (personalised sound profile)
    GoldenSound { state: Switch },
    /// Equalizer preset
    Eq { preset: EqArg },
    /// Make the earbuds ring (loud: take them out of your ears first)
    Find { state: OnOff },
}

#[derive(Clone, Copy, ValueEnum)]
enum Switch {
    On,
    Off,
    Toggle,
}

#[derive(Clone, Copy, ValueEnum)]
enum OnOff {
    On,
    Off,
}

#[derive(Clone, Copy, ValueEnum)]
enum AncArg {
    Off,
    /// Noise cancellation at the current level
    On,
    High,
    Medium,
    Low,
    Auto,
    Adaptive,
    Transparency,
}

impl From<AncArg> for AncMode {
    fn from(a: AncArg) -> Self {
        match a {
            AncArg::Off => AncMode::Off,
            AncArg::On => AncMode::On,
            AncArg::High => AncMode::High,
            AncArg::Medium => AncMode::Medium,
            AncArg::Low => AncMode::Low,
            AncArg::Auto => AncMode::Auto,
            AncArg::Adaptive => AncMode::Adaptive,
            AncArg::Transparency => AncMode::Transparency,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum EqArg {
    Balanced,
    Serenade,
    Bass,
    Custom,
}

impl From<EqArg> for EqPreset {
    fn from(e: EqArg) -> Self {
        match e {
            EqArg::Balanced => EqPreset::Balanced,
            EqArg::Serenade => EqPreset::Serenade,
            EqArg::Bass => EqPreset::Bass,
            EqArg::Custom => EqPreset::Custom,
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    env_logger::Builder::new()
        .filter_level(if cli.verbose { log::LevelFilter::Debug } else { log::LevelFilter::Warn })
        .format_timestamp_millis()
        .init();

    let devices = find_devices().await.context("cannot query BlueZ")?;
    if let Command::Devices = cli.command {
        if devices.is_empty() {
            println!("No OPO earbuds known to BlueZ.");
        }
        for d in &devices {
            let support = if d.model.is_supported() { "supported" } else { "not supported yet" };
            let state = if d.connected { "connected" } else { "disconnected" };
            println!("{}  {}  ({state}, {support})", d.address, d.name);
        }
        return Ok(());
    }

    let device = pick_device(&devices, cli.device.as_deref())?;
    let channel = device.model.rfcomm_channel().ok_or_else(|| {
        anyhow!("{} is not supported yet: its values have not been verified", device.name)
    })?;
    let mut session = match Session::connect(device.address, channel).await {
        Ok(s) => s,
        Err(opomelody::Error::Io(e)) if e.kind() == std::io::ErrorKind::ResourceBusy => bail!(
            "the OPO channel of {} is in use by another program on this computer \
             (opomelody-tray?): only one connection at a time is possible",
            device.name
        ),
        Err(e) => return Err(e).with_context(|| format!("cannot open a session with {}", device.name)),
    };

    match cli.command {
        Command::Devices => unreachable!(),
        Command::Status => print_status(&device, &session.read_settings().await?),
        Command::Game { state } => switch(&mut session, Toggle::GameMode, state).await?,
        Command::Spatial { state } => switch(&mut session, Toggle::SpatialAudio, state).await?,
        Command::Basswave { state } => switch(&mut session, Toggle::BassWave, state).await?,
        Command::GoldenSound { state } => switch(&mut session, Toggle::GoldenSound, state).await?,
        Command::BasswaveLevel { level } => {
            session.set_bass_level(level).await?;
            sleep(SETTLE).await;
            println!("BassWave level: {}", session.read_bass_level().await?);
        }
        Command::Anc { mode } => {
            let mut events = session.notifications();
            session.set_anc(mode.into()).await?;
            let state = match wait_for(&mut events, |n| matches!(n, Notification::Anc(_))).await {
                Some(Notification::Anc(s)) => s,
                _ => {
                    sleep(SETTLE).await;
                    session.read_anc().await?
                }
            };
            println!("Noise control: {state}");
        }
        Command::Eq { preset } => {
            let mut events = session.notifications();
            session.set_eq(preset.into()).await?;
            let state = match wait_for(&mut events, |n| matches!(n, Notification::EqPreset(_))).await {
                Some(Notification::EqPreset(p)) => p,
                _ => {
                    sleep(SETTLE).await;
                    session.read_eq().await?
                }
            };
            println!("Equalizer: {state}");
        }
        Command::Find { state } => {
            let ring = matches!(state, OnOff::On);
            session.find(ring).await?;
            println!("{}", if ring { "Ringing (stop with: opomelody find off)" } else { "Ringing stopped" });
        }
    }
    Ok(())
}

fn pick_device(devices: &[DeviceInfo], wanted: Option<&str>) -> Result<DeviceInfo> {
    if let Some(addr) = wanted {
        return devices
            .iter()
            .find(|d| d.address.to_string().eq_ignore_ascii_case(addr))
            .cloned()
            .ok_or_else(|| anyhow!("no OPO earbuds with address {addr}"));
    }
    let connected: Vec<_> = devices.iter().filter(|d| d.connected).collect();
    match connected.as_slice() {
        [] => bail!("no OPO earbuds connected"),
        [one] => Ok((*one).clone()),
        several => {
            let supported: Vec<_> = several.iter().filter(|d| d.model.is_supported()).collect();
            match supported.as_slice() {
                [one] => Ok((**one).clone()),
                _ => bail!("several earbuds connected: choose one with --device (see: opomelody devices)"),
            }
        }
    }
}

async fn switch(session: &mut Session, t: Toggle, state: Switch) -> Result<()> {
    let target = match state {
        Switch::On => true,
        Switch::Off => false,
        Switch::Toggle => !session.read_toggle(t).await?,
    };
    let mut events = session.notifications();
    session.set_toggle(t, target).await?;
    let value = match wait_for(&mut events, |n| t == Toggle::GameMode && matches!(n, Notification::GameMode(_))).await {
        Some(Notification::GameMode(v)) => v,
        _ => {
            sleep(SETTLE).await;
            session.read_toggle(t).await?
        }
    };
    println!("{}: {}", t.label(), on_off(value));
    if value != target {
        bail!("{} did not change", t.label());
    }
    Ok(())
}

/// Waits up to 2 s for a notification matching `want` (only if one is expected).
async fn wait_for(
    events: &mut broadcast::Receiver<Notification>,
    want: impl Fn(&Notification) -> bool,
) -> Option<Notification> {
    timeout(Duration::from_secs(2), async {
        loop {
            match events.recv().await {
                Ok(n) if want(&n) => return Some(n),
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten()
}

fn on_off(v: bool) -> &'static str {
    if v { "on" } else { "off" }
}

fn print_status(device: &DeviceInfo, s: &Settings) {
    let unknown = || "?".to_string();
    let level = |l: Option<Level>| match l {
        Some(l) => format!("{}%{}", l.percent, if l.charging { " (charging)" } else { "" }),
        None => "-".to_string(),
    };
    println!("{} ({})", device.name, device.address);
    match &s.battery {
        // The earbuds report the case only while they sit in it (lid open): no mention otherwise.
        Some(b) => {
            let case = if b.case.is_some() { format!(", case {}", level(b.case)) } else { String::new() };
            println!("  Battery:       left {}, right {}{case}", level(b.left), level(b.right));
        }
        None => println!("  Battery:       ?"),
    }
    println!("  Noise control: {}", s.anc.map(|a| a.to_string()).unwrap_or_else(unknown));
    for t in Toggle::ALL {
        let mut line = s.toggle(t).map(|v| on_off(v).to_string()).unwrap_or_else(unknown);
        if t == Toggle::BassWave {
            if let Some(l) = s.bass_level {
                line.push_str(&format!(" (level {l})"));
            }
        }
        println!("  {:<14} {line}", format!("{}:", t.label()));
    }
    println!("  Equalizer:     {}", s.eq.map(|e| e.to_string()).unwrap_or_else(unknown));
}
