//! Unofficial implementation of the OPO protocol used by OnePlus/OPPO earbuds and the
//! HeyMelody app, over Bluetooth Classic RFCOMM (BlueZ).
//!
//! Only frames observed in captures of the official app are sent, and only to models
//! whose values have been verified (currently: OnePlus Buds 4).

pub mod buds4;
pub mod discovery;
mod error;
pub mod frame;
pub mod protocol;
pub mod session;

pub use buds4::{AncMode, AncState, Battery, EqPreset, Settings, Toggle};
pub use discovery::{DeviceInfo, Model, find_devices, find_devices_on};
pub use error::{Error, Result};
pub use session::{Notification, Session};
