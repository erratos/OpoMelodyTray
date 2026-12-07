//! Tray icons for earbuds: one icon per connected pair, shown when the earbuds connect and
//! removed when they disconnect.
//!
//! What is common to every model lives here: watching BlueZ, the icon, its tooltip and its
//! menu. What depends on the model is a [`Driver`], which talks to the earbuds and describes
//! what to show as a [`View`]. The `opomelody-tray` program uses the [`Buds4`] driver; another
//! program can add its own:
//!
//! ```no_run
//! # async fn example() -> anyhow::Result<()> {
//! use opomelody_tray::{App, Buds4};
//!
//! App::new("OpoMelodyTray").driver::<Buds4>().run().await
//! # }
//! ```

mod app;
mod buds4;
mod case_cache;
mod driver;
mod icon;
mod worker;

pub use app::App;
pub use bluer::{Address, Uuid};
pub use buds4::Buds4;
pub use driver::{Device, Driver, Entry, View};
pub use opomelody::buds4::Level;
