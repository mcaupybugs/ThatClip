//! Gets the search model the first time. The only thing ThatClip ever downloads.

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use std::{fs, io::{Read, Write}, path::Path};

const URL: &str = "https://huggingface.co/timm/vit_large_patch14_clip_224.openai/resolve/18d0535469bb561bf468d76c1d73aa35156c922b/open_clip_model.safetensors";
const SHA: &str = "9ce2e8a8ebfff3793d7d375ad6d3c35cb9aebf3de7ace0fc7308accab7cd207e";
pub const SIZE: u64 = 1_710_517_724;

/// Picks up where an interrupted download stopped, and only keeps the file if it is complete and unaltered.
pub fn model(to: &Path, progress: impl FnMut(u64)) -> Result<()> {
    get(URL, SIZE, SHA, to, progress)
}

fn get(url: &str, size: u64, sha: &str, to: &Path, mut progress: impl FnMut(u64)) -> Result<()> {
    fs::create_dir_all(to.parent().unwrap())?;
    let part = to.with_extension("part");
    let mut have = part.metadata().map_or(0, |m| m.len());
    if have > size {
        fs::remove_file(&part)?;
        have = 0;
    }
    if have < size {
        let answer = ureq::get(url).header("Range", format!("bytes={have}-")).call()?;
        let resumed = answer.status().as_u16() == 206;
        let mut file = fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(&part)?;
        if !resumed {
            have = 0;
        }
        let mut body = answer.into_body().into_with_config().limit(size + 1).reader();
        let mut buf = vec![0; 1 << 20];
        loop {
            let n = body.read(&mut buf)?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])?;
            have += n as u64;
            progress(have);
        }
        file.sync_all()?;
    }
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(&part)?, &mut hash)?;
    let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sum != sha {
        if have >= size {
            fs::remove_file(&part)?;
        }
        bail!("the download was incomplete");
    }
    fs::rename(&part, to)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::BufRead, net::TcpListener, thread};

    /// Serves "hello world" once from the asked byte, and returns the address.
    fn serve(cut: usize) -> String {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model", server.local_addr().unwrap());
        thread::spawn(move || {
            let (mut to, _) = server.accept().unwrap();
            let lines: Vec<String> = std::io::BufReader::new(to.try_clone().unwrap()).lines().map_while(|l| l.ok().filter(|l| !l.is_empty())).collect();
            let range = lines.iter().find_map(|l| l.to_lowercase().strip_prefix("range: bytes=").map(str::to_owned)).unwrap();
            let body = &b"hello world"[range.trim_end_matches('-').parse().unwrap()..];
            write!(to, "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            to.write_all(&body[..body.len() - cut]).unwrap();
        });
        url
    }

    #[test]
    fn resumes_after_a_dropped_connection_and_refuses_altered_files() {
        let sha = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";
        let dir = std::env::temp_dir().join(format!("thatclip-fetch-{}", std::process::id()));
        let to = dir.join("model.safetensors");
        assert!(get(&serve(5), 11, sha, &to, |_| ()).is_err());
        assert!(!to.exists());
        assert_eq!(fs::read(to.with_extension("part")).unwrap(), b"hello ");
        let mut seen = 0;
        get(&serve(0), 11, sha, &to, |n| seen = n).unwrap();
        assert_eq!((seen, fs::read(&to).unwrap()), (11, b"hello world".to_vec()));
        fs::remove_file(&to).unwrap();
        assert!(get(&serve(0), 11, "something else", &to, |_| ()).is_err());
        assert!(!to.exists() && !to.with_extension("part").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
