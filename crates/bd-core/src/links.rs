//! Finds download links in any text: a single URL, a list, a forum post or
//! an HTML page.

use url::Url;

/// Schemes that start a link, with the `hxxp` obfuscations used on forums.
const SCHEMES: [&str; 4] = ["https://", "http://", "hxxps://", "hxxp://"];

/// Characters that never belong to a link in free text.
fn is_separator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '`' | '«' | '»' | '“' | '”' | '‘' | '’'
        )
}

/// Returns the unique http(s) URLs found in `text`, in order of appearance.
///
/// Handles what people paste from forums and pages: `hxxp://` obfuscations,
/// trailing punctuation, `&amp;` from HTML, several links glued together
/// without a space, and hoster links written without `https://`
/// (`rapidgator.net/file/…`, `www.example.com/file.zip`).
pub fn extract_links(text: &str) -> Vec<Url> {
    let mut found: Vec<Url> = Vec::new();
    let mut push = |url: Url| {
        if !found.contains(&url) {
            found.push(url);
        }
    };
    for raw in text.split(is_separator).filter(|t| !t.is_empty()) {
        if let Some(pos) = raw.find("magnet:?") {
            if let Ok(url) = Url::parse(raw[pos..].trim_end_matches(['.', ',', ';'])) {
                push(url);
            }
            continue;
        }
        let starts = scheme_starts(raw);
        if starts.is_empty() {
            if let Some(url) = bare_link(raw) {
                push(url);
            }
            continue;
        }
        for (i, &start) in starts.iter().enumerate() {
            let end = starts.get(i + 1).copied().unwrap_or(raw.len());
            if let Some(url) = parse_candidate(&raw[start..end]) {
                push(url);
            }
        }
    }
    found
}

/// Where links start in one token. A scheme right after `=`, `/`, `?`, `&`
/// or `%` is part of the link before it (`?url=https://…`), so it does not
/// start a new one; anywhere else, two links were glued together.
fn scheme_starts(token: &str) -> Vec<usize> {
    let lower = token.to_ascii_lowercase();
    let mut starts: Vec<usize> = Vec::new();
    for scheme in SCHEMES {
        let mut from = 0;
        while let Some(i) = lower[from..].find(scheme) {
            starts.push(from + i);
            from += i + scheme.len();
        }
    }
    starts.sort_unstable();
    let mut kept: Vec<usize> = Vec::new();
    for start in starts {
        let inside =
            kept.last().is_some_and(|_| matches!(token[..start].chars().last(), Some('=' | '/' | '?' | '&' | '%')));
        if !inside {
            kept.push(start);
        }
    }
    kept
}

fn trim_link_end(s: &str) -> &str {
    s.trim_end_matches(['.', ',', ';', ':', '!', '?', '…'])
}

fn parse_candidate(candidate: &str) -> Option<Url> {
    let candidate = trim_link_end(candidate).replace("&amp;", "&");
    let lower = candidate.to_ascii_lowercase();
    let normalized = if lower.starts_with("hxxps://") {
        format!("https://{}", &candidate[8..])
    } else if lower.starts_with("hxxp://") {
        format!("http://{}", &candidate[7..])
    } else {
        candidate
    };
    let url = Url::parse(&normalized).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.host().is_some()).then_some(url)
}

/// A link written without its scheme. Only taken when it is clearly a
/// download link, so that file names and sentences are not caught: the host
/// is a known file hoster or starts with `www.`, and there is a path.
fn bare_link(token: &str) -> Option<Url> {
    // BBCode and HTML leftovers: `url=rapidgator.net/file/…`.
    let token = token.rsplit_once('=').filter(|(_, rest)| rest.contains('/')).map_or(token, |(_, rest)| rest);
    let token = trim_link_end(token);
    if token.contains('@') || token.starts_with('/') {
        return None;
    }
    let (host, path) = token.split_once('/')?;
    if path.is_empty() || !host.contains('.') || host.ends_with('.') {
        return None;
    }
    if !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) {
        return None;
    }
    let url = parse_candidate(&format!("https://{token}"))?;
    let www = host.to_ascii_lowercase().starts_with("www.");
    (www || crate::hosters::hoster_of(&url).is_some()).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(text: &str) -> Vec<String> {
        extract_links(text).iter().map(|u| u.to_string()).collect()
    }

    #[test]
    fn finds_links_in_free_text() {
        let text = "Parts: https://a.example/f1.rar, https://a.example/f2.rar.\n\
                    mirror (hxxp://b.example/x.zip) and <a href=\"https://c.example/y\">y</a>\n\
                    again https://a.example/f1.rar and ftp://nope.example/z";
        assert_eq!(
            strings(text),
            vec![
                "https://a.example/f1.rar",
                "https://a.example/f2.rar",
                "http://b.example/x.zip",
                "https://c.example/y"
            ]
        );
    }

    #[test]
    fn ignores_text_without_links() {
        assert!(extract_links("nothing to see here").is_empty());
        assert!(extract_links("https://").is_empty());
        assert!(extract_links("see movie.part1.rar and e.g. this, mail me at a@b.example/x").is_empty());
        // A hoster named in a sentence is not a file link.
        assert!(extract_links("I use rapidgator.net and 1fichier.com.").is_empty());
    }

    #[test]
    fn splits_links_glued_together() {
        assert_eq!(
            strings("https://a.example/f1.rarhttps://a.example/f2.rar|https://a.example/f3.rar"),
            vec!["https://a.example/f1.rar", "https://a.example/f2.rar", "https://a.example/f3.rar"]
        );
        // A link inside a query belongs to the link around it.
        assert_eq!(
            strings("https://out.example/go?url=https://a.example/f.zip"),
            vec!["https://out.example/go?url=https://a.example/f.zip"]
        );
    }

    #[test]
    fn finds_hoster_links_without_scheme() {
        assert_eq!(
            strings("Mirror: rapidgator.net/file/abc123/f.rar.html, 1fichier.com/?xyz789 www.example.com/files/a.zip"),
            vec![
                "https://rapidgator.net/file/abc123/f.rar.html",
                "https://1fichier.com/?xyz789",
                "https://www.example.com/files/a.zip"
            ]
        );
        assert_eq!(strings("[url=katfile.com/abc/f.rar]part 1[/url]"), vec!["https://katfile.com/abc/f.rar"]);
        // Unknown site without www: could be anything, left alone.
        assert!(extract_links("example.com/a.zip").is_empty());
    }

    #[test]
    fn cleans_html_and_punctuation() {
        assert_eq!(strings("«https://a.example/d?id=1&amp;t=2»…"), vec!["https://a.example/d?id=1&t=2"]);
        assert_eq!(strings("HXXPS://a.example/f.zip"), vec!["https://a.example/f.zip"]);
    }
}
