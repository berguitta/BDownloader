//! Headless screenshot mode (development only, `snapshot` feature).
//!
//! Renders the real UI with Slint's software renderer, without a visible
//! window, for a few seconds and saves the last frame as a PNG. Used to check
//! the UI from scripts and CI.
//!
//! ```text
//! BD_SNAPSHOT=out.png BD_SNAPSHOT_SECONDS=6 BD_SNAPSHOT_LINKS="https://…" bdownloader
//! ```
//! Optional: `BD_SNAPSHOT_PAGE` (0 downloads, 3 settings), `BD_SNAPSHOT_THEME`
//! (1 light, 2 dark), `BD_SNAPSHOT_SELECT` (row index to select),
//! `BD_SNAPSHOT_SIZE` (`1440x900`), `BD_SNAPSHOT_TORRENT` (sample swarm details
//! for a selected torrent job, so the detail pane can be checked offline),
//! `BD_SNAPSHOT_KEYS` (keys pressed halfway through, comma-separated: a chord
//! such as `Control+K` or `Down`, or plain text to type, e.g. `Control+K,pau`),
//! `BD_SNAPSHOT_UPDATE` (the "Update available" dialog with a sample release).
//! The status bar always shows a sample public IP address (203.0.113.7, CH)
//! when that setting is on; nothing is looked up.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{PhysicalSize, PlatformError};

pub struct Snapshot {
    pub output: PathBuf,
    pub seconds: f64,
    pub links: Option<String>,
    pub page: Option<i32>,
    pub theme: Option<i32>,
    pub select: Option<i32>,
    pub keys: Option<String>,
}

impl Snapshot {
    pub fn from_env() -> Option<Self> {
        let output = PathBuf::from(std::env::var_os("BD_SNAPSHOT")?);
        let num = |key: &str| std::env::var(key).ok().and_then(|v| v.parse::<i32>().ok());
        Some(Snapshot {
            output,
            seconds: std::env::var("BD_SNAPSHOT_SECONDS").ok().and_then(|v| v.parse().ok()).unwrap_or(3.0),
            links: std::env::var("BD_SNAPSHOT_LINKS").ok(),
            page: num("BD_SNAPSHOT_PAGE"),
            theme: num("BD_SNAPSHOT_THEME"),
            select: num("BD_SNAPSHOT_SELECT"),
            keys: std::env::var("BD_SNAPSHOT_KEYS").ok(),
        })
    }

    /// Must run before the first window is created.
    pub fn install(&self) -> Result<(), PlatformError> {
        let (width, height) = std::env::var("BD_SNAPSHOT_SIZE")
            .ok()
            .and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))))
            .unwrap_or((1440u32, 900u32));
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        window.set_size(PhysicalSize::new(width, height));
        slint::platform::set_platform(Box::new(SnapshotPlatform {
            window,
            start: Instant::now(),
            output: self.output.clone(),
            seconds: self.seconds,
            size: (width, height),
            keys: std::cell::RefCell::new(self.keys.clone()),
        }))
        .map_err(|e| PlatformError::Other(e.to_string()))
    }
}

struct SnapshotPlatform {
    window: Rc<MinimalSoftwareWindow>,
    start: Instant,
    output: PathBuf,
    seconds: f64,
    size: (u32, u32),
    /// Keys still to press (`BD_SNAPSHOT_KEYS`).
    keys: std::cell::RefCell<Option<String>>,
}

impl SnapshotPlatform {
    fn press_keys(&self, keys: &str) {
        use slint::platform::{Key, WindowEvent};
        let window = self.window.window();
        let send = |text: slint::SharedString, pressed: bool| {
            let event = if pressed { WindowEvent::KeyPressed { text } } else { WindowEvent::KeyReleased { text } };
            window.dispatch_event(event);
        };
        let named = |name: &str| -> Option<slint::SharedString> {
            Some(
                match name {
                    "Control" => Key::Control,
                    "Shift" => Key::Shift,
                    "Alt" => Key::Alt,
                    "Up" => Key::UpArrow,
                    "Down" => Key::DownArrow,
                    "Return" | "Enter" => Key::Return,
                    "Escape" => Key::Escape,
                    "Delete" => Key::Delete,
                    "Space" => Key::Space,
                    "Home" => Key::Home,
                    "End" => Key::End,
                    "F1" => Key::F1,
                    "F2" => Key::F2,
                    _ => return None,
                }
                .into(),
            )
        };
        for token in keys.split(',').filter(|t| !t.is_empty()) {
            let parts: Vec<&str> = token.split('+').collect();
            if parts.len() == 1 && named(token).is_none() {
                for c in token.chars() {
                    send(c.to_string().into(), true);
                    send(c.to_string().into(), false);
                }
                continue;
            }
            let texts: Vec<slint::SharedString> =
                parts.iter().map(|p| named(p).unwrap_or_else(|| p.to_lowercase().into())).collect();
            for text in &texts {
                send(text.clone(), true);
            }
            for text in texts.iter().rev() {
                send(text.clone(), false);
            }
        }
    }
}

impl Platform for SnapshotPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }

    fn run_event_loop(&self) -> Result<(), PlatformError> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let mut buffer = vec![PremultipliedRgbaColor::default(); width * height];
        while self.start.elapsed().as_secs_f64() < self.seconds {
            if self.start.elapsed().as_secs_f64() >= self.seconds / 2.0 {
                if let Some(keys) = self.keys.borrow_mut().take() {
                    self.press_keys(&keys);
                }
            }
            slint::platform::update_timers_and_animations();
            self.window.request_redraw();
            self.window.draw_if_needed(|renderer| {
                renderer.render(&mut buffer, width);
            });
            std::thread::sleep(Duration::from_millis(30));
        }
        save_png(&self.output, &buffer, self.size).map_err(|e| PlatformError::Other(e.to_string()))
    }
}

fn save_png(path: &PathBuf, pixels: &[PremultipliedRgbaColor], (width, height): (u32, u32)) -> std::io::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(std::io::Error::other)?;
    // The window background is opaque, so premultiplied RGB is plain RGB.
    let data: Vec<u8> = pixels.iter().flat_map(|p| [p.red, p.green, p.blue]).collect();
    writer.write_image_data(&data).map_err(std::io::Error::other)
}

/// Sample swarm shown for a selected torrent when `BD_SNAPSHOT_TORRENT` is
/// set: screenshots must not depend on a live swarm.
pub fn demo_torrent() -> Option<bd_core::torrent::TorrentDetail> {
    std::env::var_os("BD_SNAPSHOT_TORRENT")?;
    let pieces: Vec<bool> = (0..1490u32).map(|i| i < 820 || (i * 7919) % 13 < 5).collect();
    let have = pieces.iter().filter(|p| **p).count() as u32;
    let peer = |address: &str, client: &str, down: f64, up: f64| bd_core::torrent::PeerInfo {
        address: address.to_owned(),
        client: (!client.is_empty()).then(|| client.to_owned()),
        down_bps: down,
        up_bps: up,
    };
    Some(bd_core::torrent::TorrentDetail {
        pieces_have: have,
        pieces_total: pieces.len() as u32,
        piece_size: 4 * 1024 * 1024,
        map: bd_core::torrent::piece_map(pieces.into_iter(), bd_core::torrent::PIECE_MAP_CELLS),
        down_bps: 7.4 * 1_048_576.0,
        up_bps: 610.0 * 1024.0,
        peers_live: 38,
        seeds_live: 21,
        peers_known: 214,
        downloaded: 3_520_000_000,
        uploaded: 1_310_000_000,
        total: 6_250_000_000,
        eta_secs: Some(368),
        peers: vec![
            peer("203.0.113.24:51413", "qBittorrent 5.0.1", 1_900_000.0, 12_000.0),
            peer("198.51.100.7:6881", "Transmission 4.0.6", 1_200_000.0, 80_000.0),
            peer("[2001:db8::42]:49160", "libtorrent 2.0.10", 860_000.0, 0.0),
            peer("192.0.2.150:6889", "Deluge 2.1.1", 510_000.0, 240_000.0),
            peer("203.0.113.91:51000", "", 220_000.0, 31_000.0),
        ],
        dht_nodes: Some(312),
    })
}

/// Sample release shown in the "Update available" dialog when
/// `BD_SNAPSHOT_UPDATE` is set, so the dialog can be checked offline.
pub fn demo_release() -> Option<bd_core::update::Release> {
    std::env::var_os("BD_SNAPSHOT_UPDATE")?;
    let notes = "### Added\n\n- **Update check**: BDownloader asks GitHub Releases once a day and shows\n  the release notes before you download.\n- Signed MSI installer and portable zip for every release.\n\n### Fixed\n\n- The speed box keeps its content inside its panel.\n";
    Some(bd_core::update::Release {
        version: bd_core::update::Version::parse("9.9.0")?,
        tag: "v9.9.0".to_owned(),
        notes: bd_core::update::plain_notes(notes),
        page: bd_core::update::RELEASES_PAGE.to_owned(),
        published: "2026-12-24".to_owned(),
        installer: None,
        portable: None,
    })
}
