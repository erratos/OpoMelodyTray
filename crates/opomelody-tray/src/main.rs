//! `opomelody-tray`: one tray icon per connected pair of supported earbuds.

use anyhow::Result;
use opomelody_tray::{App, Buds4};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    env_logger::Builder::new().filter_level(log::LevelFilter::Info).parse_default_env().init();
    App::new("OpoMelodyTray").driver::<Buds4>().run().await
}
