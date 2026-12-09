//! File names: reading them from URLs and `Content-Disposition` headers, and
//! making any name (a server file name, a video title, a package name) safe
//! for a Windows file or folder name.

use url::Url;

/// Characters that Windows refuses in file names.
const FORBIDDEN: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// Device names reserved by Windows, whatever the extension.
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8",
    "LPT9", "LPT¹", "LPT²", "LPT³",
];

/// Longest name kept, in UTF-16 units (what Windows counts). NTFS allows 255;
/// staying lower leaves room for the folder path and for `.part` suffixes.
const MAX_UNITS: usize = 200;

/// Longest extension kept apart when a long name is shortened.
const MAX_EXTENSION: usize = 16;

/// Makes a name safe to use as a local file or folder name on Windows, while
/// keeping it as close to the original as possible: forbidden and control
/// characters become `_`, leading spaces and trailing dots and spaces go,
/// reserved device names get a `_` prefix, and long names are shortened with
/// their extension kept.
pub fn sanitize_file_name(name: &str) -> String {
    let cleaned: String =
        name.chars().map(|c| if FORBIDDEN.contains(&c) || c.is_control() { '_' } else { c }).collect();
    let mut name = shorten(trim_name(&cleaned));
    if name.is_empty() {
        return "download".to_owned();
    }
    // Windows ignores the extension and trailing spaces of a device name.
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        name.insert(0, '_');
    }
    name
}

fn trim_name(name: &str) -> &str {
    name.trim().trim_end_matches(['.', ' '])
}

/// Cuts a name to [`MAX_UNITS`], keeping a short extension.
fn shorten(name: &str) -> String {
    if units(name) <= MAX_UNITS {
        return name.to_owned();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty() && !ext.is_empty() && units(ext) <= MAX_EXTENSION && !ext.contains(' ') =>
        {
            (stem, Some(ext))
        }
        _ => (name, None),
    };
    let budget = MAX_UNITS - ext.map_or(0, |e| units(e) + 1);
    let mut cut = String::new();
    for c in stem.chars() {
        if units(&cut) + c.len_utf16() > budget {
            break;
        }
        cut.push(c);
    }
    let cut = trim_name(&cut);
    match ext {
        Some(ext) if !cut.is_empty() => format!("{cut}.{ext}"),
        _ => cut.to_owned(),
    }
}

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Last non-empty path segment of the URL, percent-decoded.
pub fn file_name_from_url(url: &Url) -> Option<String> {
    let segment = url.path_segments()?.rfind(|s| !s.is_empty())?;
    let decoded = percent_decode(segment);
    (!decoded.is_empty()).then(|| sanitize_file_name(&decoded))
}

/// Extracts the file name from a `Content-Disposition` header value.
/// Supports both `filename="a.zip"` and RFC 5987 `filename*=UTF-8''a%20b.zip`.
pub fn file_name_from_disposition(value: &str) -> Option<String> {
    let mut plain = None;
    for part in value.split(';').map(str::trim) {
        let Some((key, val)) = part.split_once('=') else { continue };
        let key = key.trim().to_ascii_lowercase();
        let val = val.trim();
        if key == "filename*" {
            let encoded = val.splitn(3, '\'').nth(2).unwrap_or(val);
            let decoded = percent_decode(encoded.trim_matches('"'));
            if !decoded.is_empty() {
                return Some(sanitize_file_name(&decoded));
            }
        } else if key == "filename" {
            plain = Some(val.trim_matches('"').to_owned());
        }
    }
    plain.filter(|s| !s.is_empty()).map(|s| sanitize_file_name(&s))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&input[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_forbidden_and_reserved_names() {
        assert_eq!(sanitize_file_name("a:b?.zip"), "a_b_.zip");
        assert_eq!(sanitize_file_name("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_file_name("  "), "download");
        assert_eq!(sanitize_file_name("name. "), "name");
    }

    #[test]
    fn keeps_video_titles_readable() {
        assert_eq!(
            sanitize_file_name("Q&A: Why? \"Rust\" <vs> C/C++ | Part 1*"),
            "Q&A_ Why_ _Rust_ _vs_ C_C++ _ Part 1_"
        );
        assert_eq!(sanitize_file_name("Tab\there\nnew line"), "Tab_here_new line");
        assert_eq!(sanitize_file_name("Été à Montréal 🎬 — 4K"), "Été à Montréal 🎬 — 4K");
        assert_eq!(sanitize_file_name("Version 2.0..."), "Version 2.0");
        assert_eq!(sanitize_file_name("???"), "___");
        assert_eq!(sanitize_file_name(" . "), "download");
    }

    #[test]
    fn prefixes_every_reserved_device_name() {
        for name in ["nul", "Aux.mp4", "COM1.tar.gz", "lpt9", "CON .txt", "conin$", "COM¹", "COM0"] {
            assert!(sanitize_file_name(name).starts_with('_'), "{name}");
        }
        for name in ["CONSOLE", "COM10", "Null.mp4", "auxiliary"] {
            assert_eq!(sanitize_file_name(name), name);
        }
    }

    #[test]
    fn shortens_long_names_and_keeps_the_extension() {
        let long = format!("{}.mp4", "a".repeat(300));
        let short = sanitize_file_name(&long);
        assert_eq!(short.encode_utf16().count(), MAX_UNITS);
        assert!(short.ends_with("aaa.mp4"));

        // Emoji take two UTF-16 units each and are never split.
        let emoji = "🎬".repeat(150);
        let short = sanitize_file_name(&emoji);
        assert_eq!(short.encode_utf16().count(), MAX_UNITS);
        assert_eq!(short.chars().count(), MAX_UNITS / 2);

        // A cut never leaves a trailing dot or space.
        let spaced = format!("{} end", "a.".repeat(150));
        let short = sanitize_file_name(&spaced);
        assert!(!short.ends_with('.') && !short.ends_with(' '), "{short}");
        assert!(short.encode_utf16().count() <= MAX_UNITS);
    }

    #[test]
    fn reads_name_from_url() {
        let url = Url::parse("https://example.com/files/My%20File.part1.rar?x=1").unwrap();
        assert_eq!(file_name_from_url(&url).as_deref(), Some("My File.part1.rar"));
        let root = Url::parse("https://example.com/").unwrap();
        assert_eq!(file_name_from_url(&root), None);
    }

    #[test]
    fn reads_name_from_content_disposition() {
        assert_eq!(file_name_from_disposition(r#"attachment; filename="a b.zip""#).as_deref(), Some("a b.zip"));
        assert_eq!(
            file_name_from_disposition("attachment; filename=x.bin; filename*=UTF-8''%C3%A9t%C3%A9.7z").as_deref(),
            Some("été.7z")
        );
        assert_eq!(file_name_from_disposition("inline"), None);
    }
}
