//! Application state shared by the UI callbacks and the refresh timer.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bd_core::accounts::{service, AccountStore, ServiceKind};
use bd_core::clicknload::Received;
use bd_core::extract::{ExtractOptions, ExtractReport};
use bd_core::grabber::{GrabbedLink, Grabber, LinkStatus};
use bd_core::hosters::{AccountCheck, CaptchaMode, HosterResolver, ResolverOptions};
use bd_core::manager::{save_records, ManagerConfig, ManagerEvent};
use bd_core::task::ControlSlot;
use bd_core::tools::{self, Tool};
use bd_core::video::{is_video_url, AudioQuality, VideoBackend, VideoFormat, VideoOptions};
use bd_core::{DownloadManager, JobId, JobKind, JobSnapshot, JobSpec, JobState, ModuleRegistry, Settings};
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::i18n::{t, tf};
use crate::tray::Tray;
use crate::{
    format, platform, AccountRow, AppWindow, Connection, DownloadsState, FilterItem, GrabRow, GrabberState, JobRow,
    KeyValue, PeerRow,
};
use crate::{AccountsState, ExtractRow, ExtractionState, SettingsState};

const TOAST_DURATION: Duration = Duration::from_millis(2600);
pub const HISTORY_SECONDS: usize = 60;
/// Torrents with at most this many files show their file list at once.
const TORRENT_FILES_OPEN: usize = 30;

/// Results of background work, handled on the UI thread.
pub enum UiMsg {
    AccountChecked {
        service: String,
        username: String,
        result: Result<AccountCheck, String>,
        save_secret: Option<String>,
    },
    ToolInstalled {
        tool: Tool,
        result: Result<PathBuf, String>,
    },
    ClickNLoad(Received),
    ClickNLoadStopped(String),
    /// The browser extension listener stopped (port taken).
    BridgeStopped(String),
    Extracted {
        package: String,
        report: ExtractReport,
    },
    Favicon {
        host: String,
        image: Option<(Vec<u8>, u32, u32)>,
    },
    /// A toast; `true` for an error.
    Toast(String, bool),
    /// Free mode asks the user to type a captcha.
    Captcha(bd_core::free::CaptchaRequest, tokio::sync::oneshot::Sender<Option<String>>),
    Checksums {
        package: String,
        results: Vec<bd_core::checksum::CheckResult>,
    },
    /// Links from the command line or from a second launch (magnet link,
    /// .torrent file). Empty: just show the window.
    Launch(Vec<String>),
    /// Answer of an update check; `manual` when asked from Settings.
    Update {
        result: Result<Option<bd_core::update::Release>, String>,
        manual: bool,
    },
    /// Answer of a public IP lookup (see src/publicip.rs).
    PublicIp(Result<bd_core::publicip::PublicIp, String>),
}

/// One archive on the Extraction screen.
pub struct ExtractJob {
    pub archive: PathBuf,
    pub package: String,
    pub dir: PathBuf,
    /// None while running.
    pub outcome: Option<Result<usize, String>>,
}

pub struct App {
    pub runtime: Handle,
    pub manager: DownloadManager,
    pub grabber: Grabber,
    pub resolver: Arc<HosterResolver>,
    pub accounts: AccountStore,
    pub account_status: Vec<(String, String, Result<AccountCheck, String>)>,
    pub settings: Settings,
    pub settings_path: Option<PathBuf>,
    pub queue_path: Option<PathBuf>,
    pub modules: ModuleRegistry,
    pub rows: std::rc::Rc<VecModel<JobRow>>,
    pub row_ids: Vec<JobId>,
    pub jobs: Vec<JobSnapshot>,
    pub selected: Option<JobId>,
    pub history: VecDeque<f64>,
    pub last_history: Instant,
    /// Text, error style, when shown.
    pub toast: Option<(String, bool, Instant)>,
    pub grab_rows: std::rc::Rc<VecModel<GrabRow>>,
    pub grab_revision: u64,
    pub closed_packages: HashSet<String>,
    /// Torrent links whose file list the user opened or closed (the default
    /// depends on how many files there are).
    pub toggled_torrents: HashSet<u64>,
    /// What each row of the grabber list stands for (link id or package).
    pub grab_targets: Vec<crate::menu::Target>,
    /// Grabber filters: hidden hoster names and status kinds.
    pub hidden_hosts: HashSet<String>,
    pub hidden_statuses: HashSet<i32>,
    /// Save folder chosen in the grabber, `None` for the default folder.
    pub grab_folder: Option<PathBuf>,
    pub menu: crate::menu::Open,
    /// Last swarm details of the selected torrent and when they were read.
    pub torrent_detail: Option<(JobId, Instant, Option<bd_core::torrent::TorrentDetail>)>,
    pub saved_revision: u64,
    pub last_save: Instant,
    pub events: Option<Receiver<ManagerEvent>>,
    pub messages: Receiver<UiMsg>,
    pub sender: Sender<UiMsg>,
    pub tray: Option<Tray>,
    pub clipboard_seq: u32,
    pub ignore_clipboard: Option<String>,
    pub clicknload: Option<CancellationToken>,
    pub clicknload_status: String,
    /// Browser extension bridge and its running listener.
    pub bridge: Arc<bd_core::bridge::Bridge>,
    pub bridge_server: Option<CancellationToken>,
    pub tool_slot: Option<(Tool, Arc<ControlSlot>)>,
    pub quitting: bool,
    pub favicons: HashMap<String, Option<slint::Image>>,
    pub extract_jobs: Vec<ExtractJob>,
    pub extract_revision: u64,
    /// Job and action waiting for the input dialog (rename, file limit).
    pub input_action: Option<(JobId, String)>,
    pub was_busy: bool,
    pub schedule: crate::scheduler::State,
    pub torrent: Option<Arc<bd_core::torrent::TorrentBackend>>,
    pub last_slow_tick: Instant,
    pub last_account_check: Instant,
    pub awake: bool,
    pub mini: Option<crate::MiniWindow>,
    pub captchas: crate::captcha::Queue,
    /// Update check state and the newer release, if any.
    pub update: crate::update::State,
    /// Public IP address shown in the status bar.
    pub public_ip: crate::publicip::State,
}

impl App {
    pub fn save_settings(&mut self) {
        self.settings.modules = self.modules.states();
        if let Some(path) = &self.settings_path {
            if let Err(e) = self.settings.save_to(path) {
                tracing::warn!(error = %e, "cannot save settings");
            }
        }
    }

    pub fn save_queue(&mut self) {
        let Some(path) = &self.queue_path else { return };
        if let Err(e) = save_records(path, &self.manager.records()) {
            tracing::warn!(error = %e, "cannot save the queue");
        }
        self.saved_revision = self.manager.revision();
        self.last_save = Instant::now();
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), false, Instant::now()));
    }

    pub fn toast_error(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), true, Instant::now()));
    }

    /// Folder the grabber saves to: the one chosen there, else the default.
    pub fn grab_root(&self) -> PathBuf {
        self.grab_folder.clone().unwrap_or_else(|| self.settings.download_dir.clone())
    }

    /// Save folders used lately in the grabber, newest first.
    pub fn recent_folders(&self) -> Vec<PathBuf> {
        self.settings.text("recent-folders", "").lines().filter(|l| !l.trim().is_empty()).map(PathBuf::from).collect()
    }

    pub fn remember_folder(&mut self, folder: &std::path::Path) {
        let mut list = self.recent_folders();
        list.retain(|p| p != folder);
        list.insert(0, folder.to_path_buf());
        list.truncate(8);
        let text = list.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
        self.settings.set_option("recent-folders", text);
    }

    /// Whether the grabber filters let this link through.
    pub fn grab_visible(&self, link: &GrabbedLink) -> bool {
        !self.hidden_hosts.contains(&link.host()) && !self.hidden_statuses.contains(&status_kind(&link.status))
    }

    pub fn manager_config(settings: &Settings, modules: &ModuleRegistry) -> ManagerConfig {
        ManagerConfig {
            dest_dir: settings.download_dir.clone(),
            max_parallel: settings.max_parallel,
            connections: settings.connections_per_download,
            multi_connection: modules.is_enabled("multi-connection"),
            resume: modules.is_enabled("resume"),
            if_exists: match settings.text("if-exists", "rename") {
                "skip" => bd_net::IfExists::Skip,
                "overwrite" => bd_net::IfExists::Overwrite,
                _ => bd_net::IfExists::Rename,
            },
            preallocate: settings.flag("preallocate", true),
        }
    }

    /// Pushes settings and module states to the engine, queue and resolver.
    pub fn apply_config(&mut self) {
        let config = Self::manager_config(&self.settings, &self.modules);
        self.manager.update_config(|c| *c = config);
        let mut limit = if self.modules.is_enabled("speed-limit") { self.settings.speed_limit_kib * 1024 } else { 0 };
        // A scheduler rule overrides the global limit while it applies.
        if let Some(kib) = self.schedule.limit_kib {
            limit = if limit == 0 { kib * 1024 } else { limit.min(kib * 1024) };
        }
        self.manager.set_speed_limit(limit);
        bd_net::dns::set_secure_dns(match self.settings.text("secure-dns", "off") {
            "off" => None,
            "custom" => bd_net::dns::endpoint_of(self.settings.text("secure-dns-url", "").trim()),
            provider => bd_net::dns::endpoint_of(provider),
        });
        self.resolver.set_credentials(self.accounts.credentials());
        self.resolver.set_options(ResolverOptions {
            prefer_debrid: self.settings.flag("prefer-debrid", false),
            free_fallback: self.settings.flag("free-fallback", true),
            captcha: match self.settings.text("captcha-mode", "browser") {
                "notify" => CaptchaMode::Notify,
                "skip" => CaptchaMode::Skip,
                _ => CaptchaMode::Browser,
            },
            reconnect: crate::actions::reconnect_hook(self),
            captcha_timeout: Duration::from_secs(self.settings.number("captcha-timeout", 120).clamp(20, 900) as u64),
        });
        self.grabber.set_page_scan(self.modules.is_enabled("page-scan"));
        let backend = self.video_backend();
        self.manager.set_video_backend(backend.clone());
        self.grabber.set_video_backend(backend);
        // Torrent session: created once, its port, upload limit and sharing
        // switch apply at the next start.
        if self.modules.is_enabled("torrent") {
            if self.torrent.is_none() {
                let options = bd_core::torrent::TorrentOptions {
                    port: self.settings.number("torrent-port", 51413).clamp(1024, 65535) as u16,
                    upload_kib: self.settings.number("torrent-upload", 2048).clamp(0, u32::MAX as i64) as u32,
                    ratio: self.settings.number("torrent-ratio", 1).max(0) as f64,
                    seed: self.settings.flag("torrent-seed", true),
                };
                self.torrent = Some(bd_core::torrent::TorrentBackend::new(options, self.settings.download_dir.clone()));
            }
            self.manager.set_torrent_backend(self.torrent.clone());
            self.grabber.set_torrent_backend(self.torrent.clone());
        } else {
            self.manager.set_torrent_backend(None);
            self.grabber.set_torrent_backend(None);
        }
    }

    pub fn video_backend(&self) -> Option<VideoBackend> {
        if !self.modules.is_enabled("video") {
            return None;
        }
        let options = VideoOptions {
            container: self.settings.text("video-container", "mp4").to_owned(),
            subtitles: self
                .settings
                .flag("subtitles", false)
                .then(|| self.settings.text("subtitle-langs", "en, fr").to_owned()),
            embed_metadata: self.settings.flag("embed-metadata", true),
            audio_quality: AudioQuality::from_setting(self.settings.text("audio-quality", "best")),
        };
        Some(VideoBackend { yt_dlp: tools::find(Tool::YtDlp)?, ffmpeg: tools::find(Tool::Ffmpeg), options })
    }

    /// Entry point for every new link: to the grabber, or straight to the
    /// queue when the user chose so (never for Click'n'Load).
    pub fn add_links(&mut self, links: Vec<Url>, source: &str, force_grabber: bool) -> usize {
        if links.is_empty() {
            return 0;
        }
        if self.settings.auto_start_grabbed && !force_grabber {
            let count = links.len();
            for url in links {
                let kind = if is_video_url(&url) {
                    JobKind::Video { format: self.default_video_format() }
                } else {
                    JobKind::Http
                };
                self.manager.add_spec(JobSpec { kind, ..JobSpec::http(url, self.settings.download_dir.clone()) });
            }
            count
        } else {
            self.grabber.add(links, source)
        }
    }

    fn default_video_format(&self) -> VideoFormat {
        match self.settings.text("video-quality", "best") {
            "2160" => VideoFormat::MaxHeight { height: 2160 },
            "1080" => VideoFormat::MaxHeight { height: 1080 },
            "720" => VideoFormat::MaxHeight { height: 720 },
            "audio" => VideoFormat::AudioBest,
            "mp3" => VideoFormat::AudioMp3,
            "m4a" => VideoFormat::AudioM4a,
            "opus" => VideoFormat::AudioOpus,
            _ => VideoFormat::Best,
        }
    }

    pub fn notify(&self, level_error: bool, title: &str, body: &str) {
        if !self.modules.is_enabled("notifications") {
            return;
        }
        let wanted = match self.settings.text("notifications", "finished-errors") {
            "none" => false,
            "errors" => level_error,
            _ => true,
        };
        if wanted {
            platform::notify(title, body);
        }
    }

    /// Favicon of a host, fetched once in the background.
    pub fn favicon(&mut self, host: &str) -> Option<slint::Image> {
        if let Some(icon) = self.favicons.get(host) {
            return icon.clone();
        }
        self.favicons.insert(host.to_owned(), None);
        let (host, sender, client) = (host.to_owned(), self.sender.clone(), self.manager.engine().client().clone());
        self.runtime.spawn(async move {
            let image = crate::favicon::fetch(&client, &host).await;
            let _ = sender.send(UiMsg::Favicon { host, image });
        });
        None
    }

    pub fn rebuild_tray(&mut self) {
        if !self.modules.is_enabled("tray") {
            self.tray = None;
            return;
        }
        self.tray = None;
        match Tray::new(self.modules.is_enabled("clipboard")) {
            Ok(tray) => self.tray = Some(tray),
            Err(e) => tracing::warn!(error = %e, "cannot create the tray icon"),
        }
    }

    pub fn restart_clicknload(&mut self) {
        if let Some(cancel) = self.clicknload.take() {
            cancel.cancel();
        }
        self.sync_clicknload();
    }

    /// Extracts the archives of a finished package in the background.
    pub fn start_extraction(&mut self, package: String, dir: PathBuf, files: Vec<PathBuf>, password: Option<String>) {
        let firsts: Vec<PathBuf> = files
            .iter()
            .filter(|f| f.file_name().and_then(|n| n.to_str()).is_some_and(bd_core::packages::is_first_volume))
            .cloned()
            .collect();
        if firsts.is_empty() {
            return;
        }
        for archive in &firsts {
            self.extract_jobs.retain(|j| &j.archive != archive);
            self.extract_jobs.push(ExtractJob {
                archive: archive.clone(),
                package: package.clone(),
                dir: dir.clone(),
                outcome: None,
            });
        }
        self.extract_revision += 1;
        let options = ExtractOptions {
            passwords: if self.settings.flag("try-passwords", true) {
                self.settings.archive_passwords.clone()
            } else {
                Vec::new()
            },
            delete_archives: self.settings.delete_archives,
            nested: self.settings.flag("nested", true),
        };
        let target = if self.settings.text("extract-into", "package") == "subfolder" {
            let first =
                firsts[0].file_name().and_then(|n| n.to_str()).map(bd_core::packages::package_name).unwrap_or_default();
            dir.join(first)
        } else {
            dir
        };
        let sender = self.sender.clone();
        self.runtime.spawn_blocking(move || {
            let report = bd_core::extract::extract_package(&files, &target, password.as_deref(), &options);
            let _ = sender.send(UiMsg::Extracted { package, report });
        });
    }

    pub fn refresh_extraction(&mut self, ui: &AppWindow, force: bool) {
        if !force && self.extract_revision == 0 {
            return;
        }
        let rows: Vec<ExtractRow> = self
            .extract_jobs
            .iter()
            .rev()
            .map(|j| {
                let name = j.archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let format = j.archive.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
                let (status, kind) = match &j.outcome {
                    None => (t("Extracting…"), 1),
                    Some(Ok(n)) => (tf("Done · {} files", &[n]), 2),
                    Some(Err(e)) => (e.clone(), 3),
                };
                ExtractRow {
                    archive: name.into(),
                    package: j.package.as_str().into(),
                    format: format.into(),
                    status: status.into(),
                    kind,
                }
            })
            .collect();
        let running = self.extract_jobs.iter().filter(|j| j.outcome.is_none()).count();
        ui.set_extract_badge(if running > 0 { running.to_string() } else { String::new() }.into());
        ui.global::<ExtractionState>().set_jobs(ModelRc::new(VecModel::from(rows)));
        self.extract_revision = 0;
    }

    /// Every ten seconds: scheduler, free disk space, accounts, anti-standby.
    fn slow_tick(&mut self) {
        crate::scheduler::tick(self);
        crate::update::tick(self);

        let min_gb = self.settings.number("min-free", 5).max(0) as u64;
        let downloading = self.jobs.iter().any(|j| j.state == JobState::Downloading);
        if min_gb > 0 && downloading {
            if let Ok(free) = fs4::available_space(&self.settings.download_dir).or_else(|_| {
                fs4::available_space(
                    self.settings.download_dir.ancestors().find(|p| p.exists()).unwrap_or(std::path::Path::new(".")),
                )
            }) {
                if free < min_gb * 1_000_000_000 {
                    self.manager.pause_all();
                    let text = tf("Disk almost full: {} left, downloads paused", &[&format::bytes(free)]);
                    self.toast_error(text.clone());
                    self.notify(true, "BDownloader", &text);
                }
            }
        }

        let hours = self.settings.number("account-check", 6).clamp(1, 72) as u64;
        if self.last_account_check.elapsed() >= Duration::from_secs(hours * 3600) {
            self.last_account_check = Instant::now();
            for (account, secret) in self.accounts.credentials() {
                let (resolver, sender) = (self.resolver.clone(), self.sender.clone());
                self.runtime.spawn(async move {
                    let result = resolver.check_account(&account.service, &account.username, &secret).await;
                    let _ = sender.send(UiMsg::AccountChecked {
                        service: account.service,
                        username: account.username,
                        result,
                        save_secret: None,
                    });
                });
            }
        }

        let busy = downloading || self.extract_jobs.iter().any(|j| j.outcome.is_none());
        let want_awake = busy && self.modules.is_enabled("anti-standby");
        if want_awake != self.awake {
            self.awake = want_awake;
            platform::keep_awake(want_awake, self.settings.flag("keep-screen-on", false));
        }
    }

    /// "When the queue is finished" action, once the last download ends.
    fn check_queue_done(&mut self, _ui: &AppWindow) {
        let busy = self.jobs.iter().any(|j| matches!(j.state, JobState::Downloading | JobState::Queued));
        let finished_something = self.jobs.iter().any(|j| j.state == JobState::Finished);
        if self.was_busy && !busy && finished_something {
            crate::actions::send_event(self, "queue-done", "", "", "", false);
            let action =
                if self.modules.is_enabled("power") { self.settings.text("when-done", "nothing") } else { "nothing" };
            match action {
                "close" => {
                    self.quitting = true;
                    let _ = slint::quit_event_loop();
                }
                "sleep" => platform::sleep_computer(),
                "shutdown" => platform::shutdown_computer(),
                "hibernate" => platform::hibernate_computer(),
                _ => {}
            }
        }
        self.was_busy = busy;
    }

    pub fn job_at(&self, row: i32) -> Option<&JobSnapshot> {
        let id = *self.row_ids.get(usize::try_from(row).ok()?)?;
        self.jobs.iter().find(|j| j.id == id)
    }

    /// Called by the timer: pulls fresh state and pushes it to the UI.
    pub fn refresh(&mut self, ui: &AppWindow) {
        self.handle_messages(ui);
        crate::captcha::refresh(self, ui);
        self.handle_events();
        self.refresh_downloads(ui);
        self.refresh_grabber(ui, false);
        self.refresh_extraction(ui, false);
        self.refresh_tool_status(ui);
        self.check_queue_done(ui);
        crate::publicip::tick(self, ui);
        if let Some(mini) = &self.mini {
            crate::mini::refresh(self, mini);
        }
        if self.last_slow_tick.elapsed() >= Duration::from_secs(10) {
            self.last_slow_tick = Instant::now();
            self.slow_tick();
        }

        if self.manager.revision() != self.saved_revision && self.last_save.elapsed() > Duration::from_secs(2) {
            self.save_queue();
        }
        match &self.toast {
            Some((text, error, at)) if at.elapsed() < TOAST_DURATION => {
                ui.set_toast_text(text.as_str().into());
                ui.set_toast_error(*error);
                ui.set_toast_visible(true);
            }
            _ => ui.set_toast_visible(false),
        }
    }

    fn refresh_downloads(&mut self, ui: &AppWindow) {
        self.jobs = self.manager.snapshot();
        #[cfg(feature = "snapshot")]
        if let Some(jobs) = crate::snapshot::demo_jobs() {
            self.jobs = jobs;
        }
        let state = ui.global::<DownloadsState>();
        let count = |f: &dyn Fn(&JobState) -> bool| self.jobs.iter().filter(|j| f(&j.state)).count();
        let active = count(&|s| *s == JobState::Downloading);
        let queued = count(&|s| *s == JobState::Queued);
        // `+ 0.0` turns the -0.0 of an empty sum into 0.0.
        let speed: f64 = self.jobs.iter().map(|j| j.speed).sum::<f64>() + 0.0;
        state.set_total_jobs(self.jobs.len() as i32);
        state.set_count_all(format::thousands(self.jobs.len()).into());
        state.set_count_active(format::thousands(active).into());
        state.set_count_queued(format::thousands(queued).into());
        state.set_count_paused(format::thousands(count(&|s| *s == JobState::Paused)).into());
        state.set_count_finished(format::thousands(count(&|s| *s == JobState::Finished)).into());
        state.set_count_failed(format::thousands(count(&|s| matches!(s, JobState::Failed(_)))).into());
        state.set_speed_now(format!("{:.1} MB/s", speed / 1_048_576.0).into());
        ui.set_nav_badge(if active > 0 { active.to_string() } else { String::new() }.into());
        ui.set_status_down(if speed >= 1.0 { format::speed(speed) } else { "0 B/s".to_owned() }.into());
        ui.set_status_active(active.to_string().into());
        ui.set_status_queued(queued.to_string().into());
        ui.set_status_folder(self.settings.download_dir.display().to_string().into());
        let limit = self.settings.speed_limit_kib;
        let limited = limit > 0 && self.modules.is_enabled("speed-limit");
        ui.set_speed_limited(limited);
        ui.set_speed_limit_label(if limited { format::speed(limit as f64 * 1024.0) } else { t("Unlimited") }.into());
        ui.set_window_title(if self.settings.flag("speed-in-title", false) && speed >= 1.0 {
            format!("{} · BDownloader", format::speed(speed)).into()
        } else {
            "BDownloader".into()
        });
        if let Some(tray) = &self.tray {
            let tip = if active > 0 {
                format!("BDownloader · {active} ↓ · {}", format::speed(speed))
            } else {
                "BDownloader".to_owned()
            };
            tray.set_tooltip(&tip);
        }

        if self.last_history.elapsed() >= Duration::from_secs(1) {
            self.last_history = Instant::now();
            self.history.pop_front();
            self.history.push_back(speed);
        }
        let (line, area) = sparkline(&self.history);
        state.set_spark_line(line.into());
        state.set_spark_area(area.into());

        let filter = state.get_filter();
        let query = state.get_query().to_lowercase();
        let query = query.trim();
        let visible: Vec<&JobSnapshot> = self
            .jobs
            .iter()
            .filter(|j| match filter {
                1 => j.state == JobState::Downloading,
                2 => j.state == JobState::Queued,
                3 => j.state == JobState::Paused,
                4 => j.state == JobState::Finished,
                5 => matches!(j.state, JobState::Failed(_)),
                _ => true,
            })
            .filter(|j| {
                query.is_empty()
                    || j.name.to_lowercase().contains(query)
                    || j.url.host_str().is_some_and(|h| h.to_lowercase().contains(query))
                    || j.spec.package.as_deref().is_some_and(|p| p.to_lowercase().contains(query))
            })
            .collect();
        let ids: Vec<JobId> = visible.iter().map(|j| j.id).collect();
        let visible: Vec<JobSnapshot> = visible.into_iter().cloned().collect();
        let rows: Vec<JobRow> = visible.iter().map(|j| self.job_row(j)).collect();
        if ids == self.row_ids {
            for (i, row) in rows.into_iter().enumerate() {
                if self.rows.row_data(i).as_ref() != Some(&row) {
                    self.rows.set_row_data(i, row);
                }
            }
        } else {
            self.row_ids = ids;
            self.rows.set_vec(rows);
        }
        self.refresh_detail(ui);
    }

    /// Swarm details of the selected torrent, asked once a second: peer
    /// speeds come from byte counts between two calls.
    fn torrent_detail(&mut self, id: JobId) -> Option<bd_core::torrent::TorrentDetail> {
        if let Some((cached, at, detail)) = &self.torrent_detail {
            if *cached == id && at.elapsed() < Duration::from_secs(1) {
                return detail.clone();
            }
        }
        let detail = self.manager.torrent_detail(id);
        #[cfg(feature = "snapshot")]
        let detail = detail.or_else(crate::snapshot::demo_torrent);
        self.torrent_detail = Some((id, Instant::now(), detail.clone()));
        detail
    }

    fn refresh_detail(&mut self, ui: &AppWindow) {
        let state = ui.global::<DownloadsState>();
        let Some(job) = self.selected.and_then(|id| self.jobs.iter().find(|j| j.id == id)).cloned() else {
            state.set_has_selection(false);
            return;
        };
        let torrent = matches!(job.spec.kind, JobKind::Torrent);
        state.set_detail_torrent(torrent);
        state.set_has_selection(true);
        state.set_detail_title(job.name.as_str().into());
        let kv = |k: String, v: String| KeyValue { key: k.into(), value: v.into() };
        let progress = match job.total {
            Some(total) if total > 0 => tf(
                "{} of {} · {}%",
                &[
                    &format::bytes(job.downloaded),
                    &format::bytes(total),
                    &format!("{:.1}", job.downloaded as f64 * 100.0 / total as f64),
                ],
            ),
            _ => format::bytes(job.downloaded),
        };
        let saved = job.path.clone().unwrap_or_else(|| job.dest_dir.join(&job.name));
        let mut info = if torrent {
            vec![kv(t("Source"), t("Torrent via BitTorrent"))]
        } else {
            vec![kv(t("Link"), job.url.to_string())]
        };
        info.push(kv(t("Progress"), progress));
        if let Some(package) = &job.spec.package {
            info.push(kv(t("Package"), package.clone()));
        }
        info.push(kv(t("Saved as"), saved.display().to_string()));
        let priority = match job.spec.priority {
            2 => Some(t("Highest")),
            1 => Some(t("High")),
            -1 => Some(t("Low")),
            -2 => Some(t("Lowest")),
            _ => None,
        };
        if let Some(priority) = priority {
            info.push(kv(t("Priority"), priority));
        }
        if let JobKind::Video { format } = &job.spec.kind {
            info.push(kv(t("Format"), t(&format.label())));
        }
        if let JobState::Failed(error) = &job.state {
            info.push(kv(t("Error"), t(error)));
        }
        state.set_detail_info(ModelRc::new(VecModel::from(info)));
        if torrent {
            self.refresh_torrent_detail(ui, job.id);
            return;
        }
        state.set_detail_right_title(
            match (job.segments.len(), &job.spec.kind) {
                (_, JobKind::Video { .. }) => t("Streams"),
                (0, _) => t("Waiting for the server"),
                (1, _) => t("1 connection"),
                (n, _) => tf("{} connections ({} active)", &[&n, &job.connections]),
            }
            .into(),
        );
        let video = matches!(job.spec.kind, JobKind::Video { .. });
        let connections: Vec<Connection> = job
            .segments
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let progress = s.len.map(|len| if len == 0 { 1.0 } else { s.done as f64 / len as f64 }).unwrap_or(0.0);
                let label = if video { tf("Stream {}", &[&(i + 1)]) } else { tf("Conn. {}", &[&(i + 1)]) };
                Connection {
                    label: label.into(),
                    progress: progress as f32,
                    percent: if s.len.is_some() {
                        format!("{}%", (progress * 100.0).floor())
                    } else {
                        format::bytes(s.done)
                    }
                    .into(),
                }
            })
            .collect();
        state.set_detail_connections(ModelRc::new(VecModel::from(connections)));
    }

    /// Right column of the detail pane for a torrent: piece map, live stats
    /// and the fastest peers.
    fn refresh_torrent_detail(&mut self, ui: &AppWindow, id: JobId) {
        let state = ui.global::<DownloadsState>();
        let detail = self.torrent_detail(id);
        let Some(d) = detail else {
            state.set_detail_right_title(t("Pieces").into());
            state.set_detail_pieces(ModelRc::default());
            state.set_detail_stats_a(ModelRc::default());
            state.set_detail_stats_b(ModelRc::default());
            state.set_detail_peers(ModelRc::default());
            state.set_detail_swarm(t("Swarm details appear while the torrent is running.").into());
            return;
        };
        state.set_detail_right_title(
            tf("Pieces · {} peers · ratio {}", &[&d.peers_live, &format!("{:.2}", d.ratio())]).into(),
        );
        state.set_detail_pieces(ModelRc::new(VecModel::from(d.map.clone())));
        let kv = |k: String, v: String| KeyValue { key: k.into(), value: v.into() };
        let speed = |bps: f64| if bps >= 1.0 { format::speed(bps) } else { "0 B/s".to_owned() };
        let stats_a = vec![
            kv(t("Download"), speed(d.down_bps)),
            kv(t("Upload"), speed(d.up_bps)),
            kv(t("Seeds"), d.seeds_live.to_string()),
            kv(t("Peers"), tf("{} of {}", &[&d.peers_live, &d.peers_known])),
            kv(t("ETA"), d.eta_secs.map(|s| format::duration(s as f64)).unwrap_or_else(|| "—".to_owned())),
        ];
        let mut stats_b = vec![
            kv(t("Uploaded"), format::bytes(d.uploaded)),
            kv(t("Ratio"), format!("{:.2}", d.ratio())),
            kv(t("Pieces"), tf("{} of {}", &[&d.pieces_have, &d.pieces_total])),
        ];
        if d.piece_size > 0 {
            stats_b.push(kv(t("Piece size"), format::bytes(u64::from(d.piece_size))));
        }
        state.set_detail_stats_a(ModelRc::new(VecModel::from(stats_a)));
        state.set_detail_stats_b(ModelRc::new(VecModel::from(stats_b)));
        let peers: Vec<PeerRow> = d
            .peers
            .iter()
            .map(|p| PeerRow {
                address: p.address.as_str().into(),
                client: p.client.clone().unwrap_or_default().into(),
                down: format::speed(p.down_bps).into(),
                up: format::speed(p.up_bps).into(),
            })
            .collect();
        state.set_detail_peers(ModelRc::new(VecModel::from(peers)));
        state.set_detail_swarm(
            match d.dht_nodes {
                Some(nodes) => tf("DHT: {} nodes", &[&nodes]),
                None => String::new(),
            }
            .into(),
        );
    }

    pub fn refresh_grabber(&mut self, ui: &AppWindow, force: bool) {
        let revision = self.grabber.revision();
        if revision == self.grab_revision && !force {
            return;
        }
        self.grab_revision = revision;
        let links = self.grabber.snapshot();
        #[cfg(feature = "snapshot")]
        let links = crate::snapshot::demo_links().unwrap_or(links);
        for link in &links {
            self.favicon(&favicon_host(&link.url));
        }
        let state = ui.global::<GrabberState>();
        let icon_of = |app: &App, url: &Url| app.favicons.get(&favicon_host(url)).cloned().flatten();

        // Filter panel: every hoster and status, with counts over all links.
        let mut hosts: Vec<(String, usize, Url)> = Vec::new();
        for link in &links {
            let host = link.host();
            match hosts.iter_mut().find(|(h, _, _)| *h == host) {
                Some(entry) => entry.1 += 1,
                None => hosts.push((host, 1, link.url.clone())),
            }
        }
        hosts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        let host_items: Vec<FilterItem> = hosts
            .iter()
            .map(|(host, count, url)| {
                let icon = icon_of(self, url);
                FilterItem {
                    key: host.as_str().into(),
                    label: host.as_str().into(),
                    count: *count as i32,
                    shown: !self.hidden_hosts.contains(host),
                    has_icon: icon.is_some(),
                    icon: icon.unwrap_or_default(),
                    kind: -1,
                }
            })
            .collect();
        let status_items: Vec<FilterItem> =
            [(1, t("Online")), (2, t("Unknown")), (3, t("Offline")), (4, t("Check failed")), (0, t("Checking…"))]
                .into_iter()
                .filter_map(|(kind, label)| {
                    let count = links.iter().filter(|l| status_kind(&l.status) == kind).count();
                    let shown = !self.hidden_statuses.contains(&kind);
                    (count > 0 || !shown).then(|| FilterItem {
                        key: kind.to_string().into(),
                        label: label.into(),
                        count: count as i32,
                        shown,
                        kind,
                        ..Default::default()
                    })
                })
                .collect();

        let visible: Vec<&GrabbedLink> = links.iter().filter(|l| self.grab_visible(l)).collect();
        let mut packages: Vec<String> = Vec::new();
        for link in &visible {
            if !packages.contains(&link.package) {
                packages.push(link.package.clone());
            }
        }
        let default_folder = self.grab_root();
        let rule = crate::schema::subfolder_rule(&self.settings);
        let mut rows = Vec::new();
        let mut targets = Vec::new();
        let mut selected = 0;
        let mut selected_size = 0u64;
        for package in &packages {
            let members: Vec<&GrabbedLink> = visible.iter().copied().filter(|l| &l.package == package).collect();
            let online = members.iter().filter(|l| matches!(l.status, LinkStatus::Online)).count();
            let size: u64 = members.iter().filter_map(|l| l.size).sum();
            let open = !self.closed_packages.contains(package);
            let all_checked = members.iter().all(|l| l.selected || l.status.is_offline());
            let name = if package == "Videos" { t("Videos") } else { package.clone() };
            let own_folder = self.grabber.package_folder(package);
            let subfolder = self.grabber.package_subfolder(package, rule);
            let dir = self.grabber.package_dir(package, &default_folder, rule);
            rows.push(GrabRow {
                is_package: true,
                id: -1,
                package: package.as_str().into(),
                name: name.into(),
                size: if size > 0 { format::bytes(size) } else { String::new() }.into(),
                status_kind: 1,
                checked: all_checked && members.iter().any(|l| l.selected),
                open,
                password: self.grabber.package_password(package).unwrap_or_default().into(),
                source: members.first().map(|l| l.source.clone()).unwrap_or_default().into(),
                archive: members.iter().any(|l| bd_core::packages::is_archive_part(&l.name)),
                files: members.len() as i32,
                online: online as i32,
                folder: folder_label(own_folder.as_deref(), &dir, subfolder).into(),
                folder_path: if own_folder.is_none() && !subfolder {
                    tf("Default folder: {}", &[&default_folder.display()])
                } else {
                    dir.display().to_string()
                }
                .into(),
                subfolder,
                ..Default::default()
            });
            targets.push(crate::menu::Target::GrabPackage(package.clone()));
            for link in &members {
                if Grabber::is_startable(link) {
                    selected += 1;
                    selected_size += link.size.unwrap_or(0);
                }
                if !open {
                    continue;
                }
                let can_start = t("It can still be started: the download checks the link.");
                let (status, tip) = match &link.status {
                    LinkStatus::Checking => (t("Checking…"), String::new()),
                    LinkStatus::Online => (t("Online"), String::new()),
                    LinkStatus::Unknown(reason) => (t("Unknown"), format!("{}\n{can_start}", t(reason))),
                    LinkStatus::Offline(reason) => (t("Offline"), t(reason)),
                    LinkStatus::Error(reason) => (t("Check failed"), format!("{}\n{can_start}", t(reason))),
                };
                let formats: Vec<SharedString> = link
                    .video
                    .as_ref()
                    .map(|v| {
                        v.choices
                            .iter()
                            .map(|c| {
                                let size = c.size.map(|s| format!(" · {}", format::bytes(s))).unwrap_or_default();
                                let missing = if c.available { "" } else { " (ffmpeg)" };
                                SharedString::from(format!("{}{size}{missing}", t(&c.label)))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let icon = icon_of(self, &link.url);
                rows.push(GrabRow {
                    is_package: false,
                    id: link.id as i32,
                    package: package.as_str().into(),
                    name: link.name.as_str().into(),
                    host: link.host().into(),
                    has_icon: icon.is_some(),
                    icon: icon.unwrap_or_default(),
                    size: link.size.map(format::bytes).unwrap_or_default().into(),
                    status: status.into(),
                    status_tip: tip.into(),
                    status_kind: status_kind(&link.status),
                    checked: link.selected,
                    mirrors: if link.mirrors.is_empty() { String::new() } else { format!("+{}", link.mirrors.len()) }
                        .into(),
                    is_video: link.video.is_some(),
                    formats: ModelRc::new(VecModel::from(formats)),
                    format_index: link.video_choice as i32,
                    source: link.source.as_str().into(),
                    torrent_files: if link.torrent_files.len() > 1 { link.torrent_files.len() as i32 } else { 0 },
                    files_open: self.torrent_files_open(link),
                    ..Default::default()
                });
                targets.push(crate::menu::Target::GrabLink(link.id));
                // What a torrent will download, one line per file.
                if link.torrent_files.len() > 1 && self.torrent_files_open(link) {
                    for file in &link.torrent_files {
                        rows.push(GrabRow {
                            is_file: true,
                            id: link.id as i32,
                            package: package.as_str().into(),
                            name: file.path.as_str().into(),
                            size: format::bytes(file.size).into(),
                            ..Default::default()
                        });
                        targets.push(crate::menu::Target::GrabLink(link.id));
                    }
                }
            }
        }
        state.set_total(links.len() as i32);
        state.set_shown_count(visible.len() as i32);
        state.set_hidden_count((links.len() - visible.len()) as i32);
        state.set_checking_count(links.iter().filter(|l| l.status == LinkStatus::Checking).count() as i32);
        state.set_hosts(ModelRc::new(VecModel::from(host_items)));
        state.set_statuses(ModelRc::new(VecModel::from(status_items)));
        state.set_selected_count(selected);
        state.set_selected_size(format::bytes(selected_size).into());
        state.set_recent_folders(ModelRc::new(VecModel::from(
            self.recent_folders().iter().map(|p| SharedString::from(p.display().to_string())).collect::<Vec<_>>(),
        )));
        ui.set_grab_badge(if links.is_empty() { String::new() } else { links.len().to_string() }.into());
        self.grab_targets = targets;
        self.grab_rows.set_vec(rows);
    }

    /// Whether the file list of a torrent link is shown: open by default
    /// when it is short, unless the user toggled it.
    pub fn torrent_files_open(&self, link: &GrabbedLink) -> bool {
        (link.torrent_files.len() <= TORRENT_FILES_OPEN) != self.toggled_torrents.contains(&link.id)
    }

    pub fn refresh_accounts(&self, ui: &AppWindow) {
        let state = ui.global::<AccountsState>();
        let rows: Vec<AccountRow> = self
            .accounts
            .list()
            .iter()
            .map(|a| {
                let svc = service(&a.service);
                let (status, kind) =
                    match self.account_status.iter().find(|(s, u, _)| s == &a.service && u == &a.username) {
                        Some((_, _, Ok(check))) => (t(&check.summary), if check.premium { 1 } else { 2 }),
                        Some((_, _, Err(e))) => (t(e), 3),
                        None => (t("Saved"), 0),
                    };
                AccountRow {
                    service: a.service.as_str().into(),
                    service_name: svc.map(|s| s.name).unwrap_or(&a.service).into(),
                    username: a.username.as_str().into(),
                    kind: match svc.map(|s| s.kind) {
                        Some(ServiceKind::Debrid) => t("Debrid"),
                        _ => t("Premium"),
                    }
                    .into(),
                    status: status.into(),
                    status_kind: kind,
                    enabled: a.enabled,
                }
            })
            .collect();
        state.set_accounts(ModelRc::new(VecModel::from(rows)));
    }

    pub fn refresh_modules(&self, ui: &AppWindow) {
        crate::settings_view::refresh(self, ui);
        let g = ui.global::<GrabberState>();
        g.set_clipboard_on(self.modules.is_enabled("clipboard"));
        g.set_clicknload_on(self.modules.is_enabled("click-n-load"));
        g.set_clicknload_status(self.clicknload_status.as_str().into());
        if let Some(tray) = &self.tray {
            tray.set_watch_clipboard(self.modules.is_enabled("clipboard"));
        }
    }

    pub fn refresh_tool_status(&self, ui: &AppWindow) {
        let s = ui.global::<SettingsState>();
        let describe = |tool: Tool| match tools::find(tool) {
            Some(path) => (format!("{} · {}", t("Installed"), path.display()), true),
            None => (t("Not installed"), false),
        };
        let (mut yt, yt_ok) = describe(Tool::YtDlp);
        let (mut ff, ff_ok) = describe(Tool::Ffmpeg);
        if let Some((tool, slot)) = &self.tool_slot {
            let text = match slot.progress() {
                Some(p) => match p.total {
                    Some(total) if total > 0 => {
                        format!("{:.0}% · {}", p.downloaded as f64 * 100.0 / total as f64, format::bytes(total))
                    }
                    _ => format::bytes(p.downloaded),
                },
                None => "…".to_owned(),
            };
            match tool {
                Tool::YtDlp => yt = text,
                Tool::Ffmpeg => ff = text,
            }
        }
        s.set_yt_dlp_status(yt.into());
        s.set_yt_dlp_installed(yt_ok);
        s.set_ffmpeg_status(ff.into());
        s.set_ffmpeg_installed(ff_ok);
        s.set_tool_busy(self.tool_slot.is_some());
    }

    /// Finished packages: notification and extraction.
    fn handle_events(&mut self) {
        let Some(events) = &self.events else { return };
        let drained: Vec<ManagerEvent> = events.try_iter().collect();
        for event in drained {
            match event {
                ManagerEvent::JobFailed { name, error, .. } => {
                    crate::actions::send_event(self, "failed", &name, &error, "", false);
                    self.notify(true, &t("Download failed"), &format!("{name}\n{error}"));
                }
                ManagerEvent::DeleteFailed { name, error } => {
                    self.toast_error(crate::i18n::tf("Could not delete {}: {}", &[&name, &error]));
                }
                ManagerEvent::JobFinished { name, path, .. } => {
                    crate::actions::send_event(self, "finished", &name, &path.display().to_string(), "", false);
                    if self.settings.text("notifications", "finished-errors") == "all" {
                        self.notify(false, &t("Download finished"), &name);
                    }
                }
                ManagerEvent::PackageFinished { package, dir, files, password } => {
                    crate::actions::send_event(self, "package", &package, &dir.display().to_string(), &package, false);
                    if self.modules.is_enabled("checksum") && self.settings.flag("verify-hash", true) {
                        let (sender, files, package) = (self.sender.clone(), files.clone(), package.clone());
                        self.runtime.spawn_blocking(move || {
                            let results = bd_core::checksum::verify(&files);
                            let _ = sender.send(UiMsg::Checksums { package, results });
                        });
                    }
                    let has_archives = files.iter().any(|f| {
                        f.file_name().and_then(|n| n.to_str()).is_some_and(bd_core::packages::is_first_volume)
                    });
                    if has_archives && self.modules.is_enabled("extraction") {
                        self.start_extraction(package, dir, files, password);
                    } else {
                        self.notify(false, &t("Package finished"), &package);
                    }
                }
            }
        }
    }

    fn handle_messages(&mut self, ui: &AppWindow) {
        while let Ok(msg) = self.messages.try_recv() {
            match msg {
                UiMsg::AccountChecked { service, username, result, save_secret } => {
                    let state = ui.global::<AccountsState>();
                    state.set_form_busy(false);
                    match (&result, save_secret) {
                        (Ok(check), Some(secret)) => {
                            let account = bd_core::accounts::Account {
                                service: service.clone(),
                                username: username.clone(),
                                enabled: true,
                            };
                            match self.accounts.upsert(account, &secret) {
                                Ok(()) => {
                                    state.set_form_error(false);
                                    state.set_form_message(check.summary.as_str().into());
                                    state.set_form_secret(SharedString::new());
                                    state.set_form_username(SharedString::new());
                                }
                                Err(e) => {
                                    state.set_form_error(true);
                                    state.set_form_message(e.into());
                                }
                            }
                        }
                        (Err(e), Some(_)) => {
                            state.set_form_error(true);
                            state.set_form_message(e.as_str().into());
                        }
                        _ => {}
                    }
                    self.account_status.retain(|(s, u, _)| !(s == &service && u == &username));
                    self.account_status.push((service, username, result));
                    self.resolver.set_credentials(self.accounts.credentials());
                    self.refresh_accounts(ui);
                }
                UiMsg::ToolInstalled { tool, result } => {
                    self.tool_slot = None;
                    match result {
                        Ok(path) => self.toast(format!("{} · {}", t("Installed"), path.display())),
                        Err(e) => self.toast_error(format!("{}: {e}", tool.exe_name())),
                    }
                    self.apply_config();
                    self.refresh_tool_status(ui);
                }
                UiMsg::ClickNLoad(received) => {
                    let count = received.links.len();
                    let source =
                        received.package.clone().or(received.source.clone()).unwrap_or_else(|| received.via.to_owned());
                    let before: HashSet<u64> = self.grabber.snapshot().iter().map(|l| l.id).collect();
                    self.add_links(received.links, &source, true);
                    if let Some(package) = &received.package {
                        for link in self.grabber.snapshot().iter().filter(|l| !before.contains(&l.id)) {
                            self.grabber.rename_package(&link.package, package);
                        }
                    }
                    if let Some(pw) = &received.passwords {
                        if let Some(package) = &received.package {
                            self.grabber.set_package_password(package, pw);
                        }
                    }
                    self.toast(format!("{}: {count}", received.via));
                    self.notify(false, received.via, &format!("{count} · {source}"));
                }
                UiMsg::ClickNLoadStopped(error) => {
                    self.clicknload = None;
                    self.clicknload_status = error;
                    self.refresh_modules(ui);
                }
                UiMsg::BridgeStopped(error) => {
                    self.bridge_server = None;
                    self.toast_error(format!("{}: {error}", t("Browser extension")));
                }
                UiMsg::Favicon { host, image } => {
                    let icon = image.map(|(rgba, w, h)| {
                        slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&rgba, w, h))
                    });
                    self.favicons.insert(host, icon);
                    self.grab_revision = u64::MAX;
                }
                UiMsg::Extracted { package, report } => {
                    for result in &report.results {
                        if let Some(job) = self.extract_jobs.iter_mut().find(|j| j.archive == result.archive) {
                            job.outcome = Some(result.outcome.clone());
                        }
                    }
                    self.extract_revision += 1;
                    let files: usize = report.results.iter().filter_map(|r| r.outcome.as_ref().ok()).sum();
                    let errors: Vec<String> = report
                        .results
                        .iter()
                        .filter_map(|r| r.outcome.as_ref().err().map(|e| format!("{}: {e}", r.archive.display())))
                        .collect();
                    let (title, body) = if errors.is_empty() {
                        (t("Extraction finished"), format!("{package} · {files}"))
                    } else {
                        (t("Extraction failed"), format!("{package}\n{}", errors.join("\n")))
                    };
                    if errors.is_empty() {
                        self.toast(format!("{title}: {package}"));
                    } else {
                        self.toast_error(format!("{title}: {package}"));
                    }
                    self.notify(!errors.is_empty(), &title, &body);
                    crate::actions::send_event(self, "extracted", &package, "", &package, false);
                }
                UiMsg::Launch(items) => self.launched(ui, &items),
                UiMsg::Update { result, manual } => crate::update::handle(self, ui, result, manual),
                UiMsg::PublicIp(result) => crate::publicip::handle(self, ui, result),
                UiMsg::Toast(text, false) => self.toast(text),
                UiMsg::Toast(text, true) => self.toast_error(text),
                UiMsg::Captcha(request, reply) => crate::captcha::push(self, ui, request, reply),
                UiMsg::Checksums { package, results } => {
                    let bad: Vec<String> = results
                        .iter()
                        .filter(|r| r.ok == Some(false))
                        .map(|r| r.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
                        .collect();
                    let good = results.iter().filter(|r| r.ok == Some(true)).count();
                    if !bad.is_empty() {
                        let text = tf("Checksum error: {}", &[&bad.join(", ")]);
                        self.toast_error(text.clone());
                        self.notify(true, &package, &text);
                    } else if good > 0 {
                        self.toast(tf("Checksums OK: {} ({} files)", &[&package, &good]));
                    }
                }
            }
        }
    }

    /// Links handed over by Windows: add them and bring the window forward.
    fn launched(&mut self, ui: &AppWindow, items: &[String]) {
        let urls = crate::launch::to_urls(items);
        if !urls.is_empty() {
            let added = self.add_links(urls, "Windows", false);
            self.toast(format!("{} {added}", t("Links added:")));
            ui.set_page(if self.settings.auto_start_grabbed { 0 } else { 1 });
            self.refresh_grabber(ui, true);
        }
        if let Some(mini) = &self.mini {
            let _ = mini.hide();
        }
        let _ = ui.show();
        ui.window().set_minimized(false);
        ui.window().with_winit_window(|w| w.focus_window());
    }

    /// Starts or stops the Click'n'Load listener to match the module state.
    pub fn sync_clicknload(&mut self) {
        let wanted = self.modules.is_enabled("click-n-load");
        match (wanted, &self.clicknload) {
            (true, None) => {
                let cancel = CancellationToken::new();
                let sender = self.sender.clone();
                let on_links: bd_core::clicknload::OnLinks = {
                    let sender = sender.clone();
                    Arc::new(move |r| {
                        let _ = sender.send(UiMsg::ClickNLoad(r));
                    })
                };
                let port = self.settings.clicknload_port;
                let token = cancel.clone();
                self.runtime.spawn(async move {
                    if let Err(e) = bd_core::clicknload::serve(port, on_links, token).await {
                        let _ = sender.send(UiMsg::ClickNLoadStopped(tf("Port {}: {}", &[&port, &e])));
                    }
                });
                self.clicknload = Some(cancel);
                self.clicknload_status = format!("127.0.0.1:{port}");
            }
            (false, Some(cancel)) => {
                cancel.cancel();
                self.clicknload = None;
                self.clicknload_status = String::new();
            }
            _ => {}
        }
    }

    /// Starts or stops the browser extension listener to match the module.
    pub fn sync_bridge(&mut self) {
        let wanted = self.modules.is_enabled("browser-extension");
        match (wanted, &self.bridge_server) {
            (true, None) => {
                let cancel = CancellationToken::new();
                let sender = self.sender.clone();
                let port =
                    self.settings.number("bridge-port", bd_core::bridge::DEFAULT_PORT as i64).clamp(1024, 65535) as u16;
                let (bridge, token) = (self.bridge.clone(), cancel.clone());
                self.runtime.spawn(async move {
                    if let Err(e) = bd_core::bridge::serve(bridge, port, token).await {
                        let _ = sender.send(UiMsg::BridgeStopped(tf("Port {}: {}", &[&port, &e])));
                    }
                });
                self.bridge_server = Some(cancel);
            }
            (false, Some(cancel)) => {
                cancel.cancel();
                self.bridge_server = None;
            }
            _ => {}
        }
    }

    pub fn restart_bridge(&mut self) {
        if let Some(cancel) = self.bridge_server.take() {
            cancel.cancel();
        }
        self.sync_bridge();
    }

    /// Reacts to clipboard changes (sequence number) and grabs new links.
    pub fn check_clipboard(&mut self) {
        let seq = platform::clipboard_sequence();
        if seq == self.clipboard_seq {
            return;
        }
        self.clipboard_seq = seq;
        if !self.modules.is_enabled("clipboard") {
            return;
        }
        let Some(text) = platform::clipboard_text() else { return };
        if self.ignore_clipboard.as_deref() == Some(text.as_str()) {
            return;
        }
        let links = bd_core::links::extract_links(&text);
        let added = self.add_links(links, "Clipboard", false);
        if added > 0 {
            self.toast(format!("{} {added}", t("Links added:")));
        }
    }
}

impl App {
    fn job_row(&mut self, job: &JobSnapshot) -> JobRow {
        let selected = self.selected == Some(job.id);
        let icon_host = favicon_host(&job.url);
        let icon = self.favicon(&icon_host);
        let fraction = match job.total {
            Some(0) => 1.0,
            Some(total) => job.downloaded as f64 / total as f64,
            None if job.state == JobState::Finished => 1.0,
            None => 0.0,
        };
        let wait = job.wait.filter(|_| job.state == JobState::Downloading);
        let segs: Vec<f32> = if let Some((left, total)) = wait {
            // The bar fills as the hoster's wait timer runs out.
            vec![1.0 - left as f32 / total.max(1) as f32]
        } else if job.segments.is_empty() {
            vec![fraction as f32]
        } else {
            job.segments
                .iter()
                .map(|s| match s.len {
                    Some(0) => 1.0,
                    Some(len) => (s.done as f64 / len as f64) as f32,
                    None => {
                        if job.state == JobState::Finished {
                            1.0
                        } else {
                            0.0
                        }
                    }
                })
                .collect()
        };
        let (status, kind) = match &job.state {
            JobState::Queued => (t("Queued"), 0),
            JobState::Downloading if job.status.is_some() => (t(job.status.as_deref().unwrap_or_default()), 1),
            JobState::Downloading if job.total.is_none() && job.downloaded == 0 => (t("Connecting…"), 1),
            // The host limits connections: segments wait for a free slot.
            JobState::Downloading if job.connections == 0 => (t("Waiting for a connection"), 1),
            JobState::Downloading => (
                if job.connections > 1 {
                    tf("Downloading · {} connections", &[&job.connections])
                } else {
                    t("Downloading")
                },
                1,
            ),
            JobState::Paused => (t("Paused"), 6),
            JobState::Finished => (t("Finished"), 4),
            JobState::Failed(e) => (short_error(e), 5),
        };
        let tag = match job.spec.kind {
            JobKind::Video { ref format } if format.is_audio() => "AUDIO",
            JobKind::Video { .. } => "VIDEO",
            JobKind::Torrent => "TORRENT",
            JobKind::Http => match bd_core::hosters::hoster_of(&job.url) {
                Some(_) => "DDL",
                None => "HTTP",
            },
        };
        JobRow {
            id: job.id as i32,
            name: job.name.as_str().into(),
            host: bd_core::hosters::hoster_of(&job.url)
                .map(str::to_owned)
                .unwrap_or_else(|| job.url.host_str().unwrap_or_default().to_owned())
                .into(),
            size: job.total.map(format::bytes).unwrap_or_default().into(),
            fraction: match wait {
                Some((left, total)) => 1.0 - left as f32 / total.max(1) as f32,
                None => fraction as f32,
            },
            segs: ModelRc::new(VecModel::from(segs)),
            bar_kind: match job.state {
                _ if wait.is_some() => 3,
                JobState::Finished => 1,
                JobState::Downloading => 0,
                _ => 2,
            },
            bar_label: wait
                .map(|(left, _)| format!("{} {}", t("Wait"), format::duration(left as f64)))
                .unwrap_or_default()
                .into(),
            percent: if wait.is_some() {
                String::new()
            } else if job.total.is_some() || job.state == JobState::Finished {
                format!("{}%", (fraction * 100.0).floor())
            } else {
                String::new()
            }
            .into(),
            speed: format::speed(job.speed).into(),
            eta: wait
                .map(|(left, _)| format::duration(left as f64))
                .or_else(|| job.eta().map(format::duration))
                .unwrap_or_default()
                .into(),
            status: status.into(),
            status_kind: kind,
            selected,
            tag: tag.into(),
            has_icon: icon.is_some(),
            icon: icon.unwrap_or_default(),
            package: job.spec.package.clone().unwrap_or_default().into(),
            added: format::date(job.spec.added).into(),
            downloaded: if job.downloaded > 0 { format::bytes(job.downloaded) } else { String::new() }.into(),
            conns: if job.connections > 0 { job.connections.to_string() } else { String::new() }.into(),
            priority: job.spec.priority,
            is_archive: bd_core::packages::is_first_volume(&job.name),
            has_limit: job.spec.rate_limit > 0,
        }
    }
}

/// Domain whose favicon represents the link (the hoster's main domain).
pub fn favicon_host(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    bd_core::hosters::HOSTERS
        .iter()
        .find(|(_, domains, _)| domains.iter().any(|d| host == *d || host.ends_with(&format!(".{d}"))))
        .map(|(_, domains, _)| domains[0].to_owned())
        .unwrap_or_else(|| host.trim_start_matches("www.").to_owned())
}

fn short_error(error: &str) -> String {
    if error.contains("status 404") {
        t("File not found (404)")
    } else if error.contains("status 403") {
        t("Access denied (403)")
    } else if error.contains("status 429") {
        t("Too many requests")
    } else if error.starts_with("network error") {
        t("Network error")
    } else {
        t(error)
    }
}

/// Status of a grabbed link as the UI codes it: 0 checking, 1 online,
/// 2 unknown, 3 offline, 4 error.
pub fn status_kind(status: &LinkStatus) -> i32 {
    match status {
        LinkStatus::Checking => 0,
        LinkStatus::Online => 1,
        LinkStatus::Unknown(_) => 2,
        LinkStatus::Offline(_) => 3,
        LinkStatus::Error(_) => 4,
    }
}

/// Sparkline paths in a 150x34 viewbox.
fn sparkline(history: &VecDeque<f64>) -> (String, String) {
    let max = history.iter().copied().fold(1_048_576.0, f64::max);
    let n = history.len().max(2) - 1;
    let line: String = history
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = i as f64 / n as f64 * 150.0;
            let y = 32.0 - v / max * 30.0;
            format!("{}{x:.1} {y:.1}", if i == 0 { "M" } else { "L" })
        })
        .collect();
    let area = format!("{line}L150 34L0 34Z");
    (line, area)
}

/// Short name of where a grabber package is saved: "" for the default folder,
/// else the name of the last folder (the package's sub-folder when it has
/// one). The row's tooltip shows the full path.
fn folder_label(own: Option<&Path>, dir: &Path, subfolder: bool) -> String {
    if own.is_none() && !subfolder {
        return String::new();
    }
    dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(dir.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_labels() {
        assert_eq!(folder_label(None, Path::new("D:/dl"), false), "");
        assert_eq!(folder_label(None, Path::new("D:/dl/Movie"), true), "Movie");
        assert_eq!(folder_label(Some(Path::new("E:/series")), Path::new("E:/series"), false), "series");
        assert_eq!(folder_label(Some(Path::new("E:/series")), Path::new("E:/series/Show"), true), "Show");
    }
}
