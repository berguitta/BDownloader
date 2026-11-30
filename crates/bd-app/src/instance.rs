//! One BDownloader at a time. The first instance holds a lock file and
//! listens on a local socket (127.0.0.1, random port, written next to the
//! settings with a random token). A second launch, for example when the user
//! clicks a magnet link, hands its links to the first one and exits; the
//! first instance adds them and shows its window.

use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::Duration;

use crate::app::UiMsg;

const MAX_MESSAGE: u64 = 1024 * 1024;

pub enum Instance {
    /// This process is the one running the app.
    Primary(Primary),
    /// Another instance got the links: this process should exit.
    Forwarded,
}

pub struct Primary {
    _lock: File,
    listener: TcpListener,
    token: String,
}

fn token() -> String {
    let a = RandomState::new().build_hasher().finish();
    let mut b = RandomState::new().build_hasher();
    b.write_u32(std::process::id());
    format!("{a:016x}{:016x}", b.finish())
}

/// Takes the instance lock in `dir`, or forwards `items` to the instance that
/// holds it. When the other instance cannot be reached, this one runs too.
pub fn acquire(dir: &Path, items: &[String]) -> Option<Instance> {
    std::fs::create_dir_all(dir).ok()?;
    let lock = File::options().create(true).truncate(false).write(true).open(dir.join("instance.lock")).ok()?;
    let address_file = dir.join("instance.txt");
    if lock.try_lock().is_err() {
        match forward(&address_file, items) {
            Ok(()) => return Some(Instance::Forwarded),
            Err(e) => {
                tracing::warn!(error = %e, "another BDownloader holds the lock but does not answer");
                return None;
            }
        }
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let token = token();
    std::fs::write(&address_file, format!("{port}\n{token}\n")).ok()?;
    Some(Instance::Primary(Primary { _lock: lock, listener, token }))
}

/// Sends the links to the running instance. No links means "show yourself".
fn forward(address_file: &Path, items: &[String]) -> std::io::Result<()> {
    let text = std::fs::read_to_string(address_file)?;
    let (port, token) = parse_address(&text).ok_or_else(|| std::io::Error::other("invalid instance file"))?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2))?;
    stream.write_all(encode(&token, items).as_bytes())?;
    stream.flush()
}

fn parse_address(text: &str) -> Option<(u16, String)> {
    let mut lines = text.lines();
    let port = lines.next()?.trim().parse().ok()?;
    let token = lines.next()?.trim().to_owned();
    (!token.is_empty()).then_some((port, token))
}

fn encode(token: &str, items: &[String]) -> String {
    let mut message = format!("{token}\n");
    for item in items {
        message.push_str(&item.replace(['\r', '\n'], ""));
        message.push('\n');
    }
    message
}

/// The links of a message, when its token is right.
fn decode(token: &str, message: &str) -> Option<Vec<String>> {
    let mut lines = message.lines();
    (lines.next()? == token).then(|| lines.map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect())
}

impl Primary {
    /// Answers later launches in the background.
    pub fn serve(self, sender: Sender<UiMsg>) {
        std::thread::Builder::new()
            .name("bd-instance".into())
            .spawn(move || {
                let _lock = self._lock;
                for stream in self.listener.incoming().flatten() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut message = String::new();
                    if BufReader::new(stream).take(MAX_MESSAGE).read_to_string(&mut message).is_err() {
                        continue;
                    }
                    if let Some(items) = decode(&self.token, &message) {
                        if sender.send(UiMsg::Launch(items)).is_err() {
                            break;
                        }
                    }
                }
            })
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_with_the_token() {
        let items = vec!["magnet:?xt=urn:btih:abc".to_owned(), "C:\\x.torrent".to_owned()];
        let message = encode("t0k", &items);
        assert_eq!(decode("t0k", &message), Some(items));
        assert_eq!(decode("other", &message), None, "wrong token is ignored");
        assert_eq!(decode("t0k", "t0k\n"), Some(Vec::new()), "no links: just show the window");
        assert_eq!(parse_address("51234\nabc\n"), Some((51234, "abc".to_owned())));
        assert_eq!(parse_address("x\nabc"), None);
    }

    #[test]
    fn second_launch_hands_links_to_the_first() {
        let dir = std::env::temp_dir().join(format!("bd-instance-{}", std::process::id()));
        let Some(Instance::Primary(primary)) = acquire(&dir, &[]) else { panic!("first launch must be primary") };
        let (sender, receiver) = std::sync::mpsc::channel();
        primary.serve(sender);
        let links = vec!["magnet:?xt=urn:btih:abc".to_owned()];
        assert!(matches!(acquire(&dir, &links), Some(Instance::Forwarded)));
        match receiver.recv_timeout(Duration::from_secs(5)) {
            Ok(UiMsg::Launch(items)) => assert_eq!(items, links),
            _ => panic!("the first instance did not get the links"),
        }
    }
}
