//! The tray icon of one pair of earbuds and its menu.
//!
//! Left click toggles game mode; right click opens the menu. Menu callbacks only send an
//! [`Action`] to the worker, which talks to the earbuds and then updates the shown state.

use std::path::PathBuf;

use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{Category, MenuItem, ToolTip};
use opomelody::buds4::Level;
use opomelody::{AncMode, AncState, DeviceInfo, EqPreset, Settings, Toggle};
use tokio::sync::mpsc::UnboundedSender;

use crate::case_cache;

use crate::worker::Action;

const ICON: &str = "audio-headphones";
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

pub struct BudsTray {
    name: String,
    id: String,
    pub settings: Settings,
    /// Set after "start ringing" was accepted, cleared by "stop ringing".
    pub ringing: bool,
    /// Last case level seen (kept on disk, see [`case_cache`]).
    last_case: Option<u8>,
    case_file: Option<PathBuf>,
    actions: UnboundedSender<Action>,
    quit: UnboundedSender<()>,
}

impl BudsTray {
    pub fn new(
        device: &DeviceInfo,
        settings: Settings,
        actions: UnboundedSender<Action>,
        quit: UnboundedSender<()>,
    ) -> Self {
        let id = format!("opomelody_{}", device.address.to_string().replace(':', "").to_lowercase());
        let case_file = case_cache::path(device.address);
        let last_case = case_file.as_ref().and_then(case_cache::load);
        BudsTray { name: device.name.clone(), id, settings, ringing: false, last_case, case_file, actions, quit }
    }

    /// Records the case level when the earbuds report a new one. Returns the file to update.
    pub fn note_case(&mut self) -> Option<(PathBuf, u8)> {
        let percent = self.settings.battery.and_then(|b| b.case)?.percent;
        if self.last_case == Some(percent) {
            return None;
        }
        self.last_case = Some(percent);
        Some((self.case_file.clone()?, percent))
    }

    fn send(&self, action: Action) {
        // Fails only while the worker is stopping: nothing to do then.
        let _ = self.actions.send(action);
    }

    fn earbuds_text(&self) -> String {
        let level = |l: Option<Level>| l.map(level_text).unwrap_or_else(|| "–".to_string());
        match &self.settings.battery {
            Some(b) => format!("L {} · R {}", level(b.left), level(b.right)),
            None => "battery unknown".to_string(),
        }
    }

    /// Case level and whether the earbuds just reported it. The earbuds report the case only
    /// while they sit in it (lid open); otherwise the last known level is returned, as stale.
    fn case_status(&self) -> Option<(String, bool)> {
        match self.settings.battery.and_then(|b| b.case) {
            Some(level) => Some((level_text(level), true)),
            None => self.last_case.map(|p| (format!("{p}%"), false)),
        }
    }

    fn anc_label(&self) -> String {
        match self.settings.anc {
            Some(state) => ANC_CHOICES
                .iter()
                .find(|c| c.1 == state)
                .map(|c| c.2.to_string())
                .unwrap_or_else(|| state.to_string()),
            None => "unknown".to_string(),
        }
    }

    fn toggle_item(&self, t: Toggle, label: &str) -> MenuItem<Self> {
        let value = self.settings.toggle(t);
        CheckmarkItem {
            label: label.to_string(),
            enabled: value.is_some(),
            checked: value.unwrap_or(false),
            activate: Box::new(move |tray: &mut Self| {
                if let Some(v) = tray.settings.toggle(t) {
                    tray.send(Action::Toggle(t, !v));
                }
            }),
            ..Default::default()
        }
        .into()
    }

    fn radio_submenu(
        label: String,
        options: Vec<String>,
        selected: Option<usize>,
        select: impl Fn(&mut Self, usize) + Send + 'static,
    ) -> MenuItem<Self> {
        let count = options.len();
        let group = RadioGroup {
            // An index past the end selects nothing (value unknown).
            selected: selected.unwrap_or(count),
            select: Box::new(select),
            options: options.into_iter().map(|label| RadioItem { label, ..Default::default() }).collect(),
        };
        SubMenu { label, submenu: vec![group.into()], ..Default::default() }.into()
    }
}

impl ksni::Tray for BudsTray {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn title(&self) -> String {
        self.name.clone()
    }

    fn category(&self) -> Category {
        Category::Hardware
    }

    fn icon_name(&self) -> String {
        ICON.into()
    }

    fn overlay_icon_name(&self) -> String {
        if self.settings.game_mode == Some(true) { GAME_MODE_OVERLAY.into() } else { String::new() }
    }

    fn tool_tip(&self) -> ToolTip {
        let case = match self.case_status() {
            Some((level, true)) => format!(" · case {level}"),
            // Plasma renders it as Qt StyledText: <font color> works, <span style> is ignored.
            Some((level, false)) => format!(r##" · <font color="#808080">(case {level})</font>"##),
            None => String::new(),
        };
        let game = match self.settings.game_mode {
            Some(true) => "on",
            Some(false) => "off",
            None => "unknown",
        };
        ToolTip {
            title: self.name.clone(),
            // Plasma shows the description as styled text (Text.AutoText): <br> for line breaks.
            description: format!(
                "{}{case}<br>Noise control: {}<br>Game mode: {game} (left click to toggle)",
                self.earbuds_text(),
                self.anc_label()
            ),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        if let Some(on) = self.settings.game_mode {
            self.send(Action::Toggle(Toggle::GameMode, !on));
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let s = &self.settings;
        let anc_selected = s.anc.and_then(|a| ANC_CHOICES.iter().position(|c| c.1 == a));
        let eq_selected = s.eq.and_then(|e| EQ_CHOICES.iter().position(|c| c.0 == e));
        let bass_selected = s.bass_level.and_then(|l| BASS_LEVELS.clone().position(|x| x == l));
        let eq_label = eq_selected.map(|i| EQ_CHOICES[i].1.to_string()).unwrap_or_else(|| "unknown".into());
        let bass_label = s.bass_level.map(|l| format!("{l:+}")).unwrap_or_else(|| "unknown".into());

        let mut items: Vec<MenuItem<Self>> =
            vec![StandardItem { label: self.earbuds_text(), ..Default::default() }.into()];
        // A stale case level is shown greyed (disabled item) and in parentheses.
        if let Some((level, fresh)) = self.case_status() {
            let label = if fresh { format!("Case {level}") } else { format!("(Case {level})") };
            items.push(StandardItem { label, enabled: fresh, ..Default::default() }.into());
        }
        items.extend([
            MenuItem::Separator,
            self.toggle_item(Toggle::GameMode, "Game mode"),
            Self::radio_submenu(
                format!("Noise control: {}", self.anc_label()),
                ANC_CHOICES.iter().map(|c| c.2.to_string()).collect(),
                anc_selected,
                |tray, i| tray.send(Action::Anc(ANC_CHOICES[i].0)),
            ),
            MenuItem::Separator,
            self.toggle_item(Toggle::SpatialAudio, "3D audio"),
            self.toggle_item(Toggle::BassWave, "BassWave"),
            Self::radio_submenu(
                format!("BassWave level: {bass_label}"),
                BASS_LEVELS.map(|l| format!("{l:+}")).collect(),
                bass_selected,
                |tray, i| {
                    if let Some(level) = BASS_LEVELS.clone().nth(i) {
                        tray.send(Action::BassLevel(level));
                    }
                },
            ),
            self.toggle_item(Toggle::GoldenSound, "Golden Sound"),
            Self::radio_submenu(
                format!("Equalizer: {eq_label}"),
                EQ_CHOICES.iter().map(|c| c.1.to_string()).collect(),
                eq_selected,
                |tray, i| tray.send(Action::Eq(EQ_CHOICES[i].0)),
            ),
            MenuItem::Separator,
            SubMenu {
                label: if self.ringing { "Find my earbuds (ringing)".into() } else { "Find my earbuds".into() },
                submenu: vec![
                    StandardItem {
                        label: "Start ringing (loud: take them off first)".into(),
                        activate: Box::new(|tray: &mut Self| tray.send(Action::Find(true))),
                        ..Default::default()
                    }
                    .into(),
                    StandardItem {
                        label: "Stop ringing".into(),
                        activate: Box::new(|tray: &mut Self| tray.send(Action::Find(false))),
                        ..Default::default()
                    }
                    .into(),
                ],
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Refresh".into(),
                icon_name: "view-refresh".into(),
                activate: Box::new(|tray: &mut Self| tray.send(Action::Refresh)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit OpoMelodyTray".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.quit.send(());
                }),
                ..Default::default()
            }
            .into(),
        ]);
        items
    }
}

fn level_text(l: Level) -> String {
    format!("{}%{}", l.percent, if l.charging { " ⚡" } else { "" })
}
