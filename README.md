<div align="center">

<img src="assets/logo.png" width="96" alt="BulkDL logo">

# BulkDL

**A snappy bulk video downloader for Windows 11, written in Rust**

![Rust](https://img.shields.io/badge/Rust-1.95%2B-orange?logo=rust&logoColor=white)
![Platform](https://img.shields.io/badge/Windows-11-0067C0)
![GUI](https://img.shields.io/badge/GUI-egui-8A2BE2)
![Engine](https://img.shields.io/badge/engine-yt--dlp-red)

Coded by **Tharindu Liyanage**

<img src="assets/screenshot.png" width="760" alt="BulkDL main window (Linux test build)">

<sub>Screenshot from the Linux test build. Fonts differ slightly on Windows.</sub>

</div>

---

## Features

| | |
|---|---|
| **Paste and go** | Press `Ctrl+V` to add links and start |
| **Parallel** | 1–8 videos at once, up to 8 fragments each where supported |
| **Quality presets** | Best (up to 4K/8K), MP4, 1080p, 720p, MP3, original audio |
| **Playlists** | Expands a playlist into one row per video |
| **Resilient** | One automatic retry, and unfinished links are saved |
| **Checked setup** | Engine downloads are verified with SHA-256 |
| **Single file** | About 9 MB, with the engine fetched on first launch |

## Quick start

1. Download `BulkDL.exe` from the **Releases** page.
2. Run it. If SmartScreen appears, choose **More info → Run anyway** (the app is not code-signed).
3. Wait for the first-run engine setup (about 350 MB on disk).
4. Copy your links and press **Ctrl+V**.

Videos are saved to `Videos\BulkDL` by default.

## Architecture

```mermaid
flowchart LR
    U(["User"]) -->|paste links| GUI["egui window<br/>main.rs"]
    GUI -->|queue| SCH["Scheduler<br/>1 to 8 slots"]
