# ThatClip

Find a moment in your videos by describing it.

Choose a folder, type what you remember ("a man working on a laptop at the beach"), and ThatClip shows the five closest moments. Click one to play the video from that second.

ThatClip runs on your computer. It downloads its search model once (1.7 GB) and makes no other connections. It reads your videos and never changes them.

## What you need

- macOS 13 or later, Windows 10 or later, or Linux with WebKitGTK 4.1 (Ubuntu 22.04 or later)
- `ffmpeg` and `ffprobe`
  - macOS: `brew install ffmpeg`
  - Windows: `winget install ffmpeg`
  - Linux: the `.deb` installs it for you; otherwise use your package manager

## How it works

1. ffmpeg takes one frame from every second of video.
2. A vision model (CLIP ViT-L/14) turns each frame into 768 numbers. These, and a small picture of each frame, are kept in one SQLite file. Your footage stays where it is.
3. Your words go through the same model, and the frames whose numbers are closest come first. Blurred frames are left out.

On an M2 Mac mini it gets through 6 to 7 frames a second, so an hour of footage takes about 10 minutes. It runs on the graphics chip on Macs and on the processor on Windows and Linux, where it is slower. If you have an NVIDIA card and the CUDA toolkit, build with `--features cuda`.

## What it can't do

- It doesn't search speech.
- It always shows its closest matches, even when nothing fits.
- It sees single frames, so it can't tell opening a door from closing it.

## Build it

Install Rust and Node, then:

```
cargo test --release
npx @tauri-apps/cli@2 build --bundles app     # macOS
npx @tauri-apps/cli@2 build --bundles nsis    # Windows
npx @tauri-apps/cli@2 build --bundles deb     # Linux
```

On Ubuntu, first install `libwebkit2gtk-4.1-dev librsvg2-dev`.

The apps are not signed with a paid certificate, so macOS and Windows warn you the first time you open one.
