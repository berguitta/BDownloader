//! Every option shown in Settings, grouped in sections like the mockup.
//! The UI is generated from this table, so search, "show advanced" and
//! "reset this page" work the same for all options.
//!
//! Texts are written in English here and translated through the gettext
//! catalogues with [`t`] (see `docs/translations.md`).

use bd_core::grabber::SubfolderRule;
use bd_core::{Settings, ThemeMode};

use crate::i18n::t;

#[derive(Clone, Copy)]
pub enum Kind {
    Toggle(bool),
    Number {
        default: i64,
        min: i64,
        max: i64,
        unit: &'static str,
    },
    /// (stored value, label)
    Select {
        default: &'static str,
        options: &'static [(&'static str, &'static str)],
    },
    Text(&'static str),
    Path,
    /// A button running an action (its label).
    Button(&'static str),
    /// The interface language: the options come from `i18n::LANGUAGES`.
    Language,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ready,
    /// Takes effect after restarting BDownloader.
    Restart,
}

pub struct Def {
    pub cat: usize,
    pub id: &'static str,
    pub en: &'static str,
    pub hint_en: &'static str,
    pub kind: Kind,
    pub advanced: bool,
    pub status: Status,
}

/// Section names. Some sections have extra content built in the UI (tools
/// for video, the rule editor for the scheduler, modules).
pub const CATEGORIES: &[&str] = &[
    "General",
    "Connection",
    "Downloads",
    "Hosters & accounts",
    "Captcha",
    "Extraction",
    "Video (yt-dlp)",
    "Torrent",
    "Clipboard & Click'n'Load",
    "Scheduler",
    "Reconnect",
    "Event scripts",
    "Checksums",
    "Interface",
    "Language",
    "Modules",
    "Advanced",
];

pub const MODULES_CATEGORY: usize = 15;

pub fn category_name(index: usize) -> String {
    t(CATEGORIES[index.min(CATEGORIES.len() - 1)])
}

const fn d(cat: usize, id: &'static str, en: &'static str, hint_en: &'static str, kind: Kind) -> Def {
    Def { cat, id, en, hint_en, kind, advanced: false, status: Status::Ready }
}

const fn adv(mut def: Def) -> Def {
    def.advanced = true;
    def
}

const fn restart(mut def: Def) -> Def {
    def.status = Status::Restart;
    def
}

const fn num(default: i64, min: i64, max: i64, unit: &'static str) -> Kind {
    Kind::Number { default, min, max, unit }
}

pub const DEFS: &[Def] = &[
    // General
    d(
        0,
        "start-on-launch",
        "Start downloads when BDownloader opens",
        "Otherwise the saved queue comes back paused.",
        Kind::Toggle(true),
    ),
    d(0, "launch-with-windows", "Launch with Windows", "Starts minimized in the tray.", Kind::Toggle(false)),
    d(
        0,
        "close-to-tray",
        "Close button keeps BDownloader in the tray",
        "Downloads continue. Quit from the tray menu.",
        Kind::Toggle(true),
    ),
    d(0, "minimize-to-tray", "Minimize hides the window to the tray", "", Kind::Toggle(false)),
    d(0, "download-dir", "Default download folder", "", Kind::Path),
    d(
        0,
        "package-folders",
        "Save each package in a sub-folder named after it",
        "Each package can still be switched in the link grabber.",
        Kind::Select {
            default: "several",
            options: &[
                ("never", "Never"),
                ("several", "Packages with several files"),
                ("always", "Always, a single file too"),
            ],
        },
    ),
    d(
        0,
        "when-done",
        "When the queue is finished",
        "Power actions module.",
        Kind::Select {
            default: "nothing",
            options: &[
                ("nothing", "Do nothing"),
                ("close", "Close BDownloader"),
                ("sleep", "Sleep"),
                ("hibernate", "Hibernate"),
                ("shutdown", "Shut down"),
            ],
        },
    ),
    d(
        0,
        "auto-start-grabbed",
        "Start new links without the link grabber",
        "Click'n'Load links always go to the link grabber.",
        Kind::Toggle(false),
    ),
    d(
        0,
        "check-updates",
        "Check for updates",
        "Asks GitHub once a day. Nothing is downloaded or installed without you.",
        Kind::Toggle(true),
    ),
    d(0, "check-updates-now", "Check for updates now", "", Kind::Button("Check now")),
    // Connection
    d(1, "parallel", "Parallel downloads", "Files downloading at the same time.", num(4, 1, 50, "files")),
    d(1, "connections", "Connections per file", "Used when the hoster or account allows it.", num(8, 1, 32, "max")),
    d(
        1,
        "speed-limit",
        "Global speed limit",
        "Any value, 0 means unlimited. Also from the speed button at the bottom right.",
        num(0, 0, 10_000_000, "KB/s"),
    ),
    restart(d(
        1,
        "proxy",
        "Proxy",
        "",
        Kind::Select {
            default: "system",
            options: &[("none", "None"), ("system", "System settings"), ("http", "HTTP"), ("socks5", "SOCKS5")],
        },
    )),
    restart(d(1, "proxy-address", "Proxy address", "host:port, for HTTP or SOCKS5.", Kind::Text(""))),
    restart(adv(d(
        1,
        "per-host",
        "Connections per host",
        "Starting limit, lowered automatically when a server refuses.",
        num(16, 1, 64, "max"),
    ))),
    d(
        1,
        "secure-dns",
        "Secure DNS",
        "Only for BDownloader. Windows and your other programs are not changed.",
        Kind::Select {
            default: "off",
            options: &[
                ("off", "Off (DNS of the network card)"),
                ("cloudflare", "Cloudflare (1.1.1.1)"),
                ("quad9", "Quad9 (9.9.9.9)"),
                ("google", "Google (8.8.8.8)"),
                ("custom", "My own server"),
            ],
        },
    ),
    adv(d(
        1,
        "secure-dns-url",
        "Own secure DNS server",
        "DNS over HTTPS address, like https://dns.example/dns-query",
        Kind::Text(""),
    )),
    d(
        1,
        "public-ip",
        "Show the public IP address",
        "In the status bar, with the country flag. Handy to check that a VPN is on.",
        Kind::Toggle(true),
    ),
    restart(adv(d(1, "timeout", "Connection timeout", "", num(30, 5, 300, "s")))),
    restart(adv(d(1, "retries", "Retries before an error", "", num(5, 0, 50, "times")))),
    // Downloads
    d(
        2,
        "if-exists",
        "If the file already exists",
        "",
        Kind::Select {
            default: "rename",
            options: &[("rename", "Rename the new file"), ("skip", "Skip"), ("overwrite", "Overwrite")],
        },
    ),
    d(
        2,
        "min-free",
        "Pause when free disk space is under",
        "Checked on the download folder's drive. 0 turns it off.",
        num(5, 0, 2000, "GB"),
    ),
    adv(d(
        2,
        "preallocate",
        "Reserve disk space before downloading",
        "Avoids fragmentation on hard drives.",
        Kind::Toggle(true),
    )),
    // Hosters & accounts
    d(3, "prefer-debrid", "Prefer debrid services over premium accounts", "", Kind::Toggle(false)),
    d(
        3,
        "free-fallback",
        "Fall back to free mode",
        "Wait timers and site steps handled in the background when no account can be used.",
        Kind::Toggle(true),
    ),
    adv(d(
        3,
        "account-check",
        "Re-check accounts every",
        "Keeps the premium status and expiry up to date.",
        num(6, 1, 72, "hours"),
    )),
    // Captcha
    d(
        4,
        "captcha-mode",
        "When a site asks \"I am not a robot\"",
        "Codes and images to copy are always typed in BDownloader.",
        Kind::Select {
            default: "browser",
            options: &[
                ("browser", "Open the page in my browser"),
                ("notify", "Notify me only"),
                ("skip", "Skip the file (no captcha at all)"),
            ],
        },
    ),
    d(4, "captcha-timeout", "Wait for my answer", "After that, the download is retried later.", num(120, 20, 900, "s")),
    d(4, "captcha-front", "Bring the window to the front", "", Kind::Toggle(true)),
    d(
        4,
        "bridge-pair",
        "Pair the browser extension",
        "Turn on the Browser extension module, then paste the code in the extension.",
        Kind::Button("Pair"),
    ),
    d(4, "bridge-forget", "Forget the paired browser", "", Kind::Button("Forget")),
    adv(d(
        4,
        "bridge-port",
        "Browser extension port",
        "Change it in the extension too.",
        num(bd_core::bridge::DEFAULT_PORT as i64, 1024, 65535, ""),
    )),
    // Extraction
    d(
        5,
        "after-extract",
        "After a successful extraction",
        "",
        Kind::Select { default: "delete", options: &[("keep", "Keep archives"), ("delete", "Delete archives")] },
    ),
    d(
        5,
        "extract-into",
        "Extract into",
        "",
        Kind::Select {
            default: "package",
            options: &[("package", "Package folder"), ("subfolder", "Sub-folder per archive")],
        },
    ),
    d(5, "try-passwords", "Try passwords from the list", "The list is on the Extraction screen.", Kind::Toggle(true)),
    adv(d(5, "nested", "Extract archives inside archives", "One level deep.", Kind::Toggle(true))),
    // Video
    d(
        6,
        "video-quality",
        "Video quality for automatic starts",
        "In the link grabber you choose per video.",
        Kind::Select {
            default: "best",
            options: &[
                ("best", "Best available"),
                ("2160", "Best up to 2160p"),
                ("1080", "Best up to 1080p"),
                ("720", "Best up to 720p"),
                ("audio", "Audio only"),
                ("mp3", "Audio only (MP3)"),
                ("m4a", "Audio only (M4A/AAC)"),
                ("opus", "Audio only (Opus)"),
            ],
        },
    ),
    d(
        6,
        "audio-quality",
        "Audio quality for conversions",
        "MP3, M4A and Opus. Needs ffmpeg.",
        Kind::Select {
            default: "best",
            options: &[
                ("best", "Best (variable bitrate)"),
                ("320", "320 kbit/s"),
                ("256", "256 kbit/s"),
                ("192", "192 kbit/s"),
                ("128", "128 kbit/s"),
            ],
        },
    ),
    d(
        6,
        "video-container",
        "Container",
        "Used when video and audio are merged (needs ffmpeg).",
        Kind::Select { default: "mp4", options: &[("mp4", "mp4"), ("mkv", "mkv"), ("webm", "webm")] },
    ),
    d(6, "subtitles", "Download subtitles", "", Kind::Toggle(false)),
    d(6, "subtitle-langs", "Subtitle languages", "Comma separated, e.g. en, fr.", Kind::Text("en, fr")),
    adv(d(6, "embed-metadata", "Embed thumbnail and metadata", "Needs ffmpeg.", Kind::Toggle(true))),
    d(
        6,
        "update-yt-dlp",
        "Keep yt-dlp up to date",
        "Checks for a new version when BDownloader starts.",
        Kind::Toggle(true),
    ),
    // Torrent
    restart(d(7, "torrent-port", "Listening port", "", num(51413, 1024, 65535, ""))),
    restart(d(
        7,
        "torrent-seed",
        "Share with other peers (seeding)",
        "Off: download only, nothing is sent.",
        Kind::Toggle(true),
    )),
    restart(d(7, "torrent-upload", "Upload limit", "0 means unlimited.", num(2048, 0, 1_000_000, "KB/s"))),
    d(
        7,
        "torrent-ratio",
        "Stop seeding at ratio",
        "1 means you give back as much as you downloaded. 0 stops at once.",
        num(1, 0, 10, "×"),
    ),
    d(
        7,
        "magnet-handler",
        "Open magnet links with BDownloader",
        "For your Windows account. Windows may ask you to confirm the app the first time.",
        Kind::Toggle(false),
    ),
    d(
        7,
        "torrent-files",
        "Open .torrent files with BDownloader",
        "Double-clicking a .torrent file adds it to the link grabber.",
        Kind::Toggle(false),
    ),
    // Clipboard & Click'n'Load
    d(
        8,
        "clicknload-port",
        "Click'n'Load port",
        "9666 is the standard port used by link sites.",
        num(9666, 1024, 65535, ""),
    ),
    // Scheduler: rules are edited in their own editor.
    // Reconnect
    d(
        10,
        "reconnect-method",
        "How to get a new IP",
        "",
        Kind::Select { default: "upnp", options: &[("upnp", "Internet box (UPnP)"), ("script", "Custom command")] },
    ),
    d(
        10,
        "reconnect-script",
        "Custom command",
        "Run with cmd /C, e.g. a script that restarts your connection.",
        Kind::Text(""),
    ),
    d(10, "reconnect-after", "Reconnect when a hoster asks to wait at least", "", num(5, 1, 120, "min")),
    d(
        10,
        "reconnect-now",
        "Test the reconnection",
        "Your internet is cut for a few seconds.",
        Kind::Button("Reconnect now"),
    ),
    // Event scripts
    d(11, "discord-webhook", "Discord webhook URL", "Server settings › Integrations › Webhooks.", Kind::Text("")),
    d(11, "telegram-token", "Telegram bot token", "Given by @BotFather.", Kind::Text("")),
    d(11, "telegram-chat", "Telegram chat id", "", Kind::Text("")),
    d(11, "script-command", "Command to run", "{event}, {name}, {path} and {package} are replaced.", Kind::Text("")),
    d(11, "event-finished", "When a download finishes", "", Kind::Toggle(false)),
    d(11, "event-package", "When a package finishes", "", Kind::Toggle(true)),
    d(11, "event-failed", "When a download fails", "", Kind::Toggle(true)),
    d(11, "event-extracted", "When an extraction ends", "", Kind::Toggle(true)),
    d(11, "event-queue-done", "When the queue is finished", "", Kind::Toggle(true)),
    d(11, "event-test", "Send a test message", "", Kind::Button("Test")),
    // Checksums
    d(
        12,
        "verify-hash",
        "Verify packages with their checksum files",
        "Uses .sfv, .md5, .sha1 and .sha256 files found next to the downloads.",
        Kind::Toggle(true),
    ),
    // Interface
    d(
        13,
        "theme",
        "Theme",
        "",
        Kind::Select {
            default: "system",
            options: &[("system", "Follow Windows"), ("light", "Light"), ("dark", "Dark")],
        },
    ),
    d(
        13,
        "density",
        "List density",
        "",
        Kind::Select { default: "comfortable", options: &[("comfortable", "Comfortable"), ("compact", "Compact")] },
    ),
    d(
        13,
        "notifications",
        "Notifications",
        "",
        Kind::Select {
            default: "finished-errors",
            options: &[
                ("all", "Everything"),
                ("finished-errors", "Finished and errors"),
                ("errors", "Errors only"),
                ("none", "None"),
            ],
        },
    ),
    d(
        13,
        "mini-corner",
        "Mini window corner",
        "",
        Kind::Select {
            default: "top-right",
            options: &[
                ("top-right", "Top right"),
                ("top-left", "Top left"),
                ("bottom-right", "Bottom right"),
                ("bottom-left", "Bottom left"),
            ],
        },
    ),
    adv(d(13, "speed-in-title", "Show speed in the window title", "", Kind::Toggle(false))),
    adv(d(
        13,
        "keep-screen-on",
        "Keep the screen on during downloads",
        "Anti-standby module. By default only the computer stays awake.",
        Kind::Toggle(false),
    )),
    // Language
    d(
        14,
        "language",
        "Interface language",
        "Missing or wrong words? Translations are plain text files: see docs/translations.md.",
        Kind::Language,
    ),
    // Advanced
    restart(adv(d(
        16,
        "log-level",
        "Log level",
        "",
        Kind::Select {
            default: "info",
            options: &[("error", "Error"), ("warn", "Warning"), ("info", "Info"), ("debug", "Debug")],
        },
    ))),
    restart(adv(d(
        16,
        "portable",
        "Portable mode",
        "Keep settings and data next to the .exe, for a USB stick.",
        Kind::Toggle(false),
    ))),
];

/// Longer explanations shown behind the "i" button.
pub fn info(id: &str) -> Option<&'static str> {
    Some(match id {
        "clicknload-port" => "Click'n'Load lets download sites send their links straight to BDownloader: when you click the site's Click'n'Load button, the links appear in the link grabber. BDownloader listens only on your own computer (127.0.0.1), never on the network.",
        "proxy" => "A proxy sends all traffic through another server. Keep \"System settings\" unless you know you need one.",
        "per-host" => "Some servers refuse too many simultaneous connections. BDownloader starts with this limit and lowers it by itself when a server answers \"too many requests\".",
        "connections" => "A file is cut into parts downloaded at the same time, which is often much faster. Free hosters usually allow only one.",
        "preallocate" => "The full file size is reserved on disk at the start: the file is not fragmented and you know at once if there is enough space.",
        "secure-dns" => "To open a site, BDownloader first asks a DNS server for its address. Some internet providers answer with a block page for some file hosters. With secure DNS, BDownloader asks the server you choose, encrypted (DNS over HTTPS). Only BDownloader's downloads use it: Windows, your network card and your other programs keep their DNS. Turn it off to go back. Videos (yt-dlp) and torrents keep the system DNS.",
        "public-ip" => "The status bar shows the address that download sites see, and the flag of its country. To find it, BDownloader asks Cloudflare (one.one.one.one) every 5 minutes and when the network changes, or country.is when Cloudflare cannot be reached. The request goes through the proxy and secure DNS settings, like downloads. Turn this off and nothing is asked. Click the address to check again.",
        "prefer-debrid" => "With both a premium account and a debrid service for the same hoster, use the debrid service first.",
        "free-fallback" => "Without an account, BDownloader downloads like a visitor of the site, in the background: it clicks through the free download pages and waits the timers the site imposes (the countdown shows in the list). When the site asks to copy a code, a small window lets you type it in BDownloader.",
        "bridge-pair" => "With the BDownloader extension in Chrome or Edge, you pass the \"I am not a robot\" check on the hoster page yourself, click the site's download button, and the extension gives the download back to BDownloader. The extension never answers a captcha. BDownloader listens only on your own computer (127.0.0.1) and only answers the paired extension.",
        "captcha-mode" => "BDownloader never solves a captcha for you. Codes and images to copy are shown in BDownloader. The \"I am not a robot\" boxes (reCAPTCHA, hCaptcha, Turnstile) only work in a browser: BDownloader opens the page, notifies you, or skips the file. A debrid account avoids them.",
        "audio-quality" => "Used when a video or a track is saved as MP3, M4A or Opus. Converting never adds quality: a site that streams at 128 kbit/s gives a file that sounds like 128 kbit/s, whatever you choose. Best keeps the size reasonable for the source.",
        "video-container" => "The file format of merged videos. mp4 plays everywhere; mkv supports more audio and subtitle tracks.",
        "torrent-seed" => "BitTorrent works by sharing: while you download, other peers get pieces from you, and after the download you can keep sharing up to the ratio below. Turn this off to only download: BDownloader then sends nothing and leaves the swarm as soon as the torrent is complete. Some peers give less to clients that never share, so downloads can be slower.",
        "torrent-ratio" => "After downloading, BDownloader keeps sharing until it has sent this many times the size of the torrent, then stops. Sharing back keeps torrents alive.",
        "reconnect-method" => "Free hosters count the downloads per IP address. Getting a new IP from your internet box lets you skip their wait timer. UPnP must be enabled on the box.",
        "script-command" => "Any program or script, started after the chosen events. Example: a script that converts videos with ffmpeg, or that moves files.",
        "verify-hash" => "A checksum is a fingerprint of a file. When the uploader adds .sfv or .md5 files, BDownloader compares them to detect damaged downloads.",
        "if-exists" => "When a file with the same name is already in the folder: keep both (the new one becomes \"name (1)\"), skip the download, or replace the old file.",
        "portable" => "Everything (settings, queue, accounts list) is kept in a data folder next to BDownloader.exe, so you can carry it on a USB stick.",
        _ => return None,
    })
}

pub fn def(id: &str) -> Option<&'static Def> {
    DEFS.iter().find(|d| d.id == id)
}

impl Def {
    pub fn label(&self) -> String {
        t(self.en)
    }

    pub fn hint(&self) -> String {
        if self.hint_en.is_empty() {
            String::new()
        } else {
            t(self.hint_en)
        }
    }

    pub fn info(&self) -> String {
        info(self.id).map(t).unwrap_or_default()
    }
}

/// Every English text of the schema, for the translation check.
#[cfg(test)]
pub fn all_texts() -> Vec<&'static str> {
    let mut texts: Vec<&'static str> = CATEGORIES.to_vec();
    for def in DEFS {
        texts.extend([def.en, def.hint_en]);
        match def.kind {
            Kind::Select { options, .. } => texts.extend(options.iter().map(|(_, label)| *label)),
            Kind::Button(label) => texts.push(label),
            Kind::Number { unit, .. } => texts.push(unit),
            _ => {}
        }
        texts.extend(info(def.id));
    }
    texts.retain(|t| t.chars().any(char::is_alphabetic));
    texts
}

/// Current value as text (toggles are "true"/"false", selects the stored value).
pub fn get(s: &Settings, id: &str) -> String {
    match id {
        "start-on-launch" => s.start_on_launch.to_string(),
        "close-to-tray" => s.close_to_tray.to_string(),
        "minimize-to-tray" => s.minimize_to_tray.to_string(),
        "download-dir" => s.download_dir.display().to_string(),
        "auto-start-grabbed" => s.auto_start_grabbed.to_string(),
        "parallel" => s.max_parallel.to_string(),
        "connections" => s.connections_per_download.to_string(),
        "speed-limit" => s.speed_limit_kib.to_string(),
        "clicknload-port" => s.clicknload_port.to_string(),
        "language" => s.language.clone(),
        "after-extract" => if s.delete_archives { "delete" } else { "keep" }.to_owned(),
        // Replaces the former "folder-per-package" switch.
        "package-folders" => match s.option("package-folders") {
            Some(v) => v.to_owned(),
            None if !s.flag("folder-per-package", true) => "never".to_owned(),
            None => default_text("package-folders"),
        },
        "portable" => Settings::portable_dir().is_some().to_string(),
        "theme" => match s.theme {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
        .to_owned(),
        other => match s.option(other) {
            Some(v) => v.to_owned(),
            None => default_text(other),
        },
    }
}

pub fn default_text(id: &str) -> String {
    match def(id).map(|d| d.kind) {
        Some(Kind::Toggle(v)) => v.to_string(),
        Some(Kind::Number { default, .. }) => default.to_string(),
        Some(Kind::Select { default, .. }) => default.to_owned(),
        Some(Kind::Language) => "en".to_owned(),
        Some(Kind::Text(v)) => v.to_owned(),
        _ => String::new(),
    }
}

/// When the grabber saves a package in a sub-folder named after it.
pub fn subfolder_rule(s: &Settings) -> SubfolderRule {
    SubfolderRule::from_setting(&get(s, "package-folders"))
}

/// Stores a value given as text.
pub fn set(s: &mut Settings, id: &str, value: &str) {
    let b = value == "true";
    let n = value.parse::<i64>().unwrap_or(0).max(0);
    match id {
        "start-on-launch" => s.start_on_launch = b,
        "close-to-tray" => s.close_to_tray = b,
        "minimize-to-tray" => s.minimize_to_tray = b,
        "download-dir" => {
            if !value.trim().is_empty() {
                s.download_dir = value.trim().into();
            }
        }
        "auto-start-grabbed" => s.auto_start_grabbed = b,
        "parallel" => s.max_parallel = n.clamp(1, 50) as usize,
        "connections" => s.connections_per_download = n.clamp(1, 32) as usize,
        "speed-limit" => s.speed_limit_kib = n as u64,
        "clicknload-port" => s.clicknload_port = n.clamp(1024, 65535) as u16,
        "language" => s.language = value.to_owned(),
        "after-extract" => s.delete_archives = value == "delete",
        "portable" => {
            if let Err(e) = s.set_portable(b) {
                tracing::warn!(error = %e, "cannot change portable mode");
            }
        }
        "theme" => {
            s.theme = match value {
                "light" => ThemeMode::Light,
                "dark" => ThemeMode::Dark,
                _ => ThemeMode::System,
            }
        }
        other => s.set_option(other, value),
    }
}

/// Puts every option of a section back to its default.
pub fn reset_category(s: &mut Settings, cat: usize) {
    for def in DEFS
        .iter()
        .filter(|d| d.cat == cat && !matches!(d.kind, Kind::Button(..) | Kind::Language) && d.id != "portable")
    {
        if def.id == "download-dir" {
            s.download_dir = Settings::default().download_dir;
            continue;
        }
        let value = default_text(def.id);
        set(s, def.id, &value);
    }
}
