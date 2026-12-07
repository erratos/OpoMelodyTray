//! What a model of earbuds provides: a connection ([`Driver`]) and a description of what the
//! icon shows ([`View`]), independent of the tray library.

use std::collections::HashSet;
use std::fmt::Debug;
use std::time::Duration;

use anyhow::Result;
use bluer::{Address, Uuid};
use opomelody::buds4::Level;

/// A device known to BlueZ.
#[derive(Debug, Clone)]
pub struct Device {
    pub address: Address,
    pub name: String,
    /// Service UUIDs announced by the device.
    pub uuids: HashSet<Uuid>,
    pub connected: bool,
}

/// One model of earbuds. A value is an open connection to a connected pair, together with
/// its last known settings; it is dropped when the earbuds disconnect.
///
/// An error from `connect`, `changed`, `perform` or `refresh` means that the connection is
/// lost: the icon is removed and a new connection attempted a few seconds later.
pub trait Driver: Sized + Send + 'static {
    /// What the menu can ask for.
    type Command: Clone + Debug + Send + 'static;

    /// Time between two full re-reads of the settings.
    const REFRESH: Duration;

    /// Whether this driver handles `device`.
    fn supports(device: &Device) -> bool;

    /// Connects to the earbuds and reads their settings.
    fn connect(device: &Device) -> impl Future<Output = Result<Self>> + Send;

    /// What to show for the last known settings.
    fn view(&self) -> View<Self::Command>;

    /// Applies a menu choice. A choice refused by the earbuds is not an error.
    fn perform(&mut self, command: Self::Command) -> impl Future<Output = Result<()>> + Send;

    /// Reads the settings again.
    fn refresh(&mut self) -> impl Future<Output = Result<()>> + Send;

    /// Waits until the earbuds report a change, for models that can. Must be cancel safe:
    /// the future is dropped whenever something else happens first.
    fn changed(&mut self) -> impl Future<Output = Result<()>> + Send {
        std::future::pending()
    }
}

/// What the icon shows. `C` is the driver's [`Command`](Driver::Command).
#[derive(Debug, Clone)]
pub struct View<C> {
    pub left: Option<Level>,
    pub right: Option<Level>,
    /// `None` when the earbuds do not report it now: the last level seen is shown greyed.
    pub case: Option<Level>,
    /// Name of a small icon drawn over the main one.
    pub overlay: Option<&'static str>,
    /// Tooltip lines, below the battery levels.
    pub details: Vec<String>,
    /// Command sent by a left click.
    pub left_click: Option<C>,
    /// Menu entries, between the battery levels and "Refresh".
    pub entries: Vec<Entry<C>>,
}

#[derive(Debug, Clone)]
pub enum Entry<C> {
    Separator,
    Action {
        label: String,
        command: C,
    },
    /// An on/off setting. `command` is sent by a click; `None` greys the entry.
    Toggle {
        label: String,
        checked: bool,
        command: Option<C>,
    },
    /// A setting with several values, as a submenu. `selected` is an index into `options`.
    Choice {
        label: String,
        options: Vec<(String, C)>,
        selected: Option<usize>,
    },
    Submenu {
        label: String,
        entries: Vec<Entry<C>>,
    },
}
