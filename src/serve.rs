//! Linux only: hands the opened video to the window over HTTP, because WebKitGTK won't play one from the
//! app's own scheme. It listens on this computer alone, and each video has an address that can't be guessed.

use std::{
    collections::HashMap,
    fs::File,
    hash::{BuildHasher, RandomState},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

type Files = Arc<Mutex<HashMap<String, PathBuf>>>;

pub struct Server {
    port: u16,
    files: Files,
}

impl Server {
    pub fn start() -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let (port, files) = (listener.local_addr()?.port(), Files::default());
        let known = files.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let known = known.clone();
                std::thread::spawn(move || answer(stream, &known));
            }
        });
        Ok(Self { port, files })
    }

    /// The address of one video. The same file always gets the same one.
    pub fn address(&self, file: &Path) -> String {
        let mut files = self.files.lock().unwrap();
        let known = files.iter().find(|(_, f)| *f == file).map(|(k, _)| k.clone());
        let key = known.unwrap_or_else(|| {
            let part = || RandomState::new().hash_one(file);
            let key = format!("{:016x}{:016x}", part(), part());
            files.insert(key.clone(), file.to_path_buf());
            key
        });
        format!("http://127.0.0.1:{}/{key}", self.port)
    }
}

fn answer(mut stream: TcpStream, files: &Files) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut lines = BufReader::new(stream.try_clone()?.take(16 * 1024)).lines();
    let first = lines.next().unwrap_or(Ok(String::new()))?;
    let mut range = None;
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range = Some(value.trim().to_string());
        }
    }
    let mut words = first.split(' ');
    let (method, key) = (words.next().unwrap_or(""), words.next().unwrap_or("").trim_start_matches('/'));
    let path = files.lock().unwrap().get(key).cloned();
    let Some(mut file) = path.filter(|_| matches!(method, "GET" | "HEAD")).and_then(|p| File::open(p).ok()) else {
        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    };
    let size = file.metadata()?.len();
    let (status, from, to) = match range.map(|r| part(&r, size)) {
        None => ("200 OK", 0, size),
        Some(Some((from, to))) => ("206 Partial Content", from, to),
        Some(None) => {
            return write!(stream, "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    };
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\n", to - from)?;
    if status.starts_with("206") {
        write!(stream, "Content-Range: bytes {from}-{}/{size}\r\n", to - 1)?;
    }
    stream.write_all(b"Connection: close\r\n\r\n")?;
    if method == "GET" {
        file.seek(SeekFrom::Start(from))?;
        io::copy(&mut file.take(to - from), &mut stream)?;
    }
    Ok(())
}

/// The part of the file that "bytes=5-9", "bytes=5-" or "bytes=-5" asks for, as start and end.
fn part(range: &str, size: u64) -> Option<(u64, u64)> {
    let (from, to) = range.strip_prefix("bytes=")?.split_once('-')?;
    let (from, to) = match (from.parse::<u64>().ok(), to.parse::<u64>().ok()) {
        (Some(a), Some(b)) => (a, b.saturating_add(1).min(size)),
        (Some(a), None) if to.is_empty() => (a, size),
        (None, Some(n)) if from.is_empty() => (size.saturating_sub(n), size),
        _ => return None,
    };
    (from < to).then_some((from, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(address: &str, path: &str, range: &str) -> String {
        let host = address.trim_start_matches("http://").split('/').next().unwrap();
        let mut s = TcpStream::connect(host).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\n{range}\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn serves_only_opened_videos_and_the_part_asked_for() {
        let file = std::env::temp_dir().join(format!("thatclip-serve-{}", std::process::id()));
        std::fs::write(&file, "0123456789").unwrap();
        let server = Server::start().unwrap();
        let address = server.address(&file);
        assert_eq!(address, server.address(&file));
        let path = format!("/{}", address.rsplit('/').next().unwrap());

        let all = ask(&address, &path, "");
        assert!(all.starts_with("HTTP/1.1 200") && all.ends_with("\r\n\r\n0123456789"));
        let some = ask(&address, &path, "Range: bytes=2-4\r\n");
        assert!(some.starts_with("HTTP/1.1 206") && some.contains("bytes 2-4/10") && some.ends_with("\r\n\r\n234"));
        assert!(ask(&address, &path, "range: bytes=7-\r\n").ends_with("\r\n\r\n789"));
        assert!(ask(&address, &path, "Range: bytes=-2\r\n").ends_with("\r\n\r\n89"));
        assert!(ask(&address, &path, "Range: bytes=10-\r\n").starts_with("HTTP/1.1 416"));
        assert!(ask(&address, "/etc/passwd", "").starts_with("HTTP/1.1 404"));
        assert!(ask(&address, "/", "").starts_with("HTTP/1.1 404"));
        std::fs::remove_file(file).unwrap();
    }
}
