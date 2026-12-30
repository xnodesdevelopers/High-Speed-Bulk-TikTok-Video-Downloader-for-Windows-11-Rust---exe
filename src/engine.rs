//! yt-dlp process handling and first-run setup.
use std::collections::VecDeque;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Res<T> = Result<T, String>;
fn e<E: std::fmt::Display>(x: E) -> String { x.to_string() }

// ---------- locations (same layout as the earlier C# build, so the engine is shared) ----------

pub fn data_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from)
    };
    base.unwrap_or_else(std::env::temp_dir).join("BulkDL")
}
fn bin() -> PathBuf { data_dir().join("bin") }
fn exe(dir: &str, name: &str) -> PathBuf {
    bin().join(dir).join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}
pub fn ytdlp() -> PathBuf { exe("ytdlp", "yt-dlp") }
pub fn ffmpeg() -> PathBuf { exe("ffmpeg", "ffmpeg") }
pub fn deno() -> PathBuf { exe("deno", "deno") }
pub fn ready() -> bool { ytdlp().exists() && ffmpeg().exists() && deno().exists() }

// ---------- installer ----------

const YT: &str = "https://github.com/yt-dlp/yt-dlp-nightly-builds/releases/latest/download/";
const FF: &str = "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download/";
const DENO: &str = "https://github.com/denoland/deno/releases/latest/download/";

fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    ureq::Agent::config_builder()
        .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_recv_body(Some(Duration::from_secs(1800)))
        .user_agent("BulkDL/2.0")
        .build()
        .into()
}

pub fn install(only_ytdlp: bool, report: &dyn Fn(String)) -> Res<()> {
    fs::create_dir_all(bin()).map_err(e)?;
    if only_ytdlp || !ytdlp().exists() {
        package("yt-dlp", YT, "yt-dlp_win.zip", "SHA2-256SUMS", "ytdlp", None, report)?;
    }
    if only_ytdlp { return Ok(()); }
    if !ffmpeg().exists() {
        let f = "ffmpeg-master-latest-win64-gpl-shared.zip";
        package("FFmpeg", FF, f, "checksums.sha256", "ffmpeg", Some("/bin/"), report)?;
        let _ = fs::remove_file(bin().join("ffmpeg").join("ffplay.exe"));
    }
    if !deno().exists() {
        let d = "deno-x86_64-pc-windows-msvc.zip";
        package("Deno", DENO, d, &format!("{d}.sha256sum"), "deno", None, report)?;
    }
    Ok(())
}

pub fn find_hash(sums: &str, file: &str) -> Res<String> {
    let is_hash = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    for line in sums.lines() {
        let p: Vec<&str> = line.split_whitespace().collect();
        if p.len() >= 2 && is_hash(p[0]) && p[p.len() - 1].trim_start_matches('*') == file {
            return Ok(p[0].to_lowercase());
        }
    }
    // Deno publishes a single "Hash : XXXX" entry.
    let all: Vec<&str> = sums.split_whitespace().filter(|s| is_hash(s)).collect();
    if all.len() == 1 { Ok(all[0].to_lowercase()) } else { Err(format!("No checksum found for {file}")) }
}

fn package(label: &str, base: &str, file: &str, sums: &str, folder: &str, under: Option<&str>, report: &dyn Fn(String)) -> Res<()> {
    let zip_path = bin().join(format!("{file}.download"));
    let stage = bin().join(format!("{folder}.new"));
    let target = bin().join(folder);
    let old = bin().join(format!("{folder}.old"));
    let result = (|| -> Res<()> {
        use sha2::{Digest, Sha256};
        let http = agent();
        let text = http.get(format!("{base}{sums}")).call().map_err(e)?.body_mut().read_to_string().map_err(e)?;
        let expected = find_hash(&text, file)?;

        let mut resp = http.get(format!("{base}{file}")).call().map_err(e)?;
        let total: u64 = resp.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
        let mut src = resp.body_mut().as_reader();
        let mut dst = fs::File::create(&zip_path).map_err(e)?;
        let (mut hash, mut got, mut buf) = (Sha256::new(), 0u64, vec![0u8; 1 << 17]);
        let mut shown = Instant::now();
        loop {
            let n = src.read(&mut buf).map_err(e)?;
            if n == 0 { break; }
            dst.write_all(&buf[..n]).map_err(e)?;
            hash.update(&buf[..n]);
            got += n as u64;
            if shown.elapsed() > Duration::from_millis(200) {
                shown = Instant::now();
                report(format!("Downloading {label}  {} / {} MB", got >> 20, total >> 20));
            }
        }
        drop(dst);
        let actual: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if actual != expected {
            return Err(format!("{label} failed its checksum. Nothing was installed; please try again."));
        }
        report(format!("Unpacking {label}..."));
        extract(&zip_path, &stage, under)?;
        if old.exists() { fs::remove_dir_all(&old).map_err(e)?; }
        if target.exists() { fs::rename(&target, &old).map_err(e)?; }
        if let Err(err) = fs::rename(&stage, &target) {
            let _ = fs::rename(&old, &target);
            return Err(e(err));
        }
        let _ = fs::remove_dir_all(&old);
        Ok(())
    })();
    let _ = fs::remove_file(&zip_path);
    let _ = fs::remove_dir_all(&stage);
    result
}

fn extract(zip_path: &Path, dest: &Path, under: Option<&str>) -> Res<()> {
    if dest.exists() { fs::remove_dir_all(dest).map_err(e)?; }
    fs::create_dir_all(dest).map_err(e)?;
    let mut z = zip::ZipArchive::new(BufReader::new(fs::File::open(zip_path).map_err(e)?)).map_err(e)?;
    for i in 0..z.len() {
        let mut entry = z.by_index(i).map_err(e)?;
        if entry.is_dir() { continue; }
        // enclosed_name rejects paths that would escape the destination.
        let Some(safe) = entry.enclosed_name() else { return Err("Unsafe path in archive.".into()) };
        let mut name = safe.to_string_lossy().replace('\\', "/");
        if let Some(u) = under {
            let Some(at) = name.find(u) else { continue };
            name = name[at + u.len()..].to_string();
        }
        if name.is_empty() { continue; }
        let out = dest.join(name);
        fs::create_dir_all(out.parent().unwrap()).map_err(e)?;
        io::copy(&mut entry, &mut fs::File::create(out).map_err(e)?).map_err(e)?;
    }
    Ok(())
}

// ---------- process tree ----------

/// Windows job object: stopping a download also stops the ffmpeg/deno children.
#[cfg(windows)]
struct Tree(isize);
#[cfg(windows)]
impl Tree {
    fn new(child: &Child) -> Self {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const _, size_of_val(&info) as u32);
            AssignProcessToJobObject(job, child.as_raw_handle() as _);
            Tree(job as isize)
        }
    }
}
#[cfg(windows)]
impl Drop for Tree {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0 as _); }
    }
}
#[cfg(not(windows))]
struct Tree;
#[cfg(not(windows))]
impl Tree {
    fn new(_: &Child) -> Self { Tree }
}

// ---------- download jobs ----------

pub const QUALITIES: [&str; 6] = [
    "Best quality (up to 4K/8K)",
    "MP4, most compatible",
    "1080p MP4",
    "720p MP4",
    "Audio: MP3",
    "Audio: original",
];

#[derive(Clone, Default)]
pub struct Options {
    pub quality: usize,
    pub folder: String,
    pub playlists: bool,
    pub subtitles: bool,
    pub firefox: bool,
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum State { #[default] Queued, Running, Done, Failed, Stopped }

#[derive(Default)]
pub struct Info {
    pub state: State,
    pub title: String,
    pub status: String,
    pub speed: String,
    pub eta: String,
    pub file: String,
    pub percent: f32,
    pub log: VecDeque<String>,
    /// Links found in a playlist, waiting to become their own rows.
    pub expanded: Vec<String>,
}

#[derive(Default)]
pub struct Job {
    pub url: String,
    pub info: Mutex<Info>,
    stop: std::sync::atomic::AtomicBool,
    child: Mutex<Option<(Arc<Mutex<Child>>, Tree)>>,
}

use std::sync::atomic::Ordering::SeqCst;

fn args(url: &str, o: &Options, expand: bool) -> Vec<String> {
    let mut a: Vec<String> = ["--ignore-config", "--encoding", "utf-8", "--color", "never"].map(String::from).into();
    let mut add = |list: &[&str]| a.extend(list.iter().map(|s| s.to_string()));
    if deno().exists() { add(&["--js-runtimes", &format!("deno:{}", deno().display())]); }
    if o.firefox { add(&["--cookies-from-browser", "firefox"]); }
    if expand {
        add(&["--flat-playlist", "--yes-playlist", "--print", "@E\t%(_type|video)s\t%(url|)s", "--", url]);
        return a;
    }
    let ff = ffmpeg().parent().unwrap().display().to_string();
    add(&["--ffmpeg-location", &ff, "--windows-filenames",
        "-P", &o.folder, "-o", "%(title).150B [%(id)s].%(ext)s",
        "-N", "8", "--retries", "10", "--fragment-retries", "10", "--retry-sleep", "exp=1:20",
        "--newline", "--progress", "--progress-delta", "0.25", "--no-simulate",
        "--progress-template", "download:@P|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|%(info.vcodec)s",
        "--progress-template", "postprocess:@X|%(progress.postprocessor)s",
        "--print", "before_dl:@T|%(title)s",
        "--print", "after_move:@F|%(filepath)s"]);
    add(&[if o.playlists { "--yes-playlist" } else { "--no-playlist" }]);
    match o.quality {
        1 => add(&["-t", "mp4"]),
        2 => add(&["-S", "res:1080,vcodec:h264,acodec:aac", "--merge-output-format", "mp4", "--remux-video", "mp4"]),
        3 => add(&["-S", "res:720,vcodec:h264,acodec:aac", "--merge-output-format", "mp4", "--remux-video", "mp4"]),
        4 => add(&["-t", "mp3", "--audio-quality", "0", "--embed-metadata"]),
        5 => add(&["-f", "ba/b", "-x", "--embed-metadata"]),
        _ => add(&["-f", "bv*+ba/b", "--merge-output-format", "mkv", "--embed-metadata"]),
    }
    if o.subtitles && o.quality < 4 { add(&["--write-subs", "--sub-langs", "en.*", "--embed-subs"]); }
    add(&["--", url]);
    a
}

fn lines(r: impl Read, mut f: impl FnMut(String)) {
    let mut r = BufReader::new(r);
    let mut buf = Vec::new();
    while matches!(r.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
        f(String::from_utf8_lossy(&buf).trim_end().to_string());
        buf.clear();
    }
}

impl Info {
    fn push_log(&mut self, line: String) {
        if self.log.len() >= 500 { self.log.pop_front(); }
        self.log.push_back(line);
    }

    fn parse(&mut self, line: String) {
        if let Some(rest) = line.strip_prefix("@E\t") {
            // Only real playlist entries link to other pages; videos embedded in one page stay together.
            if let Some((kind, link)) = rest.split_once('\t') {
                if kind.starts_with("url") && link.starts_with("http") && !self.expanded.iter().any(|x| x == link) {
                    self.expanded.push(link.to_string());
                }
            }
        } else if let Some(rest) = line.strip_prefix("@P|") {
            let f: Vec<&str> = rest.split('|').collect();
            if f.len() < 6 { return; }
            let num = |s: &str| s.parse::<f64>().unwrap_or(0.0);
            let total = if num(f[1]) > 0.0 { num(f[1]) } else { num(f[2]) };
            if total > 0.0 { self.percent = (num(f[0]) * 100.0 / total).clamp(0.0, 100.0) as f32; }
            let speed = num(f[3]);
            self.speed = if speed > 0.0 { format!("{:.1} MB/s", speed / 1048576.0) } else { String::new() };
            let s = num(f[4]) as u64;
            self.eta = match s {
                0 => String::new(),
                _ if s >= 3600 => format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60),
                _ => format!("{}:{:02}", s / 60, s % 60),
            };
            self.status = if f[5] == "none" { "Downloading audio" } else { "Downloading" }.into();
        } else if line.starts_with("@X|") {
            self.status = "Processing".into();
            self.speed.clear();
            self.eta.clear();
        } else if let Some(t) = line.strip_prefix("@T|") {
            self.title = t.to_string();
            self.percent = 0.0;
        } else if let Some(f) = line.strip_prefix("@F|") {
            self.file = f.to_string();
        } else {
            self.push_log(line);
        }
    }
}

impl Job {
    pub fn new(url: String) -> Arc<Job> {
        Arc::new(Job { url, info: Mutex::new(Info { status: "Queued".into(), ..Default::default() }), ..Default::default() })
    }

    pub fn state(&self) -> State { self.info.lock().unwrap().state }

    pub fn set(&self, state: State, status: &str) {
        let mut i = self.info.lock().unwrap();
        i.state = state;
        i.status = status.into();
    }

    pub fn start(self: &Arc<Self>, o: Options, expand: bool, changed: impl Fn() + Send + Sync + 'static) {
        self.stop.store(false, SeqCst);
        {
            let mut i = self.info.lock().unwrap();
            *i = Info { state: State::Running, status: "Starting".into(), title: std::mem::take(&mut i.title), ..Default::default() };
        }
        let job = self.clone();
        std::thread::spawn(move || {
            let changed = Arc::new(changed);
            let mut result = job.run(&o, expand && o.playlists, &changed);
            // One automatic retry for passing network or site errors.
            if result.is_err() && !job.stop.load(SeqCst) {
                job.set(State::Running, "Retrying");
                changed();
                std::thread::sleep(Duration::from_secs(2));
                result = job.run(&o, expand && o.playlists, &changed);
            }
            let mut i = job.info.lock().unwrap();
            i.speed.clear();
            i.eta.clear();
            if job.stop.load(SeqCst) {
                i.state = State::Stopped;
                i.status = "Stopped".into();
            } else {
                match result {
                    Ok(()) => {
                        i.state = State::Done;
                        if i.expanded.is_empty() {
                            i.status = "Done".into();
                            i.percent = 100.0;
                        }
                    }
                    Err(msg) => {
                        i.state = State::Failed;
                        i.status = msg;
                    }
                }
            }
            drop(i);
            changed();
        });
    }

    fn run(self: &Arc<Self>, o: &Options, expand: bool, changed: &Arc<impl Fn() + Send + Sync + 'static>) -> Res<()> {
        if self.stop.load(SeqCst) { return Ok(()); }
        fs::create_dir_all(&o.folder).map_err(e)?;
        if expand {
            self.info.lock().unwrap().status = "Reading playlist".into();
            changed();
        }
        let mut cmd = Command::new(ytdlp());
        cmd.args(args(&self.url, o, expand)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // CREATE_NO_WINDOW
        let mut child = cmd.spawn().map_err(|x| format!("Could not start yt-dlp: {x}"))?;
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        let tree = Tree::new(&child);
        let child = Arc::new(Mutex::new(child));
        *self.child.lock().unwrap() = Some((child.clone(), tree));
        if self.stop.load(SeqCst) { self.kill(); }

        let job = self.clone();
        let errors = std::thread::spawn(move || {
            let mut last = String::new();
            lines(err, |l| {
                if l.starts_with("ERROR") { last = l.clone(); }
                job.info.lock().unwrap().push_log(l);
            });
            last
        });
        lines(out, |l| {
            self.info.lock().unwrap().parse(l);
            changed();
        });
        let last = errors.join().unwrap_or_default();
        let status = child.lock().unwrap().wait().map_err(e)?;
        *self.child.lock().unwrap() = None;

        if self.stop.load(SeqCst) { return Ok(()); }
        if !status.success() {
            return Err(if last.is_empty() { "Failed (double-click for details)".into() } else { last });
        }
        if expand {
            let n = self.info.lock().unwrap().expanded.len();
            // Not a playlist of links: download this address as it is.
            if n == 0 { return self.run(o, false, changed); }
            self.info.lock().unwrap().status = format!("Added {n}");
        }
        Ok(())
    }

    fn kill(&self) {
        // Dropping the job object ends the whole process tree.
        if let Some((child, tree)) = self.child.lock().unwrap().take() {
            drop(tree);
            if let Ok(mut c) = child.try_lock() { let _ = c.kill(); }
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, SeqCst);
        self.kill();
    }
}

/// Every http(s) link in a block of text.
pub fn links(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || "\"'<>".contains(c))
        .filter_map(|w| {
            let lower = w.to_ascii_lowercase();
            let at = lower.find("https://").or_else(|| lower.find("http://"))?;
            let url = w[at..].trim_end_matches([',', ';']);
            (url.len() > 10).then(|| url.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing() {
        assert_eq!(links("a https://x.com/1, <http://y.org/2> nope https://x.com/1"),
            ["https://x.com/1", "http://y.org/2", "https://x.com/1"]);
        let h = "a".repeat(64);
        assert_eq!(find_hash(&format!("{h}  f.zip\n{}  g.zip", "b".repeat(64)), "f.zip").unwrap(), h);
        assert_eq!(find_hash(&format!("Hash : {}", h.to_uppercase()), "d.zip").unwrap(), h);
    }

    /// Fetches the real Windows packages; run with --ignored.
    #[test]
    #[ignore]
    fn real_install() {
        install(false, &|_| {}).unwrap();
        for f in ["ytdlp/yt-dlp.exe", "ffmpeg/ffmpeg.exe", "deno/deno.exe"] {
            assert!(bin().join(f).exists(), "{f}");
        }
    }
}
