//! Command line of the app: `--minimized`, and links Windows hands over when
//! the user clicks a magnet link or opens a `.torrent` file
//! (`bdownloader.exe "magnet:?xt=…"`, `bdownloader.exe "D:\file.torrent"`).

use std::path::Path;

use url::Url;

/// What the app was started with.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub minimized: bool,
    /// Magnet links, web links and `.torrent` paths, as given.
    pub items: Vec<String>,
}

/// Reads the arguments after the program name. Unknown flags are ignored.
pub fn parse(args: impl IntoIterator<Item = String>) -> Launch {
    let mut launch = Launch::default();
    for arg in args {
        let arg = arg.trim().trim_matches('"').to_owned();
        if arg == "--minimized" {
            launch.minimized = true;
        } else if is_link(&arg) || is_torrent_path(&arg) {
            launch.items.push(arg);
        }
    }
    launch
}

fn is_link(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.starts_with("magnet:?") || lower.starts_with("http://") || lower.starts_with("https://")
}

fn is_torrent_path(text: &str) -> bool {
    !text.starts_with('-') && text.to_ascii_lowercase().ends_with(".torrent")
}

/// Links to add to the grabber. `.torrent` files become `file://` links;
/// paths that do not exist are dropped.
pub fn to_urls(items: &[String]) -> Vec<Url> {
    items
        .iter()
        .filter_map(|item| {
            if is_link(item) {
                return Url::parse(item).ok();
            }
            let path = Path::new(item);
            let path = std::path::absolute(path).ok()?;
            path.is_file().then(|| Url::from_file_path(&path).ok()).flatten()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn reads_flags_links_and_torrent_files() {
        let launch = parse(args(&[
            "--minimized",
            "magnet:?xt=urn:btih:abc&dn=x",
            "\"C:\\Downloads\\Some File.torrent\"",
            "--unknown",
            "notes.txt",
            "https://example.com/a.zip",
        ]));
        assert!(launch.minimized);
        assert_eq!(
            launch.items,
            args(&["magnet:?xt=urn:btih:abc&dn=x", "C:\\Downloads\\Some File.torrent", "https://example.com/a.zip"])
        );
        assert_eq!(parse(args(&[])), Launch::default());
    }

    #[test]
    fn turns_items_into_links() {
        let dir = std::env::temp_dir().join(format!("bd-launch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("debian.torrent");
        std::fs::write(&file, b"d4:infod4:name1:xee").unwrap();
        let items = vec![
            "MAGNET:?xt=urn:btih:abc".to_owned(),
            file.display().to_string(),
            dir.join("missing.torrent").display().to_string(),
        ];
        let urls = to_urls(&items);
        assert_eq!(urls.len(), 2, "missing files are dropped");
        assert_eq!(urls[0].scheme(), "magnet");
        assert_eq!(urls[1].scheme(), "file");
        assert!(urls[1].path().ends_with("debian.torrent"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
