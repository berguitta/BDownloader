//! Translation checks: every language has every text, placeholders are
//! kept, and no user-visible text is hardcoded outside the catalogues.
//!
//! When a check fails it prints the missing entries in `.po` format, ready to
//! paste into the catalogue and translate.

use std::collections::BTreeSet;
use std::path::Path;

use super::*;

const UI_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/ui");
const SRC_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src");

fn files(dir: &str, extension: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![Path::new(dir).to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("readable source folder").flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == extension) {
                let text = std::fs::read_to_string(&path).expect("readable source file");
                out.push((path.display().to_string(), text));
            }
        }
    }
    out
}

/// Reads a string literal starting at `text[0] == '"'`; returns it unescaped
/// and the rest of the text.
fn literal(text: &str) -> Option<(String, &str)> {
    let mut chars = text.char_indices();
    if chars.next()?.1 != '"' {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for (i, c) in chars {
        if escaped {
            out.push(match c {
                'n' => '\n',
                't' => '\t',
                other => other,
            });
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            return Some((out, &text[i + 1..]));
        } else {
            out.push(c);
        }
    }
    None
}

/// `@tr("…")` texts of the Slint files: (singular, plural).
fn slint_texts() -> Vec<(String, Option<String>)> {
    let mut texts = Vec::new();
    for (_, source) in files(UI_DIR, "slint") {
        let mut rest = source.as_str();
        while let Some(pos) = rest.find("@tr(") {
            rest = rest[pos + 4..].trim_start();
            let Some((id, after)) = literal(rest) else { continue };
            let after = after.trim_start();
            let plural = after.strip_prefix('|').and_then(|p| literal(p.trim_start())).map(|(p, _)| p);
            texts.push((id, plural));
            rest = after;
        }
    }
    texts
}

/// Literal arguments of `t("…")` and `tf("…", …)` in the Rust sources.
fn rust_texts() -> Vec<String> {
    let mut texts = Vec::new();
    for (path, source) in files(SRC_DIR, "rs") {
        if path.ends_with("tests.rs") {
            continue;
        }
        for call in ["t(", "tf("] {
            let mut rest = source.as_str();
            while let Some(pos) = rest.find(call) {
                let before = rest[..pos].chars().next_back();
                rest = &rest[pos + call.len()..];
                let qualified =
                    rest[..0].is_empty() && source[..source.len() - rest.len() - call.len()].ends_with("i18n::");
                if !qualified && before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == ':') {
                    continue;
                }
                if let Some((text, _)) = literal(rest.trim_start()) {
                    texts.push(text);
                }
            }
        }
    }
    texts
}

/// Every text that must be in each catalogue.
fn all_texts() -> BTreeSet<(String, Option<String>)> {
    let mut all: BTreeSet<(String, Option<String>)> = slint_texts().into_iter().collect();
    let mut single: Vec<String> = rust_texts();
    single.extend(crate::schema::all_texts().into_iter().map(str::to_owned));
    single.extend(DYNAMIC.iter().map(|s| (*s).to_owned()));
    single.extend(CORE_TEXTS.iter().map(|s| (*s).to_owned()));
    for module in bd_core::modules::BUILTIN_MODULES {
        single.extend([module.name.to_owned(), module.description.to_owned(), module.category.label().to_owned()]);
    }
    for service in bd_core::accounts::SERVICES {
        single.push(service.secret_label.to_owned());
        if service.help.contains(' ') {
            single.push(service.help.to_owned());
        }
    }
    for text in single {
        if !all.iter().any(|(id, _)| *id == text) {
            all.insert((text, None));
        }
    }
    all.retain(|(id, _)| id.chars().any(char::is_alphabetic) && !UNTRANSLATED.contains(&id.as_str()));
    all
}

fn placeholders(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}') else { break };
        found.push(rest[start..start + end + 1].to_owned());
        rest = &rest[start + end + 1..];
    }
    found.sort();
    found
}

fn nplurals(po: &str) -> usize {
    po.split("nplurals=").nth(1).and_then(|r| r.split(';').next()).and_then(|n| n.trim().parse().ok()).unwrap_or(2)
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

#[test]
fn every_language_has_every_text() {
    let wanted = all_texts();
    let mut problems = Vec::new();
    for language in LANGUAGES.iter().skip(1) {
        let entries = parse(language.catalog);
        let forms = nplurals(language.catalog);
        let mut missing = String::new();
        for (id, plural) in &wanted {
            match entries.iter().find(|e| e.id == *id) {
                Some(entry) if entry.strs.iter().any(|s| !s.is_empty()) => {
                    for translated in &entry.strs {
                        let source = if plural.is_some() { plural.as_deref().unwrap_or(id) } else { id };
                        // `{n}` may be dropped in a singular form ("one link").
                        let (want, got) = (placeholders(source), placeholders(translated));
                        let ok = want == got || (plural.is_some() && got.iter().all(|p| want.contains(p)));
                        if !ok {
                            problems.push(format!("{}: placeholders differ in {id:?}", language.code));
                        }
                    }
                    if plural.is_some() && entry.strs.len() != forms {
                        problems.push(format!("{}: {id:?} needs {forms} plural forms", language.code));
                    }
                }
                _ => {
                    missing.push_str(&format!("msgid {}\n", quote(id)));
                    match plural {
                        Some(p) => {
                            missing.push_str(&format!("msgid_plural {}\n", quote(p)));
                            for i in 0..forms {
                                missing.push_str(&format!("msgstr[{i}] \"\"\n"));
                            }
                        }
                        None => missing.push_str("msgstr \"\"\n"),
                    }
                    missing.push('\n');
                }
            }
        }
        if !missing.is_empty() {
            problems.push(format!("{} is missing:\n\n{missing}", language.code));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Writes `translations/bd-app.pot`, the list of every text, for new
/// languages and translation tools:
/// `cargo test -p bd-app write_template -- --ignored`.
#[test]
#[ignore]
fn write_template() {
    let mut pot = String::from(
        "# BDownloader interface texts. Copy to <lang>/LC_MESSAGES/bd-app.po and translate.\n\
         msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\"Language: \\n\"\n\
         \"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\n",
    );
    for (id, plural) in all_texts() {
        pot.push_str(&format!("msgid {}\n", quote(&id)));
        match plural {
            Some(p) => pot.push_str(&format!("msgid_plural {}\nmsgstr[0] \"\"\nmsgstr[1] \"\"\n\n", quote(&p))),
            None => pot.push_str("msgstr \"\"\n\n"),
        }
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/translations/bd-app.pot");
    std::fs::write(path, pot).expect("writable translations folder");
}

#[test]
fn template_is_up_to_date() {
    let pot = include_str!("../../translations/bd-app.pot");
    let listed: BTreeSet<String> = parse(pot).into_iter().map(|e| e.id).collect();
    let wanted: BTreeSet<String> = all_texts().into_iter().map(|(id, _)| id).collect();
    assert_eq!(listed, wanted, "run `cargo test -p bd-app write_template -- --ignored`");
}

#[test]
fn catalogues_have_no_stale_texts() {
    let wanted: BTreeSet<String> = all_texts().into_iter().map(|(id, _)| id).collect();
    for language in LANGUAGES.iter().skip(1) {
        let stale: Vec<String> =
            parse(language.catalog).into_iter().map(|e| e.id).filter(|id| !wanted.contains(id)).collect();
        assert!(stale.is_empty(), "{}: texts no longer used: {stale:#?}", language.code);
    }
}

/// Lines of the Slint files that show a literal text instead of `@tr`.
#[test]
fn no_hardcoded_texts_in_slint() {
    const PROPERTIES: &[&str] = &["text", "title", "placeholder-text", "tooltip", "subtitle", "hint", "label"];
    const ALLOWED: &[&str] = &["BDownloader", "yt-dlp", "ffmpeg", "KB/s", "MB/s"];
    let mut found = Vec::new();
    for (path, source) in files(UI_DIR, "slint") {
        for (n, line) in source.lines().enumerate() {
            for property in PROPERTIES {
                let mut rest = line;
                while let Some(pos) = rest.find(&format!("{property}: \"")) {
                    let before = rest[..pos].chars().next_back();
                    rest = &rest[pos + property.len() + 2..];
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '-') {
                        continue;
                    }
                    let Some((text, _)) = literal(rest) else { continue };
                    if text.chars().filter(|c| c.is_alphabetic()).count() >= 2 && !ALLOWED.contains(&text.as_str()) {
                        found.push(format!("{path}:{}: {text:?}", n + 1));
                    }
                }
            }
        }
    }
    assert!(found.is_empty(), "wrap these texts in @tr(…):\n{}", found.join("\n"));
}

/// Toasts and detail lines built in Rust must go through `t`/`tf`.
#[test]
fn no_hardcoded_texts_in_rust() {
    const CALLS: &[&str] =
        &[".toast(\"", ".toast(format!(\"", "kv(\"", "UiMsg::Toast(format!(\"", "set_input_title(\""];
    let mut found = Vec::new();
    for (path, source) in files(SRC_DIR, "rs") {
        if path.ends_with("tests.rs") {
            continue;
        }
        for (n, line) in source.lines().enumerate() {
            for call in CALLS {
                let Some(pos) = line.find(call) else { continue };
                let rest = &line[pos + call.len() - 1..];
                let Some((text, _)) = literal(rest) else { continue };
                // Words of three letters or more are text to translate;
                // `{name}` placeholders and product names are not.
                let mut plain = String::new();
                let mut depth = 0;
                for c in text.replace("Click'n'Load", "").replace("BDownloader", "").chars() {
                    match c {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ if depth == 0 => plain.push(c),
                        _ => {}
                    }
                }
                let has_words = plain.split(|c: char| !c.is_alphabetic()).any(|w| w.chars().count() >= 3);
                if has_words {
                    found.push(format!("{path}:{}: {text:?}", n + 1));
                }
            }
        }
    }
    assert!(found.is_empty(), "translate these texts with t()/tf():\n{}", found.join("\n"));
}

#[test]
fn reads_po_entries() {
    let po = "msgid \"\"\nmsgstr \"\"\n\"Language: fr\\n\"\n\nmsgid \"Add\"\nmsgstr \"Ajouter\"\n\n\
              msgid \"{n} link\"\nmsgid_plural \"{n} links\"\nmsgstr[0] \"{n} lien\"\nmsgstr[1] \"{n} liens\"\n\n\
              msgid \"Say \\\"hi\\\"\"\nmsgstr \"\"\n\"Dites \"\n\"« salut »\"\n";
    let entries = parse(po);
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0], Entry { id: "Add".into(), plural: None, strs: vec!["Ajouter".into()] });
    assert_eq!(entries[1].strs, vec!["{n} lien".to_owned(), "{n} liens".to_owned()]);
    assert_eq!(entries[2].id, "Say \"hi\"");
    assert_eq!(entries[2].strs, vec!["Dites « salut »".to_owned()]);
}

#[test]
fn templates_keep_their_parts() {
    assert_eq!(
        match_template("Free mode, {} wait: {} s", "Free mode, DataNodes (free) wait: 12 s"),
        Some(vec!["DataNodes (free)", "12"])
    );
    assert_eq!(match_template("file offline: {}", "file offline: removed"), Some(vec!["removed"]));
    assert_eq!(match_template("file offline: {}", "file offline: "), None);
    assert_eq!(fill("{} of {}", &[&1, &"two"]), "1 of two");
    assert_eq!(fill("{} and {}", &[&1]), "1 and {}");
}
