//! The tray icon of one pair of earbuds and its menu, drawn from a [`View`].
//!
//! Callbacks only send a [`Request`] to the worker, which talks to the earbuds and then
//! updates the view.

use std::path::PathBuf;

use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{Category, MenuItem, ToolTip};
use opomelody::buds4::Level;
use tokio::sync::mpsc::UnboundedSender;

use crate::app::Program;
use crate::case_cache;
use crate::driver::{Device, Entry, View};

const ICON: &str = "audio-headphones";

/// What the icon asks the worker.
#[derive(Debug)]
pub(crate) enum Request<C> {
    Command(C),
    Refresh,
}

pub(crate) struct Icon<C> {
    name: String,
    id: String,
    view: View<C>,
    /// Last case level seen (kept on disk, see [`case_cache`]).
    last_case: Option<u8>,
    case_file: Option<PathBuf>,
    requests: UnboundedSender<Request<C>>,
    program: Program,
}

impl<C: Clone + Send + 'static> Icon<C> {
    pub fn new(
        device: &Device,
        view: View<C>,
        requests: UnboundedSender<Request<C>>,
        program: Program,
    ) -> Self {
        let id = format!("opomelody_{}", device.address.to_string().replace(':', "").to_lowercase());
        let case_file = case_cache::path(device.address);
        let last_case = case_file.as_ref().and_then(case_cache::load);
        Icon { name: device.name.clone(), id, view, last_case, case_file, requests, program }
    }

    /// Changes what is shown. Returns the file to update when the case level is a new one.
    pub fn set_view(&mut self, view: View<C>) -> Option<(PathBuf, u8)> {
        self.view = view;
        let percent = self.view.case?.percent;
        if self.last_case == Some(percent) {
            return None;
        }
        self.last_case = Some(percent);
        Some((self.case_file.clone()?, percent))
    }

    fn send(&self, request: Request<C>) {
        // Fails only while the worker is stopping: nothing to do then.
        let _ = self.requests.send(request);
    }

    fn earbuds_text(&self) -> String {
        let level = |l: Option<Level>| l.map(level_text).unwrap_or_else(|| "–".to_string());
        match (self.view.left, self.view.right) {
            (None, None) => "battery unknown".to_string(),
            (left, right) => format!("L {} · R {}", level(left), level(right)),
        }
    }

    /// Case level and whether the earbuds report it now; otherwise the last known level is
    /// returned, as stale.
    fn case_status(&self) -> Option<(String, bool)> {
        match self.view.case {
            Some(level) => Some((level_text(level), true)),
            None => self.last_case.map(|p| (format!("{p}%"), false)),
        }
    }
}

impl<C: Clone + Send + 'static> ksni::Tray for Icon<C> {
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
        self.view.overlay.unwrap_or_default().into()
    }

    fn tool_tip(&self) -> ToolTip {
        let case = match self.case_status() {
            Some((level, true)) => format!(" · case {level}"),
            // Plasma renders it as Qt StyledText: <font color> works, <span style> is ignored.
            Some((level, false)) => format!(r##" · <font color="#808080">(case {level})</font>"##),
            None => String::new(),
        };
        let mut lines = vec![format!("{}{case}", self.earbuds_text())];
        lines.extend_from_slice(&self.view.details);
        ToolTip {
            title: self.name.clone(),
            // Plasma shows the description as styled text (Text.AutoText): <br> for line breaks.
            description: lines.join("<br>"),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        if let Some(command) = self.view.left_click.clone() {
            self.send(Request::Command(command));
        }
    }

    // The menu opens with the last known values, which change under the pointer if needed.
    fn menu_about_to_show(&mut self) {
        self.send(Request::Refresh);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items: Vec<MenuItem<Self>> =
            vec![StandardItem { label: self.earbuds_text(), ..Default::default() }.into()];
        // A stale case level is shown greyed (disabled item) and in parentheses.
        if let Some((level, fresh)) = self.case_status() {
            let label = if fresh { format!("Case {level}") } else { format!("(Case {level})") };
            items.push(StandardItem { label, enabled: fresh, ..Default::default() }.into());
        }
        items.push(MenuItem::Separator);
        items.extend(self.view.entries.iter().map(menu_item));
        items.push(
            StandardItem {
                label: "Refresh".into(),
                icon_name: "view-refresh".into(),
                activate: Box::new(|icon: &mut Self| icon.send(Request::Refresh)),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: format!("Quit {}", self.program.name),
                icon_name: "application-exit".into(),
                activate: Box::new(|icon: &mut Self| {
                    let _ = icon.program.quit.send(());
                }),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

fn menu_item<C: Clone + Send + 'static>(entry: &Entry<C>) -> MenuItem<Icon<C>> {
    match entry {
        Entry::Separator => MenuItem::Separator,
        Entry::Action { label, command } => {
            let command = command.clone();
            StandardItem {
                label: label.clone(),
                activate: Box::new(move |icon: &mut Icon<C>| icon.send(Request::Command(command.clone()))),
                ..Default::default()
            }
            .into()
        }
        Entry::Toggle { label, checked, command } => {
            let enabled = command.is_some();
            let command = command.clone();
            CheckmarkItem {
                label: label.clone(),
                enabled,
                checked: *checked,
                activate: Box::new(move |icon: &mut Icon<C>| {
                    if let Some(command) = command.clone() {
                        icon.send(Request::Command(command));
                    }
                }),
                ..Default::default()
            }
            .into()
        }
        Entry::Choice { label, options, selected } => {
            let commands: Vec<C> = options.iter().map(|o| o.1.clone()).collect();
            let group = RadioGroup {
                // An index past the end selects nothing (value unknown).
                selected: selected.unwrap_or(options.len()),
                select: Box::new(move |icon: &mut Icon<C>, i| {
                    if let Some(command) = commands.get(i) {
                        icon.send(Request::Command(command.clone()));
                    }
                }),
                options: options
                    .iter()
                    .map(|o| RadioItem { label: o.0.clone(), ..Default::default() })
                    .collect(),
            };
            SubMenu { label: label.clone(), submenu: vec![group.into()], ..Default::default() }.into()
        }
        Entry::Submenu { label, entries } => SubMenu {
            label: label.clone(),
            submenu: entries.iter().map(menu_item).collect(),
            ..Default::default()
        }
        .into(),
    }
}

fn level_text(l: Level) -> String {
    format!("{}%{}", l.percent, if l.charging { " ⚡" } else { "" })
}

#[cfg(test)]
mod tests {
    use ksni::Tray;
    use tokio::sync::mpsc;

    use super::*;

    fn icon(case: Option<Level>) -> (Icon<&'static str>, mpsc::UnboundedReceiver<Request<&'static str>>) {
        let level = |percent| Some(Level { percent, charging: false });
        let view = View {
            left: level(90),
            right: level(80),
            case,
            overlay: None,
            details: vec!["Game mode: off".into()],
            left_click: Some("game on"),
            entries: vec![Entry::Choice {
                label: "Level".into(),
                options: vec![("Low".into(), "low"), ("High".into(), "high")],
                selected: None,
            }],
        };
        let (requests, received) = mpsc::unbounded_channel();
        let (quit, _) = mpsc::unbounded_channel();
        let icon = Icon {
            name: "Test".into(),
            id: "test".into(),
            view,
            last_case: Some(70),
            case_file: Some("case".into()),
            requests,
            program: Program { name: "Test", quit },
        };
        (icon, received)
    }

    #[test]
    fn stale_case_level_is_greyed() {
        let (icon, _) = icon(None);
        assert_eq!(
            icon.tool_tip().description,
            r##"L 90% · R 80% · <font color="#808080">(case 70%)</font><br>Game mode: off"##
        );
        let MenuItem::Standard(case) = &icon.menu()[1] else { panic!("case entry expected") };
        assert_eq!((case.label.as_str(), case.enabled), ("(Case 70%)", false));
    }

    #[test]
    fn reported_case_level_is_shown_and_noted_once() {
        let (mut icon, _) = icon(Some(Level { percent: 60, charging: true }));
        assert_eq!(icon.tool_tip().description, "L 90% · R 80% · case 60% ⚡<br>Game mode: off");
        let view = icon.view.clone();
        assert_eq!(icon.set_view(view.clone()), Some(("case".into(), 60)));
        assert_eq!(icon.set_view(view), None);
    }

    #[test]
    fn opening_the_menu_reads_the_settings() {
        let (mut icon, mut received) = icon(None);
        icon.menu_about_to_show();
        assert!(matches!(received.try_recv(), Ok(Request::Refresh)));
    }

    #[test]
    fn clicks_send_the_commands() {
        let (mut icon, mut received) = icon(None);
        icon.activate(0, 0);
        assert!(matches!(received.try_recv(), Ok(Request::Command("game on"))));
        let menu = icon.menu();
        let MenuItem::SubMenu(choice) = &menu[3] else { panic!("choice expected") };
        let MenuItem::RadioGroup(group) = &choice.submenu[0] else { panic!("options expected") };
        assert_eq!(group.selected, 2); // unknown value: past the end
        (group.select)(&mut icon, 1);
        assert!(matches!(received.try_recv(), Ok(Request::Command("high"))));
    }
}
