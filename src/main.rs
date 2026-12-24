#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    time::Instant,
};
use tauri::{AppHandle, Emitter, Manager, State, http};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use thatclip::{
    fetch,
    index::{self, Control, Progress},
    model::Text,
    search::{self, Hit},
    serve::Server,
    store::{Folder, Store, Video},
    video,
};

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    /// Use a model file that is already on this computer.
    model: Option<PathBuf>,
    cooling_breaks: bool,
}

struct App {
    dir: PathBuf,
    settings: Mutex<Settings>,
    store: Mutex<Store>,
    pictures: Mutex<Store>,
    videos: RwLock<Vec<Video>>,
    text: Mutex<Option<Text>>,
    control: Control,
    kick: Mutex<mpsc::Sender<()>>,
    progress: Mutex<Progress>,
    problem: Mutex<Option<String>>,
    downloading: AtomicBool,
    downloaded: Mutex<Option<u64>>,
    /// Only on Linux, where the window can't play files directly.
    server: Option<Server>,
}

type Shared = Arc<App>;
type Answer<T> = Result<T, String>;

fn say(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl App {
    fn db(&self) -> PathBuf {
        self.dir.join("index.db")
    }

    fn model(&self) -> PathBuf {
        let chosen = self.settings.lock().unwrap().model.clone();
        chosen.filter(|p| p.is_file()).unwrap_or_else(|| self.dir.join("models/clip-vit-l14.safetensors"))
    }

    /// Looks for new videos, restarting if that is already happening.
    fn look_again(&self) {
        self.control.stop.store(true, Relaxed);
        self.control.paused.store(false, Relaxed);
        let _ = self.kick.lock().unwrap().send(());
    }
}

#[derive(Serialize)]
struct Status {
    os: &'static str,
    folders: Vec<Folder>,
    videos: usize,
    seconds: f64,
    progress: Progress,
    model_ready: bool,
    model_size: u64,
    downloaded: Option<u64>,
    ffmpeg: bool,
    cooling_breaks: bool,
    problem: Option<String>,
}

#[tauri::command(async)]
fn status(app: State<Shared>) -> Answer<Status> {
    let folders = app.store.lock().unwrap().folders().map_err(say)?;
    let videos = app.videos.read().unwrap();
    let mut progress = app.progress.lock().unwrap().clone();
    // The button answers at once, even while the model is still loading.
    progress.paused = progress.running && app.control.paused.load(Relaxed);
    Ok(Status {
        os: std::env::consts::OS,
        folders,
        videos: videos.len(),
        seconds: videos.iter().map(|v| v.duration).sum(),
        progress,
        model_ready: app.model().is_file(),
        model_size: fetch::SIZE,
        downloaded: *app.downloaded.lock().unwrap(),
        ffmpeg: video::ffmpeg_ready(),
        cooling_breaks: app.settings.lock().unwrap().cooling_breaks,
        problem: app.problem.lock().unwrap().clone(),
    })
}

#[tauri::command(async)]
fn add_folder(handle: AppHandle, app: State<Shared>) -> Answer<bool> {
    let Some(p) = handle.dialog().file().blocking_pick_folder() else { return Ok(false) };
    let p = p.into_path().map_err(say)?;
    if !app.store.lock().unwrap().add_folder(&p.to_string_lossy()).map_err(say)? {
        return Err("That folder is already included.".into());
    }
    app.look_again();
    Ok(true)
}

#[tauri::command(async)]
fn remove_folder(app: State<Shared>, id: i64) -> Answer<()> {
    app.control.stop.store(true, Relaxed);
    app.store.lock().unwrap().remove_folder(id).map_err(say)?;
    app.videos.write().unwrap().retain(|v| v.folder != id);
    app.look_again();
    Ok(())
}

#[tauri::command(async)]
fn pause(handle: AppHandle, app: State<Shared>, on: bool) {
    app.control.paused.store(on, Relaxed);
    let _ = handle.emit("changed", ());
}

#[tauri::command(async)]
fn look_again(app: State<Shared>) {
    app.look_again();
}

#[tauri::command(async)]
fn set_cooling_breaks(app: State<Shared>, on: bool) -> Answer<()> {
    let mut s = app.settings.lock().unwrap();
    s.cooling_breaks = on;
    fs::write(app.dir.join("settings.json"), serde_json::to_vec_pretty(&*s).map_err(say)?).map_err(say)
}

#[tauri::command(async)]
fn find(app: State<Shared>, words: String, limit: usize) -> Answer<Vec<Hit>> {
    let query = {
        let mut text = app.text.lock().unwrap();
        if text.is_none() {
            *text = Some(Text::load(&app.model()).map_err(say)?);
        }
        text.as_ref().unwrap().embed(&words).map_err(say)?
    };
    Ok(search::search(&app.videos.read().unwrap(), &query, limit))
}

/// The newest videos, shown before anything is typed. Each gets its sharpest frame.
#[tauri::command(async)]
fn browse(app: State<Shared>, limit: usize) -> Vec<Hit> {
    let videos = app.videos.read().unwrap();
    videos
        .iter()
        .rev()
        .filter_map(|v| {
            let best = (0..v.secs.len()).max_by(|&a, &b| v.sharp[a].total_cmp(&v.sharp[b]))?;
            Some(Hit {
                video: v.id,
                sec: v.secs[best],
                score: 0.0,
                path: v.path.clone(),
                name: Path::new(&v.path).file_name()?.to_string_lossy().into_owned(),
                duration: v.duration,
                width: v.width,
                height: v.height,
                secs: v.secs.clone(),
                trace: Vec::new(),
            })
        })
        .take(limit)
        .collect()
}

/// The window can only play videos that were opened through here, and only ones in the index.
#[tauri::command(async)]
fn unlock(handle: AppHandle, app: State<Shared>, video: i64) -> Answer<String> {
    let path = app.videos.read().unwrap().iter().find(|v| v.id == video).map(|v| v.path.clone());
    let file = PathBuf::from(path.ok_or("This video is no longer in the index.")?).canonicalize().map_err(say)?;
    if let Some(server) = &app.server {
        return Ok(server.address(&file));
    }
    handle.asset_protocol_scope().allow_file(&file).map_err(say)?;
    Ok(file.to_string_lossy().into_owned())
}

#[tauri::command(async)]
fn show_file(handle: AppHandle, path: String) -> Answer<()> {
    on_disk(&path)?;
    handle.opener().reveal_item_in_dir(&path).map_err(say)
}

#[tauri::command(async)]
fn open_file(handle: AppHandle, path: String) -> Answer<()> {
    on_disk(&path)?;
    handle.opener().open_path(&path, None::<&str>).map_err(say)
}

#[tauri::command(async)]
fn on_disk(path: &str) -> Answer<()> {
    if Path::new(path).exists() { Ok(()) } else { Err("This video can't be reached. Is its drive connected?".into()) }
}

#[tauri::command(async)]
fn download_model(handle: AppHandle, app: State<Shared>) -> Answer<()> {
    if app.downloading.swap(true, Relaxed) {
        return Ok(());
    }
    *app.problem.lock().unwrap() = None;
    let mut last = Instant::now();
    let done = fetch::model(&app.dir.join("models/clip-vit-l14.safetensors"), |n| {
        *app.downloaded.lock().unwrap() = Some(n);
        if last.elapsed().as_millis() > 300 {
            last = Instant::now();
            let _ = handle.emit("changed", ());
        }
    });
    app.downloading.store(false, Relaxed);
    *app.downloaded.lock().unwrap() = None;
    match done {
        Ok(()) => app.look_again(),
        Err(e) => *app.problem.lock().unwrap() = Some(format!("The model could not be downloaded: {e}. Try again to continue where it stopped.")),
    }
    let _ = handle.emit("changed", ());
    Ok(())
}

/// Waits for a reason to look at the folders, then indexes whatever is new.
fn indexer(handle: AppHandle, app: Shared, wake: mpsc::Receiver<()>) {
    while wake.recv().is_ok() {
        while wake.try_recv().is_ok() {}
        app.control.stop.store(false, Relaxed);
        if !app.model().is_file() || !video::ffmpeg_ready() {
            let _ = handle.emit("changed", ());
            continue;
        }
        *app.problem.lock().unwrap() = None;
        let breaks = app.settings.lock().unwrap().cooling_breaks;
        let result = index::run(
            &app.db(),
            &app.model(),
            breaks,
            &app.control,
            |p| {
                *app.progress.lock().unwrap() = p;
                let _ = handle.emit("changed", ());
            },
            |v| {
                let mut all = app.videos.write().unwrap();
                all.retain(|o| o.path != v.path);
                all.push(v);
            },
            |ids| app.videos.write().unwrap().retain(|v| !ids.contains(&v.id)),
        );
        *app.progress.lock().unwrap() = Progress::default();
        if let Err(e) = result
            && !app.control.stop.load(Relaxed)
        {
            *app.problem.lock().unwrap() = Some(format!("Indexing stopped: {e}"));
        }
        let _ = handle.emit("changed", ());
    }
}

/// Stored frames, at frame://localhost/<video>/<second>.
fn frame(app: &App, path: &str) -> Option<Vec<u8>> {
    let (v, s) = path.trim_start_matches('/').split_once('/')?;
    app.pictures.lock().unwrap().picture(v.parse().ok()?, s.parse().ok()?).ok()?
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("frame", |ctx, request, responder| {
            let app = ctx.app_handle().state::<Shared>().inner().clone();
            std::thread::spawn(move || {
                let jpg = frame(&app, request.uri().path());
                let answer = http::Response::builder()
                    .status(if jpg.is_some() { 200 } else { 404 })
                    .header("Content-Type", "image/jpeg")
                    .header("Cache-Control", "max-age=31536000, immutable")
                    .body(jpg.unwrap_or_default())
                    .unwrap();
                responder.respond(answer);
            });
        })
        .setup(|tauri| {
            let dir = std::env::var_os("THATCLIP_DATA").map(PathBuf::from).map_or_else(|| tauri.path().app_local_data_dir(), Ok)?;
            fs::create_dir_all(&dir)?;
            let settings = fs::read(dir.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            let store = Store::open(&dir.join("index.db"))?;
            let (kick, wake) = mpsc::channel();
            let app = Arc::new(App {
                videos: RwLock::new(store.load()?),
                pictures: Mutex::new(Store::open(&dir.join("index.db"))?),
                store: Mutex::new(store),
                settings: Mutex::new(settings),
                text: Mutex::new(None),
                control: Control::default(),
                kick: Mutex::new(kick),
                progress: Mutex::default(),
                problem: Mutex::default(),
                downloading: AtomicBool::new(false),
                downloaded: Mutex::default(),
                server: if cfg!(target_os = "linux") { Some(Server::start()?) } else { None },
                dir,
            });
            tauri.manage(app.clone());
            app.look_again();
            let handle = tauri.handle().clone();
            std::thread::spawn({
                let app = app.clone();
                move || indexer(handle, app, wake)
            });
            // Loading the text model takes a moment, so have it ready before the first search.
            std::thread::spawn(move || {
                let mut text = app.text.lock().unwrap();
                if app.model().is_file() && text.is_none() {
                    *text = Text::load(&app.model()).ok().inspect(|t| drop(t.embed("warm up")));
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            status, add_folder, remove_folder, pause, look_again, set_cooling_breaks, find, browse, unlock, show_file, open_file,
            on_disk, download_model
        ])
        .run(tauri::generate_context!())
        .expect("ThatClip could not start");
}
