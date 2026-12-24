const { invoke, convertFileSrc } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = id => document.getElementById(id);

const FIRST = 5, MORE = 30, GAP = 14;
const fileManager = { macos: "Show in Finder", windows: "Show in Explorer" };
const ffmpegHelp = {
  macos: "ThatClip needs ffmpeg to read videos. In Terminal, run: brew install ffmpeg",
  windows: "ThatClip needs ffmpeg to read videos. In a terminal, run: winget install ffmpeg",
  linux: "ThatClip needs ffmpeg to read videos. Install the ffmpeg package from your system.",
};

let state, clips = [], limit = FIRST, open = -1, asked = 0, shownVideos = -1, drawnWords = null;

const frameUrl = (video, sec) =>
  (state.os === "windows" ? "http://frame.localhost/" : "frame://localhost/") + video + "/" + sec;
const clock = s => {
  s = Math.floor(s);
  const h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, two = n => String(n).padStart(2, "0");
  return h ? `${h}:${two(m)}:${two(s % 60)}` : `${m}:${two(s % 60)}`;
};
const count = (n, word) => `${n.toLocaleString()} ${word}${n === 1 ? "" : "s"}`;
const about = s => s < 90 ? "about a minute" : s < 5400 ? `about ${Math.round(s / 60)} minutes` : `about ${Math.round(s / 3600)} hours`;
const el = (tag, cls) => Object.assign(document.createElement(tag), { className: cls ?? "" });

/* The trace: one piece per second of video, brighter where it matches the words better. */
function trace(clip) {
  const box = el("span", "trace"), strip = el("span"), head = el("i"), n = clip.secs.length;
  const stops = clip.trace.map((v, i) => {
    const c = `rgb(255 210 31 / ${(v ** 3).toFixed(3)})`;
    return `${c} ${(i / n * 100).toFixed(2)}% ${((i + 1) / n * 100).toFixed(2)}%`;
  });
  strip.style.backgroundImage = `linear-gradient(90deg, ${stops.join()})`;
  box.append(strip, head);
  box.point = sec => head.style.left = Math.min(100, (sec + .5) / n * 100) + "%";
  box.point(clip.sec);
  return box;
}

function tile(clip, i) {
  const b = el("button", "clip"), img = el("img"), line = el("span", "about"), name = el("span"), time = el("time");
  img.src = frameUrl(clip.video, clip.sec);
  img.loading = "lazy";
  img.alt = "";
  name.textContent = clip.name;
  b.title = clip.path;
  const strip = clip.trace.length ? trace(clip) : null;
  const rest = strip ? clock(clip.sec) : clock(clip.duration);
  time.textContent = rest;
  line.append(name, time);
  b.append(img, ...(strip ? [strip] : []), line);
  b.setAttribute("aria-label", strip ? `${clip.name}, at ${rest}` : clip.name);
  let shown = clip.sec;
  const show = sec => {
    if (sec === shown) return;
    shown = sec;
    img.src = frameUrl(clip.video, sec);
    strip?.point(sec);
  };
  b.onpointermove = e => {
    const r = b.getBoundingClientRect();
    const k = Math.max(0, Math.min(.999, (e.clientX - r.left) / r.width));
    show(clip.secs[Math.floor(k * clip.secs.length)]);
    time.textContent = clock(shown);
  };
  b.onpointerleave = () => { show(clip.sec); time.textContent = rest; };
  b.onclick = e => view(i, e.detail ? shown : clip.sec);
  return b;
}

/* Rows of equal height that fill the width, so tall and wide videos sit together uncropped. */
/* Split the tiles into full-width rows, in order, with every row as close to the wanted height as it can be. */
function layout() {
  const width = $("grid").clientWidth, tiles = [...$("grid").children], n = tiles.length;
  if (!width || !n) return;
  const wanted = n <= FIRST ? 270 : 210;
  const shape = clips.map(c => Math.max(.4, Math.min(3, c.width / c.height || 1)));
  const best = [{ cost: 0 }];
  for (let end = 1; end <= n; end++) {
    best[end] = { cost: Infinity };
    for (let start = end - 1, sum = 0; start >= 0; start--) {
      sum += shape[start];
      const full = (width - GAP * (end - start - 1) - 1) / sum;
      const height = Math.min(full, wanted * 1.6);
      const cost = best[start].cost + (height - wanted) ** 2 + (full - height) ** 2 / 4;
      if (cost < best[end].cost) best[end] = { cost, start, height };
      if (full < wanted / 3) break;
    }
  }
  for (let end = n; end > 0; end = best[end].start) {
    for (let i = best[end].start; i < end; i++) {
      tiles[i].style.width = Math.floor(best[end].height * shape[i] * 100) / 100 + "px";
      tiles[i].firstChild.style.height = best[end].height + "px";
    }
  }
}

function draw(list) {
  clips = list;
  $("grid").replaceChildren(...clips.map(tile));
  layout();
}

async function refresh() {
  const words = $("words").value.trim(), turn = ++asked;
  const canSearch = state.model_ready && state.videos > 0;
  let list = [], note = "";
  if (words && canSearch) {
    try { list = await invoke("find", { words, limit }); }
    catch (e) { note = `The search failed: ${e}`; }
    if (list.length) note = "These are the closest matches, even when nothing fits well. If none is right, describe what you would see in the picture.";
  } else if (state.videos) {
    list = await invoke("browse", { limit: 120 });
  } else if (state.progress.running) {
    note = "Your videos appear here as they are indexed. You can search as soon as the first one is in.";
  }
  if (turn !== asked) return;
  shownVideos = state.videos;
  draw(list);
  if (words !== drawnWords) $("page").scrollTop = 0;
  drawnWords = words;
  $("note").textContent = note;
  $("note").hidden = !note;
  $("more").hidden = !(words && list.length === FIRST && state.videos > FIRST);
}

/* Everything around the results */
async function update() {
  state = await invoke("status");
  document.documentElement.className = state.os;
  const none = !state.folders.length, p = state.progress;
  $("welcome").hidden = !none;
  $("first-download").hidden = state.model_ready;
  $("open-folders").hidden = none;
  // No search box until there is something to search.
  const box = $("words"), searchable = state.model_ready && state.videos > 0;
  if (box.disabled === searchable) {
    box.disabled = !searchable;
    if (searchable && !document.querySelector("dialog[open]")) box.focus();
  }

  let text = "", part = null, button = null;
  if (!state.ffmpeg) {
    text = ffmpegHelp[state.os] ?? ffmpegHelp.linux;
    button = ["Try again", () => invoke("look_again")];
  } else if (state.downloaded !== null) {
    part = state.downloaded / state.model_size;
    text = `Downloading the search model, ${(state.downloaded / 1e9).toFixed(1)} of ${(state.model_size / 1e9).toFixed(1)} GB`;
  } else if (!state.model_ready && !none) {
    text = state.problem ?? "ThatClip needs its search model once, a 1.7 GB download.";
    button = ["Download", () => invoke("download_model")];
  } else if (state.problem) {
    text = state.problem;
    button = ["Try again", () => invoke("look_again")];
  } else if (p.running) {
    part = p.done / p.total;
    text = `Indexed ${p.done.toLocaleString()} of ${count(p.total, "new video")}`;
    if (p.paused) text += ", paused";
    else if (p.resting) text += ", resting so the computer stays cool";
    else if (p.seconds_left !== null) text += `, ${about(p.seconds_left)} left`;
    button = p.paused ? ["Continue", () => invoke("pause", { on: false })] : ["Pause", () => invoke("pause", { on: true })];
  }
  $("bar").hidden = !text;
  $("bar-text").textContent = text;
  $("bar-progress").hidden = part === null;
  if (part !== null) $("bar-progress").value = part;
  $("bar-button").hidden = !button;
  if (button) { $("bar-button").textContent = button[0]; $("bar-button").onclick = button[1]; }

  $("breaks").checked = state.cooling_breaks;
  $("folder-list").replaceChildren(...state.folders.map(f => {
    const li = el("li"), box = el("div"), name = el("b"), info = el("small"), remove = el("button", "plain");
    name.textContent = f.path;
    name.title = f.path;
    info.textContent = !f.online ? "Not connected" : count(f.videos, "video") + (f.failed ? `, ${f.failed} couldn't be read` : "");
    remove.textContent = "Remove";
    remove.onclick = async () => { await invoke("remove_folder", { id: f.id }); await update(); refresh(); };
    box.append(name, info);
    li.append(box, remove);
    return li;
  }));

  // New videos appear while indexing, but never under the pointer in the middle of a search.
  const fresh = state.videos !== shownVideos;
  if (fresh && (!clips.length || !p.running || (!$("words").value.trim() && state.videos < 40))) refresh();
}

async function addFolder() {
  $("folder-problem").hidden = true;
  try { await invoke("add_folder"); }
  catch (e) { $("folder-problem").textContent = e; $("folder-problem").hidden = false; }
  update();
}

/* Watching one video */
let bigTrace;
async function view(i, sec) {
  open = i;
  const clip = clips[i], video = $("video");
  $("viewer-name").textContent = clip.name;
  $("viewer-folder").textContent = clip.path.slice(0, -clip.name.length - 1);
  $("viewer-show").textContent = fileManager[state.os] ?? "Show in folder";
  $("viewer-problem").hidden = $("viewer-open").hidden = $("still").hidden = true;
  video.hidden = false;
  bigTrace = clip.trace.length ? trace(clip) : null;
  $("viewer-trace").replaceChildren(...(bigTrace ? [bigTrace] : []));
  bigTrace?.point(sec);
  if (bigTrace) bigTrace.onclick = e => {
    const r = bigTrace.getBoundingClientRect();
    video.currentTime = (e.clientX - r.left) / r.width * clip.secs.length;
  };
  video.onerror = () => {
    if (open !== i) return;
    video.hidden = true;
    $("still").src = frameUrl(clip.video, sec);
    $("still").hidden = $("viewer-problem").hidden = $("viewer-open").hidden = false;
    invoke("on_disk", { path: clip.path }).then(
      () => $("viewer-problem").textContent = `This kind of video can't play here. The moment is at ${clock(sec)}.`,
      e => { $("viewer-problem").textContent = e; $("viewer-open").hidden = true; });
  };
  video.ontimeupdate = () => bigTrace?.point(video.currentTime);
  if (!$("viewer").open) $("viewer").showModal();
  let file;
  try { file = await invoke("unlock", { video: clip.video }); }
  catch { return video.onerror(); }
  if (open !== i) return;
  video.poster = frameUrl(clip.video, sec);
  video.src = (file.startsWith("http://127.0.0.1:") ? file : convertFileSrc(file)) + "#t=" + sec;
  video.play().catch(() => {});
}
function closeViewer() { $("viewer").close(); }
$("viewer").onclose = () => {
  const video = $("video");
  video.onerror = null;
  video.pause();
  video.removeAttribute("src");
  video.load();
  $("grid").children[open]?.focus({ preventScroll: false });
  open = -1;
};
const act = name => () => invoke(name, { path: clips[open].path }).catch(e => {
  $("viewer-problem").textContent = e;
  $("viewer-problem").hidden = false;
});
$("viewer-show").onclick = act("show_file");
$("viewer-open").onclick = act("open_file");
$("viewer-close").onclick = closeViewer;

$("first-folder").onclick = $("add-folder").onclick = addFolder;
$("open-folders").onclick = () => $("folders").showModal();
$("close-folders").onclick = () => $("folders").close();
$("rescan").onclick = () => { invoke("look_again"); $("folders").close(); };
$("breaks").onchange = e => invoke("set_cooling_breaks", { on: e.target.checked });
$("more").onclick = () => { limit = MORE; refresh(); };

let timer;
$("words").oninput = () => { clearTimeout(timer); limit = FIRST; timer = setTimeout(refresh, 140); };

addEventListener("keydown", e => {
  if ((e.metaKey || e.ctrlKey) && e.key === "f") { e.preventDefault(); $("words").focus(); $("words").select(); return; }
  if ($("folders").open) return;
  if ($("viewer").open) {
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (step && clips[open + step]) { e.preventDefault(); view(open + step, clips[open + step].sec); }
    return;
  }
  const tiles = [...$("grid").children], here = tiles.indexOf(document.activeElement);
  const go = i => { e.preventDefault(); tiles[i]?.focus(); };
  if (document.activeElement === $("words")) {
    if (e.key === "ArrowDown") go(0);
    if (e.key === "Enter" && tiles.length && $("words").value.trim()) go(0);
    if (e.key === "Escape" && $("words").value) { $("words").value = ""; refresh(); }
  } else if (here >= 0) {
    if (e.key === "ArrowRight") go(Math.min(here + 1, tiles.length - 1));
    if (e.key === "ArrowLeft") go(Math.max(here - 1, 0));
    const top = tiles[here].offsetTop, x = tiles[here].offsetLeft + tiles[here].offsetWidth / 2;
    const near = list => list.sort((a, b) => Math.abs(a.offsetLeft + a.offsetWidth / 2 - x) - Math.abs(b.offsetLeft + b.offsetWidth / 2 - x))[0];
    if (e.key === "ArrowDown") {
      const next = tiles.find(t => t.offsetTop > top);
      if (next) go(tiles.indexOf(near(tiles.filter(t => t.offsetTop === next.offsetTop))));
    }
    if (e.key === "ArrowUp") {
      const prev = tiles.findLast(t => t.offsetTop < top);
      if (prev) go(tiles.indexOf(near(tiles.filter(t => t.offsetTop === prev.offsetTop))));
      else { e.preventDefault(); $("words").focus(); }
    }
    if (e.key === "Escape" || (e.key.length === 1 && e.key !== " " && !e.metaKey && !e.ctrlKey && !e.altKey)) $("words").focus();
  }
});
let laid = 0;
new ResizeObserver(() => { const w = $("grid").clientWidth; if (w !== laid) { laid = w; layout(); } }).observe($("grid"));

let queued = false;
listen("changed", () => {
  if (queued) return;
  queued = true;
  setTimeout(() => { queued = false; update(); }, 250);
});
await update();
$("words").focus();
