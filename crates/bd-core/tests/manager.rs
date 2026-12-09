//! Queue behaviour against a local HTTP server.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bd_core::manager::ManagerConfig;
use bd_core::{DownloadManager, JobState};
use bd_net::Engine;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

/// Serves `data` at any path, with range support and a small delay per chunk.
async fn server(data: Arc<Vec<u8>>, delay: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = data.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut tmp).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&tmp[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf).to_ascii_lowercase();
                let total = data.len();
                let (start, end) = head
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes="))
                    .map(|r| {
                        let (a, b) = r.trim().split_once('-').unwrap();
                        (
                            a.parse::<usize>().unwrap(),
                            if b.is_empty() { total - 1 } else { b.parse::<usize>().unwrap() },
                        )
                    })
                    .unwrap_or((0, total - 1));
                let header = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{total}\r\nConnection: close\r\n\r\n",
                    end - start + 1
                );
                let _ = socket.write_all(header.as_bytes()).await;
                for chunk in data[start..=end].chunks(16 * 1024) {
                    if socket.write_all(chunk).await.is_err() {
                        return;
                    }
                    tokio::time::sleep(delay).await;
                }
            });
        }
    });
    format!("http://{addr}")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bd-core-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

async fn wait_until(manager: &DownloadManager, timeout: Duration, done: impl Fn(&[bd_core::JobSnapshot]) -> bool) {
    let start = Instant::now();
    loop {
        let jobs = manager.snapshot();
        if done(&jobs) {
            return;
        }
        assert!(start.elapsed() < timeout, "timed out: {jobs:#?}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_the_queue_with_a_parallel_limit_and_pause() {
    let data = Arc::new((0..600_000u32).map(|i| (i * 7 % 251) as u8).collect::<Vec<u8>>());
    let base = server(data.clone(), Duration::from_millis(2)).await;
    let dir = temp_dir("queue");
    let config = ManagerConfig {
        dest_dir: dir.clone(),
        max_parallel: 2,
        connections: 4,
        multi_connection: true,
        resume: true,
        if_exists: bd_net::IfExists::Rename,
        preallocate: true,
    };
    let manager =
        DownloadManager::new(Engine::new().unwrap().min_segment(64 * 1024), config, tokio::runtime::Handle::current());

    let ids: Vec<_> = (1..=3).map(|i| manager.add(Url::parse(&format!("{base}/file{i}.bin")).unwrap())).collect();
    let states: Vec<JobState> = manager.snapshot().into_iter().map(|j| j.state).collect();
    assert_eq!(states, vec![JobState::Downloading, JobState::Downloading, JobState::Queued]);

    manager.pause(ids[0]);
    wait_until(&manager, Duration::from_secs(5), |jobs| jobs[2].state == JobState::Downloading).await;
    assert_eq!(manager.snapshot()[0].state, JobState::Paused);

    manager.resume(ids[0]);
    wait_until(&manager, Duration::from_secs(30), |jobs| jobs.iter().all(|j| j.state == JobState::Finished)).await;

    for i in 1..=3 {
        assert_eq!(std::fs::read(dir.join(format!("file{i}.bin"))).unwrap(), *data);
    }
    manager.remove(ids[1], true);
    assert_eq!(manager.snapshot().len(), 2);
}

fn manager_in(dir: &std::path::Path, max_parallel: usize) -> DownloadManager {
    let config = ManagerConfig {
        dest_dir: dir.to_path_buf(),
        max_parallel,
        connections: 2,
        multi_connection: true,
        resume: true,
        if_exists: bd_net::IfExists::Rename,
        preallocate: true,
    };
    DownloadManager::new(Engine::new().unwrap().min_segment(64 * 1024), config, tokio::runtime::Handle::current())
}

/// Waits until `path` is gone (deletion runs in the background).
async fn wait_gone(path: &std::path::Path) {
    let start = Instant::now();
    while path.exists() {
        assert!(start.elapsed() < Duration::from_secs(10), "still there: {}", path.display());
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

fn names_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_files_removes_a_finished_file() {
    let data = Arc::new(vec![7u8; 200_000]);
    let base = server(data, Duration::ZERO).await;
    let dir = temp_dir("delete-finished");
    let manager = manager_in(&dir, 2);
    let id = manager.add(Url::parse(&format!("{base}/done.bin")).unwrap());
    wait_until(&manager, Duration::from_secs(20), |jobs| jobs[0].state == JobState::Finished).await;
    assert!(dir.join("done.bin").exists());

    manager.remove(id, true);
    assert!(manager.snapshot().is_empty());
    wait_gone(&dir.join("done.bin")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_files_removes_partial_files_of_a_paused_download() {
    let data = Arc::new(vec![3u8; 2_000_000]);
    let base = server(data, Duration::from_millis(20)).await;
    let dir = temp_dir("delete-paused");
    let manager = manager_in(&dir, 2);
    let id = manager.add(Url::parse(&format!("{base}/slow.bin")).unwrap());
    wait_until(&manager, Duration::from_secs(10), |jobs| jobs[0].downloaded > 0).await;
    manager.pause(id);
    wait_until(&manager, Duration::from_secs(10), |_| dir.join("slow.bin.part.json").exists()).await;

    manager.remove(id, true);
    wait_gone(&dir.join("slow.bin.part")).await;
    wait_gone(&dir.join("slow.bin.part.json")).await;
    assert_eq!(names_in(&dir), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_files_removes_partial_files_of_a_running_download() {
    let data = Arc::new(vec![5u8; 2_000_000]);
    let base = server(data, Duration::from_millis(20)).await;
    let dir = temp_dir("delete-running");
    let manager = manager_in(&dir, 2);
    let id = manager.add(Url::parse(&format!("{base}/running.bin")).unwrap());
    wait_until(&manager, Duration::from_secs(10), |jobs| jobs[0].downloaded > 0).await;

    manager.remove(id, true);
    wait_gone(&dir.join("running.bin.part")).await;
    // The cancelled task may write its state last: give it time, then check.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(names_in(&dir), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_from_zero_downloads_a_finished_file_again_under_its_name() {
    let data = Arc::new((0..300_000u32).map(|i| (i % 253) as u8).collect::<Vec<u8>>());
    let base = server(data.clone(), Duration::ZERO).await;
    let dir = temp_dir("restart-finished");
    let manager = manager_in(&dir, 2);
    let id = manager.add(Url::parse(&format!("{base}/again.bin")).unwrap());
    wait_until(&manager, Duration::from_secs(20), |jobs| jobs[0].state == JobState::Finished).await;

    manager.reset(id, true);
    wait_until(&manager, Duration::from_secs(20), |jobs| jobs[0].state == JobState::Finished).await;
    assert_eq!(names_in(&dir), vec!["again.bin".to_owned()]);
    assert_eq!(std::fs::read(dir.join("again.bin")).unwrap(), *data);
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_from_zero_of_a_running_download_ends_with_a_whole_file() {
    let data = Arc::new((0..1_500_000u32).map(|i| (i % 241) as u8).collect::<Vec<u8>>());
    let base = server(data.clone(), Duration::from_millis(5)).await;
    let dir = temp_dir("restart-running");
    let manager = manager_in(&dir, 2);
    let id = manager.add(Url::parse(&format!("{base}/restart.bin")).unwrap());
    wait_until(&manager, Duration::from_secs(10), |jobs| jobs[0].downloaded > 100_000).await;

    manager.reset(id, true);
    wait_until(&manager, Duration::from_secs(30), |jobs| jobs[0].state == JobState::Finished).await;
    assert_eq!(names_in(&dir), vec!["restart.bin".to_owned()]);
    assert_eq!(std::fs::read(dir.join("restart.bin")).unwrap(), *data);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_and_reset_keeps_the_job_paused_without_files() {
    let data = Arc::new(vec![9u8; 2_000_000]);
    let base = server(data, Duration::from_millis(20)).await;
    let dir = temp_dir("reset-paused");
    let manager = manager_in(&dir, 2);
    let id = manager.add(Url::parse(&format!("{base}/reset.bin")).unwrap());
    wait_until(&manager, Duration::from_secs(10), |jobs| jobs[0].downloaded > 0).await;

    manager.reset(id, false);
    wait_gone(&dir.join("reset.bin.part")).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let job = &manager.snapshot()[0];
    assert_eq!(job.state, JobState::Paused);
    assert_eq!(job.downloaded, 0);
    assert_eq!(names_in(&dir), Vec::<String>::new());
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn delete_with_files_reports_a_file_it_could_not_delete() {
    use std::os::windows::fs::OpenOptionsExt;
    let data = Arc::new(vec![1u8; 100_000]);
    let base = server(data, Duration::ZERO).await;
    let dir = temp_dir("delete-locked");
    let manager = manager_in(&dir, 2);
    let events = manager.take_events().unwrap();
    let id = manager.add(Url::parse(&format!("{base}/locked.bin")).unwrap());
    wait_until(&manager, Duration::from_secs(20), |jobs| jobs[0].state == JobState::Finished).await;

    // Open in "another program" that does not share it.
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(dir.join("locked.bin")).unwrap();
    manager.remove(id, true);
    let start = Instant::now();
    let failed = loop {
        match events.try_recv() {
            Ok(bd_core::manager::ManagerEvent::DeleteFailed { name, .. }) => break name,
            Ok(_) => {}
            Err(_) => {
                assert!(start.elapsed() < Duration::from_secs(10), "no DeleteFailed event");
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }
    };
    assert_eq!(failed, "locked.bin");
    drop(held);
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_files_removes_the_package_sub_folder_once_empty() {
    let data = Arc::new(vec![4u8; 100_000]);
    let base = server(data, Duration::ZERO).await;
    let dir = temp_dir("delete-package");
    let manager = manager_in(&dir, 2);
    let spec = |name: &str| bd_core::JobSpec {
        package: Some("My Pack".into()),
        ..bd_core::JobSpec::http(Url::parse(&format!("{base}/{name}")).unwrap(), dir.join("My Pack"))
    };
    let first = manager.add_spec(spec("one.bin"));
    let second = manager.add_spec(spec("two.bin"));
    wait_until(&manager, Duration::from_secs(20), |jobs| jobs.iter().all(|j| j.state == JobState::Finished)).await;

    // Another file is still in the folder: it stays.
    manager.remove(first, true);
    wait_gone(&dir.join("My Pack/one.bin")).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(names_in(&dir.join("My Pack")), vec!["two.bin".to_owned()]);

    manager.remove(second, true);
    wait_gone(&dir.join("My Pack")).await;
    assert!(dir.exists(), "the download folder itself stays");
}
