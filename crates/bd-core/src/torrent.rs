//! BitTorrent and magnet links through librqbit, next to the DDL queue, the
//! file list read from a torrent's metadata for the link grabber, and the
//! swarm details shown in the detail pane (piece map, peers, speeds).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bd_net::{Progress, SegmentProgress};
use futures_util::future::BoxFuture;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ListenerOptions, ManagedTorrent, Session, SessionOptions,
};
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::task::{ControlSlot, RunError, RunResult, TaskControl};

/// Whether a link is a magnet or a .torrent file.
pub fn is_torrent_url(url: &Url) -> bool {
    url.scheme() == "magnet" || url.path().to_ascii_lowercase().ends_with(".torrent")
}

/// Name given in a magnet link (`dn=`), if any.
pub fn magnet_name(url: &Url) -> Option<String> {
    (url.scheme() == "magnet")
        .then(|| url.query_pairs().find(|(k, _)| k == "dn").map(|(_, v)| v.into_owned()))
        .flatten()
}

/// How long the grabber waits for a magnet's metadata from the swarm.
pub const LIST_TIMEOUT: Duration = Duration::from_secs(90);

/// One file of a torrent, as listed in its metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TorrentFile {
    /// Position in the torrent's file list (librqbit's file id).
    pub index: usize,
    /// Path inside the torrent, folders joined with `/`.
    pub path: String,
    pub size: u64,
}

/// What a torrent will download: its name and its files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TorrentListing {
    pub name: Option<String>,
    pub files: Vec<TorrentFile>,
}

impl TorrentListing {
    pub fn total_size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Builds the listing from `(path parts, size, is padding)` per file, in
/// torrent order. Padding files (BEP 47) are not real files and are left out.
pub fn listing<I, P>(name: Option<String>, files: I) -> TorrentListing
where
    I: IntoIterator<Item = (P, u64, bool)>,
    P: IntoIterator<Item = String>,
{
    let files = files
        .into_iter()
        .enumerate()
        .filter(|(_, (_, _, padding))| !padding)
        .map(|(index, (parts, size, _))| TorrentFile {
            index,
            path: parts.into_iter().collect::<Vec<_>>().join("/"),
            size,
        })
        .collect();
    TorrentListing { name: name.filter(|n| !n.is_empty()), files }
}

/// Cells of the piece map at most; more pieces are grouped per cell.
pub const PIECE_MAP_CELLS: usize = 400;
/// Peers listed in the detail pane, fastest first.
pub const PEERS_SHOWN: usize = 20;

/// What the swarm looks like right now, for the detail pane. Only what
/// librqbit reports: per-peer progress and tracker states are not available.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TorrentDetail {
    pub pieces_have: u32,
    pub pieces_total: u32,
    pub piece_size: u32,
    /// Share of pieces owned in each cell of the map, 0 to 1.
    pub map: Vec<f32>,
    pub down_bps: f64,
    pub up_bps: f64,
    pub peers_live: u32,
    pub seeds_live: u32,
    /// Peers heard of (connected or not).
    pub peers_known: u32,
    pub downloaded: u64,
    pub uploaded: u64,
    pub total: u64,
    pub eta_secs: Option<u64>,
    /// Fastest connected peers.
    pub peers: Vec<PeerInfo>,
    /// Nodes in the DHT routing table, when DHT runs.
    pub dht_nodes: Option<usize>,
}

impl TorrentDetail {
    pub fn ratio(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.uploaded as f64 / self.total as f64
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PeerInfo {
    pub address: String,
    pub client: Option<String>,
    pub down_bps: f64,
    pub up_bps: f64,
}

/// Groups owned pieces into at most `cells` cells, each the share of its
/// pieces that are owned.
pub fn piece_map(have: impl ExactSizeIterator<Item = bool>, cells: usize) -> Vec<f32> {
    let total = have.len();
    if total == 0 || cells == 0 {
        return Vec::new();
    }
    let count = total.min(cells);
    let mut owned = vec![0u32; count];
    let mut sizes = vec![0u32; count];
    for (i, piece) in have.enumerate() {
        let cell = i * count / total;
        sizes[cell] += 1;
        owned[cell] += u32::from(piece);
    }
    owned.iter().zip(&sizes).map(|(o, s)| if *s == 0 { 0.0 } else { *o as f32 / *s as f32 }).collect()
}

/// When peer byte counts were read, and the counts (down, up) per address.
type PeerSamples = (Instant, HashMap<String, (u64, u64)>);

/// Bytes per second from two cumulative byte counts.
fn rate(now: u64, before: u64, seconds: f64) -> f64 {
    if seconds <= 0.0 {
        0.0
    } else {
        now.saturating_sub(before) as f64 / seconds
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TorrentOptions {
    pub port: u16,
    /// Upload limit in KiB/s, 0 for none.
    pub upload_kib: u32,
    /// Keep seeding until uploaded / size reaches this ratio (0 = stop at once).
    pub ratio: f64,
    /// Send data to other peers. Off: download only, never upload, and leave
    /// the swarm as soon as the torrent is complete.
    pub seed: bool,
}

impl TorrentOptions {
    /// Whether a finished torrent should stay in the swarm, given what it has
    /// uploaded so far.
    pub fn keep_seeding(&self, uploaded: u64, total: u64) -> bool {
        self.seed && self.ratio > 0.0 && total > 0 && (uploaded as f64) < self.ratio * total as f64
    }
}

impl Default for TorrentOptions {
    fn default() -> Self {
        TorrentOptions { port: 51413, upload_kib: 2048, ratio: 1.0, seed: true }
    }
}

/// One librqbit session shared by every torrent job, created on first use.
pub struct TorrentBackend {
    options: TorrentOptions,
    session: OnceCell<Arc<Session>>,
    base_dir: PathBuf,
    /// Torrents in the session by job link, with where their data goes, so a
    /// paused or removed job can be found again.
    managed: Mutex<HashMap<Url, (usize, PathBuf)>>,
}

impl TorrentBackend {
    pub fn new(options: TorrentOptions, base_dir: PathBuf) -> Arc<Self> {
        Arc::new(TorrentBackend { options, session: OnceCell::new(), base_dir, managed: Mutex::default() })
    }

    fn managed(&self) -> std::sync::MutexGuard<'_, HashMap<Url, (usize, PathBuf)>> {
        self.managed.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes the torrent of a job out of the session: a paused torrent stays
    /// there and keeps its files open. With `delete_files`, librqbit also
    /// deletes what it downloaded. Returns false when the session did not
    /// hold it (finished, or the app restarted since).
    pub async fn forget(&self, url: &Url, delete_files: bool) -> bool {
        let Some((id, _)) = self.managed().remove(url) else { return false };
        let Some(session) = self.session.get() else { return false };
        match session.delete(id.into(), delete_files).await {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, "could not remove the torrent from the session");
                false
            }
        }
    }

    pub fn options(&self) -> &TorrentOptions {
        &self.options
    }

    async fn session(&self) -> Result<Arc<Session>, String> {
        self.session
            .get_or_try_init(|| async {
                let options = SessionOptions {
                    listen: Some(ListenerOptions {
                        listen_addr: SocketAddr::from(([0, 0, 0, 0], self.options.port)),
                        ..Default::default()
                    }),
                    ratelimits: librqbit::limits::LimitsConfig {
                        upload_bps: NonZeroU32::new(self.options.upload_kib.saturating_mul(1024)),
                        download_bps: None,
                    },
                    client_name_and_version: Some(concat!("BDownloader ", env!("CARGO_PKG_VERSION")).to_owned()),
                    disable_upload: !self.options.seed,
                    ..Default::default()
                };
                Session::new_with_opts(self.base_dir.clone(), options).await.map_err(|e| e.to_string())
            })
            .await
            .cloned()
    }

    /// Reads the file list of a magnet or .torrent link without downloading
    /// it. A magnet needs peers to send the metadata, so this can take a while;
    /// it gives up after [`LIST_TIMEOUT`].
    pub async fn list_files(&self, url: &Url) -> Result<TorrentListing, String> {
        let session = self.session().await?;
        let source = torrent_source(url).await?;
        let options = AddTorrentOptions { list_only: true, ..Default::default() };
        let added = tokio::time::timeout(LIST_TIMEOUT, session.add_torrent(source, Some(options)))
            .await
            .map_err(|_| "no peer sent the file list in time".to_owned())?
            .map_err(|e| e.to_string())?;
        match added {
            AddTorrentResponse::ListOnly(list) => {
                let info = &list.info;
                let files = info.iter_file_details().map(|f| (f.filename.to_vec(), f.len, f.attrs().padding));
                Ok(listing(info.name().map(|n| n.into_owned()), files))
            }
            // Already running in this session: read the list from it.
            AddTorrentResponse::AlreadyManaged(_, handle) | AddTorrentResponse::Added(_, handle) => handle
                .with_metadata(|m| {
                    let files = m.info.iter_file_details().map(|f| (f.filename.to_vec(), f.len, f.attrs().padding));
                    listing(m.info.name().map(|n| n.into_owned()), files)
                })
                .map_err(|e| e.to_string()),
        }
    }

    pub fn run(self: &Arc<Self>, url: Url, dest_dir: PathBuf, slot: Arc<ControlSlot>) -> BoxFuture<'static, RunResult> {
        let backend = self.clone();
        Box::pin(async move {
            slot.set_status(Some("Connecting to peers…"));
            let session = backend.session().await.map_err(RunError::Failed)?;
            tokio::fs::create_dir_all(&dest_dir).await.map_err(|e| RunError::Failed(e.to_string()))?;
            let source = torrent_source(&url).await.map_err(RunError::Failed)?;
            // Read the metadata first: a torrent with several files goes into
            // a folder named after it, as in other clients. Given the download
            // folder itself, librqbit would spread the files over it.
            let listed = session
                .add_torrent(source, Some(AddTorrentOptions { list_only: true, ..Default::default() }))
                .await
                .map_err(|e| RunError::Failed(e.to_string()))?;
            let (handle, output) = match listed {
                AddTorrentResponse::ListOnly(list) => {
                    let files = list.info.iter_file_details().count();
                    let output = output_path(&dest_dir, list.info.name().as_deref(), files);
                    let folder = if files > 1 { &output } else { &dest_dir };
                    let added = session
                        .add_torrent(
                            AddTorrent::from_bytes(list.torrent_bytes),
                            Some(AddTorrentOptions {
                                output_folder: Some(folder.to_string_lossy().into_owned()),
                                overwrite: true,
                                initial_peers: Some(list.seen_peers),
                                ..Default::default()
                            }),
                        )
                        .await
                        .map_err(|e| RunError::Failed(e.to_string()))?;
                    match added {
                        AddTorrentResponse::Added(_, handle) | AddTorrentResponse::AlreadyManaged(_, handle) => {
                            (handle, output)
                        }
                        AddTorrentResponse::ListOnly(_) => {
                            return Err(RunError::Failed("torrent could not be started".into()))
                        }
                    }
                }
                // Already in the session: paused by the user, or still there
                // from an earlier run.
                AddTorrentResponse::Added(_, handle) | AddTorrentResponse::AlreadyManaged(_, handle) => {
                    let known = backend.managed().get(&url).map(|(_, path)| path.clone());
                    let output = known.unwrap_or_else(|| {
                        let files = handle.with_metadata(|m| m.info.iter_file_details().count()).unwrap_or(1);
                        output_path(&dest_dir, handle.name().as_deref(), files)
                    });
                    (handle, output)
                }
            };
            backend.managed().insert(url.clone(), (handle.id(), output.clone()));
            // Pausing a job pauses its torrent, and adding it again does not
            // start it: without this, a resumed torrent never moved again.
            if handle.is_paused() {
                session.unpause(&handle).await.map_err(|e| RunError::Failed(e.to_string()))?;
            }
            slot.set_status(None);
            let control = Arc::new(TorrentControl {
                handle: handle.clone(),
                session: session.clone(),
                cancel: CancellationToken::new(),
                last: Mutex::default(),
                peer_samples: Mutex::new((Instant::now(), HashMap::new())),
            });
            slot.set(control.clone());

            tokio::select! {
                _ = control.cancel.cancelled() => {
                    let _ = session.pause(&handle).await;
                    return Err(RunError::Cancelled);
                }
                done = handle.wait_until_completed() => done.map_err(|e| RunError::Failed(e.to_string()))?,
            }

            // Seed until the wanted ratio (unless sharing is off), then leave
            // the swarm (files stay).
            loop {
                let stats = handle.stats();
                if !backend.options.keep_seeding(stats.uploaded_bytes, stats.total_bytes) {
                    break;
                }
                slot.set_status(Some("Seeding"));
                tokio::select! {
                    _ = control.cancel.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                }
            }
            backend.managed().remove(&url);
            let _ = session.delete(handle.id().into(), false).await;
            Ok(output)
        })
    }
}

/// Where a torrent's data ends up: a folder named after the torrent when it
/// has several files, else its single file, which librqbit names after it.
fn output_path(dest_dir: &Path, name: Option<&str>, files: usize) -> PathBuf {
    let name = name.map(str::trim).filter(|n| !n.is_empty()).unwrap_or("torrent");
    if files > 1 {
        dest_dir.join(bd_net::sanitize_file_name(name))
    } else {
        dest_dir.join(name)
    }
}

/// What to hand librqbit for a link. A .torrent file opened from Windows
/// comes as a file:// link.
async fn torrent_source(url: &Url) -> Result<AddTorrent<'static>, String> {
    match url.to_file_path() {
        Ok(path) if url.scheme() == "file" => {
            let bytes = tokio::fs::read(&path).await.map_err(|e| e.to_string())?;
            Ok(AddTorrent::from_bytes(bytes))
        }
        _ => Ok(AddTorrent::from_url(url.as_str().to_owned())),
    }
}

struct TorrentControl {
    handle: Arc<ManagedTorrent>,
    session: Arc<Session>,
    cancel: CancellationToken,
    last: Mutex<Progress>,
    /// Last byte counts per peer, to turn them into speeds.
    peer_samples: Mutex<PeerSamples>,
}

impl TaskControl for TorrentControl {
    fn progress(&self) -> Progress {
        let stats = self.handle.stats();
        let mut p = self.last.lock().unwrap_or_else(|e| e.into_inner());
        p.file_name = self.handle.name().or(p.file_name.take());
        p.total = (stats.total_bytes > 0).then_some(stats.total_bytes);
        p.downloaded = stats.progress_bytes;
        p.segments = vec![SegmentProgress { done: stats.progress_bytes, len: p.total }];
        p.active_connections = stats.live.as_ref().map(|l| l.snapshot.peer_stats.live as usize).unwrap_or(0);
        p.clone()
    }

    fn cancel(&self) {
        self.cancel.cancel();
    }

    fn torrent_detail(&self) -> Option<TorrentDetail> {
        const MIB: f64 = 1024.0 * 1024.0;
        let stats = self.handle.stats();
        let mut detail = TorrentDetail {
            downloaded: stats.progress_bytes,
            uploaded: stats.uploaded_bytes,
            total: stats.total_bytes,
            dht_nodes: self.session.get_dht().map(|d| d.stats().routing_table_size),
            ..TorrentDetail::default()
        };
        if let Some(live) = &stats.live {
            let peers = &live.snapshot.peer_stats;
            detail.down_bps = live.download_speed.mbps * MIB;
            detail.up_bps = live.upload_speed.mbps * MIB;
            detail.peers_live = peers.live;
            detail.seeds_live = peers.live_seeders;
            detail.peers_known = peers.seen;
            let left = stats.total_bytes.saturating_sub(stats.progress_bytes);
            detail.eta_secs = (detail.down_bps >= 1.0 && left > 0).then(|| (left as f64 / detail.down_bps) as u64);
        }
        if let Ok(size) = self.handle.with_metadata(|m| m.lengths().default_piece_length()) {
            detail.piece_size = size;
        }
        let api = librqbit::Api::new(self.session.clone(), None);
        if let Ok((have, total)) = api.api_dump_haves(librqbit::api::TorrentIdOrHash::Id(self.handle.id())) {
            let total = (total as usize).min(have.len());
            detail.pieces_total = total as u32;
            detail.pieces_have = have.iter().take(total).filter(|b| **b).count() as u32;
            detail.map = piece_map(have.iter().take(total).map(|b| *b), PIECE_MAP_CELLS);
        }
        if let Some(live) = self.handle.live() {
            let snapshot = live.per_peer_stats_snapshot(Default::default());
            let mut samples = self.peer_samples.lock().unwrap_or_else(|e| e.into_inner());
            let seconds = samples.0.elapsed().as_secs_f64();
            let mut next = HashMap::with_capacity(snapshot.peers.len());
            let mut peers: Vec<PeerInfo> = snapshot
                .peers
                .into_iter()
                .map(|(address, peer)| {
                    let (down, up) = (peer.counters.fetched_bytes, peer.counters.uploaded_bytes);
                    let (down_before, up_before) = samples.1.get(&address).copied().unwrap_or((down, up));
                    next.insert(address.clone(), (down, up));
                    PeerInfo {
                        address,
                        client: peer.client_name,
                        down_bps: rate(down, down_before, seconds),
                        up_bps: rate(up, up_before, seconds),
                    }
                })
                .collect();
            *samples = (Instant::now(), next);
            peers.sort_by(|a, b| (b.down_bps + b.up_bps).total_cmp(&(a.down_bps + a.up_bps)));
            peers.truncate(PEERS_SHOWN);
            detail.peers = peers;
        }
        Some(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_torrent_links() {
        let magnet = Url::parse("magnet:?xt=urn:btih:abc&dn=debian-13.iso").unwrap();
        assert!(is_torrent_url(&magnet));
        assert_eq!(magnet_name(&magnet).as_deref(), Some("debian-13.iso"));
        assert!(is_torrent_url(&Url::parse("https://example.com/x.torrent").unwrap()));
        assert!(!is_torrent_url(&Url::parse("https://example.com/x.zip").unwrap()));
    }

    #[test]
    fn a_torrent_with_several_files_gets_its_own_folder() {
        let dir = Path::new("C:/dl");
        assert_eq!(output_path(dir, Some("Album: Live"), 3), Path::new("C:/dl/Album_ Live"));
        assert_eq!(output_path(dir, Some("debian.iso"), 1), Path::new("C:/dl/debian.iso"));
        assert_eq!(output_path(dir, None, 2), Path::new("C:/dl/torrent"));
        assert_eq!(output_path(dir, Some("  "), 1), Path::new("C:/dl/torrent"));
    }

    #[test]
    fn lists_files_without_padding() {
        let parts = |p: &[&str]| p.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let list = listing(
            Some("Album".into()),
            vec![
                (parts(&["CD1", "01.flac"]), 30, false),
                (parts(&[".pad", "0"]), 2, true),
                (parts(&["cover.jpg"]), 5, false),
            ],
        );
        assert_eq!(list.name.as_deref(), Some("Album"));
        assert_eq!(list.files.len(), 2, "padding file left out");
        assert_eq!(list.files[0], TorrentFile { index: 0, path: "CD1/01.flac".into(), size: 30 });
        assert_eq!(list.files[1].index, 2, "keeps librqbit's file id");
        assert_eq!(list.total_size(), 35);
        assert_eq!(listing(Some(String::new()), Vec::<(Vec<String>, u64, bool)>::new()).name, None);
    }

    #[test]
    fn piece_map_keeps_or_groups_pieces() {
        let small = piece_map([true, false, true].into_iter(), 400);
        assert_eq!(small, vec![1.0, 0.0, 1.0], "one cell per piece when they fit");
        let many: Vec<bool> = (0..1000).map(|i| i < 500 || i % 2 == 0).collect();
        let map = piece_map(many.into_iter(), 400);
        assert_eq!(map.len(), 400);
        assert_eq!(map[0], 1.0, "first half is owned");
        assert!((map[399] - 0.5).abs() < 0.34, "second half is half owned: {}", map[399]);
        assert!(piece_map(std::iter::empty(), 400).is_empty());
        assert_eq!(rate(3_000, 1_000, 2.0), 1_000.0);
        assert_eq!(rate(1_000, 3_000, 2.0), 0.0, "a reconnected peer starts again");
    }

    #[test]
    fn seeding_stops_at_ratio_or_when_sharing_is_off() {
        let options = TorrentOptions { ratio: 1.5, ..TorrentOptions::default() };
        assert!(options.keep_seeding(1_000, 1_000), "below the ratio");
        assert!(!options.keep_seeding(1_500, 1_000), "ratio reached");
        assert!(!options.keep_seeding(0, 0), "unknown size");
        assert!(!TorrentOptions { ratio: 0.0, ..options.clone() }.keep_seeding(0, 1_000), "ratio 0 stops at once");
        assert!(!TorrentOptions { seed: false, ..options }.keep_seeding(0, 1_000), "sharing off never seeds");
    }
}
