# How ThatClip works

A Rust program with a small web page as its window, held together by [Tauri](https://tauri.app). There is no server and no build step for the page.

```
folder ──> ffmpeg ──> one frame a second ──> CLIP (pictures) ──> index.db
                                                                    │
words  ──────────────────────────────────> CLIP (sentences) ──> compare ──> five moments
```

## Indexing

1. `index.rs` walks the folders and compares each video's size and date with the index. Only new and changed videos are read. If a drive is unplugged, its videos stay in the index.
2. `video.rs` asks ffmpeg for one frame per second, 512 pixels on the long side. On a Mac the graphics chip does the decoding. Three videos are read at once.
3. `model.rs` turns each frame into 768 numbers with the picture half of CLIP ViT-L/14. When nothing has moved since the last frame, it reuses the previous numbers.
4. Each frame also gets a sharpness score. Smears and blank walls match almost any words, so they are kept but never chosen as the best moment.
5. `store.rs` writes the numbers and a small JPEG of each frame to one SQLite file. The videos themselves are never written to.

By default it rests for 2 minutes after every 5 minutes of work.

## Searching

`search.rs` turns the words into 768 numbers with the sentence half of CLIP and multiplies them with every frame in memory. There is no search index, because plain arithmetic is quick enough. Each video is represented by its best frame, and the best five are shown.

The yellow line under a match has one piece per second. Its brightness runs from the lower quarter of all scores (dark) to the best score of this search (bright).

## The window

`ui/` is plain HTML, CSS and JavaScript. `main.rs` offers it a few commands, plus `frame://` for the stored pictures. The window can only play a video after asking `unlock` for it, and `unlock` only allows videos that are in the index. On Linux the web view won't play files that way, so `serve.rs` hands them over from a small server that only this computer can reach, at an address that can't be guessed.

## The model

`fetch.rs` downloads the model once from Hugging Face, resumes if it is interrupted, and checks the finished file against a fixed SHA-256 before using it. It runs through [candle](https://github.com/huggingface/candle): Metal on Macs, the processor elsewhere, or CUDA if built with that feature.

## Trying things without the window

```bash
cargo build --release --example thatclip-cli
cli=target/release/examples/thatclip-cli
$cli fetch model.safetensors
$cli index data model.safetensors ~/Videos
$cli search data model.safetensors "palm tree at sunset"
```

`THATCLIP_DATA` makes the app use another data folder.

## Releases

Pushing a `v*` tag builds all three systems. Each build runs the unit tests, downloads the model, indexes a generated video, checks two searches, installs the package with the install script and opens the app. If they all pass, the packages and their checksums become a GitHub release.

The website is in `docs/`. Its searches are results the app gave for 28 clips, saved with `thatclip-cli json`.
