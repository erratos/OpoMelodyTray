//! Settings of the OnePlus Buds 4, as observed in captures of the official app.
//!
//! Every payload written here was seen in a capture; values differ between models, so this
//! module must not be used with other earbuds without new captures.

use std::fmt;

use crate::protocol::*;
use crate::session::Session;
use crate::{Error, Result};

/// Settings read by the official app with one `MISC_REQ` (types listed in its own order).
const MISC_REQ_PAYLOAD: [u8; 10] = [0x09, 0x05, 0x04, 0x0b, 0x11, 0x18, 0x06, 0x1b, 0x1d, 0x1c];
const ANC_REQ_MODE: [u8; 2] = [0x01, 0x01];
const BASS_RANGE: [u8; 2] = [0xfb, 0x05]; // -5 ..= +5
const GOLDEN_PREPARE_PAYLOAD: [u8; 5] = [0x01, 0x01, 0x01, 0x00, 0x07];
/// Operation byte of `EQ_CUSTOM_SET` that applies a stored custom equalizer (the official
/// app uses `01` once, when it creates the curve: never sent here).
const EQ_CUSTOM_APPLY: u8 = 0x02;

/// On/off settings (written with `MISC_SET`, payload `[type, 0|1]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Toggle {
    GameMode,
    SpatialAudio,
    BassWave,
    GoldenSound,
}

impl Toggle {
    pub const ALL: [Toggle; 4] = [Toggle::GameMode, Toggle::SpatialAudio, Toggle::BassWave, Toggle::GoldenSound];

    fn code(self) -> u8 {
        match self {
            Toggle::GameMode => 0x06,
            Toggle::SpatialAudio => 0x1b,
            Toggle::BassWave => 0x1d,
            Toggle::GoldenSound => 0x0b,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Toggle::GameMode => "Game mode",
            Toggle::SpatialAudio => "3D audio",
            Toggle::BassWave => "BassWave",
            Toggle::GoldenSound => "Golden Sound",
        }
    }
}

/// Noise-control modes that can be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AncMode {
    Off,
    /// Noise cancellation at the earbuds' current/default level.
    On,
    High,
    Medium,
    Low,
    Auto,
    Adaptive,
    Transparency,
}

impl AncMode {
    fn payload(self) -> &'static [u8] {
        match self {
            AncMode::Off => &[0x01, 0x01, 0x01],
            AncMode::On => &[0x01, 0x01, 0x02],
            AncMode::Transparency => &[0x01, 0x01, 0x04],
            AncMode::Adaptive => &[0x01, 0x01, 0x00, 0x08],
            AncMode::High => &[0x01, 0x01, 0x10],
            AncMode::Medium => &[0x01, 0x01, 0x20],
            AncMode::Low => &[0x01, 0x01, 0x40],
            AncMode::Auto => &[0x01, 0x01, 0x80],
        }
    }
}

/// Noise-control state reported by the earbuds (16-bit code, one bit per state).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AncState {
    Off,
    High,
    Medium,
    Low,
    Auto,
    Transparency,
    Adaptive,
    Unknown(u16),
}

impl AncState {
    pub(crate) fn from_code(code: u16) -> Self {
        match code {
            0x0008 => AncState::Off,
            0x0010 => AncState::High,
            0x0020 => AncState::Medium,
            0x0040 => AncState::Low,
            0x0080 => AncState::Auto,
            0x0100 => AncState::Transparency,
            0x0800 => AncState::Adaptive,
            other => AncState::Unknown(other),
        }
    }
}

impl fmt::Display for AncState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AncState::Off => write!(f, "off"),
            AncState::High => write!(f, "noise cancellation (high)"),
            AncState::Medium => write!(f, "noise cancellation (medium)"),
            AncState::Low => write!(f, "noise cancellation (low)"),
            AncState::Auto => write!(f, "noise cancellation (auto)"),
            AncState::Transparency => write!(f, "transparency"),
            AncState::Adaptive => write!(f, "adaptive"),
            AncState::Unknown(code) => write!(f, "unknown (0x{code:04x})"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EqPreset {
    Balanced,
    Serenade,
    Bass,
    Custom,
    Unknown(u8),
}

impl EqPreset {
    pub(crate) fn from_code(code: u8) -> Self {
        match code {
            0x00 => EqPreset::Balanced,
            0x01 => EqPreset::Serenade,
            0x02 => EqPreset::Bass,
            0x04 => EqPreset::Custom,
            other => EqPreset::Unknown(other),
        }
    }
}

impl fmt::Display for EqPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EqPreset::Balanced => write!(f, "balanced"),
            EqPreset::Serenade => write!(f, "serenade"),
            EqPreset::Bass => write!(f, "bass"),
            EqPreset::Custom => write!(f, "custom"),
            EqPreset::Unknown(code) => write!(f, "unknown (0x{code:02x})"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Battery {
    pub left: Option<Level>,
    pub right: Option<Level>,
    pub case: Option<Level>,
}

impl Battery {
    /// Parses `count, (index, level)*` where index 1/2/3 = left/right/case and
    /// level = percent (7 bits) | 0x80 when charging.
    pub(crate) fn parse(p: &[u8]) -> Option<Self> {
        let (&count, pairs) = p.split_first()?;
        let mut battery = Battery::default();
        for pair in pairs.chunks_exact(2).take(usize::from(count)) {
            let level = Some(Level { percent: pair[1] & 0x7f, charging: pair[1] & 0x80 != 0 });
            match pair[0] {
                1 => battery.left = level,
                2 => battery.right = level,
                3 => battery.case = level,
                _ => {}
            }
        }
        Some(battery)
    }
}

/// Snapshot of every readable setting. `None` = could not be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub game_mode: Option<bool>,
    pub spatial_audio: Option<bool>,
    pub bass_wave: Option<bool>,
    pub golden_sound: Option<bool>,
    pub anc: Option<AncState>,
    pub eq: Option<EqPreset>,
    pub bass_level: Option<i8>,
    pub battery: Option<Battery>,
}

impl Settings {
    pub fn toggle(&self, t: Toggle) -> Option<bool> {
        match t {
            Toggle::GameMode => self.game_mode,
            Toggle::SpatialAudio => self.spatial_audio,
            Toggle::BassWave => self.bass_wave,
            Toggle::GoldenSound => self.golden_sound,
        }
    }
}

impl Session {
    /// Reads all misc on/off settings: map of type code -> value.
    async fn read_misc(&mut self) -> Result<Vec<(u8, bool)>> {
        let p = self.request_ok(MISC_REQ, &MISC_REQ_PAYLOAD).await?;
        let (&count, body) = p.split_first().ok_or_else(|| Error::Protocol("empty misc answer".into()))?;
        Ok(body.chunks_exact(2).take(usize::from(count)).map(|c| (c[0], c[1] == 1)).collect())
    }

    pub async fn read_toggle(&mut self, t: Toggle) -> Result<bool> {
        self.read_misc()
            .await?
            .into_iter()
            .find(|(code, _)| *code == t.code())
            .map(|(_, v)| v)
            .ok_or_else(|| Error::Protocol(format!("{} missing from answer", t.label())))
    }

    pub async fn read_anc(&mut self) -> Result<AncState> {
        let p = self.request_ok(ANC_REQ, &ANC_REQ_MODE).await?;
        match p.as_slice() {
            [0x01, _, lo, hi, ..] => Ok(AncState::from_code(u16::from_le_bytes([*lo, *hi]))),
            _ => Err(Error::Protocol("noise-control answer".into())),
        }
    }

    pub async fn read_eq(&mut self) -> Result<EqPreset> {
        let p = self.request_ok(EQ_PRESET_REQ, &[]).await?;
        p.first().map(|&c| EqPreset::from_code(c)).ok_or_else(|| Error::Protocol("equalizer answer".into()))
    }

    pub async fn read_bass_level(&mut self) -> Result<i8> {
        let p = self.request_ok(BASS_LEVEL_REQ, &[]).await?;
        match p.as_slice() {
            [_, _, level, ..] => Ok(*level as i8),
            _ => Err(Error::Protocol("BassWave level answer".into())),
        }
    }

    pub async fn read_battery(&mut self) -> Result<Battery> {
        let p = self.request_ok(BATTERY_REQ, &[]).await?;
        Battery::parse(&p).ok_or_else(|| Error::Protocol("battery answer".into()))
    }

    /// Reads everything; a setting that fails to read is left as `None`.
    pub async fn read_settings(&mut self) -> Result<Settings> {
        let mut s = Settings::default();
        if let Ok(misc) = self.read_misc().await {
            for (code, value) in misc {
                match Toggle::ALL.iter().find(|t| t.code() == code) {
                    Some(Toggle::GameMode) => s.game_mode = Some(value),
                    Some(Toggle::SpatialAudio) => s.spatial_audio = Some(value),
                    Some(Toggle::BassWave) => s.bass_wave = Some(value),
                    Some(Toggle::GoldenSound) => s.golden_sound = Some(value),
                    None => {}
                }
            }
        }
        s.anc = self.read_anc().await.ok();
        s.eq = self.read_eq().await.ok();
        s.bass_level = self.read_bass_level().await.ok();
        s.battery = self.read_battery().await.ok();
        Ok(s)
    }

    pub async fn set_toggle(&mut self, t: Toggle, on: bool) -> Result<()> {
        if t == Toggle::GoldenSound && on {
            return self.golden_sound_on().await;
        }
        self.request_ok(MISC_SET, &[t.code(), u8::from(on)]).await.map(drop)
    }

    /// Replays the official app: read both personal profiles, send them back unchanged,
    /// then switch the setting on. The profiles are never modified.
    async fn golden_sound_on(&mut self) -> Result<()> {
        let profile_a = self.request_ok(GOLDEN_PROFILE_A_REQ, &[]).await?;
        let profile_b = self.request_ok(GOLDEN_PROFILE_B_REQ, &[]).await?;
        if profile_a.is_empty() || profile_b.is_empty() {
            return Err(Error::Protocol("empty Golden Sound profile: nothing sent".into()));
        }
        self.request_ok(GOLDEN_PREPARE, &GOLDEN_PREPARE_PAYLOAD).await?;
        self.request_ok(GOLDEN_PROFILE_A_SET, &profile_a).await?;
        self.request_ok(GOLDEN_PROFILE_B_SET, &profile_b).await?;
        self.request_ok(MISC_SET, &[Toggle::GoldenSound.code(), 1]).await.map(drop)
    }

    pub async fn set_anc(&mut self, mode: AncMode) -> Result<()> {
        self.request_ok(ANC_SET, mode.payload()).await.map(drop)
    }

    pub async fn set_eq(&mut self, preset: EqPreset) -> Result<()> {
        match preset {
            EqPreset::Balanced => self.request_ok(EQ_PRESET_SET, &[0x00]).await.map(drop),
            EqPreset::Serenade => self.request_ok(EQ_PRESET_SET, &[0x01]).await.map(drop),
            EqPreset::Bass => self.request_ok(EQ_PRESET_SET, &[0x02]).await.map(drop),
            EqPreset::Custom => self.custom_eq_on().await,
            EqPreset::Unknown(_) => Err(Error::Unsupported("unknown equalizer preset".into())),
        }
    }

    /// Replays the official app: read the custom equalizer stored in the earbuds and send it
    /// back unchanged to select it. The curve is never modified.
    async fn custom_eq_on(&mut self) -> Result<()> {
        let stored = self.request_ok(EQ_CUSTOM_REQ, &[]).await?;
        let record = custom_eq_record(&stored)?;
        let mut payload = vec![EQ_CUSTOM_APPLY];
        payload.extend_from_slice(record);
        self.request_ok(EQ_CUSTOM_SET, &payload).await.map(drop)
    }

    pub async fn set_bass_level(&mut self, level: i8) -> Result<()> {
        if !(-5..=5).contains(&level) {
            return Err(Error::Unsupported("BassWave level must be between -5 and 5".into()));
        }
        self.request_ok(BASS_LEVEL_SET, &[BASS_RANGE[0], BASS_RANGE[1], level as u8]).await.map(drop)
    }

    /// Starts (`true`) or stops (`false`) the "find my earbuds" ringing. Loud!
    pub async fn find(&mut self, ring: bool) -> Result<()> {
        self.request_ok(FIND_DEVICE, &[u8::from(ring)]).await.map(drop)
    }
}

impl AncMode {
    /// State the earbuds report once this mode is applied (`None` for `On`: it keeps the
    /// current noise-cancellation level, which is not known in advance).
    pub fn expected_state(self) -> Option<AncState> {
        match self {
            AncMode::Off => Some(AncState::Off),
            AncMode::On => None,
            AncMode::High => Some(AncState::High),
            AncMode::Medium => Some(AncState::Medium),
            AncMode::Low => Some(AncState::Low),
            AncMode::Auto => Some(AncState::Auto),
            AncMode::Adaptive => Some(AncState::Adaptive),
            AncMode::Transparency => Some(AncState::Transparency),
        }
    }
}

impl Settings {
    pub fn set_toggle(&mut self, t: Toggle, value: bool) {
        let slot = match t {
            Toggle::GameMode => &mut self.game_mode,
            Toggle::SpatialAudio => &mut self.spatial_audio,
            Toggle::BassWave => &mut self.bass_wave,
            Toggle::GoldenSound => &mut self.golden_sound,
        };
        *slot = Some(value);
    }

    /// Updates the snapshot from a notification. A battery notification carries the same
    /// list as a battery read (a missing level = not available, e.g. the case when the
    /// earbuds are worn), so it replaces the battery state.
    pub fn apply(&mut self, n: &crate::Notification) {
        use crate::Notification;
        match n {
            Notification::GameMode(v) => self.game_mode = Some(*v),
            Notification::Anc(state) => self.anc = Some(*state),
            Notification::EqPreset(preset) => self.eq = Some(*preset),
            Notification::Battery(b) => self.battery = Some(*b),
            Notification::Other { .. } => {}
        }
    }
}

/// Extracts the stored curve from an `EQ_CUSTOM_REQ` answer (status byte removed):
/// `count, active, fa 06, id, name length, name (UTF-8), band count, (Hz u16 LE, gain)*`.
/// Only one curve is supported, and the whole answer must match this layout: otherwise
/// nothing is sent.
fn custom_eq_record(stored: &[u8]) -> Result<&[u8]> {
    match stored.first() {
        Some(0) | None => {
            return Err(Error::Unsupported(
                "no custom equalizer stored in the earbuds: create one with the official app".into(),
            ));
        }
        Some(1) => {}
        Some(_) => return Err(Error::Unsupported("several custom equalizers: not supported yet".into())),
    }
    let record = stored.get(2..).unwrap_or_default();
    let bad = || Error::Protocol("custom equalizer: unexpected layout, nothing sent".into());
    let name_len = usize::from(*record.get(3).ok_or_else(bad)?);
    let bands = usize::from(*record.get(4 + name_len).ok_or_else(bad)?);
    if record.len() != 4 + name_len + 1 + bands * 3 {
        return Err(bad());
    }
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_parses_capture() {
        // Notification 0x0204 payload "01 02 01 5a 02 5a" without its type byte.
        let b = Battery::parse(&[0x02, 0x01, 0x5a, 0x02, 0x5a]).unwrap();
        assert_eq!(b.left, Some(Level { percent: 90, charging: false }));
        assert_eq!(b.right, Some(Level { percent: 90, charging: false }));
        assert_eq!(b.case, None);
    }

    #[test]
    fn anc_payloads_match_capture() {
        assert_eq!(AncMode::Off.payload(), &[1, 1, 1]);
        assert_eq!(AncMode::Adaptive.payload(), &[1, 1, 0, 8]);
        assert_eq!(AncState::from_code(0x0800), AncState::Adaptive);
        assert_eq!(AncState::from_code(0x0010), AncState::High);
    }

    /// Synthetic answer to `EQ_CUSTOM_REQ`, same layout as the captured ones: one curve named
    /// "My EQ", preset id 04, 6 bands.
    const STORED_EQ: [u8; 32] = [
        0x01, 0x00, 0xfa, 0x06, 0x04, 0x05, b'M', b'y', b' ', b'E', b'Q', 0x06, 0x3e, 0x00, 0x02, 0xfa,
        0x00, 0xff, 0xe8, 0x03, 0x00, 0xa0, 0x0f, 0x01, 0x40, 0x1f, 0x00, 0x80, 0x3e, 0xfe, 0x00, 0x00,
    ];

    #[test]
    fn custom_eq_record_is_extracted_unchanged() {
        let stored = &STORED_EQ[..30];
        assert_eq!(custom_eq_record(stored).unwrap(), &stored[2..]);
    }

    #[test]
    fn custom_eq_record_is_checked() {
        // No curve stored.
        assert!(custom_eq_record(&[0x00]).is_err());
        // Trailing bytes: layout not understood, nothing sent.
        assert!(custom_eq_record(&STORED_EQ).is_err());
        // Truncated.
        assert!(custom_eq_record(&STORED_EQ[..20]).is_err());
        // Two curves: not supported.
        let mut two = STORED_EQ[..30].to_vec();
        two[0] = 0x02;
        assert!(custom_eq_record(&two).is_err());
    }
}
