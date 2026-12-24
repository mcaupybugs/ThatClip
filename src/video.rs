//! Reads videos with ffmpeg: one frame per second, decoded on the graphics chip where possible.

use anyhow::{Context, Result, bail};
use image::{RgbImage, imageops};
use serde_json::Value;
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
};

const LONG_SIDE: f64 = 512.0;
const EXTENSIONS: [&str; 11] = [
    "mp4", "mov", "m4v", "mkv", "webm", "avi", "mts", "m2ts", "mpg", "mpeg", "3gp",
];

pub fn is_video(p: &Path) -> bool {
    let hidden = p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase());
    !hidden && ext.is_some_and(|e| EXTENSIONS.contains(&e.as_str()))
}

/// Next to the app first, then the PATH, then the usual places an app can't see right after an install.
fn tool(name: &'static str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(&file)));
    let path = std::env::var_os("PATH").unwrap_or_default();
    beside
        .into_iter()
        .chain(std::env::split_paths(&path).map(|d| d.join(&file)))
        .chain(std::env::var_os("LOCALAPPDATA").map(|d| Path::new(&d).join("Microsoft/WinGet/Links").join(&file)))
        .chain(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(|d| Path::new(d).join(&file)))
        .find(|p| p.is_file())
        .unwrap_or_else(|| file.into())
}

fn command(name: &'static str) -> Command {
    static FFMPEG: OnceLock<PathBuf> = OnceLock::new();
    static FFPROBE: OnceLock<PathBuf> = OnceLock::new();
    let cell = if name == "ffmpeg" { &FFMPEG } else { &FFPROBE };
    #[allow(unused_mut)]
    let mut c = Command::new(cell.get_or_init(|| tool(name)));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c
}

pub fn ffmpeg_ready() -> bool {
    ["ffmpeg", "ffprobe"].iter().all(|n| {
        tool(n).is_file()
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// As stored, before rotation.
    pub width: u32,
    pub height: u32,
    /// Clockwise turns of 90 degrees needed to show it upright.
    pub turns: u8,
    pub ten_bit: bool,
    pub duration: f64,
}

impl Info {
    pub fn shown_size(&self) -> (u32, u32) {
        if self.turns % 2 == 1 { (self.height, self.width) } else { (self.width, self.height) }
    }
}

pub fn probe(path: &Path) -> Result<Info> {
    let out = command("ffprobe")
        // Plain on purpose: ffprobe before version 5 refuses to pick out the rotation by name.
        .args(["-v", "error", "-select_streams", "v:0", "-show_streams", "-show_format", "-of", "json"])
        .arg(path)
        .output()
        .context("could not start ffprobe")?;
    parse_probe(&out.stdout).context("no readable video in this file")
}

fn parse_probe(json: &[u8]) -> Result<Info> {
    let v: Value = serde_json::from_slice(json)?;
    let s = &v["streams"][0];
    let size = |k: &str| s[k].as_u64().filter(|n| *n > 0).map(|n| n as u32);
    let (Some(width), Some(height)) = (size("width"), size("height")) else { bail!("no video stream") };
    let ccw = s["side_data_list"]
        .as_array()
        .and_then(|l| l.iter().find_map(|d| d["rotation"].as_f64()))
        .unwrap_or(0.0);
    Ok(Info {
        width,
        height,
        turns: (-(ccw / 90.0).round() as i64).rem_euclid(4) as u8,
        ten_bit: s["pix_fmt"].as_str().is_some_and(|p| p.contains("10")),
        duration: v["format"]["duration"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0.0),
    })
}

/// Calls `each(second, frame)` for one frame per second. Return false from it to stop early.
pub fn frames(path: &Path, info: &Info, mut each: impl FnMut(u32, RgbImage) -> bool) -> Result<u32> {
    let k = (LONG_SIDE / info.width.max(info.height) as f64).min(1.0);
    let even = |n: u32| ((n as f64 * k / 2.0).round() as u32 * 2).max(2);
    let (w, h) = (even(info.width), even(info.height));
    let fps = "fps=1:start_time=0:round=up";
    let plain = format!("{fps},scale={w}:{h}");
    let mut ways: Vec<(Vec<&str>, String)> = Vec::new();
    if cfg!(target_os = "macos") {
        // Frames stay on the media engine, and only the one kept per second is copied out.
        let pix = if info.ten_bit { "p010le" } else { "nv12" };
        ways.push((
            vec!["-hwaccel", "videotoolbox", "-hwaccel_output_format", "videotoolbox_vld"],
            format!("{fps},hwdownload,format={pix},scale={w}:{h}"),
        ));
    }
    ways.push((vec!["-hwaccel", "auto"], plain.clone()));
    ways.push((vec![], plain));

    let mut why = String::new();
    for (hw, filter) in ways {
        let mut child = command("ffmpeg")
            .args(["-v", "error", "-nostdin", "-noautorotate"])
            .args(hw)
            .arg("-i")
            .arg(path)
            .args(["-map", "0:v:0", "-an", "-sn", "-dn", "-vf", &filter])
            .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("could not start ffmpeg")?;
        let mut err = child.stderr.take().unwrap();
        let errors = std::thread::spawn(move || {
            let mut s = Vec::new();
            let _ = err.read_to_end(&mut s);
            String::from_utf8_lossy(&s).into_owned()
        });
        let mut out = child.stdout.take().unwrap();
        let mut n = 0;
        loop {
            let mut buf = vec![0; (w * h * 3) as usize];
            if out.read_exact(&mut buf).is_err() {
                break;
            }
            let img = RgbImage::from_raw(w, h, buf).unwrap();
            let img = match info.turns {
                1 => imageops::rotate90(&img),
                2 => imageops::rotate180(&img),
                3 => imageops::rotate270(&img),
                _ => img,
            };
            n += 1;
            if !each(n - 1, img) {
                let _ = child.kill();
                break;
            }
        }
        drop(out);
        let _ = child.wait();
        why = errors.join().unwrap_or_default();
        if n > 0 {
            return Ok(n);
        }
    }
    bail!("{}", why.lines().last().unwrap_or("no frames could be read"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iphone_portrait_is_turned_upright() {
        let json = br#"{"streams":[{"width":3840,"height":2160,"pix_fmt":"yuv420p10le",
            "side_data_list":[{},{"rotation":-90}]}],"format":{"duration":"8.5"}}"#;
        let i = parse_probe(json).unwrap();
        assert_eq!((i.turns, i.ten_bit, i.shown_size()), (1, true, (2160, 3840)));
    }

    #[test]
    fn sound_only_files_are_refused() {
        assert!(parse_probe(br#"{"streams":[],"format":{"duration":"3"}}"#).is_err());
    }

    #[test]
    fn hidden_mac_files_are_not_videos() {
        assert!(!is_video(Path::new("/a/._IMG_1.MOV")));
        assert!(is_video(Path::new("/a/IMG_1.MOV")));
        assert!(!is_video(Path::new("/a/IMG_1.jpg")));
    }
}
