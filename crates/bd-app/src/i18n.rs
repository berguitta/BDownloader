//! Languages. Every user-visible text is written in English and translated
//! through one gettext catalogue per language
//! (`translations/<lang>/LC_MESSAGES/bd-app.po`):
//!
//! - the Slint interface uses `@tr("…")`, and Slint bundles the catalogues
//!   into the binary at build time;
//! - texts built in Rust (statuses, notifications, settings, modules) go
//!   through [`t`] and [`tf`], which read the same catalogues.
//!
//! Texts that come from `bd-core` with a variable part ("Free mode, X wait:
//! 12 s") are matched against [`DYNAMIC`] templates and translated with their
//! parts kept. A test checks that every language has every text.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::RwLock;

pub struct Language {
    /// Folder name under `translations/` and value stored in the settings.
    pub code: &'static str,
    /// Native name, shown as is in every language.
    pub name: &'static str,
    catalog: &'static str,
}

macro_rules! language {
    ($code:literal, $name:literal) => {
        Language {
            code: $code,
            name: $name,
            catalog: include_str!(concat!("../translations/", $code, "/LC_MESSAGES/bd-app.po")),
        }
    };
}

/// In the order shown in Settings. English is the source language.
pub const LANGUAGES: &[Language] = &[
    Language { code: "en", name: "English", catalog: "" },
    language!("fr", "Français"),
    language!("de", "Deutsch"),
    language!("es", "Español"),
    language!("it", "Italiano"),
    language!("pt-BR", "Português (Brasil)"),
    language!("nl", "Nederlands"),
    language!("pl", "Polski"),
    language!("cs", "Čeština"),
    language!("sv", "Svenska"),
    language!("ro", "Română"),
    language!("hu", "Magyar"),
    language!("tr", "Türkçe"),
    language!("ru", "Русский"),
    language!("uk", "Українська"),
    language!("id", "Bahasa Indonesia"),
    language!("ja", "日本語"),
    language!("ko", "한국어"),
    language!("zh-CN", "简体中文"),
    language!("zh-TW", "繁體中文"),
];

/// Texts built outside the app with a variable part, `{}` marking each part.
/// The parts are kept (and translated when they are known texts themselves).
pub const DYNAMIC: &[&str] = &[
    "Free mode, {} wait: {} s",
    "Free mode, 1fichier asks to wait: {} s",
    "{} free mode needs a check in your browser: the page was opened there",
    "{} free mode needs a check in your browser: open the link there",
    "{} free mode needs a check in a browser: skipped",
    "{}: add a premium or debrid account, or turn on free mode",
    "file offline: {}",
    "{}: file offline: {}",
    "Premium until {} · {}",
    "Premium until {}",
    "Premium · {}",
    "Free account · {}",
    "{}p video + audio",
];

/// Fixed texts made in `bd-core` and shown by the app through [`t`]:
/// statuses, link check results, account summaries, video formats. Listed
/// for the translation check.
#[cfg(test)]
pub const CORE_TEXTS: &[&str] = &[
    "Free mode…",
    bd_core::bridge::WAITING_STATUS,
    "Getting a new IP…",
    "Captcha: waiting for your answer",
    "TorBox is preparing the file…",
    "empty folder",
    "video link: turn on the video module and install yt-dlp in Settings",
    "unsupported video link",
    "empty playlist",
    "web page, not a file (turn on Web page scan)",
    "web page without file links",
    "file removed",
    "removed",
    "not shared publicly",
    "File removed (410)",
    "Server unreachable",
    bd_core::hosters::UNKNOWN_CAPTCHA,
    bd_core::hosters::UNKNOWN_NO_INFO,
    bd_core::hosters::UNKNOWN_SESSION,
    bd_core::hosters::UNKNOWN_HOSTER,
    bd_core::grabber::TORRENT_LIST_FAILED,
    "Premium",
    "Free account",
    "Saved, checked on first download",
    "Best quality (video + audio)",
    "Audio only (original, M4A/Opus)",
    "Audio only (MP3)",
    "Audio only (M4A/AAC)",
    "Audio only (Opus)",
];

/// Texts passed through [`t`] that stay the same in every language (formats,
/// protocols, product names): not listed in the catalogues.
#[cfg(test)]
pub const UNTRANSLATED: &[&str] = &[
    "mkv",
    "mp4",
    "webm",
    "HTTP",
    "SOCKS5",
    "Cloudflare (1.1.1.1)",
    "Google (8.8.8.8)",
    "Quad9 (9.9.9.9)",
    "Click'n'Load",
    "Debrid",
    "320 kbit/s",
    "256 kbit/s",
    "192 kbit/s",
    "128 kbit/s",
];

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static CATALOG: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());

pub fn index_of(code: &str) -> usize {
    LANGUAGES.iter().position(|l| l.code == code).unwrap_or(0)
}

/// Windows UI font for a language. CJK scripts need a font that has their
/// glyphs: font fallback alone can pick a Japanese font for Chinese.
pub fn font_of(code: &str) -> &'static str {
    match code {
        "ja" => "Yu Gothic UI",
        "ko" => "Malgun Gothic",
        "zh-CN" => "Microsoft YaHei UI",
        "zh-TW" => "Microsoft JhengHei UI",
        _ => "Segoe UI",
    }
}

/// Switches the interface and the Rust texts to a language.
pub fn select(index: usize) -> &'static str {
    let index = index.min(LANGUAGES.len() - 1);
    CURRENT.store(index, Ordering::Relaxed);
    let language = &LANGUAGES[index];
    let catalog: BTreeMap<String, String> =
        parse(language.catalog).into_iter().filter_map(|e| Some((e.id, e.strs.into_iter().next()?))).collect();
    *CATALOG.write().unwrap_or_else(|e| e.into_inner()) = catalog;
    if let Err(e) = slint::select_bundled_translation(language.code) {
        tracing::warn!(error = ?e, code = language.code, "cannot select translation");
    }
    language.code
}

fn lookup(text: &str) -> Option<String> {
    CATALOG.read().unwrap_or_else(|e| e.into_inner()).get(text).filter(|s| !s.is_empty()).cloned()
}

/// Translates a fixed English text.
pub fn t(text: &str) -> String {
    if let Some(found) = lookup(text) {
        return found;
    }
    for template in DYNAMIC {
        if let Some(parts) = match_template(template, text) {
            let parts: Vec<String> = parts.iter().map(|p| lookup(p).unwrap_or_else(|| p.to_string())).collect();
            let args: Vec<&dyn Display> = parts.iter().map(|p| p as &dyn Display).collect();
            return fill(&lookup(template).unwrap_or_else(|| (*template).to_owned()), &args);
        }
    }
    text.to_owned()
}

/// Translates a text with `{}` placeholders, then fills them in order.
pub fn tf(template: &str, args: &[&dyn Display]) -> String {
    fill(&t(template), args)
}

fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut args = args.iter();
    while let Some(pos) = rest.find("{}") {
        out.push_str(&rest[..pos]);
        match args.next() {
            Some(arg) => out.push_str(&arg.to_string()),
            None => out.push_str("{}"),
        }
        rest = &rest[pos + 2..];
    }
    out.push_str(rest);
    out
}

/// The parts of `text` standing for each `{}` of `template`, if it matches.
fn match_template<'a>(template: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let literals: Vec<&str> = template.split("{}").collect();
    if literals.len() < 2 {
        return None;
    }
    let first = literals[0];
    let last = literals[literals.len() - 1];
    if !text.starts_with(first) || !text.ends_with(last) || text.len() < first.len() + last.len() {
        return None;
    }
    let mut body = &text[first.len()..text.len() - last.len()];
    let mut parts = Vec::new();
    for literal in &literals[1..literals.len() - 1] {
        let pos = body.find(literal)?;
        parts.push(&body[..pos]);
        body = &body[pos + literal.len()..];
    }
    parts.push(body);
    parts.iter().all(|p| !p.is_empty()).then_some(parts)
}

/// One entry of a `.po` file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub plural: Option<String>,
    pub strs: Vec<String>,
}

/// Minimal `.po` reader: `msgid`, `msgid_plural`, `msgstr`, `msgstr[n]` and
/// continuation lines. The header entry (empty `msgid`) is skipped.
pub fn parse(po: &str) -> Vec<Entry> {
    #[derive(PartialEq)]
    enum Field {
        None,
        Id,
        Plural,
        Str,
    }
    let mut entries = Vec::new();
    let mut entry = Entry::default();
    let mut field = Field::None;
    let mut started = false;
    let mut finish = |entry: &mut Entry, started: &mut bool| {
        if *started && !entry.id.is_empty() {
            entries.push(std::mem::take(entry));
        }
        *entry = Entry::default();
        *started = false;
    };
    for line in po.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("msgid_plural ") {
            entry.plural = Some(unquote(rest));
            field = Field::Plural;
        } else if let Some(rest) = line.strip_prefix("msgid ") {
            finish(&mut entry, &mut started);
            started = true;
            entry.id = unquote(rest);
            field = Field::Id;
        } else if let Some(rest) = line.strip_prefix("msgstr") {
            let value = rest.split_once('"').map(|(_, v)| format!("\"{v}")).unwrap_or_default();
            entry.strs.push(unquote(&value));
            field = Field::Str;
        } else if line.starts_with('"') {
            let more = unquote(line);
            match field {
                Field::Id => entry.id.push_str(&more),
                Field::Plural => entry.plural.get_or_insert_with(String::new).push_str(&more),
                Field::Str => {
                    if let Some(last) = entry.strs.last_mut() {
                        last.push_str(&more);
                    }
                }
                Field::None => {}
            }
        }
    }
    finish(&mut entry, &mut started);
    entries
}

fn unquote(quoted: &str) -> String {
    let inner = quoted.trim().trim_start_matches('"').strip_suffix('"').unwrap_or_default();
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests;
