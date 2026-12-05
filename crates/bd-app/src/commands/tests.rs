//! Checks that the command table matches the key bindings of `ui/app.slint`,
//! and tests the palette search and the list navigation.

use super::*;

const APP_SLINT: &str = include_str!("../../ui/app.slint");

/// The digits on an AZERTY keyboard, bound next to Ctrl+1…Ctrl+5.
const AZERTY_DIGITS: [(&str, &str); 5] = [("&", "1"), ("é", "2"), ("\"", "3"), ("'", "4"), ("(", "5")];

fn all() -> Vec<Command> {
    commands(Context { dark: false, downloads_page: true, has_selection: true })
}

/// `@keys(Control + Shift + P)` → "Ctrl+Shift+P", in the table's spelling.
fn normalize(slint_keys: &str) -> String {
    slint_keys
        .split(" + ")
        .map(|part| {
            let part = part.trim();
            let part = match part {
                "Control" => "Ctrl",
                "UpArrow" => "Up",
                "DownArrow" => "Down",
                "Return" => "Enter",
                "Delete" => "Del",
                // "\"" is written with an escape in Slint.
                "\"\\\"\"" => "\"",
                other => other.trim_matches('"'),
            };
            AZERTY_DIGITS.iter().find(|(azerty, _)| *azerty == part).map_or(part, |(_, digit)| digit).to_owned()
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// (command id, keys) of each `KeyBinding` line that runs a command.
fn slint_bindings() -> Vec<(String, String)> {
    APP_SLINT
        .lines()
        .filter(|line| line.trim_start().starts_with("KeyBinding {"))
        .filter_map(|line| {
            let keys = line.split_once("@keys(")?.1.rsplit_once("); activated")?.0;
            let id = line.split_once("run-command(\"")?.1.split_once('"')?.0;
            Some((id.to_owned(), normalize(keys)))
        })
        .collect()
}

#[test]
fn every_binding_is_in_the_table() {
    let table = all();
    let bindings = slint_bindings();
    assert!(bindings.len() > 20, "KeyBinding lines not found in app.slint");
    for (id, keys) in &bindings {
        let command = table.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("{id} is bound but not in the table"));
        assert!(command.keys.contains(&keys.as_str()), "{id}: {keys} is bound in app.slint but not listed");
    }
}

#[test]
fn every_listed_shortcut_is_bound() {
    let bindings = slint_bindings();
    for command in all() {
        for keys in command.keys {
            assert!(
                bindings.iter().any(|(id, k)| id == command.id && k == keys),
                "{}: {keys} is listed but not bound in app.slint",
                command.id
            );
        }
    }
}

#[test]
fn no_shortcut_is_used_twice() {
    let mut seen = std::collections::HashMap::new();
    for command in all() {
        for keys in command.keys {
            if let Some(other) = seen.insert(*keys, command.id) {
                panic!("{keys} is used by {other} and {}", command.id);
            }
        }
    }
}

#[test]
fn every_command_has_a_handler() {
    // Commands run in Rust, see `run`.
    let in_rust = |id: &str| id == "paste-links" || id.starts_with("select-") || id.starts_with("job-");
    for command in all() {
        let in_slint = APP_SLINT.contains(&format!("id == \"{}\"", command.id));
        assert!(in_rust(command.id) != in_slint, "{} needs exactly one handler", command.id);
    }
}

#[test]
fn key_names_are_shown_in_words() {
    assert_eq!(keys_label("Ctrl+Shift+P"), "Ctrl+Shift+P");
    assert_eq!(keys_label("Ctrl+,"), "Ctrl+,");
    assert_eq!(keys_label("Ctrl+Up"), "Ctrl+↑");
    assert_eq!(keys_label("Del"), "Del");
    assert_eq!(keys_label(""), "");
}

#[test]
fn score_prefers_prefixes_then_words_then_letters() {
    let prefix = score("pau", "Pause all").unwrap();
    let word = score("all", "Pause all").unwrap();
    let inside = score("use", "Pause all").unwrap();
    let letters = score("pal", "Pause all").unwrap();
    assert!(prefix > word && word > inside && inside > letters, "{prefix} {word} {inside} {letters}");
    assert_eq!(score("xyz", "Pause all"), None);
    assert_eq!(score("  ", "Pause all"), Some(0));
    assert_eq!(score("PAUSE", "pause all"), Some(400));
}

#[test]
fn search_lists_everything_for_an_empty_query() {
    let context = Context { dark: true, downloads_page: true, has_selection: true };
    let found = search(context, "");
    let expected: Vec<_> = commands(context).into_iter().filter(|c| c.in_palette).map(|c| c.id).collect();
    assert_eq!(found.iter().map(|c| c.id).collect::<Vec<_>>(), expected);
    assert!(found.iter().all(|c| !c.label.is_empty()));
}

#[test]
fn search_puts_the_best_match_first() {
    let context = Context::default();
    assert_eq!(search(context, "pause")[0].id, "pause-all");
    assert_eq!(search(context, "sett")[0].id, "page-settings");
    assert_eq!(search(context, "theme")[0].id, "toggle-theme");
    assert!(search(context, "qqqq").is_empty());
}

#[test]
fn download_commands_need_a_selection_on_the_downloads_page() {
    let ids = |context| search(context, "").into_iter().map(|c| c.id).collect::<Vec<_>>();
    let none = ids(Context { dark: false, downloads_page: true, has_selection: false });
    assert!(none.contains(&"focus-filter") && !none.contains(&"job-remove"));
    let other_page = ids(Context { dark: false, downloads_page: false, has_selection: true });
    assert!(!other_page.contains(&"focus-filter") && !other_page.contains(&"job-remove"));
    let selected = ids(Context { dark: false, downloads_page: true, has_selection: true });
    assert!(selected.contains(&"job-remove"));
    // Moving the selection is a key, not a palette entry.
    assert!(!selected.iter().any(|id| id.starts_with("select-")));
}

#[test]
fn step_moves_within_the_list() {
    let rows = [10, 20, 30];
    assert_eq!(step(&rows, None, Step::Next), Some(0));
    assert_eq!(step(&rows, None, Step::Previous), Some(2));
    assert_eq!(step(&rows, Some(&10), Step::Next), Some(1));
    assert_eq!(step(&rows, Some(&30), Step::Next), Some(2));
    assert_eq!(step(&rows, Some(&10), Step::Previous), Some(0));
    assert_eq!(step(&rows, Some(&20), Step::First), Some(0));
    assert_eq!(step(&rows, Some(&20), Step::Last), Some(2));
    // A selection hidden by the filter starts over.
    assert_eq!(step(&rows, Some(&99), Step::Next), Some(0));
    assert_eq!(step::<i32>(&[], None, Step::Next), None);
}
