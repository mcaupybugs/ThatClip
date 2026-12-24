//! Walks the folders and indexes what is new. Three videos are read at once while one thread runs the model.

use crate::{
    model::{self, Vision},
    store::{Store, Video},
    video,
};
use anyhow::Result;
use image::{codecs::jpeg::JpegEncoder, imageops};
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant, UNIX_EPOCH},
};

const READERS: usize = 3;
const BATCH: usize = 8;
const PICTURE_SIDE: u32 = 400;
const WORK: Duration = Duration::from_secs(300);
const REST: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Default, Serialize)]
pub struct Progress {
    pub running: bool,
    pub paused: bool,
    pub resting: bool,
    pub done: usize,
    pub total: usize,
    pub failed: usize,
    pub seconds_left: Option<u64>,
}

#[derive(Default)]
pub struct Control {
    pub paused: AtomicBool,
    pub stop: AtomicBool,
}

struct Job {
    folder: i64,
    path: PathBuf,
    size: i64,
    modified: i64,
}

enum Msg {
    Start(usize, video::Info),
    /// `pixels` is empty when nothing moved since the frame before.
    Frame { job: usize, sec: u32, pixels: Vec<f32>, sharp: f32, jpg: Vec<u8> },
    Done(usize, Option<String>),
}

#[derive(Default)]
struct Part {
    video: Video,
    jpgs: Vec<Vec<u8>>,
}

fn stamp(p: &Path) -> Option<(i64, i64)> {
    let m = p.metadata().ok()?;
    let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((m.len() as i64, t.as_secs() as i64))
}

/// Everything new or changed. Videos that are gone are dropped, unless their whole folder is unreachable.
fn plan(store: &Store, gone: &mut Vec<i64>) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    for f in store.folders()?.into_iter().filter(|f| f.online) {
        let mut known = store.known(f.id)?;
        let mut complete = true;
        for entry in walkdir::WalkDir::new(&f.path).sort_by_file_name() {
            let Ok(entry) = entry else {
                complete = false;
                continue;
            };
            if !video::is_video(entry.path()) || !entry.path().is_file() {
                continue;
            }
            let old = known.remove(&*entry.path().to_string_lossy());
            let Some((size, modified)) = stamp(entry.path()) else { continue };
            if old.is_none_or(|k| k.size != size || k.modified != modified) {
                jobs.push(Job { folder: f.id, path: entry.into_path(), size, modified });
            }
        }
        if complete && Path::new(&f.path).is_dir() {
            for k in known.values() {
                store.remove_video(k.id)?;
                gone.push(k.id);
            }
        }
    }
    Ok(jobs)
}

fn read(i: usize, job: &Job, tx: &mpsc::SyncSender<Msg>, ctl: &Control) {
    let result = video::probe(&job.path).and_then(|info| {
        let _ = tx.send(Msg::Start(i, info.clone()));
        let mut last = Vec::new();
        video::frames(&job.path, &info, |sec, img| {
            while ctl.paused.load(Relaxed) && !ctl.stop.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(200));
            }
            if ctl.stop.load(Relaxed) {
                return false;
            }
            let now = model::glance(&img);
            let same = model::unchanged(&last, &now);
            if !same {
                last = now;
            }
            let (w, h) = img.dimensions();
            let k = PICTURE_SIDE as f32 / w.max(h) as f32;
            let small = imageops::resize(&img, (w as f32 * k) as u32, (h as f32 * k) as u32, imageops::FilterType::Triangle);
            let mut jpg = Vec::new();
            let _ = JpegEncoder::new_with_quality(&mut jpg, 78).encode_image(&small);
            let pixels = if same { Vec::new() } else { model::pixels(&model::as_photo(&img)) };
            tx.send(Msg::Frame { job: i, sec, pixels, sharp: model::sharpness(&img), jpg }).is_ok()
        })
    });
    let _ = tx.send(Msg::Done(i, result.err().map(|e| e.to_string())));
}

/// Runs until everything is indexed or `ctl.stop` is set.
/// `ready` gets each finished video, `gone` the ones that no longer exist.
pub fn run(
    db: &Path,
    model: &Path,
    breaks: bool,
    ctl: &Control,
    mut report: impl FnMut(Progress),
    mut ready: impl FnMut(Video),
    mut gone: impl FnMut(Vec<i64>),
) -> Result<()> {
    let mut store = Store::open(db)?;
    let mut missing = Vec::new();
    let jobs = plan(&store, &mut missing)?;
    if !missing.is_empty() {
        gone(missing);
    }
    let mut p = Progress { running: true, total: jobs.len(), ..Default::default() };
    if jobs.is_empty() {
        report(Progress::default());
        return Ok(());
    }
    report(p.clone());
    let vision = Vision::load(model)?;
    let queue = Mutex::new((0..jobs.len()).collect::<VecDeque<_>>());
    let (tx, rx) = mpsc::sync_channel::<Msg>(48);

    std::thread::scope(|scope| -> Result<()> {
        for _ in 0..READERS {
            let (tx, queue, jobs) = (tx.clone(), &queue, &jobs);
            scope.spawn(move || {
                while !ctl.stop.load(Relaxed) {
                    let Some(i) = queue.lock().unwrap().pop_front() else { break };
                    read(i, &jobs[i], &tx, ctl);
                }
            });
        }
        drop(tx);

        let result = (|| -> Result<()> {
            let mut parts: std::collections::HashMap<usize, Part> = Default::default();
            let mut waiting: Vec<(usize, usize, Vec<f32>)> = Vec::new(); // job, frame number, pixels
            let mut busy = Duration::ZERO;
            let mut mark = Instant::now();
            let mut since_rest = Instant::now();
            let flush = |waiting: &mut Vec<(usize, usize, Vec<f32>)>, parts: &mut std::collections::HashMap<usize, Part>| -> Result<()> {
                if waiting.is_empty() {
                    return Ok(());
                }
                let px: Vec<f32> = waiting.iter_mut().flat_map(|w| std::mem::take(&mut w.2)).collect();
                for ((job, n, _), v) in waiting.drain(..).zip(vision.embed(px)?) {
                    if let Some(part) = parts.get_mut(&job) {
                        part.video.vecs[n * model::DIM..(n + 1) * model::DIM].copy_from_slice(&v);
                    }
                }
                Ok(())
            };
            for msg in &rx {
                match msg {
                    Msg::Start(i, info) => {
                        let (width, height) = info.shown_size();
                        let video = Video {
                            folder: jobs[i].folder,
                            path: jobs[i].path.to_string_lossy().into_owned(),
                            duration: info.duration,
                            width,
                            height,
                            ..Default::default()
                        };
                        parts.insert(i, Part { video, ..Default::default() });
                    }
                    Msg::Frame { job, sec, pixels, sharp, jpg } => {
                        let Some(part) = parts.get_mut(&job) else { continue };
                        let n = part.video.secs.len();
                        part.video.secs.push(sec);
                        part.video.sharp.push(sharp);
                        part.jpgs.push(jpg);
                        // NaN marks "same as the frame before", filled in when the video is finished.
                        part.video.vecs.resize((n + 1) * model::DIM, f32::NAN);
                        if !pixels.is_empty() {
                            waiting.push((job, n, pixels));
                        }
                        if waiting.len() >= BATCH {
                            flush(&mut waiting, &mut parts)?;
                        }
                    }
                    Msg::Done(i, error) => {
                        flush(&mut waiting, &mut parts)?;
                        let job = &jobs[i];
                        let mut part = parts.remove(&i).unwrap_or_default();
                        if ctl.stop.load(Relaxed) {
                            continue; // may be cut short, so do it again next time
                        }
                        if error.is_some() {
                            p.failed += 1;
                            if !job.path.exists() {
                                continue; // drive unplugged, not a bad file
                            }
                            part.video.folder = job.folder;
                            part.video.path = job.path.to_string_lossy().into_owned();
                        }
                        let v = &mut part.video;
                        for k in 1..v.secs.len() {
                            if v.vecs[k * model::DIM].is_nan() {
                                v.vecs.copy_within((k - 1) * model::DIM..k * model::DIM, k * model::DIM);
                            }
                        }
                        store.save(v, job.size, job.modified, &part.jpgs, error.as_deref())?;
                        if error.is_none() {
                            ready(part.video);
                        }
                        p.done += 1;
                        busy += mark.elapsed();
                        mark = Instant::now();
                        p.seconds_left = (p.done >= 6).then(|| {
                            let left = busy.as_secs_f64() / p.done as f64 * (p.total - p.done) as f64;
                            let rests = if breaks { (left / WORK.as_secs_f64()).floor() * REST.as_secs_f64() } else { 0.0 };
                            (left + rests) as u64
                        });
                        report(p.clone());
                        if breaks && since_rest.elapsed() > WORK && p.done < p.total {
                            p.resting = true;
                            report(p.clone());
                            let t = Instant::now();
                            while t.elapsed() < REST && !ctl.stop.load(Relaxed) {
                                std::thread::sleep(Duration::from_millis(200));
                            }
                            p.resting = false;
                            since_rest = Instant::now();
                            mark = Instant::now();
                            report(p.clone());
                        }
                    }
                }
                if ctl.paused.load(Relaxed) && !ctl.stop.load(Relaxed) {
                    p.paused = true;
                    report(p.clone());
                    while ctl.paused.load(Relaxed) && !ctl.stop.load(Relaxed) {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                    p.paused = false;
                    mark = Instant::now();
                    since_rest = Instant::now();
                    report(p.clone());
                }
            }
            Ok(())
        })();
        if result.is_err() {
            ctl.stop.store(true, Relaxed);
        }
        drop(rx); // lets any reader still waiting to send give up
        result
    })?;
    p.running = false;
    report(p);
    Ok(())
}
