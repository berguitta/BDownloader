//! Keyboard shortcuts and the command palette (Ctrl+K).
//!
//! The key bindings are declared in `ui/app.slint` (`KeyBinding` elements of
//! the `shortcuts` scope). Each one calls `run-command(id)`: commands that only
//! touch the window (pages, dialogs, theme) run there, the others arrive here
//! in [`run`]. [`commands`] is the table behind the palette and the
//! documentation (`docs/keyboard-shortcuts.md`); a test checks that it lists
//! the same keys as `app.slint`.

use slint::{ComponentHandle, ModelRc, VecModel};

use crate::app::App;
use crate::i18n::t;
use crate::{AppWindow, DownloadsState, PaletteEntry};

/// Group a command is listed under in the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    GoTo,
    Selected,
}

impl Section {
    fn label(self) -> String {
        match self {
            Section::General => t("General"),
            Section::GoTo => t("Go to"),
            Section::Selected => t("Selected download"),
        }
    }
}

/// One command: its id for `run-command`, its label and its shortcuts.
#[derive(Clone, Debug)]
pub struct Command {
    pub id: &'static str,
    pub label: String,
    /// Shortcuts, written "Ctrl+Shift+P"; the first one is shown.
    pub keys: &'static [&'static str],
    pub section: Section,
    /// Listed in the palette (moving the selection is not).
    pub in_palette: bool,
}

/// What the commands depend on when the palette opens.
#[derive(Clone, Copy, Debug, Default)]
pub struct Context {
    pub dark: bool,
    pub downloads_page: bool,
    pub has_selection: bool,
}

/// Every command, with the shortcuts bound in `ui/app.slint`.
pub fn commands(context: Context) -> Vec<Command> {
    use Section::*;
    let command = |id, label, keys, section| Command { id, label, keys, section, in_palette: true };
    let hidden = |id, keys| Command { id, label: String::new(), keys, section: Selected, in_palette: false };
    let mut list = vec![
        hidden("palette", &["Ctrl+K", "Ctrl+Shift+P"]),
        command("add-links", t("Add links"), &["Ctrl+N"], General),
        command("paste-links", t("Add links from clipboard"), &["Ctrl+V"], General),
        command("start-all", t("Start all"), &["Ctrl+R"], General),
        command("pause-all", t("Pause all"), &["Ctrl+P"], General),
        command("remove-finished", t("Remove finished"), &[], General),
        command("speed-limit", t("Speed limit"), &["Ctrl+L"], General),
        command(
            "toggle-theme",
            if context.dark { t("Switch to light theme") } else { t("Switch to dark theme") },
            &["Ctrl+T"],
            General,
        ),
        command("mini-mode", t("Mini mode"), &["Ctrl+M"], General),
        command("help", t("Help and documentation"), &["F1"], General),
        command("page-downloads", t("Downloads"), &["Ctrl+1"], GoTo),
        command("page-grabber", t("Link grabber"), &["Ctrl+2"], GoTo),
        command("page-accounts", t("Accounts"), &["Ctrl+3"], GoTo),
        command("page-extraction", t("Extraction"), &["Ctrl+4"], GoTo),
        command("page-settings", t("Settings"), &["Ctrl+5", "Ctrl+,"], GoTo),
        command("focus-filter", t("Filter by name or hoster"), &["Ctrl+F"], GoTo),
        hidden("select-next", &["Down"]),
        hidden("select-previous", &["Up"]),
        hidden("select-first", &["Home"]),
        hidden("select-last", &["End"]),
        command("job-toggle", t("Pause or resume"), &["Space"], Selected),
        hidden("job-activate", &["Enter"]),
        command("job-open-folder", t("Open folder"), &["Ctrl+E"], Selected),
        command("job-copy-link", t("Copy link"), &["Ctrl+C"], Selected),
        command("job-rename", t("Rename…"), &["F2"], Selected),
        command("job-move-up", t("Move up"), &["Ctrl+Up"], Selected),
        command("job-move-down", t("Move down"), &["Ctrl+Down"], Selected),
        command("job-move-top", t("To the top"), &["Ctrl+Home"], Selected),
        command("job-move-bottom", t("To the bottom"), &["Ctrl+End"], Selected),
        command("job-remove", t("Remove from list"), &["Del"], Selected),
    ];
    // The filter field and the selection only exist on the Downloads page.
    for c in &mut list {
        let needs_page = c.id == "focus-filter" || c.section == Selected;
        if (needs_page && !context.downloads_page) || (c.section == Selected && !context.has_selection) {
            c.in_palette = false;
        }
    }
    list
}

/// Shortcut as shown to the user, with translated key names
/// ("Ctrl+Shift+P" stays "Ctrl+Shift+P" in English, "Strg+Umschalt+P" in German).
pub fn keys_label(keys: &str) -> String {
    if keys.is_empty() {
        return String::new();
    }
    keys.split('+')
        .map(|part| match part {
            "Ctrl" => t("Ctrl"),
            "Shift" => t("Shift"),
            "Del" => t("Del"),
            "Space" => t("Space"),
            "Enter" => t("Enter"),
            "Home" => t("Home"),
            "End" => t("End"),
            "Up" => "↑".to_owned(),
            "Down" => "↓".to_owned(),
            // "Ctrl+," splits into "Ctrl" and "".
            "" => ",".to_owned(),
            other => other.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// How well `query` matches `text`, higher is better; `None` when it does
/// not. Case is ignored. A prefix beats a word start, which beats any other
/// substring, which beats letters found in order ("pa" for "Pause all").
pub fn score(query: &str, text: &str) -> Option<i32> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    let text = text.to_lowercase();
    if text.starts_with(&query) {
        return Some(400);
    }
    if let Some(pos) = text.find(&query) {
        let word_start = text[..pos].ends_with([' ', '-', '(']);
        return Some(if word_start { 300 } else { 200 } - pos.min(99) as i32);
    }
    // Letters in order, fewer gaps first.
    let mut gaps = 0;
    let mut chars = text.chars();
    for wanted in query.chars().filter(|c| !c.is_whitespace()) {
        let mut skipped = 0;
        loop {
            match chars.next() {
                Some(c) if c == wanted => break,
                Some(_) => skipped += 1,
                None => return None,
            }
        }
        gaps += skipped;
    }
    Some(100 - gaps.min(99))
}

/// Palette entries for a query, best match first; ties keep the table order.
pub fn search(context: Context, query: &str) -> Vec<Command> {
    let mut found: Vec<(i32, usize, Command)> = commands(context)
        .into_iter()
        .filter(|c| c.in_palette)
        .enumerate()
        .filter_map(|(i, c)| {
            // The English id also matches, so "pause" works in every language.
            let id = c.id.strip_prefix("job-").or_else(|| c.id.strip_prefix("page-")).unwrap_or(c.id);
            let best = score(query, &c.label).max(score(query, &id.replace('-', " ")).map(|s| s - 50))?;
            Some((best, i, c))
        })
        .collect();
    found.sort_by_key(|(best, i, _)| (-best, *i));
    found.into_iter().map(|(_, _, c)| c).collect()
}

fn context(app: &App, ui: &AppWindow) -> Context {
    Context {
        dark: ui.global::<crate::Theme>().get_dark(),
        downloads_page: ui.get_page() == 0,
        has_selection: app.selected.is_some_and(|id| app.row_ids.contains(&id)),
    }
}

/// Fills the palette list for what the user typed.
pub fn fill_palette(app: &App, ui: &AppWindow, query: &str) {
    let entries: Vec<PaletteEntry> = search(context(app, ui), query)
        .into_iter()
        .map(|c| PaletteEntry {
            id: c.id.into(),
            label: c.label.into(),
            keys: keys_label(c.keys.first().copied().unwrap_or_default()).into(),
            section: c.section.label().into(),
        })
        .collect();
    ui.set_palette_entries(ModelRc::new(VecModel::from(entries)));
    ui.set_palette_keys(keys_label("Ctrl+K").into());
}

/// Commands carried out in Rust (the others run in `app.slint`).
pub fn run(app: &mut App, ui: &AppWindow, id: &str) {
    match id {
        "paste-links" => paste_links(app, ui),
        "select-next" => select(app, ui, Step::Next),
        "select-previous" => select(app, ui, Step::Previous),
        "select-first" => select(app, ui, Step::First),
        "select-last" => select(app, ui, Step::Last),
        other => match other.strip_prefix("job-") {
            Some(action) => job(app, ui, action),
            None => tracing::debug!(command = other, "unknown command"),
        },
    }
}

/// Ctrl+V outside a text field: adds the links found in the clipboard.
fn paste_links(app: &mut App, ui: &AppWindow) {
    let links = crate::platform::clipboard_text().map(|text| bd_core::links::extract_links(&text)).unwrap_or_default();
    if links.is_empty() {
        app.toast_error(t("No link found in the clipboard"));
        return;
    }
    let count = app.add_links(links, "Clipboard", false);
    app.toast(format!("{} {count}", t("Links added:")));
    ui.set_page(if app.settings.auto_start_grabbed { 0 } else { 1 });
    app.refresh_grabber(ui, true);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Next,
    Previous,
    First,
    Last,
}

/// Row to select after a step from the selected row (`None`: nothing
/// selected). With nothing selected, Down starts at the top and Up at the
/// bottom.
pub fn step<T: PartialEq>(rows: &[T], selected: Option<&T>, direction: Step) -> Option<usize> {
    let last = rows.len().checked_sub(1)?;
    let current = selected.and_then(|s| rows.iter().position(|r| r == s));
    Some(match (direction, current) {
        (Step::First, _) | (Step::Next, None) => 0,
        (Step::Last, _) | (Step::Previous, None) => last,
        (Step::Next, Some(i)) => (i + 1).min(last),
        (Step::Previous, Some(i)) => i.saturating_sub(1),
    })
}

fn select(app: &mut App, ui: &AppWindow, direction: Step) {
    let Some(row) = step(&app.row_ids, app.selected.as_ref(), direction) else { return };
    app.selected = Some(app.row_ids[row]);
    scroll_to(ui, row);
    app.refresh(ui);
}

fn scroll_to(ui: &AppWindow, row: usize) {
    let state = ui.global::<DownloadsState>();
    state.set_scroll_row(row as i32);
    state.set_scroll_request(state.get_scroll_request().wrapping_add(1));
}

/// Shortcuts on the selected download.
fn job(app: &mut App, ui: &AppWindow, action: &str) {
    let Some(row) = app.selected.and_then(|id| app.row_ids.iter().position(|r| *r == id)) else { return };
    let Some(job) = app.job_at(row as i32).cloned() else { return };
    match action {
        "toggle" => {
            crate::wiring::toggle(app, &job);
            app.refresh(ui);
        }
        // Enter: opens a finished file, else starts or pauses, like a double-click.
        "activate" => match (&job.state, &job.path) {
            (bd_core::JobState::Finished, Some(path)) => crate::platform::open(path),
            _ => {
                crate::wiring::toggle(app, &job);
                app.refresh(ui);
            }
        },
        "remove" => {
            crate::wiring::job_action(app, ui, &job, "remove");
            // Keep a row selected at the same place, so Del can be pressed again.
            if let Some(next) = app.row_ids.get(row).or(app.row_ids.last()).copied() {
                app.selected = Some(next);
                scroll_to(ui, app.row_ids.iter().position(|r| *r == next).unwrap_or(0));
                app.refresh(ui);
            }
        }
        "move-up" | "move-down" | "move-top" | "move-bottom" => {
            let to = action.replacen("move-", "move:", 1);
            crate::wiring::job_action(app, ui, &job, &to);
            if let Some(row) = app.row_ids.iter().position(|r| *r == job.id) {
                scroll_to(ui, row);
            }
        }
        "open-folder" | "copy-link" | "rename" => crate::wiring::job_action(app, ui, &job, action),
        other => tracing::debug!(action = other, "unknown download shortcut"),
    }
}

#[cfg(test)]
mod tests;
