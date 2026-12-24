use async_channel::Sender;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

const MAX_REQUEST_BYTES: u64 = 256;
const CLIENT_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Show,
    Toggle(String),
    Open(String),
    Quit,
}

impl Request {
    pub fn parse(words: &[&str]) -> Option<Self> {
        match words {
            [] | ["show"] => Some(Self::Show),
            ["toggle", surface] => Some(Self::Toggle((*surface).to_owned())),
            ["open", page] => Some(Self::Open((*page).to_owned())),
            ["quit"] => Some(Self::Quit),
            _ => None,
        }
    }

    fn encode(&self) -> String {
        match self {
            Self::Show => "show\n".to_owned(),
            Self::Toggle(surface) => format!("toggle {surface}\n"),
            Self::Open(page) => format!("open {page}\n"),
            Self::Quit => "quit\n".to_owned(),
        }
    }
}

pub fn send(path: &Path, request: &Request) -> io::Result<()> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(CLIENT_TIMEOUT))?;
    stream.write_all(request.encode().as_bytes())?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    if reply.trim() == "ok" {
        Ok(())
    } else {
        Err(io::Error::other("request rejected"))
    }
}

pub struct Server {
    path: PathBuf,
}

impl Server {
    pub fn start(path: PathBuf, requests: Sender<Request>) -> io::Result<Self> {
        if path.exists() {
            if UnixStream::connect(&path).is_ok() {
                return Err(io::Error::from(io::ErrorKind::AddrInUse));
            }
            fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        thread::Builder::new()
            .name("ipc".to_owned())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    if requests.is_closed() {
                        break;
                    }
                    let _ = serve(stream, &requests);
                }
            })?;
        Ok(Self { path })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn serve(mut stream: UnixStream, requests: &Sender<Request>) -> io::Result<()> {
    stream.set_read_timeout(Some(CLIENT_TIMEOUT))?;
    let mut line = String::new();
    BufReader::new((&stream).take(MAX_REQUEST_BYTES)).read_line(&mut line)?;
    let words: Vec<_> = line.split_whitespace().collect();
    let accepted =
        Request::parse(&words).is_some_and(|request| requests.send_blocking(request).is_ok());
    stream.write_all(if accepted { b"ok\n" } else { b"error\n" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip() {
        for request in [
            Request::Show,
            Request::Toggle("quick-menu".to_owned()),
            Request::Open("store".to_owned()),
            Request::Quit,
        ] {
            let text = request.encode();
            let words: Vec<_> = text.split_whitespace().collect();
            assert_eq!(Request::parse(&words), Some(request));
        }
        assert_eq!(Request::parse(&["toggle"]), None);
    }
}
