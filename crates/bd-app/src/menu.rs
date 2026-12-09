//! Context menus drawn by the app (ui/menu.slint): the entries for the row
//! that was right-clicked, keyboard navigation and dispatch of the chosen
//! action. Native menus looked out of place next to the rest of the UI.

use std::path::PathBuf;

use bd_core::JobId;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::app::App;
use crate::i18n::t;
use crate::{AppWindow, DownloadsState, Icons, MenuEntry, MenuState};

/// What the open menu acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Job(JobId),
    Columns,
    GrabLink(u64),
    GrabPackage(String),
    RecentFolders,
}

/// One entry, with its submenu.
#[derive(Clone, Default)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub icon: SharedString,
    pub enabled: bool,
    pub checked: bool,
    pub danger: bool,
    pub separator: bool,
    /// Keyboard shortcut, as written in `commands::commands` ("Ctrl+C").
    pub keys: &'static str,
    pub sub: Vec<Item>,
}

impl Item {
    pub fn new(id: &str, label: String) -> Self {
        Item { id: id.to_owned(), label, enabled: true, ..Item::default() }
    }

    pub fn icon(mut self, icon: SharedString) -> Self {
        self.icon = icon;
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }

    pub fn checked(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn keys(mut self, keys: &'static str) -> Self {
        self.keys = keys;
        self
    }

    pub fn sub(mut self, items: Vec<Item>) -> Self {
        self.sub = items;
        self
    }

    pub fn separator() -> Self {
        Item { separator: true, ..Item::default() }
    }

    fn selectable(&self) -> bool {
        !self.separator && self.enabled
    }

    fn entry(&self) -> MenuEntry {
        MenuEntry {
            id: self.id.as_str().into(),
            label: self.label.as_str().into(),
            icon: self.icon.clone(),
            enabled: self.enabled,
            checked: self.checked,
            separator: self.separator,
            has_sub: !self.sub.is_empty(),
            danger: self.danger,
            shortcut: crate::commands::keys_label(self.keys).into(),
        }
    }
}

/// Open menu, kept on the Rust side for keyboard navigation.
#[derive(Default)]
pub struct Open {
    pub target: Option<Target>,
    pub items: Vec<Item>,
}

const ITEM_HEIGHT: f32 = 30.0;
const SEPARATOR_HEIGHT: f32 = 9.0;
const PADDING: f32 = 5.0;

fn entries(items: &[Item]) -> ModelRc<MenuEntry> {
    ModelRc::new(VecModel::from(items.iter().map(Item::entry).collect::<Vec<_>>()))
}

/// Shows a menu at a window position.
pub fn show(app: &mut App, ui: &AppWindow, target: Target, items: Vec<Item>, x: f32, y: f32) {
    let state = ui.global::<MenuState>();
    let mut offsets = Vec::with_capacity(items.len());
    let mut top = PADDING;
    for item in &items {
        offsets.push(top);
        top += if item.separator { SEPARATOR_HEIGHT } else { ITEM_HEIGHT };
    }
    state.set_entries(entries(&items));
    state.set_offsets(ModelRc::new(VecModel::from(offsets)));
    state.set_sub_entries(ModelRc::default());
    state.set_current(-1);
    state.set_sub_parent(-1);
    state.set_sub_current(-1);
    state.set_in_sub(false);
    state.set_x(x);
    state.set_y(y);
    state.set_open(true);
    app.menu = Open { target: Some(target), items };
}

pub fn close(app: &mut App, ui: &AppWindow) {
    ui.global::<MenuState>().set_open(false);
    app.menu = Open::default();
}

pub fn open_sub(app: &App, ui: &AppWindow, index: i32) {
    let state = ui.global::<MenuState>();
    let Some(item) = usize::try_from(index).ok().and_then(|i| app.menu.items.get(i)) else { return };
    if item.sub.is_empty() || !item.enabled {
        state.set_sub_parent(-1);
        return;
    }
    if state.get_sub_parent() != index {
        state.set_sub_entries(entries(&item.sub));
        state.set_sub_parent(index);
        state.set_sub_current(-1);
    }
}

/// Next selectable index in `items` from `from`, going `step` (+1/-1).
fn next(items: &[Item], from: i32, step: i32) -> i32 {
    let len = items.len() as i32;
    if len == 0 {
        return -1;
    }
    let mut i = from;
    for _ in 0..len {
        i = (i + step).rem_euclid(len);
        if items[i as usize].selectable() {
            return i;
        }
    }
    -1
}

/// Keyboard navigation. Returns the id to run when Enter picked an entry.
pub fn key(app: &mut App, ui: &AppWindow, key: &str) -> Option<String> {
    let state = ui.global::<MenuState>();
    let in_sub = state.get_in_sub() && state.get_sub_parent() >= 0;
    let parent = state.get_sub_parent();
    let sub: Vec<Item> =
        usize::try_from(parent).ok().and_then(|i| app.menu.items.get(i)).map(|i| i.sub.clone()).unwrap_or_default();
    match (key, in_sub) {
        ("down", false) => state.set_current(next(&app.menu.items, state.get_current(), 1)),
        ("up", false) => state.set_current(next(&app.menu.items, state.get_current().max(0), -1)),
        ("home", false) => state.set_current(next(&app.menu.items, -1, 1)),
        ("end", false) => state.set_current(next(&app.menu.items, 0, -1)),
        ("down", true) => state.set_sub_current(next(&sub, state.get_sub_current(), 1)),
        ("up", true) => state.set_sub_current(next(&sub, state.get_sub_current().max(0), -1)),
        ("home", true) => state.set_sub_current(next(&sub, -1, 1)),
        ("end", true) => state.set_sub_current(next(&sub, 0, -1)),
        ("left" | "escape", true) => {
            state.set_in_sub(false);
            state.set_sub_parent(-1);
        }
        ("escape", false) => close(app, ui),
        ("right" | "enter", false) => {
            let current = state.get_current();
            let item = usize::try_from(current).ok().and_then(|i| app.menu.items.get(i)).cloned()?;
            if !item.sub.is_empty() {
                open_sub(app, ui, current);
                state.set_in_sub(true);
                state.set_sub_current(next(&item.sub, -1, 1));
            } else if key == "enter" && item.selectable() {
                return Some(item.id);
            }
        }
        ("enter", true) => {
            let item = usize::try_from(state.get_sub_current()).ok().and_then(|i| sub.get(i))?;
            if item.selectable() {
                return Some(item.id.clone());
            }
        }
        _ => {}
    }
    None
}

/// Entries for a download.
pub fn job_items(ui: &AppWindow, job: &bd_core::JobSnapshot) -> Vec<Item> {
    use bd_core::JobState;
    let icons = ui.global::<Icons>();
    let kind = match job.state {
        JobState::Queued => 0,
        JobState::Downloading => 1,
        JobState::Finished => 4,
        JobState::Failed(_) => 5,
        JobState::Paused => 6,
    };
    let priority =
        |value: i32, label: String| Item::new(&format!("priority:{value}"), label).checked(job.spec.priority == value);
    let connections = [1, 2, 4, 8, 16]
        .iter()
        .map(|&n| Item::new(&format!("connections:{n}"), n.to_string()).checked(job.spec.connections == Some(n)))
        .collect::<Vec<_>>();
    vec![
        // Space toggles: it starts a paused or failed download, pauses the others.
        Item::new("start", t("Start"))
            .icon(icons.get_play())
            .enabled(matches!(kind, 0 | 5 | 6))
            .keys(if matches!(kind, 5 | 6) { "Space" } else { "" }),
        Item::new("force-start", t("Force start")).icon(icons.get_bolt()).enabled(kind != 1 && kind != 4),
        Item::new("pause", t("Pause"))
            .icon(icons.get_pause())
            .enabled(kind == 0 || kind == 1)
            .keys(if kind == 0 || kind == 1 { "Space" } else { "" }),
        Item::new("reset", t("Stop and reset")).icon(icons.get_stop()).enabled(kind != 4),
        Item::new("restart", t("Restart from zero")).icon(icons.get_retry()),
        Item::separator(),
        Item::new("priority", t("Priority")).icon(icons.get_up()).sub(vec![
            priority(2, t("Highest")),
            priority(1, t("High")),
            priority(0, t("Normal")),
            priority(-1, t("Low")),
            priority(-2, t("Lowest")),
        ]),
        Item::new("move", t("Move")).icon(icons.get_arrows()).sub(vec![
            Item::new("move:top", t("To the top")).keys("Ctrl+Home"),
            Item::new("move:up", t("Move up")).keys("Ctrl+Up"),
            Item::new("move:down", t("Move down")).keys("Ctrl+Down"),
            Item::new("move:bottom", t("To the bottom")).keys("Ctrl+End"),
        ]),
        Item::new("connections", t("Connections")).icon(icons.get_columns()).sub(connections),
        Item::new("file-limit", t("Speed limit for this file…")).icon(icons.get_gauge()),
        Item::new("file-limit:0", t("Remove speed limit")).enabled(job.spec.rate_limit > 0),
        Item::separator(),
        Item::new("open-file", t("Open file")).icon(icons.get_file()).enabled(kind == 4).keys(if kind == 4 {
            "Enter"
        } else {
            ""
        }),
        Item::new("open-folder", t("Open folder")).icon(icons.get_folder()).keys("Ctrl+E"),
        Item::new("extract", t("Extract now"))
            .icon(icons.get_box())
            .enabled(kind == 4 && bd_core::packages::is_first_volume(&job.name)),
        Item::new("copy", t("Copy")).icon(icons.get_copy()).sub(vec![
            Item::new("copy-link", t("Link")).keys("Ctrl+C"),
            Item::new("copy-name", t("File name")),
            Item::new("copy-path", t("File path")),
        ]),
        Item::new("rename", t("Rename…")).icon(icons.get_edit()).keys("F2"),
        Item::new("change-folder", t("Change folder…")).icon(icons.get_folder()),
        Item::new("properties", t("Properties")).icon(icons.get_info()),
        Item::separator(),
        Item::new("remove", t("Remove from list")).icon(icons.get_win_close()).keys("Del"),
        Item::new("delete", t("Delete with files")).icon(icons.get_trash()).danger(),
        Item::new("clear-finished", t("Remove all finished")),
    ]
}

/// Entries of the column header menu.
pub fn column_items(ui: &AppWindow) -> Vec<Item> {
    let c = ui.global::<DownloadsState>().get_columns();
    let column = |id: &str, label: String, on: bool| Item::new(id, label).checked(on);
    vec![
        column("hoster", t("Hoster"), c.hoster),
        column("size", t("Size"), c.size),
        column("progress", t("Progress"), c.progress),
        column("downloaded", t("Downloaded"), c.downloaded),
        column("speed", t("Speed"), c.speed),
        column("eta", t("ETA"), c.eta),
        column("status", t("Status"), c.status),
        column("package", t("Package"), c.package),
        column("connections", t("Connections"), c.connections),
        column("added", t("Added"), c.added),
        Item::separator(),
        Item::new("reset", t("Reset columns")).icon(ui.global::<Icons>().get_retry()),
    ]
}

/// Entries for a link of the grabber.
pub fn grab_link_items(ui: &AppWindow, link: &bd_core::grabber::GrabbedLink) -> Vec<Item> {
    let icons = ui.global::<Icons>();
    vec![
        Item::new("recheck", t("Check again")).icon(icons.get_retry()),
        Item::new("mirror", t("Use next mirror")).icon(icons.get_link()).enabled(!link.mirrors.is_empty()),
        Item::new("copy-link", t("Copy link")).icon(icons.get_copy()),
        Item::separator(),
        Item::new("remove", t("Remove link")).icon(icons.get_trash()).danger(),
    ]
}

/// Entries for a package of the grabber.
pub fn grab_package_items(ui: &AppWindow, open: bool, own_folder: bool, subfolder: bool) -> Vec<Item> {
    let icons = ui.global::<Icons>();
    vec![
        Item::new("folder", t("Save package to…")).icon(icons.get_folder()),
        Item::new("folder-default", t("Use the default folder")).enabled(own_folder),
        Item::new("subfolder", t("Sub-folder named after the package")).checked(subfolder),
        Item::new("rename", t("Rename package…")).icon(icons.get_edit()),
        Item::new("recheck", t("Check again")).icon(icons.get_retry()),
        Item::new("toggle", if open { t("Collapse") } else { t("Expand") }).icon(if open {
            icons.get_chevron_down()
        } else {
            icons.get_chevron()
        }),
        Item::separator(),
        Item::new("remove", t("Remove package")).icon(icons.get_trash()).danger(),
    ]
}

/// Recent save folders of the grabber.
pub fn recent_items(ui: &AppWindow, recent: &[PathBuf]) -> Vec<Item> {
    let icons = ui.global::<Icons>();
    let mut items: Vec<Item> = recent
        .iter()
        .enumerate()
        .map(|(i, p)| Item::new(&format!("recent:{i}"), p.display().to_string()).icon(icons.get_folder()))
        .collect();
    items.push(Item::separator());
    items.push(Item::new("recent-clear", t("Clear the list")).icon(icons.get_trash()));
    items
}
