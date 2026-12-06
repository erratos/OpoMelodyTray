//! Last known battery level of the charging case.
//!
//! The earbuds report the case only while they sit in it with the lid open, so the last
//! value is kept on disk, one small file per device:
//! `$XDG_CACHE_HOME/opomelody/case-<address>` (default `~/.cache/opomelody/`), holding the
//! percentage as text.

use std::path::PathBuf;

use bluer::Address;

pub fn path(address: Address) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    let name = format!("case-{}", address.to_string().replace(':', "").to_lowercase());
    Some(base.join("opomelody").join(name))
}

pub fn load(path: &PathBuf) -> Option<u8> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok().filter(|p| *p <= 100)
}

pub fn save(path: &PathBuf, percent: u8) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, format!("{percent}\n"))
}
