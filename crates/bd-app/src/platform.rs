//! Small OS integrations: Explorer, clipboard, notifications, link
//! handlers (magnet links, .torrent files) and elevation.

use std::path::Path;
use std::process::Command;

/// Opens Explorer with the file selected, or the folder itself. When the
/// folder does not exist yet, the closest existing parent opens.
pub fn reveal(path: &Path) {
    let mut cmd = Command::new("explorer.exe");
    if path.is_file() {
        // Explorer needs `/select,"path"` as one raw argument: the default
        // quoting of the whole argument makes it ignore the path.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.raw_arg(format!("/select,\"{}\"", path.display()));
        }
        #[cfg(not(windows))]
        cmd.arg(path);
    } else {
        let mut dir = path.to_path_buf();
        while !dir.is_dir() {
            match dir.parent() {
                Some(parent) => dir = parent.to_path_buf(),
                None => break,
            }
        }
        cmd.arg(&dir);
    }
    if let Err(e) = cmd.spawn() {
        tracing::warn!(error = %e, path = %path.display(), "cannot open Explorer");
    }
}

/// Opens a file with its default application.
pub fn open(path: &Path) {
    if let Err(e) = Command::new("explorer.exe").arg(path).spawn() {
        tracing::warn!(error = %e, path = %path.display(), "cannot open file");
    }
}

pub fn copy_text(text: &str) -> bool {
    match arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_owned())) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(error = %e, "cannot write to the clipboard");
            false
        }
    }
}

pub fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new().and_then(|mut c| c.get_text()).ok()
}

/// Number Windows increments on every clipboard change. Comparing it is
/// enough to react to changes without reading the content every time.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn clipboard_sequence() -> u32 {
    // SAFETY: no arguments, no pointers; documented as always safe to call.
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

#[cfg(not(windows))]
pub fn clipboard_sequence() -> u32 {
    0
}

/// Shows a Windows notification. Never blocks the UI.
pub fn notify(title: &str, body: &str) {
    let (title, body) = (title.to_owned(), body.to_owned());
    std::thread::spawn(move || {
        if let Err(e) = notify_rust::Notification::new().appname("BDownloader").summary(&title).body(&body).show() {
            tracing::debug!(error = %e, "notification failed");
        }
    });
}

/// Adds or removes BDownloader from the programs started with Windows
/// (current user only). It starts hidden in the tray.
pub fn set_launch_with_windows(on: bool) {
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let result = if on {
        let Ok(exe) = std::env::current_exe() else { return };
        Command::new("reg")
            .args([
                "add",
                KEY,
                "/v",
                "BDownloader",
                "/t",
                "REG_SZ",
                "/f",
                "/d",
                &format!("\"{}\" --minimized", exe.display()),
            ])
            .output()
    } else {
        Command::new("reg").args(["delete", KEY, "/v", "BDownloader", "/f"]).output()
    };
    if let Err(e) = result {
        tracing::warn!(error = %e, "cannot change the startup entry");
    }
}

/// Opens a web page in the default browser.
pub fn open_url(url: &str) {
    if let Err(e) = Command::new("explorer.exe").arg(url).spawn() {
        tracing::warn!(error = %e, "cannot open the browser");
    }
}

/// Puts the computer to sleep (used when the queue is finished).
pub fn sleep_computer() {
    let _ = Command::new("rundll32.exe").args(["powrprof.dll,SetSuspendState", "0,1,0"]).spawn();
}

/// Shuts the computer down in one minute, so it can still be cancelled with
/// `shutdown /a`.
pub fn shutdown_computer() {
    let message = format!("BDownloader: {}", crate::i18n::t("All downloads are finished"));
    let _ = Command::new("shutdown").args(["/s", "/t", "60", "/c", &message]).spawn();
}

/// Runs a helper program without a console window, in the background.
pub fn run_hidden(program: &Path, args: &[&str]) {
    let mut cmd = Command::new(program);
    cmd.args(args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    if let Err(e) = cmd.spawn() {
        tracing::debug!(error = %e, program = %program.display(), "cannot run helper");
    }
}

/// Hibernates the computer (used when the queue is finished).
pub fn hibernate_computer() {
    let _ = Command::new("shutdown").args(["/h"]).spawn();
}

/// Anti-standby: keeps the computer (and optionally the screen) awake while
/// downloads or extractions run. Call with `false` to let it sleep again.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn keep_awake(on: bool, screen: bool) {
    use windows_sys::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    };
    let flags = if on {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | if screen { ES_DISPLAY_REQUIRED } else { 0 }
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: plain flags, no pointers; always valid to call.
    unsafe {
        SetThreadExecutionState(flags);
    }
}

#[cfg(not(windows))]
pub fn keep_awake(_on: bool, _screen: bool) {}

/// Whether BDownloader runs as administrator. Windows then blocks tools
/// running without it (PowerToys FancyZones, some screen readers) from moving
/// or snapping its window.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn is_elevated() -> bool {
    // SAFETY: no arguments, no pointers; reports the token of this process.
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

const CLASSES: &str = r"HKCU\Software\Classes";
const TORRENT_PROG_ID: &str = "BDownloader.torrent";

fn reg(args: &[&str]) -> bool {
    let mut cmd = Command::new("reg");
    cmd.args(args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// Default value of a key under the current user's classes, if any.
fn reg_default(key: &str) -> Option<String> {
    let mut cmd = Command::new("reg");
    cmd.args(["query", key, "/ve"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines().find_map(|l| l.split_once("REG_SZ").map(|(_, v)| v.trim().to_owned()))
}

/// `"C:\…\bdownloader.exe" "%1"`
fn open_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(open_command_for(&exe))
}

fn open_command_for(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

/// Whether a registered command starts this program.
fn is_ours(command: &str) -> bool {
    command.to_ascii_lowercase().contains("bdownloader")
}

/// Opens `magnet:` links with BDownloader for the current Windows user (no
/// administrator rights). Turning it off only removes a handler that points
/// to BDownloader.
pub fn set_magnet_handler(on: bool) {
    let key = format!(r"{CLASSES}\magnet");
    let command_key = format!(r"{key}\shell\open\command");
    if on {
        let Some(command) = open_command() else { return };
        let ok = reg(&["add", &key, "/ve", "/d", "URL:Magnet link", "/f"])
            && reg(&["add", &key, "/v", "URL Protocol", "/d", "", "/f"])
            && reg(&["add", &command_key, "/ve", "/d", &command, "/f"]);
        if !ok {
            tracing::warn!("cannot register the magnet link handler");
        }
    } else if reg_default(&command_key).is_some_and(|c| is_ours(&c)) {
        reg(&["delete", &key, "/f"]);
    }
}

/// Opens `.torrent` files with BDownloader for the current Windows user.
pub fn set_torrent_files(on: bool) {
    let ext = format!(r"{CLASSES}\.torrent");
    let prog = format!(r"{CLASSES}\{TORRENT_PROG_ID}");
    if on {
        let Some(command) = open_command() else { return };
        let ok = reg(&["add", &prog, "/ve", "/d", "Torrent file", "/f"])
            && reg(&["add", &format!(r"{prog}\shell\open\command"), "/ve", "/d", &command, "/f"])
            && reg(&["add", &format!(r"{ext}\OpenWithProgids"), "/v", TORRENT_PROG_ID, "/d", "", "/f"])
            && reg(&["add", &ext, "/ve", "/d", TORRENT_PROG_ID, "/f"]);
        if !ok {
            tracing::warn!("cannot register the .torrent file handler");
        }
    } else {
        if reg_default(&ext).as_deref() == Some(TORRENT_PROG_ID) {
            reg(&["delete", &ext, "/ve", "/f"]);
        }
        reg(&["delete", &format!(r"{ext}\OpenWithProgids"), "/v", TORRENT_PROG_ID, "/f"]);
        reg(&["delete", &prog, "/f"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handler_command_quotes_the_path_and_the_link() {
        let command = open_command_for(Path::new(r"C:\Program Files\BDownloader\bdownloader.exe"));
        assert_eq!(command, r#""C:\Program Files\BDownloader\bdownloader.exe" "%1""#);
        assert!(is_ours(&command));
        assert!(!is_ours(r#""C:\Program Files\qBittorrent\qbittorrent.exe" "%1""#));
    }
}
