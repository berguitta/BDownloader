//! Link grabber: links land here first (paste, clipboard, Click'n'Load), get
//! checked online right away (name, size, online or offline), grouped into
//! packages with their mirrors, and only start once the user picked which
//! files to download and where to save them. Magnet and .torrent links get
//! their file list from the torrent's metadata, so the user sees what they
//! will download. Playlists, albums and channels of video and audio sites,
//! and podcast feeds, become one package with an entry per video, track or
//! episode.
//!
//! Checks run in the background with a global limit and a smaller limit per
//! host, so a big paste does not hammer one hoster.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use bd_net::{sanitize_file_name, Engine};
use futures_util::StreamExt;
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use url::Url;

use crate::hosters::{hoster_of, HosterResolver, LinkCheck};
use crate::manager::{JobKind, JobSpec};
use crate::packages::{links_in_page, package_name};
use crate::torrent::{TorrentBackend, TorrentFile, TorrentListing};
use crate::video::{is_video_url, ProbeError, VideoBackend, VideoInfo, VideoProbe};

pub type GrabId = u64;

const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
/// Links checked at the same time, in total and per host.
const CHECKS_AT_ONCE: usize = 8;
const CHECKS_PER_HOST: usize = 2;
/// Status reason when a torrent's file list could not be read.
pub const TORRENT_LIST_FAILED: &str = "Could not read the torrent's file list (no peer answered in time).";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkStatus {
    Checking,
    Online,
    Offline(String),
    /// The hoster cannot tell before downloading (captcha, browser check,
    /// session needed). The text says why. The link can still be added.
    Unknown(String),
    /// The check failed (network, server error). Check again later.
    Error(String),
}

impl LinkStatus {
    pub fn is_offline(&self) -> bool {
        matches!(self, LinkStatus::Offline(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrabbedLink {
    pub id: GrabId,
    pub url: Url,
    /// Other links to the same file (same name and size, other hosts).
    pub mirrors: Vec<Url>,
    pub name: String,
    pub size: Option<u64>,
    pub status: LinkStatus,
    pub selected: bool,
    pub package: String,
    /// Where it came from: "Paste", "Clipboard", "Click'n'Load", a page title…
    pub source: String,
    /// Format picker for video sites.
    pub video: Option<VideoInfo>,
    pub video_choice: usize,
    /// Files of a torrent, read from its metadata (empty until known).
    pub torrent_files: Vec<TorrentFile>,
    /// Name to save under instead of the server's (podcast episode titles).
    pub save_name: Option<String>,
}

impl GrabbedLink {
    pub fn host(&self) -> String {
        hoster_of(&self.url).map(str::to_owned).unwrap_or_else(|| self.url.host_str().unwrap_or_default().to_owned())
    }

    /// A link of a video or audio site: a known domain, or a page yt-dlp
    /// recognised.
    pub fn is_video(&self) -> bool {
        self.video.is_some() || is_video_url(&self.url)
    }
}

#[derive(Default)]
struct Inner {
    links: Vec<GrabbedLink>,
    next_id: GrabId,
    revision: u64,
    passwords: Vec<(String, String)>,
    /// Save folder chosen for a package in the grabber.
    folders: Vec<(String, PathBuf)>,
    /// Sub-folder switch the user flipped for a package; other packages
    /// follow the [`SubfolderRule`].
    subfolders: Vec<(String, bool)>,
}

/// When a package is saved in a sub-folder named after it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubfolderRule {
    Never,
    /// Only packages with several files (parts of one release, a folder link).
    #[default]
    SeveralFiles,
    /// Every package, a single file too.
    Always,
}

impl SubfolderRule {
    /// Reads the `package-folders` setting value ("never", "several",
    /// "always").
    pub fn from_setting(value: &str) -> Self {
        match value {
            "never" => SubfolderRule::Never,
            "always" => SubfolderRule::Always,
            _ => SubfolderRule::SeveralFiles,
        }
    }

    fn applies(self, files: usize) -> bool {
        match self {
            SubfolderRule::Never => false,
            SubfolderRule::SeveralFiles => files > 1,
            SubfolderRule::Always => true,
        }
    }
}

/// Limits for the background checks.
struct Limits {
    all: Semaphore,
    hosts: Mutex<HashMap<String, Arc<Semaphore>>>,
}

#[derive(Clone)]
pub struct Grabber {
    inner: Arc<Mutex<Inner>>,
    engine: Engine,
    runtime: Handle,
    video: Arc<Mutex<Option<VideoBackend>>>,
    page_scan: Arc<std::sync::atomic::AtomicBool>,
    resolver: Arc<Mutex<Option<Arc<HosterResolver>>>>,
    torrent: Arc<Mutex<Option<Arc<TorrentBackend>>>>,
    limits: Arc<Limits>,
}

impl Grabber {
    pub fn new(engine: Engine, runtime: Handle) -> Self {
        Grabber {
            inner: Arc::new(Mutex::new(Inner { next_id: 1, ..Inner::default() })),
            engine,
            runtime,
            video: Arc::default(),
            page_scan: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            resolver: Arc::default(),
            torrent: Arc::default(),
            limits: Arc::new(Limits { all: Semaphore::new(CHECKS_AT_ONCE), hosts: Mutex::default() }),
        }
    }

    /// Lets hoster checks fall back on the link-check API of the user's
    /// debrid services.
    pub fn set_resolver(&self, resolver: Arc<HosterResolver>) {
        *self.resolver.lock().unwrap_or_else(|e| e.into_inner()) = Some(resolver);
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `torrent` module: read the file list of magnet and .torrent links.
    pub fn set_torrent_backend(&self, backend: Option<Arc<TorrentBackend>>) {
        *self.torrent.lock().unwrap_or_else(|e| e.into_inner()) = backend;
    }

    pub fn set_video_backend(&self, backend: Option<VideoBackend>) {
        *self.video.lock().unwrap_or_else(|e| e.into_inner()) = backend;
    }

    /// `page-scan` module: web page links become pools of file links.
    pub fn set_page_scan(&self, on: bool) {
        self.page_scan.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn revision(&self) -> u64 {
        self.lock().revision
    }

    pub fn snapshot(&self) -> Vec<GrabbedLink> {
        self.lock().links.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().links.is_empty()
    }

    /// Adds links (duplicates are ignored) and checks them in the background.
    /// Returns how many were new.
    pub fn add(&self, urls: Vec<Url>, source: &str) -> usize {
        let ids: Vec<GrabId> = {
            let mut inner = self.lock();
            let mut ids = Vec::new();
            for url in urls {
                if inner.links.iter().any(|l| l.url == url || l.mirrors.contains(&url)) {
                    continue;
                }
                let id = inner.next_id;
                inner.next_id += 1;
                let name =
                    bd_net::file_name_from_url(&url).unwrap_or_else(|| url.host_str().unwrap_or("link").to_owned());
                inner.links.push(GrabbedLink {
                    id,
                    package: package_name(&name),
                    name,
                    url,
                    mirrors: Vec::new(),
                    size: None,
                    status: LinkStatus::Checking,
                    selected: true,
                    source: source.to_owned(),
                    video: None,
                    video_choice: 0,
                    torrent_files: Vec::new(),
                    save_name: None,
                });
                ids.push(id);
            }
            inner.revision += 1;
            ids
        };
        for id in &ids {
            self.spawn_check(*id);
        }
        ids.len()
    }

    fn spawn_check(&self, id: GrabId) {
        let grabber = self.clone();
        self.runtime.spawn(async move { grabber.check_limited(id).await });
    }

    /// Checks links again (offline, unknown or failed ones, or any the user
    /// picked). Returns how many checks started.
    pub fn recheck(&self, ids: &[GrabId]) -> usize {
        let started: Vec<GrabId> = {
            let mut inner = self.lock();
            let mut started = Vec::new();
            for link in inner.links.iter_mut().filter(|l| ids.contains(&l.id) && l.status != LinkStatus::Checking) {
                link.status = LinkStatus::Checking;
                started.push(link.id);
            }
            inner.revision += 1;
            started
        };
        for id in &started {
            self.spawn_check(*id);
        }
        started.len()
    }

    async fn check_limited(&self, id: GrabId) {
        let Some(host) = self.lock().links.iter().find(|l| l.id == id).map(|l| l.host()) else { return };
        let host_limit = self
            .limits
            .hosts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(host)
            .or_insert_with(|| Arc::new(Semaphore::new(CHECKS_PER_HOST)))
            .clone();
        let Ok(_host) = host_limit.acquire().await else { return };
        let Ok(_all) = self.limits.all.acquire().await else { return };
        self.check(id).await;
    }

    async fn check(&self, id: GrabId) {
        let Some(link) = self.lock().links.iter().find(|l| l.id == id).cloned() else { return };
        let url = link.url.clone();

        if crate::torrent::is_torrent_url(&url) {
            let backend = self.torrent.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let update = match backend {
                Some(backend) => match backend.list_files(&url).await {
                    Ok(listing) => Update::Torrent(listing),
                    Err(e) => {
                        tracing::debug!("torrent file list: {e}");
                        Update::Unknown(TORRENT_LIST_FAILED.to_owned())
                    }
                },
                None => Update::Online { name: crate::torrent::magnet_name(&url), size: None },
            };
            self.apply(id, update);
            return;
        }

        if crate::decrypt::is_container(&url) {
            match crate::decrypt::expand(&url).await {
                Ok(expanded) if !expanded.links.is_empty() => {
                    self.replace_with_pool(id, expanded.links, &expanded.name)
                }
                Ok(_) => self.apply(id, Update::Offline("empty folder".into())),
                Err(e) => self.apply(id, Update::Offline(e)),
            }
            return;
        }

        if is_video_url(&url) {
            let backend = self.video.lock().unwrap_or_else(|e| e.into_inner()).clone();
            match backend {
                Some(backend) => match backend.probe(&url, false).await {
                    Ok(probe) => self.apply_probe(id, probe),
                    Err(ProbeError::Failed(e)) => self.apply(id, Update::Offline(e)),
                    Err(ProbeError::Unsupported) => self.apply(id, Update::Offline("unsupported video link".into())),
                },
                None => self.apply(
                    id,
                    Update::Offline("video link: turn on the video module and install yt-dlp in Settings".into()),
                ),
            }
            return;
        }

        if hoster_of(&url).is_some() {
            // Hoster pages answer with HTML: read name and size from the
            // hoster's check API or its page, else from a debrid service.
            let resolver = self.resolver.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let check = match resolver {
                Some(resolver) => resolver.check_link(&url).await,
                None => crate::hosters::check_link(&url).await,
            };
            let update = match check {
                LinkCheck::Online { name, size } => Update::Online { name, size },
                LinkCheck::Offline(why) => Update::Offline(why),
                LinkCheck::Unknown(why) => Update::Unknown(why),
                LinkCheck::Error(why) => Update::Error(why),
            };
            self.apply(id, update);
            return;
        }

        match self.engine.probe(&url).await {
            Ok(remote) => {
                let is_page = remote.content_type.as_deref().is_some_and(|t| t.starts_with("text/html"));
                let maybe_feed = remote.content_type.as_deref().is_some_and(crate::podcast::is_feed_type);
                if maybe_feed && self.podcast_feed(id, &remote.url).await {
                    return;
                }
                if is_page && self.known_site(id, &url).await {
                    return;
                }
                if is_page && self.page_scan.load(std::sync::atomic::Ordering::Relaxed) {
                    self.scan_page(id, &remote.url).await;
                } else if is_page {
                    self.apply(id, Update::Unknown("web page, not a file (turn on Web page scan)".into()));
                } else {
                    self.apply(id, Update::Online { name: remote.file_name, size: remote.size });
                }
            }
            Err(e) => {
                // Video sites often refuse plain clients too.
                if self.known_site(id, &url).await {
                    return;
                }
                // Some unknown hosters refuse plain clients: look at the page
                // like a browser before calling the link offline.
                let update = match crate::free::page_info(&url).await {
                    Ok(info) if !info.offline && (info.name.is_some() || info.size.is_some()) => {
                        Update::Online { name: info.name, size: info.size }
                    }
                    Err(crate::free::FreeError::Captcha(_)) => {
                        Update::Unknown(crate::hosters::UNKNOWN_CAPTCHA.to_owned())
                    }
                    _ if is_temporary(&e) => Update::Error(short_error(&e)),
                    _ => Update::Offline(short_error(&e)),
                };
                self.apply(id, update);
            }
        }
    }

    /// A page of a site yt-dlp knows (not in our list of domains): handled
    /// as a video or a playlist. False when yt-dlp is missing or does not
    /// know the site, so the caller goes on with the page.
    async fn known_site(&self, id: GrabId, url: &Url) -> bool {
        let Some(backend) = self.video.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return false };
        match backend.probe(url, true).await {
            Ok(probe) => {
                self.apply_probe(id, probe);
                true
            }
            Err(ProbeError::Failed(e)) => {
                self.apply(id, Update::Offline(e));
                true
            }
            Err(ProbeError::Unsupported) => false,
        }
    }

    fn apply_probe(&self, id: GrabId, probe: VideoProbe) {
        match probe {
            VideoProbe::Single(info) => self.apply(id, Update::Video(info)),
            VideoProbe::Playlist { entries, .. } if entries.is_empty() => {
                self.apply(id, Update::Offline("empty playlist".into()))
            }
            VideoProbe::Playlist { title, entries } => {
                let items = entries.into_iter().map(|url| (url, None)).collect();
                self.replace_with_named(id, items, &title);
            }
        }
    }

    /// A podcast feed: one package with its episodes. False when the answer
    /// is not a feed after all.
    async fn podcast_feed(&self, id: GrabId, url: &Url) -> bool {
        let Ok(xml) = fetch_text(&self.engine, url).await else { return false };
        let Some(feed) = crate::podcast::parse_feed(&xml) else { return false };
        let package = feed.title.unwrap_or_else(|| url.host_str().unwrap_or("Podcast").to_owned());
        let items = feed.episodes.into_iter().map(|e| (e.url, e.file_name)).collect();
        self.replace_with_named(id, items, &package);
        true
    }

    /// A web page: replace it by the file links it contains, as one package.
    async fn scan_page(&self, id: GrabId, page: &Url) {
        let html = match fetch_text(&self.engine, page).await {
            Ok(html) => html,
            Err(e) => return self.apply(id, Update::Offline(e)),
        };
        if crate::free::is_xfs_page(&html) {
            // File page of an unknown hoster built on XFileSharing.
            let update = if crate::free::looks_offline(&html) {
                Update::Offline("file removed".into())
            } else {
                Update::Online { name: crate::free::name_on_page(&html), size: crate::free::size_on_page(&html) }
            };
            return self.apply(id, update);
        }
        let (title, links) = links_in_page(page, &html);
        if links.is_empty() {
            // Most likely the file page of a hoster missing from `HOSTERS`:
            // keep it, a debrid service may know it when downloading.
            return self.apply(id, Update::Unknown(crate::hosters::UNKNOWN_HOSTER.to_owned()));
        }
        let package = title.clone().unwrap_or_else(|| page.host_str().unwrap_or("Page").to_owned());
        self.replace_with_pool(id, links, &package);
    }

    /// Replaces a link (page, folder) by the links it stands for, grouped in
    /// one package.
    fn replace_with_pool(&self, id: GrabId, links: Vec<Url>, package: &str) {
        self.replace_with_named(id, links.into_iter().map(|url| (url, None)).collect(), package);
    }

    /// Like [`Self::replace_with_pool`], with a file name for some links.
    fn replace_with_named(&self, id: GrabId, items: Vec<(Url, Option<String>)>, package: &str) {
        let package = package.to_owned();
        let links: Vec<Url> = items.iter().map(|(url, _)| url.clone()).collect();
        {
            let mut inner = self.lock();
            inner.links.retain(|l| l.id != id);
            inner.revision += 1;
        }
        let before = self.lock().next_id;
        self.add(links, &package);
        // Keep the page's files together under the page title.
        let mut inner = self.lock();
        for link in inner.links.iter_mut().filter(|l| l.id >= before) {
            link.package = package.clone();
            if let Some((_, Some(name))) = items.iter().find(|(url, _)| *url == link.url) {
                link.name = name.clone();
                link.save_name = Some(name.clone());
            }
        }
        inner.revision += 1;
    }

    fn apply(&self, id: GrabId, update: Update) {
        let mut inner = self.lock();
        let Some(link) = inner.links.iter_mut().find(|l| l.id == id) else { return };
        let keep_package = link.package != default_package(link);
        match update {
            Update::Online { name, size } => {
                if let Some(name) = name.filter(|_| link.save_name.is_none()) {
                    link.name = name;
                }
                link.size = size;
                link.status = LinkStatus::Online;
            }
            Update::Torrent(listing) => {
                if let Some(name) = listing.name.clone().or_else(|| crate::torrent::magnet_name(&link.url)) {
                    link.name = name;
                }
                link.size = (!listing.files.is_empty()).then(|| listing.total_size());
                link.torrent_files = listing.files;
                link.status = LinkStatus::Online;
            }
            Update::Unknown(reason) => {
                if let Some(name) = crate::torrent::magnet_name(&link.url) {
                    link.name = name;
                }
                link.status = LinkStatus::Unknown(reason)
            }
            Update::Error(reason) => link.status = LinkStatus::Error(reason),
            Update::Video(info) => {
                link.name = info.title.clone();
                link.size = info.choices.first().and_then(|c| c.size);
                link.status = LinkStatus::Online;
                link.video = Some(info);
            }
            Update::Offline(reason) => {
                link.status = LinkStatus::Offline(reason);
                link.selected = false;
            }
        }
        if !keep_package {
            link.package = default_package(link);
        }
        merge_mirrors(&mut inner.links);
        inner.revision += 1;
    }

    pub fn set_selected(&self, id: GrabId, selected: bool) {
        let mut inner = self.lock();
        if let Some(link) = inner.links.iter_mut().find(|l| l.id == id) {
            link.selected = selected && !matches!(link.status, LinkStatus::Offline(_));
        }
        inner.revision += 1;
    }

    pub fn set_package_selected(&self, package: &str, selected: bool) {
        let mut inner = self.lock();
        for link in inner.links.iter_mut().filter(|l| l.package == package) {
            link.selected = selected && !matches!(link.status, LinkStatus::Offline(_));
        }
        inner.revision += 1;
    }

    pub fn select_all(&self, selected: bool) {
        let mut inner = self.lock();
        for link in inner.links.iter_mut() {
            link.selected = selected && !matches!(link.status, LinkStatus::Offline(_));
        }
        inner.revision += 1;
    }

    pub fn set_video_choice(&self, id: GrabId, choice: usize) {
        let mut inner = self.lock();
        if let Some(link) = inner.links.iter_mut().find(|l| l.id == id) {
            let count = link.video.as_ref().map(|v| v.choices.len()).unwrap_or(0);
            if choice < count {
                link.video_choice = choice;
                link.size = link.video.as_ref().and_then(|v| v.choices[choice].size);
            }
        }
        inner.revision += 1;
    }

    /// Makes another mirror the main link of an entry.
    pub fn use_mirror(&self, id: GrabId, mirror: usize) {
        let mut inner = self.lock();
        if let Some(link) = inner.links.iter_mut().find(|l| l.id == id) {
            if mirror < link.mirrors.len() {
                std::mem::swap(&mut link.url, &mut link.mirrors[mirror]);
            }
        }
        inner.revision += 1;
    }

    pub fn rename_package(&self, old: &str, new: &str) {
        let new = new.trim();
        if new.is_empty() {
            return;
        }
        let mut inner = self.lock();
        for link in inner.links.iter_mut().filter(|l| l.package == old) {
            link.package = new.to_owned();
        }
        // Password, folder and sub-folder choice follow the new name.
        if old != new {
            inner.passwords.retain(|(p, _)| p != new);
            inner.folders.retain(|(p, _)| p != new);
            inner.subfolders.retain(|(p, _)| p != new);
            for (p, _) in inner.passwords.iter_mut().filter(|(p, _)| p == old) {
                *p = new.to_owned();
            }
            for (p, _) in inner.folders.iter_mut().filter(|(p, _)| p == old) {
                *p = new.to_owned();
            }
            for (p, _) in inner.subfolders.iter_mut().filter(|(p, _)| p == old) {
                *p = new.to_owned();
            }
        }
        inner.revision += 1;
    }

    pub fn set_package_password(&self, package: &str, password: &str) {
        let mut inner = self.lock();
        inner.passwords.retain(|(p, _)| p != package);
        if !password.is_empty() {
            inner.passwords.push((package.to_owned(), password.to_owned()));
        }
        inner.revision += 1;
    }

    pub fn package_password(&self, package: &str) -> Option<String> {
        self.lock().passwords.iter().find(|(p, _)| p == package).map(|(_, pw)| pw.clone())
    }

    /// Save folder of one package; `None` goes back to the grabber's folder.
    pub fn set_package_folder(&self, package: &str, folder: Option<PathBuf>) {
        let mut inner = self.lock();
        inner.folders.retain(|(p, _)| p != package);
        if let Some(folder) = folder {
            inner.folders.push((package.to_owned(), folder));
        }
        inner.revision += 1;
    }

    pub fn package_folder(&self, package: &str) -> Option<PathBuf> {
        self.lock().folders.iter().find(|(p, _)| p == package).map(|(_, f)| f.clone())
    }

    /// Saves a package in a sub-folder named after it, or not, whatever the
    /// [`SubfolderRule`] says.
    pub fn set_package_subfolder(&self, package: &str, on: bool) {
        let mut inner = self.lock();
        inner.subfolders.retain(|(p, _)| p != package);
        inner.subfolders.push((package.to_owned(), on));
        inner.revision += 1;
    }

    /// Whether a package goes to a sub-folder named after it.
    pub fn package_subfolder(&self, package: &str, rule: SubfolderRule) -> bool {
        Self::uses_subfolder(&self.lock(), package, rule)
    }

    /// Folder the files of a package are saved to: its own folder or `root`,
    /// plus a sub-folder named after the package when it uses one.
    pub fn package_dir(&self, package: &str, root: &Path, rule: SubfolderRule) -> PathBuf {
        Self::dir_of(&self.lock(), package, root, rule)
    }

    fn uses_subfolder(inner: &Inner, package: &str, rule: SubfolderRule) -> bool {
        match inner.subfolders.iter().find(|(p, _)| p == package) {
            Some((_, on)) => *on,
            None => rule.applies(inner.links.iter().filter(|l| l.package == package).count()),
        }
    }

    fn dir_of(inner: &Inner, package: &str, root: &Path, rule: SubfolderRule) -> PathBuf {
        let base = inner.folders.iter().find(|(p, _)| p == package).map(|(_, f)| f.as_path()).unwrap_or(root);
        if Self::uses_subfolder(inner, package, rule) {
            base.join(subfolder_name(package))
        } else {
            base.to_path_buf()
        }
    }

    pub fn remove(&self, ids: &[GrabId]) {
        let mut inner = self.lock();
        inner.links.retain(|l| !ids.contains(&l.id));
        inner.revision += 1;
    }

    pub fn remove_package(&self, package: &str) {
        let mut inner = self.lock();
        inner.links.retain(|l| l.package != package);
        inner.revision += 1;
    }

    pub fn remove_offline(&self) {
        let mut inner = self.lock();
        inner.links.retain(|l| !matches!(l.status, LinkStatus::Offline(_)));
        inner.revision += 1;
    }

    pub fn clear(&self) {
        let mut inner = self.lock();
        inner.links.clear();
        inner.revision += 1;
    }

    /// Whether a link would be taken by [`Grabber::take_selected`] (filters
    /// aside).
    pub fn is_startable(link: &GrabbedLink) -> bool {
        link.selected && !matches!(link.status, LinkStatus::Offline(_) | LinkStatus::Checking)
    }

    /// Takes the selected links that `visible` keeps out of the grabber as
    /// jobs, saved to [`Grabber::package_dir`].
    pub fn take_selected(
        &self,
        root: &Path,
        rule: SubfolderRule,
        visible: &dyn Fn(&GrabbedLink) -> bool,
    ) -> Vec<JobSpec> {
        let mut inner = self.lock();
        let mut specs = Vec::new();
        let mut taken = Vec::new();
        for link in inner.links.iter() {
            if !Self::is_startable(link) || !visible(link) {
                continue;
            }
            let dir = Self::dir_of(&inner, &link.package, root, rule);
            let kind = match &link.video {
                Some(info) => JobKind::Video { format: info.choices[link.video_choice].format.clone() },
                None if crate::torrent::is_torrent_url(&link.url) => JobKind::Torrent,
                None => JobKind::Http,
            };
            specs.push(JobSpec {
                package: Some(link.package.clone()),
                password: inner.passwords.iter().find(|(p, _)| p == &link.package).map(|(_, pw)| pw.clone()),
                kind,
                name: link.save_name.clone(),
                ..JobSpec::http(link.url.clone(), dir)
            });
            taken.push(link.id);
        }
        inner.links.retain(|l| !taken.contains(&l.id));
        inner.revision += 1;
        specs
    }
}

/// Package a link goes to by default: a video keeps its whole title (a dot in
/// it is not an extension), a file is grouped with the other parts of its
/// archive.
fn default_package(link: &GrabbedLink) -> String {
    if link.video.is_some() {
        link.name.clone()
    } else {
        package_name(&link.name)
    }
}

/// Name of the sub-folder of a package: the package name, made safe for
/// Windows.
pub fn subfolder_name(package: &str) -> String {
    sanitize_file_name(package)
}

enum Update {
    Online { name: Option<String>, size: Option<u64> },
    Torrent(TorrentListing),
    Unknown(String),
    Error(String),
    Video(VideoInfo),
    Offline(String),
}

/// Same file on several hosts: keep one entry, list the others as mirrors.
fn merge_mirrors(links: &mut Vec<GrabbedLink>) {
    let mut i = 0;
    while i < links.len() {
        let (name, size, online) = (links[i].name.clone(), links[i].size, links[i].status == LinkStatus::Online);
        if !online || size.is_none() {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < links.len() {
            let same = links[j].status == LinkStatus::Online
                && links[j].name == name
                && links[j].size == size
                && links[j].url.host_str() != links[i].url.host_str();
            if same {
                let other = links.remove(j);
                links[i].mirrors.push(other.url);
                links[i].mirrors.extend(other.mirrors);
            } else {
                j += 1;
            }
        }
        i += 1;
    }
}

async fn fetch_text(engine: &Engine, url: &Url) -> Result<String, String> {
    let response = engine.client().get(url.clone()).send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        body.extend_from_slice(&chunk);
        if body.len() > MAX_PAGE_BYTES {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Errors that say nothing about the file itself: check again later.
fn is_temporary(e: &bd_net::Error) -> bool {
    match e {
        bd_net::Error::Status(code) => *code == 429 || *code >= 500,
        bd_net::Error::Http(_) => true,
        _ => false,
    }
}

fn short_error(e: &bd_net::Error) -> String {
    match e {
        bd_net::Error::Status(404) => "File not found (404)".to_owned(),
        bd_net::Error::Status(403) => "Access denied (403)".to_owned(),
        bd_net::Error::Status(410) => "File removed (410)".to_owned(),
        bd_net::Error::Status(code) => format!("HTTP {code}"),
        bd_net::Error::Http(_) => "Server unreachable".to_owned(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(id: GrabId, url: &str, name: &str, size: Option<u64>) -> GrabbedLink {
        GrabbedLink {
            id,
            url: Url::parse(url).unwrap(),
            mirrors: Vec::new(),
            name: name.into(),
            size,
            status: LinkStatus::Online,
            selected: true,
            package: package_name(name),
            source: "Paste".into(),
            video: None,
            video_choice: 0,
            torrent_files: Vec::new(),
            save_name: None,
        }
    }

    #[tokio::test]
    async fn torrent_listing_names_and_sizes_the_link() {
        let grabber = Grabber::new(Engine::new().unwrap(), Handle::current());
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";
        grabber.lock().links = vec![link(1, magnet, "link", None)];
        let files =
            vec![(vec!["Show".to_owned(), "e01.mkv".to_owned()], 700, false), (vec!["e02.mkv".to_owned()], 300, false)];
        grabber.apply(1, Update::Torrent(crate::torrent::listing(Some("Show S01".into()), files)));
        let link = &grabber.snapshot()[0];
        assert_eq!(link.name, "Show S01");
        assert_eq!(link.size, Some(1000));
        assert_eq!(link.status, LinkStatus::Online);
        assert_eq!(link.torrent_files.len(), 2);
        assert_eq!(link.torrent_files[0].path, "Show/e01.mkv");
    }

    #[tokio::test]
    async fn video_title_names_the_package_and_a_safe_subfolder() {
        let grabber = Grabber::new(Engine::new().unwrap(), Handle::current());
        let url = "https://www.youtube.com/watch?v=abc";
        grabber.lock().links = vec![link(1, url, "watch", None)];
        let title = "Rust 2.0: What's new? <Live> | Q&A.";
        let info = VideoInfo {
            title: title.into(),
            uploader: None,
            duration: None,
            choices: vec![crate::video::VideoChoice {
                format: crate::video::VideoFormat::AudioBest,
                label: "Audio".into(),
                size: Some(5),
                available: true,
            }],
        };
        grabber.apply(1, Update::Video(info));
        let link = &grabber.snapshot()[0];
        assert_eq!(link.package, title, "the whole title, dots included");
        assert_eq!(
            grabber.package_dir(title, Path::new("D:/dl"), SubfolderRule::Always),
            Path::new("D:/dl").join("Rust 2.0_ What's new_ _Live_ _ Q&A"),
            "not a generic folder"
        );
    }

    #[test]
    fn merges_same_file_from_other_hosts() {
        let mut links = vec![
            link(1, "https://a.example/x.rar", "x.rar", Some(10)),
            link(2, "https://b.example/x.rar", "x.rar", Some(10)),
            link(3, "https://a.example/y.rar", "y.rar", Some(10)),
            link(4, "https://c.example/x.rar", "x.rar", Some(11)),
        ];
        merge_mirrors(&mut links);
        assert_eq!(links.len(), 3);
        assert_eq!(links[0].mirrors, vec![Url::parse("https://b.example/x.rar").unwrap()]);
    }

    #[tokio::test]
    async fn takes_selected_links_into_package_folders() {
        let grabber = Grabber::new(Engine::new().unwrap(), Handle::current());
        {
            let mut inner = grabber.lock();
            inner.links = vec![
                link(1, "https://a.example/Movie.part1.rar", "Movie.part1.rar", Some(1)),
                link(2, "https://a.example/Movie.part2.rar", "Movie.part2.rar", Some(1)),
                link(3, "https://a.example/single.iso", "single.iso", Some(1)),
                link(4, "https://a.example/other.zip", "other.zip", Some(1)),
            ];
            inner.links[3].selected = false;
        }
        grabber.set_package_password("Movie", "secret");
        let specs = grabber.take_selected(Path::new("D:/dl"), SubfolderRule::SeveralFiles, &|_| true);
        assert_eq!(specs.len(), 3);
        assert_eq!(specs[0].dest_dir, Path::new("D:/dl").join("Movie"));
        assert_eq!(specs[0].password.as_deref(), Some("secret"));
        assert_eq!(specs[2].dest_dir, Path::new("D:/dl"));
        assert_eq!(grabber.snapshot().len(), 1, "unselected link stays in the grabber");
    }

    #[tokio::test]
    async fn takes_only_visible_links_into_their_package_folder() {
        let grabber = Grabber::new(Engine::new().unwrap(), Handle::current());
        {
            let mut inner = grabber.lock();
            inner.links = vec![
                link(1, "https://a.example/Show.part1.rar", "Show.part1.rar", Some(1)),
                link(2, "https://b.example/Show.part2.rar", "Show.part2.rar", Some(1)),
                link(3, "https://a.example/maybe.iso", "maybe.iso", Some(1)),
            ];
            inner.links[2].status = LinkStatus::Unknown("captcha".into());
        }
        grabber.set_package_folder("Show", Some(PathBuf::from("E:/series")));
        let specs = grabber
            .take_selected(Path::new("D:/dl"), SubfolderRule::SeveralFiles, &|l| l.url.host_str() == Some("a.example"));
        assert_eq!(specs.len(), 2, "hidden hoster stays, unknown links can start");
        assert_eq!(specs[0].dest_dir, Path::new("E:/series").join("Show"), "sub-folder inside its own folder");
        assert_eq!(specs[1].dest_dir, Path::new("D:/dl"));
        assert_eq!(grabber.snapshot().len(), 1);
    }

    #[tokio::test]
    async fn subfolder_rule_and_per_package_switch() {
        let grabber = Grabber::new(Engine::new().unwrap(), Handle::current());
        {
            let mut inner = grabber.lock();
            inner.links = vec![
                link(1, "https://a.example/Release.part1.rar", "Release.part1.rar", Some(1)),
                link(2, "https://b.example/Release.part2.rar", "Release.part2.rar", Some(1)),
                link(3, "https://a.example/single.iso", "single.iso", Some(1)),
            ];
        }
        let root = Path::new("D:/dl");
        assert!(grabber.package_subfolder("Release", SubfolderRule::SeveralFiles));
        assert!(!grabber.package_subfolder("single", SubfolderRule::SeveralFiles));
        assert!(grabber.package_subfolder("single", SubfolderRule::Always));
        assert!(!grabber.package_subfolder("Release", SubfolderRule::Never));
        assert_eq!(grabber.package_dir("single", root, SubfolderRule::Always), root.join("single"));

        // The switch of a package wins over the rule.
        grabber.set_package_subfolder("single", true);
        grabber.set_package_subfolder("Release", false);
        assert_eq!(grabber.package_dir("single", root, SubfolderRule::Never), root.join("single"));
        assert_eq!(grabber.package_dir("Release", root, SubfolderRule::Always), root);

        let specs = grabber.take_selected(root, SubfolderRule::SeveralFiles, &|_| true);
        assert_eq!(specs[0].dest_dir, root);
        assert_eq!(specs[2].dest_dir, root.join("single"));
    }

    #[tokio::test]
    async fn renamed_package_keeps_its_choices_and_names_the_subfolder() {
        let grabber = Grabber::new(Engine::new().unwrap(), Handle::current());
        {
            let mut inner = grabber.lock();
            inner.links = vec![link(1, "https://a.example/x.part1.rar", "x.part1.rar", Some(1))];
        }
        grabber.set_package_subfolder("x", true);
        grabber.set_package_password("x", "pw");
        grabber.rename_package("x", "My: Release?");
        assert_eq!(grabber.package_password("My: Release?").as_deref(), Some("pw"));
        assert!(grabber.package_subfolder("My: Release?", SubfolderRule::Never));
        assert_eq!(
            grabber.package_dir("My: Release?", Path::new("D:/dl"), SubfolderRule::Never),
            Path::new("D:/dl").join("My_ Release_"),
            "names unsafe on Windows are cleaned"
        );
    }
}
