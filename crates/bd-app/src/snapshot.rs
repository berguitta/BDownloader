//! Headless screenshot mode (development only, `snapshot` feature).
//!
//! Renders the real UI with Slint's software renderer, without a visible
//! window, for a few seconds and saves the last frame as a PNG. Used to check
//! the UI from scripts and CI.
//!
//! ```text
//! BD_SNAPSHOT=out.png BD_SNAPSHOT_SECONDS=6 BD_SNAPSHOT_LINKS="https://…" bdownloader
//! ```
//! Optional: `BD_SNAPSHOT_PAGE` (0 downloads, 1 link grabber, 4 settings), `BD_SNAPSHOT_THEME`
//! (1 light, 2 dark), `BD_SNAPSHOT_SELECT` (row index to select),
//! `BD_SNAPSHOT_SIZE` (`1440x900`), `BD_SNAPSHOT_TORRENT` (sample swarm details
//! for a selected torrent job, so the detail pane can be checked offline),
//! `BD_SNAPSHOT_KEYS` (keys pressed halfway through, comma-separated: a chord
//! such as `Control+K` or `Down`, or plain text to type, e.g. `Control+K,pau`),
//! `BD_SNAPSHOT_UPDATE` (the "Update available" dialog with a sample release),
//! `BD_SNAPSHOT_DEMO` (a sample queue and link grabber instead of the real
//! ones, for the README screenshots; see `docs/images/README.md`).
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

/// Sample queue shown instead of the real one when `BD_SNAPSHOT_DEMO` is set,
/// so README screenshots are reproducible and hold no personal data.
pub fn demo_jobs() -> Option<Vec<bd_core::JobSnapshot>> {
    use bd_core::{JobKind, JobSnapshot, JobSpec, JobState};
    std::env::var_os("BD_SNAPSHOT_DEMO")?;
    const MB: u64 = 1_048_576;
    let dest = PathBuf::from(r"D:\Downloads");
    let job = |id: u64, url: &str, name: &str, package: &str, kind: JobKind, state: JobState, total: u64, done: u64| {
        let url = url::Url::parse(url).expect("static url");
        let mut spec = JobSpec::http(url.clone(), dest.clone());
        spec.name = Some(name.to_owned());
        spec.package = (!package.is_empty()).then(|| package.to_owned());
        spec.kind = kind;
        spec.added = 1_765_000_000 + id * 60;
        JobSnapshot {
            id,
            spec,
            url,
            name: name.to_owned(),
            state,
            total: Some(total),
            downloaded: done,
            speed: 0.0,
            segments: Vec::new(),
            connections: 0,
            dest_dir: dest.clone(),
            path: None,
            resumed: false,
            status: None,
            wait: None,
        }
    };
    // Progress of each connection of a segmented download.
    let segments = |total: u64, parts: &[f64]| {
        let len = total / parts.len().max(1) as u64;
        parts
            .iter()
            .map(|p| bd_net::SegmentProgress { done: (len as f64 * p) as u64, len: Some(len) })
            .collect::<Vec<_>>()
    };
    let http = || JobKind::Http;
    let mut jobs = vec![
        job(
            1,
            "https://1fichier.com/?a1b2c3d4e5",
            "debian-12.8.0-amd64-DVD-1.iso",
            "Debian 12.8",
            http(),
            JobState::Downloading,
            3_900 * MB,
            2_480 * MB,
        ),
        job(
            2,
            "https://pixeldrain.com/u/aB3dE5fG",
            "Blender-4.3-windows-x64.zip",
            "",
            http(),
            JobState::Downloading,
            372 * MB,
            97 * MB,
        ),
        job(
            3,
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=big_buck_bunny_4k",
            "big_buck_bunny_4k",
            "",
            JobKind::Torrent,
            JobState::Downloading,
            6_250_000_000,
            3_520_000_000,
        ),
        job(
            4,
            "https://gofile.io/d/xYz123",
            "photo-archive-2025.part1.rar",
            "Photo archive 2025",
            http(),
            JobState::Downloading,
            1_024 * MB,
            0,
        ),
        job(
            5,
            "https://gofile.io/d/xYz123",
            "photo-archive-2025.part2.rar",
            "Photo archive 2025",
            http(),
            JobState::Queued,
            1_024 * MB,
            0,
        ),
        job(
            6,
            "https://www.mediafire.com/file/q1w2e3r4/LibreOffice_24.8_Win_x86-64.msi",
            "LibreOffice_24.8_Win_x86-64.msi",
            "",
            http(),
            JobState::Paused,
            352 * MB,
            141 * MB,
        ),
        job(
            7,
            "https://example.org/files/sintel-2010-1080p.mkv",
            "sintel-2010-1080p.mkv",
            "",
            http(),
            JobState::Finished,
            1_190 * MB,
            1_190 * MB,
        ),
        job(
            8,
            "https://example.org/files/tears-of-steel-sources.zip",
            "tears-of-steel-sources.zip",
            "",
            http(),
            JobState::Failed("server answered with status 404".to_owned()),
            0,
            0,
        ),
    ];
    let live = [
        (0, 18.6, 8, vec![0.9, 0.8, 0.7, 0.75, 0.6, 0.55, 0.5, 0.45]),
        (1, 9.4, 4, vec![0.4, 0.3, 0.2, 0.15]),
        (2, 7.4, 0, Vec::new()),
    ];
    for (index, speed, connections, parts) in live {
        let job = &mut jobs[index];
        job.speed = speed * MB as f64;
        job.connections = connections;
        job.segments = segments(job.total.unwrap_or(0), &parts);
    }
    jobs[3].wait = Some((42, 60));
    jobs[3].status = Some("Free mode, Gofile wait: 42 s".to_owned());
    jobs[2].connections = 21;
    jobs[6].path = Some(PathBuf::from(r"D:\Downloads\sintel-2010-1080p.mkv"));
    jobs[7].total = None;
    Some(jobs)
}

/// Sample link grabber content shown when `BD_SNAPSHOT_DEMO` is set.
pub fn demo_links() -> Option<Vec<bd_core::grabber::GrabbedLink>> {
    use bd_core::grabber::{GrabbedLink, LinkStatus};
    std::env::var_os("BD_SNAPSHOT_DEMO")?;
    const MB: u64 = 1_048_576;
    let link =
        |id: u64, url: &str, mirrors: &[&str], name: &str, size: u64, status: LinkStatus, package: &str| GrabbedLink {
            id,
            url: url::Url::parse(url).expect("static url"),
            mirrors: mirrors.iter().map(|m| url::Url::parse(m).expect("static url")).collect(),
            name: name.to_owned(),
            size: (size > 0).then_some(size),
            status,
            selected: true,
            package: package.to_owned(),
            source: "Clipboard".to_owned(),
            video: None,
            video_choice: 0,
            torrent_files: Vec::new(),
            save_name: None,
        };
    let online = || LinkStatus::Online;
    Some(vec![
        link(
            1,
            "https://1fichier.com/?k9j8h7g6f5",
            &["https://pixeldrain.com/u/Kj8Hg7Fd"],
            "nature-timelapse-collection.part1.rar",
            2_000 * MB,
            online(),
            "Nature timelapse collection",
        ),
        link(
            2,
            "https://1fichier.com/?p0o9i8u7y6",
            &["https://pixeldrain.com/u/Lm9Nb8Vc"],
            "nature-timelapse-collection.part2.rar",
            2_000 * MB,
            online(),
            "Nature timelapse collection",
        ),
        link(
            3,
            "https://1fichier.com/?t5r4e3w2q1",
            &[],
            "nature-timelapse-collection.part3.rar",
            1_240 * MB,
            online(),
            "Nature timelapse collection",
        ),
        link(
            4,
            "https://www.mediafire.com/file/z1x2c3v4/open-fonts-pack.zip",
            &[],
            "open-fonts-pack.zip",
            86 * MB,
            online(),
            "open-fonts-pack",
        ),
        link(
            5,
            "https://krakenfiles.com/view/AbC123dEf4/file.html",
            &[],
            "podcast-season-3.zip",
            1_430 * MB,
            online(),
            "podcast-season-3",
        ),
        link(
            6,
            "https://ddownload.com/a1s2d3f4g5h6",
            &[],
            "music-samples-vol2.7z",
            0,
            LinkStatus::Unknown("The hoster asks for a captcha before it shows the file.".to_owned()),
            "music-samples-vol2",
        ),
        link(
            7,
            "https://gofile.io/d/Qw3Er4",
            &[],
            "old-backup.zip",
            0,
            LinkStatus::Offline("File not found".to_owned()),
            "old-backup",
        ),
    ])
}

/// Speed history for the sparkline in demo mode: a few minutes of a busy
/// queue instead of a flat line.
pub fn demo_history(len: usize) -> Option<std::collections::VecDeque<f64>> {
    std::env::var_os("BD_SNAPSHOT_DEMO")?;
    let mb = 1_048_576.0;
    Some(
        (0..len)
            .map(|i| {
                let t = i as f64 / len as f64;
                let ramp = (t * 4.0).min(1.0);
                ramp * (30.0 + 6.0 * (t * 23.0).sin() + 3.0 * (t * 61.0).cos()) * mb
            })
            .collect(),
    )
}
