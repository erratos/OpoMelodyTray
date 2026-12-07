//! Driver of the OnePlus Buds 4.

use std::pin::Pin;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use opomelody::discovery::OPO_UUID;
use opomelody::{AncMode, AncState, EqPreset, Model, Notification, Session, Settings, Toggle};
use tokio::sync::broadcast;

use crate::driver::{Device, Driver, Entry, View};

const GAME_MODE_OVERLAY: &str = "input-gaming";

const ANC_CHOICES: [(AncMode, AncState, &str); 7] = [
    (AncMode::Off, AncState::Off, "Off"),
    (AncMode::High, AncState::High, "Noise cancellation: high"),
    (AncMode::Medium, AncState::Medium, "Noise cancellation: medium"),
    (AncMode::Low, AncState::Low, "Noise cancellation: low"),
    (AncMode::Auto, AncState::Auto, "Noise cancellation: auto"),
    (AncMode::Adaptive, AncState::Adaptive, "Adaptive"),
    (AncMode::Transparency, AncState::Transparency, "Transparency"),
];

const EQ_CHOICES: [(EqPreset, &str); 4] = [
    (EqPreset::Balanced, "Balanced"),
    (EqPreset::Serenade, "Serenade"),
    (EqPreset::Bass, "Bass"),
    (EqPreset::Custom, "Custom"),
];

const BASS_LEVELS: std::ops::RangeInclusive<i8> = -5..=5;

/// OnePlus Buds 4, over an OPO session.
pub struct Buds4 {
    name: String,
    session: Session,
    closed: Pin<Box<dyn Future<Output = ()> + Send>>,
    events: broadcast::Receiver<Notification>,
    settings: Settings,
    /// Set after "start ringing" was accepted, cleared by "stop ringing".
    ringing: bool,
}

/// Menu choices of the [`Buds4`] driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Toggle(Toggle, bool),
    Anc(AncMode),
    Eq(EqPreset),
    BassLevel(i8),
    Find(bool),
}

impl Driver for Buds4 {
    type Command = Command;

    /// To follow changes that send no notification (made from the phone, for example).
    const REFRESH: Duration = Duration::from_secs(300);

    fn supports(device: &Device) -> bool {
        device.uuids.contains(&OPO_UUID) && Model::from_name(&device.name) == Model::Buds4
    }

    async fn connect(device: &Device) -> Result<Self> {
        let Some(channel) = Model::Buds4.rfcomm_channel() else {
            bail!("model not supported");
        };
        let mut session = Session::connect(device.address, channel).await.context("cannot open a session")?;
        let closed = Box::pin(session.closed());
        let events = session.notifications();
        let settings = session.read_settings().await.context("cannot read the settings")?;
        log::info!("{}: {settings:?}", device.name);
        Ok(Buds4 { name: device.name.clone(), session, closed, events, settings, ringing: false })
    }

    fn view(&self) -> View<Command> {
        view(&self.settings, self.ringing)
    }

    async fn perform(&mut self, command: Command) -> Result<()> {
        let result = match command {
            Command::Toggle(t, on) => self.session.set_toggle(t, on).await,
            Command::Anc(mode) => self.session.set_anc(mode).await,
            Command::Eq(preset) => self.session.set_eq(preset).await,
            Command::BassLevel(level) => self.session.set_bass_level(level).await,
            Command::Find(ring) => self.session.find(ring).await,
        };
        match result {
            // Accepted: show the new value at once. Notifications and the next re-read confirm it.
            Ok(()) => match command {
                Command::Toggle(toggle, on) => self.settings.set_toggle(toggle, on),
                Command::Anc(mode) => {
                    if let Some(state) = mode.expected_state() {
                        self.settings.anc = Some(state);
                    }
                }
                Command::Eq(preset) => self.settings.eq = Some(preset),
                Command::BassLevel(level) => self.settings.bass_level = Some(level),
                Command::Find(ring) => self.ringing = ring,
            },
            Err(
                e @ (opomelody::Error::Rejected { .. }
                | opomelody::Error::Unsupported(_)
                | opomelody::Error::Protocol(_)),
            ) => {
                log::warn!("{command:?} refused: {e}");
                self.refresh().await?;
            }
            Err(e) => return Err(e.into()),
        }
        Ok(())
    }

    async fn refresh(&mut self) -> Result<()> {
        self.settings = self.session.read_settings().await?;
        Ok(())
    }

    async fn changed(&mut self) -> Result<()> {
        tokio::select! {
            () = &mut self.closed => bail!("connection closed"),
            event = self.events.recv() => match event {
                Ok(n) => {
                    log::debug!("{}: {n:?}", self.name);
                    self.settings.apply(&n);
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => bail!("connection closed"),
            },
        }
        Ok(())
    }
}

fn view(s: &Settings, ringing: bool) -> View<Command> {
    let anc_selected = s.anc.and_then(|a| ANC_CHOICES.iter().position(|c| c.1 == a));
    let anc_label = match (anc_selected, s.anc) {
        (Some(i), _) => ANC_CHOICES[i].2.to_string(),
        (None, Some(state)) => state.to_string(),
        (None, None) => "unknown".to_string(),
    };
    let eq_selected = s.eq.and_then(|e| EQ_CHOICES.iter().position(|c| c.0 == e));
    let eq_label = eq_selected.map(|i| EQ_CHOICES[i].1).unwrap_or("unknown");
    let bass_selected = s.bass_level.and_then(|l| BASS_LEVELS.clone().position(|x| x == l));
    let bass_label = s.bass_level.map(|l| format!("{l:+}")).unwrap_or_else(|| "unknown".into());
    let game = match s.game_mode {
        Some(true) => "on",
        Some(false) => "off",
        None => "unknown",
    };
    let toggle = |t: Toggle| Entry::Toggle {
        label: t.label().to_string(),
        checked: s.toggle(t).unwrap_or(false),
        command: s.toggle(t).map(|on| Command::Toggle(t, !on)),
    };
    let battery = s.battery.unwrap_or_default();

    View {
        left: battery.left,
        right: battery.right,
        case: battery.case,
        overlay: (s.game_mode == Some(true)).then_some(GAME_MODE_OVERLAY),
        details: vec![
            format!("Noise control: {anc_label}"),
            format!("Game mode: {game} (left click to toggle)"),
        ],
        left_click: s.game_mode.map(|on| Command::Toggle(Toggle::GameMode, !on)),
        entries: vec![
            toggle(Toggle::GameMode),
            Entry::Choice {
                label: format!("Noise control: {anc_label}"),
                options: ANC_CHOICES.iter().map(|c| (c.2.to_string(), Command::Anc(c.0))).collect(),
                selected: anc_selected,
            },
            Entry::Separator,
            toggle(Toggle::SpatialAudio),
            toggle(Toggle::BassWave),
            Entry::Choice {
                label: format!("BassWave level: {bass_label}"),
                options: BASS_LEVELS.map(|l| (format!("{l:+}"), Command::BassLevel(l))).collect(),
                selected: bass_selected,
            },
            toggle(Toggle::GoldenSound),
            Entry::Choice {
                label: format!("Equalizer: {eq_label}"),
                options: EQ_CHOICES.iter().map(|c| (c.1.to_string(), Command::Eq(c.0))).collect(),
                selected: eq_selected,
            },
            Entry::Separator,
            Entry::Submenu {
                label: if ringing { "Find my earbuds (ringing)" } else { "Find my earbuds" }.to_string(),
                entries: vec![
                    Entry::Action {
                        label: "Start ringing (loud: take them off first)".to_string(),
                        command: Command::Find(true),
                    },
                    Entry::Action { label: "Stop ringing".to_string(), command: Command::Find(false) },
                ],
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_click_toggles_game_mode() {
        let mut s = Settings { game_mode: Some(false), ..Default::default() };
        let v = view(&s, false);
        assert_eq!((v.left_click, v.overlay), (Some(Command::Toggle(Toggle::GameMode, true)), None));
        s.game_mode = Some(true);
        let v = view(&s, false);
        assert_eq!(v.left_click, Some(Command::Toggle(Toggle::GameMode, false)));
        assert_eq!(v.overlay, Some(GAME_MODE_OVERLAY));
    }

    #[test]
    fn unknown_settings_cannot_be_toggled() {
        let v = view(&Settings::default(), false);
        assert_eq!(v.left_click, None);
        let toggles = v.entries.iter().filter_map(|e| match e {
            Entry::Toggle { command, .. } => Some(*command),
            _ => None,
        });
        assert_eq!(toggles.collect::<Vec<_>>(), [None; 4]);
    }

    #[test]
    fn current_values_are_selected() {
        let s = Settings { bass_level: Some(-2), eq: Some(EqPreset::Bass), ..Default::default() };
        let selected: Vec<_> = view(&s, false)
            .entries
            .into_iter()
            .filter_map(|e| match e {
                Entry::Choice { label, selected, .. } => Some((label, selected)),
                _ => None,
            })
            .collect();
        assert_eq!(
            selected,
            [
                ("Noise control: unknown".to_string(), None),
                ("BassWave level: -2".to_string(), Some(3)),
                ("Equalizer: Bass".to_string(), Some(2)),
            ]
        );
    }
}
