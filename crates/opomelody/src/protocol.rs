//! Command codes (16-bit, little-endian on the wire). A response carries the request code
//! with [`RESPONSE_BIT`] set and the request's sequence number.

pub const RESPONSE_BIT: u16 = 0x8000;

pub const HELLO: u16 = 0x0100;
pub const SUBSCRIPTION_LIST_REQ: u16 = 0x0200;
pub const SUBSCRIPTION_SET: u16 = 0x0205;
/// Unsolicited notification from the earbuds (sequence number 0xFF).
pub const NOTIFICATION: u16 = 0x0204;
/// Unsolicited notification: equalizer preset changed.
pub const EQ_NOTIFICATION: u16 = 0x0504;
/// Sent by the earbuds; answered with [`TIME_RET`] and the current Unix time.
pub const TIME_REQ: u16 = 0x0500;
pub const TIME_RET: u16 = 0x8500;

pub const BATTERY_REQ: u16 = 0x0106;
pub const ANC_REQ: u16 = 0x010C;
pub const ANC_SET: u16 = 0x0404;
pub const MISC_REQ: u16 = 0x010D;
pub const MISC_SET: u16 = 0x0403;
pub const EQ_PRESET_REQ: u16 = 0x010F;
pub const EQ_PRESET_SET: u16 = 0x0406;
pub const EQ_CUSTOM_REQ: u16 = 0x0122;
pub const EQ_CUSTOM_SET: u16 = 0x0418;
pub const BASS_LEVEL_REQ: u16 = 0x0124;
pub const BASS_LEVEL_SET: u16 = 0x041B;
pub const GOLDEN_PROFILE_A_REQ: u16 = 0x0115;
pub const GOLDEN_PROFILE_B_REQ: u16 = 0x011E;
pub const GOLDEN_PREPARE: u16 = 0x0411;
pub const GOLDEN_PROFILE_A_SET: u16 = 0x040E;
pub const GOLDEN_PROFILE_B_SET: u16 = 0x0415;
pub const FIND_DEVICE: u16 = 0x0400;
