# ThatClip

Find a moment in your videos by describing it.

[![ThatClip showing five matches for "stone arch over turquoise water"](docs/demo.jpg)](https://mcaupybugs.github.io/ThatClip/)

Choose a folder and type what you remember, such as "palm tree at sunset". ThatClip shows the five closest moments, and a click plays the video from that second. It is free, it runs on Mac, Windows and Linux, and your footage never leaves your computer.

**[Try some searches on the website](https://mcaupybugs.github.io/ThatClip/)**

## Install

**Mac** (Apple chip, macOS 13 or later) and **Linux** (64-bit, Ubuntu 22.04 or later, or similar):

```bash
curl -fsSL https://raw.githubusercontent.com/mcaupybugs/ThatClip/main/install.sh | bash
```

**Windows** (10 or later), in PowerShell:

```powershell
irm https://raw.githubusercontent.com/mcaupybugs/ThatClip/main/install.ps1 | iex
```

When it first opens, ThatClip downloads its search model (1.7 GB). Run the same command again to update.

ThatClip reads videos with [ffmpeg](https://ffmpeg.org). The installer adds it on Windows, and on a Mac that has [Homebrew](https://brew.sh). Anywhere else it tells you what to run.

On Linux, playing most videos inside the app also needs your system's GStreamer codecs (`gstreamer1.0-libav` and `gstreamer1.0-plugins-good` on Ubuntu). Without them, ThatClip still finds the moment and opens the video in your usual player.

### Why a script?

Signing an app so that it opens without a warning costs money every year, and ThatClip is free. The script downloads the app from this repository's [releases](https://github.com/mcaupybugs/ThatClip/releases), checks it against the published checksums and puts it in place. Read [install.sh](install.sh) or [install.ps1](install.ps1) first if you like.

## What to expect

- An hour of footage takes about 10 minutes to read on an M2 Mac mini. Windows and Linux use the processor, so they are slower.
- Each video is read once. You can pause, and by default the app rests for 2 minutes after every 5 minutes of work to keep the computer cool.
- It doesn't search speech.
- It judges single frames, so it can't tell a door opening from a door closing.
- It always shows its closest matches, even when nothing fits.

## Privacy

ThatClip makes one connection, to download its model. It sends nothing about you or your videos. It reads your videos and never changes them.

It keeps its model, its settings, and a small picture of each second in one folder:

- Mac: `~/Library/Application Support/com.mcaupybugs.thatclip`
- Windows: `%LOCALAPPDATA%\com.mcaupybugs.thatclip`
- Linux: `~/.local/share/com.mcaupybugs.thatclip`

## Uninstall

- Mac: drag ThatClip from Applications to the Bin.
- Windows: remove it in Settings, under Apps.
- Linux: `rm -r ~/.local/share/thatclip ~/.local/bin/thatclip ~/.local/share/applications/thatclip.desktop`

Then delete the folder above to remove the model and the index.

## Build it yourself

Install Rust, Node and ffmpeg. On Ubuntu, also install `libwebkit2gtk-4.1-dev librsvg2-dev`. Then:

```bash
cargo test --release
./package.sh
```

The app lands in `dist/`. With an NVIDIA card and the CUDA toolkit, build with `npx @tauri-apps/cli@2 build --features cuda` instead. [ARCHITECTURE.md](ARCHITECTURE.md) explains how it works.

## Built on

- [CLIP ViT-L/14](https://github.com/openai/CLIP) by OpenAI, which compares words with pictures
- [candle](https://github.com/huggingface/candle), which runs the model in Rust
- [Tauri](https://tauri.app), for the window
- [ffmpeg](https://ffmpeg.org), for reading videos

## Licence

[MIT](LICENSE)
