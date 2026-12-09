//! Podcast feeds: an RSS feed pasted in the link grabber becomes one package
//! with an entry per episode, saved under the episode title (enclosure links
//! often end in an opaque id).
//!
//! The parser is deliberately small: it reads the feed title, and for each
//! `<item>` its `<title>` and its `<enclosure url=… type=…>`. Items without an
//! enclosure (text posts) are skipped.

use url::Url;

/// One episode of a feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Episode {
    pub url: Url,
    /// File name built from the episode title and the media type.
    pub file_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feed {
    pub title: Option<String>,
    pub episodes: Vec<Episode>,
}

/// Whether a server answer of this type may be a feed (still checked with
/// [`parse_feed`], since plain XML files exist too).
pub fn is_feed_type(content_type: &str) -> bool {
    let t = content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    matches!(t.as_str(), "application/rss+xml" | "application/xml" | "text/xml" | "application/x-rss+xml")
}

/// Reads an RSS feed. None when the text is not a feed with episodes.
pub fn parse_feed(xml: &str) -> Option<Feed> {
    // The root element comes first, after the XML declaration and comments.
    if !xml.find("<rss").is_some_and(|at| at < 4096) {
        return None;
    }
    let first_item = xml.find("<item").unwrap_or(xml.len());
    let title = tag_text(&xml[..first_item], "title");
    let mut episodes = Vec::new();
    let mut rest = &xml[first_item..];
    while let Some(start) = rest.find("<item") {
        let after = &rest[start..];
        let end = after.find("</item>").map(|e| e + "</item>".len()).unwrap_or(after.len());
        let item = &after[..end];
        if let Some(episode) = parse_item(item) {
            if !episodes.iter().any(|e: &Episode| e.url == episode.url) {
                episodes.push(episode);
            }
        }
        rest = &after[end..];
    }
    if episodes.is_empty() {
        return None;
    }
    Some(Feed { title, episodes })
}

fn parse_item(item: &str) -> Option<Episode> {
    let tag_start = item.find("<enclosure")?;
    let tag = &item[tag_start..];
    let tag = &tag[..tag.find('>')?];
    let url = Url::parse(&decode(&attribute(tag, "url")?)).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let extension = extension_of(&url).or_else(|| attribute(tag, "type").and_then(|t| extension_for_type(&t)));
    let file_name =
        tag_text(item, "title").map(|t| bd_net::sanitize_file_name(&t)).filter(|t| !t.is_empty()).map(|t| {
            match &extension {
                Some(ext) => format!("{t}.{ext}"),
                None => t,
            }
        });
    Some(Episode { url, file_name })
}

/// Text of the first `<name>…</name>`, CDATA and entities decoded.
fn tag_text(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}");
    let mut from = 0;
    // Skip longer tags with the same prefix (<titleType>).
    let start = loop {
        let at = from + xml[from..].find(&open)?;
        let next = xml[at + open.len()..].chars().next()?;
        if next == '>' || next.is_whitespace() {
            break at;
        }
        from = at + open.len();
    };
    let body_start = start + xml[start..].find('>')? + 1;
    let body_end = body_start + xml[body_start..].find(&format!("</{name}>"))?;
    let body = xml[body_start..body_end].trim();
    let body = body.strip_prefix("<![CDATA[").and_then(|b| b.strip_suffix("]]>")).unwrap_or(body);
    let text = decode(body.trim());
    (!text.is_empty()).then_some(text)
}

/// Value of `name="…"` (or `'…'`) inside a tag.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(found) = tag[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let before_ok = tag[..at].chars().next_back().is_some_and(char::is_whitespace);
        let rest = tag[at + name.len()..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        if !before_ok {
            continue;
        }
        let rest = rest.trim_start();
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            continue;
        }
        let value = &rest[1..];
        return Some(value[..value.find(quote)?].to_owned());
    }
    None
}

fn decode(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn extension_of(url: &Url) -> Option<String> {
    let last = url.path_segments()?.next_back()?;
    let (_, ext) = last.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    ["mp3", "m4a", "aac", "ogg", "opus", "mp4", "m4v", "mov", "wav", "flac"].contains(&ext.as_str()).then_some(ext)
}

fn extension_for_type(media_type: &str) -> Option<String> {
    let ext = match media_type.trim().to_ascii_lowercase().as_str() {
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" | "audio/aac" => "m4a",
        "audio/ogg" => "ogg",
        "audio/opus" => "opus",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        _ => return None,
    };
    Some(ext.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel>
  <title><![CDATA[Demo &amp; Friends]]></title>
  <itunes:image href="https://example.com/cover.jpg"/>
  <item>
    <title>Episode 2: A/B tests?</title>
    <enclosure url="https://cdn.example.com/e2.mp3?a=1&amp;b=2" length="123" type="audio/mpeg"/>
  </item>
  <item>
    <title>Show notes only</title>
  </item>
  <item>
    <titleType>x</titleType>
    <title>Episode 1</title>
    <enclosure type='audio/x-m4a' url='https://cdn.example.com/media/8f3a2b'/>
  </item>
</channel>
</rss>"#;

    #[test]
    fn reads_episodes_with_their_titles() {
        let feed = parse_feed(FEED).unwrap();
        assert_eq!(feed.title.as_deref(), Some("Demo & Friends"));
        assert_eq!(feed.episodes.len(), 2);
        assert_eq!(feed.episodes[0].url.as_str(), "https://cdn.example.com/e2.mp3?a=1&b=2");
        assert_eq!(
            feed.episodes[0].file_name.as_deref(),
            Some(&*format!("{}.mp3", bd_net::sanitize_file_name("Episode 2: A/B tests?")))
        );
        assert_eq!(feed.episodes[1].file_name.as_deref(), Some("Episode 1.m4a"));
    }

    #[test]
    fn ignores_other_xml() {
        assert!(parse_feed("<?xml version=\"1.0\"?><urlset><url><loc>x</loc></url></urlset>").is_none());
        assert!(parse_feed("<rss><channel><title>Empty</title></channel></rss>").is_none());
        assert!(is_feed_type("application/rss+xml; charset=utf-8"));
        assert!(is_feed_type("text/xml"));
        assert!(!is_feed_type("text/html"));
    }
}
