// The demo shows what the app itself found: searches.json holds the results it gave for each search.
const $ = id => document.getElementById(id);
const el = (tag, cls) => Object.assign(document.createElement(tag), { className: cls ?? "" });
const clock = s => `${Math.floor(s / 60)}:${String(Math.floor(s) % 60).padStart(2, "0")}`;
const yellow = v => `rgb(255 210 31 / ${(v ** 3).toFixed(3)})`;
const still = (clip, sec) => `clips/${clip}-${sec}.jpg`;
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const searches = await (await fetch("searches.json")).json();
let playing;

function tile(hit) {
  const b = el("button", "hit"), pic = el("span", "pic"), img = el("img");
  const trace = el("span", "trace"), line = el("span"), head = el("i");
  const about = el("span", "about"), name = el("span"), time = el("time"), n = hit.trace.length;
  img.src = still(hit.clip, hit.sec);
  img.alt = "";
  pic.style.aspectRatio = `${hit.w} / ${hit.h}`;
  pic.append(img);
  line.style.backgroundImage = `linear-gradient(90deg, ${hit.trace.map((v, i) => `${yellow(v)} ${i / n * 100}% ${(i + 1) / n * 100}%`)})`;
  trace.append(line, head);
  name.textContent = `${hit.clip}.mp4`;
  about.append(name, time);
  b.append(pic, trace, about);
  b.setAttribute("aria-label", `Play ${hit.clip} from ${clock(hit.sec)}`);
  const at = s => { head.style.left = `${Math.min(100, s / n * 100)}%`; time.textContent = clock(s); };
  at(hit.sec + .5);

  let video;
  b.play = () => {
    if (playing && playing !== b) playing.stop();
    playing = b;
    if (!video) {
      video = Object.assign(el("video"), { muted: true, playsInline: true, src: `clips/${hit.clip}.mp4#t=${hit.sec}`, poster: img.src });
      video.ontimeupdate = () => { if (!video.paused) at(video.currentTime); };
      // Goes round the match, not back to the start of the clip.
      video.onended = () => { video.currentTime = Math.max(0, Math.min(hit.sec, video.duration - 3)); video.play().catch(() => {}); };
      pic.append(video);
    }
    video.play().catch(() => {});
  };
  b.stop = () => video?.pause();
  b.onclick = () => video && !video.paused ? b.stop() : b.play();
  return b;
}

/* Splits the tiles into full-width rows, choosing the split whose rows come closest to one height. */
function rows(hits, tiles) {
  const width = $("hits").clientWidth, gap = width < 800 ? 8 : 14, want = width < 800 ? 170 : 300;
  let best = [Infinity];
  for (let cuts = 0; cuts < 2 ** (hits.length - 1); cuts++) {
    const split = [[]];
    hits.forEach((h, i) => { split.at(-1).push(i); if (cuts >> i & 1) split.push([]); });
    const cost = split.reduce((sum, r) => {
      const h = (width - gap * (r.length - 1)) / r.reduce((a, i) => a + hits[i].w / hits[i].h, 0);
      return sum + Math.log(h / want) ** 2;
    }, 0) / split.length;
    if (cost < best[0]) best = [cost, split];
  }
  $("hits").replaceChildren(...best[1].map(r => {
    const row = el("div", "row");
    row.append(...r.map(i => { tiles[i].style.flex = `${hits[i].w / hits[i].h} 1 0`; return tiles[i]; }));
    return row;
  }));
}

let current;
function show(k) {
  playing?.stop();
  playing = undefined;
  current = [searches[k].hits, searches[k].hits.map(tile)];
  rows(...current);
  [...$("searches").children].forEach((b, i) => b.setAttribute("aria-pressed", i === k));
  if (!calm) current[1][0].play();
}
$("searches").append(...searches.map((s, k) => {
  const b = el("button");
  b.textContent = s.words;
  b.onclick = () => show(k);
  return b;
}));
show(0);
let width = innerWidth;
addEventListener("resize", () => { if (innerWidth !== width) { width = innerWidth; rows(...current); if (playing) playing.play(); } });

const palm = searches.find(s => s.words === "palm tree at sunset").hits[0];
$("strip").append(...palm.trace.map((v, s) => {
  const f = el("div", s === palm.sec ? "best" : ""), img = el("img"), bar = el("b"), t = el("span");
  Object.assign(img, { src: still(palm.clip, s), alt: "", loading: "lazy" });
  bar.style.background = `linear-gradient(${yellow(v)}, ${yellow(v)}), #333`;
  t.textContent = clock(s);
  f.append(img, bar, t);
  return f;
}));

for (const b of document.querySelectorAll(".commands button")) b.onclick = async () => {
  await navigator.clipboard.writeText(b.previousElementSibling.textContent);
  b.textContent = "Copied";
  setTimeout(() => b.textContent = "Copy", 1800);
};
