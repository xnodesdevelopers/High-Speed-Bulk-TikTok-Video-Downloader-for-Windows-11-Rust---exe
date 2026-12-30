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

## ✨ Features

| | |
|---|---|
| 📋 **Paste and go** | Press `Ctrl+V` to add links and start |
| ⚡ **Parallel** | 1–8 videos at once, up to 8 fragments each where supported |
| 🎬 **Quality presets** | Best (up to 4K/8K), MP4, 1080p, 720p, MP3, original audio |
| 📚 **Playlists** | Expands a playlist into one row per video |
| 🔁 **Resilient** | One automatic retry, and unfinished links are saved |
| 🛡️ **Checked setup** | Engine downloads are verified with SHA-256 |
| 🪶 **Single file** | About 9 MB, with the engine fetched on first launch |

## 🚀 Quick start

1. Download `BulkDL.exe` from the **Releases** page.
2. Run it. If SmartScreen appears, choose **More info → Run anyway** (the app is not code-signed).
3. Wait for the first-run engine setup (about 350 MB on disk).
4. Copy your links and press **Ctrl+V**.

Videos are saved to `Videos\BulkDL` by default.

## 🧩 Architecture

```mermaid
flowchart LR
    U(["👤 User"]) -->|paste links| GUI["🖥️ egui window<br/>main.rs"]
    GUI -->|queue| SCH["📋 Scheduler<br/>1 to 8 slots"]
    SCH -->|thread per job| ENG["⚙️ Job engine<br/>engine.rs"]
    ENG -->|spawns| YT["yt-dlp"]
    YT --> FF["FFmpeg<br/>merge and convert"]
    YT --> DN["Deno<br/>YouTube support"]
    FF --> OUT[("💾 Videos/BulkDL")]
    YT -.->|progress lines| ENG
    ENG -.->|repaint| GUI

    classDef rust fill:#b7410e,stroke:#ffb38a,color:#fff
    classDef tool fill:#0067c0,stroke:#9fd0ff,color:#fff
    class GUI,SCH,ENG rust
    class YT,FF,DN tool
```

### Job lifecycle

```mermaid
stateDiagram-v2
    [*] --> Queued
    Queued --> Running: free slot
    Queued --> Stopped: Stop all
    Running --> Done: success
    Running --> Failed: error after one retry
    Running --> Stopped: Stop all
    Stopped --> Queued: Start
    Failed --> Queued: Retry failed
    Done --> [*]
```

### First-run setup

```mermaid
sequenceDiagram
    participant A as BulkDL
    participant G as GitHub Releases
    participant D as Local app data
    A->>G: get checksum file
    A->>G: download package
    A->>A: compare SHA-256
    alt match
        A->>D: unpack and swap into place
    else mismatch
        A-->>A: discard and report
    end
```

## 🦀 Rust highlight

Stopping a download must also stop the FFmpeg and Deno processes it started. A Windows **job object** does that:

```rust
/// Windows job object: stopping a download also stops the ffmpeg/deno children.
#[cfg(windows)]
struct Tree(isize);

#[cfg(windows)]
impl Drop for Tree {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0 as _); }
    }
}
```

The table only draws the rows you can see, which keeps long queues light:

```rust
// Only the visible rows are drawn, so long lists stay fast.
.body(|body| {
    body.rows(28.0, rows.len(), |mut row| {
        let r = &rows[row.index()];
        // ...draw title, progress, speed and status
    });
});
```

## 🛠️ Build from source

On Windows, install [Rust](https://rustup.rs) 1.95 or newer and the **Desktop development with C++** workload from Visual Studio Build Tools.

```powershell
git clone https://github.com/<your-username>/BulkDL.git
cd BulkDL
cargo test --release
cargo build --release
```

The executable is written to `target\release\BulkDL.exe`.

The included GitHub Actions workflow also builds it on Windows. Open **Actions**, pick the latest run and download the `BulkDL` artifact.

## 📁 Project layout

```text
BulkDL/
├── src/
│   ├── main.rs        # interface and scheduler
│   └── engine.rs      # setup, processes, progress parsing
├── assets/            # README images
├── .github/workflows/ # Windows build
├── app.rc             # icon and version details
├── app.manifest       # DPI and long-path settings
└── build.rs           # embeds the resources
```

## 📌 Status and limits

- Developed and tested on Linux. **Testing on real Windows 11 is still pending.**
- YouTube and other live sites have not been tested.
- Needs OpenGL, so it may not open in some virtual machines or Remote Desktop sessions.
- Complex scripts such as Sinhala may not display correctly in titles.
- Browser sign-in supports Firefox only.

## 🙏 Built with

[yt-dlp](https://github.com/yt-dlp/yt-dlp) · [FFmpeg](https://ffmpeg.org) · [Deno](https://deno.com) · [egui](https://github.com/emilk/egui)

Each tool keeps its own licence. Download only content you have the right to save, and follow each site's terms.

---

<div align="center">

**Coded by Tharindu Liyanage** 🇱🇰

</div>
