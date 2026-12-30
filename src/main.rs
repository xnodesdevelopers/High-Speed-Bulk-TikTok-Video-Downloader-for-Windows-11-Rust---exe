#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod engine;

use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use engine::{Job, Options, State, QUALITIES};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ACCENT: Color32 = Color32::from_rgb(0, 103, 192);

struct Row {
    job: Arc<Job>,
    /// False for rows that came out of a playlist, so they are not expanded again.
    expand: bool,
    selected: bool,
}

#[derive(Default)]
struct Setup {
    running: bool,
    message: String,
}

struct App {
    rows: Vec<Row>,
    input: String,
    o: Options,
    parallel: usize,
    active: bool,
    setup: Arc<Mutex<Setup>>,
    note: String,
    details: Option<Arc<Job>>,
    saved: String,
    last_save: Instant,
}

fn default_folder() -> String {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    std::path::Path::new(&home).join("Videos").join("BulkDL").display().to_string()
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        style(&cc.egui_ctx);
        let mut app = App {
            rows: Vec::new(),
            input: String::new(),
            o: Options { folder: default_folder(), ..Default::default() },
            parallel: 3,
            active: false,
            setup: Default::default(),
            note: "Copy some links, then press Ctrl+V".into(),
            details: None,
            saved: String::new(),
            last_save: Instant::now(),
        };
        app.load();
        if !engine::ready() { app.run_setup(&cc.egui_ctx, false); }
        app
    }

    fn load(&mut self) {
        let dir = engine::data_dir();
        if let Ok(s) = std::fs::read_to_string(dir.join("settings.txt")) {
            let l: Vec<&str> = s.trim_start_matches('\u{feff}').lines().collect();
            if l.len() >= 6 {
                let yes = |s: &str| s.eq_ignore_ascii_case("true");
                self.o.folder = l[0].to_string();
                self.o.quality = l[1].parse::<usize>().unwrap_or(0).min(QUALITIES.len() - 1);
                self.parallel = l[2].parse::<usize>().unwrap_or(3).clamp(1, 8);
                (self.o.playlists, self.o.subtitles, self.o.firefox) = (yes(l[3]), yes(l[4]), yes(l[5]));
            }
        }
        if let Ok(q) = std::fs::read_to_string(dir.join("queue.txt")) { self.add(&q); }
    }

    /// Writes settings and unfinished links, only when they changed.
    fn save(&mut self) {
        let settings = format!("{}\n{}\n{}\n{}\n{}\n{}\n", self.o.folder, self.o.quality, self.parallel,
            self.o.playlists, self.o.subtitles, self.o.firefox);
        let queue: String = self.rows.iter().filter(|r| r.job.state() != State::Done).map(|r| format!("{}\n", r.job.url)).collect();
        let all = format!("{settings}\0{queue}");
        if all == self.saved { return; }
        let dir = engine::data_dir();
        if std::fs::create_dir_all(&dir).is_ok()
            && std::fs::write(dir.join("settings.txt"), settings).is_ok()
            && std::fs::write(dir.join("queue.txt"), queue).is_ok()
        {
            self.saved = all;
        }
    }

    fn add(&mut self, text: &str) -> usize {
        let mut known: HashSet<String> = self.rows.iter().map(|r| r.job.url.clone()).collect();
        let before = self.rows.len();
        for url in engine::links(text) {
            if known.insert(url.clone()) {
                self.rows.push(Row { job: Job::new(url), expand: true, selected: false });
            }
        }
        let added = self.rows.len() - before;
        self.note = if added > 0 { format!("Added {added}") } else { "No new links found".into() };
        added
    }

    fn paste(&mut self) {
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(t) => { if self.add(&t) > 0 { self.start(); } }
            Err(_) => self.note = "The clipboard has no text".into(),
        }
    }

    fn start(&mut self) {
        for r in &self.rows {
            if r.job.state() == State::Stopped { r.job.set(State::Queued, "Queued"); }
        }
        self.active = true;
    }

    fn stop_all(&mut self) {
        self.active = false;
        for r in &self.rows {
            match r.job.state() {
                State::Running => r.job.stop(),
                State::Queued => r.job.set(State::Stopped, "Stopped"),
                _ => {}
            }
        }
    }

    fn remove(&mut self, pick: impl Fn(&Row) -> bool) {
        self.rows.retain(|r| {
            let gone = pick(r);
            if gone { r.job.stop(); }
            !gone
        });
    }

    fn count(&self, s: State) -> usize { self.rows.iter().filter(|r| r.job.state() == s).count() }

    fn run_setup(&mut self, ctx: &egui::Context, update: bool) {
        if self.setup.lock().unwrap().running { return; }
        if self.count(State::Running) > 0 {
            self.note = "Stop downloads before updating".into();
            return;
        }
        self.active = false;
        *self.setup.lock().unwrap() = Setup { running: true, message: "Getting the download engine...".into() };
        let (setup, ctx) = (self.setup.clone(), ctx.clone());
        std::thread::spawn(move || {
            let report = |m: String| {
                setup.lock().unwrap().message = m;
                ctx.request_repaint();
            };
            let result = engine::install(update, &report);
            let mut s = setup.lock().unwrap();
            s.running = false;
            s.message = match result {
                Ok(()) => "Engine ready".into(),
                Err(x) => format!("Setup failed: {x}. Check your connection and press Update engine."),
            };
            ctx.request_repaint();
        });
    }

    fn schedule(&mut self, ctx: &egui::Context) {
        // Turn each finished playlist into one row per video.
        let mut i = 0;
        while i < self.rows.len() {
            let links = {
                let mut info = self.rows[i].job.info.lock().unwrap();
                if info.state == State::Done { std::mem::take(&mut info.expanded) } else { Vec::new() }
            };
            if links.is_empty() {
                i += 1;
                continue;
            }
            let n = links.len();
            self.rows.splice(i..=i, links.into_iter().map(|u| Row { job: Job::new(u), expand: false, selected: false }));
            i += n;
        }

        if !self.active || self.setup.lock().unwrap().running { return; }
        if !engine::ready() {
            self.run_setup(ctx, false);
            return;
        }
        if self.o.folder.trim().is_empty() {
            self.active = false;
            self.note = "Choose a folder first".into();
            return;
        }
        let mut running = self.count(State::Running);
        for r in &self.rows {
            if running >= self.parallel { break; }
            if r.job.state() != State::Queued { continue; }
            let repaint = ctx.clone();
            r.job.start(self.o.clone(), r.expand, move || repaint.request_repaint());
            running += 1;
        }
        if running == 0 && self.count(State::Queued) == 0 { self.active = false; }
    }

    fn top(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        egui::ScrollArea::vertical().id_salt("links").max_height(62.0).show(ui, |ui| {
            ui.add(egui::TextEdit::multiline(&mut self.input)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Paste links here, one or hundreds"));
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if primary(ui, "Paste & download").clicked() { self.paste(); }
            if ui.button("Download").clicked() {
                let text = std::mem::take(&mut self.input);
                if self.add(&text) == 0 { self.input = text; }
                self.start();
            }
            if ui.button("Load .txt").clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter("Text", &["txt"]).pick_file() {
                    if let Ok(t) = std::fs::read_to_string(p) { self.add(&t); }
                }
            }
            ui.separator();
            egui::ComboBox::from_id_salt("quality")
                .width(210.0)
                .selected_text(QUALITIES[self.o.quality])
                .show_ui(ui, |ui| {
                    for (i, q) in QUALITIES.iter().enumerate() { ui.selectable_value(&mut self.o.quality, i, *q); }
                });
            ui.label("At once");
            ui.add(egui::DragValue::new(&mut self.parallel).range(1..=8));
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.o.playlists, "Whole playlists");
            ui.checkbox(&mut self.o.subtitles, "English subtitles");
            ui.checkbox(&mut self.o.firefox, "Use Firefox sign-in");
        });
        ui.horizontal(|ui| {
            ui.label("Save to");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Open folder").clicked() { open_folder(&self.o.folder); }
                if ui.button("Browse").clicked() {
                    if let Some(p) = rfd::FileDialog::new().pick_folder() { self.o.folder = p.display().to_string(); }
                }
                ui.add(egui::TextEdit::singleline(&mut self.o.folder).desired_width(ui.available_width()));
            });
        });
        ui.add_space(8.0);
    }

    fn bottom(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if primary(ui, "Start").clicked() { self.start(); }
            if ui.button("Stop all").clicked() { self.stop_all(); }
            if ui.button("Retry failed").clicked() {
                for r in &self.rows {
                    if r.job.state() == State::Failed { r.job.set(State::Queued, "Queued"); }
                }
                self.start();
            }
            if ui.button("Remove selected").clicked() { self.remove(|r| r.selected); }
            if ui.button("Clear finished").clicked() { self.remove(|r| r.job.state() == State::Done); }
            if ui.button("Update engine").clicked() { self.run_setup(ui.ctx(), true); }
        });
        let setup = self.setup.lock().unwrap();
        let text = if setup.running || setup.message.starts_with("Setup failed") {
            setup.message.clone()
        } else if self.rows.is_empty() {
            self.note.clone()
        } else {
            drop_counts(self)
        };
        ui.label(RichText::new(text).weak());
        ui.add_space(6.0);
    }

    fn table(&mut self, ui: &mut egui::Ui) {
        let mut clicked = None;
        let mut open = None;
        let rows = &self.rows;
        TableBuilder::new(ui)
            .striped(true)
            .sense(egui::Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::remainder().at_least(180.0).clip(true))
            .column(Column::exact(120.0))
            .column(Column::exact(80.0).clip(true))
            .column(Column::exact(65.0).clip(true))
            .column(Column::exact(200.0).clip(true))
            .header(26.0, |mut h| {
                for t in ["Video", "Progress", "Speed", "Left", "Status"] { h.col(|ui| { ui.strong(t); }); }
            })
            // Only the visible rows are drawn, so long lists stay fast.
            .body(|body| {
                body.rows(28.0, rows.len(), |mut row| {
                    let n = row.index();
                    let r = &rows[n];
                    row.set_selected(r.selected);
                    let i = r.job.info.lock().unwrap();
                    let cell = |ui: &mut egui::Ui, t: &str| { ui.add(egui::Label::new(t).truncate().selectable(false)); };
                    row.col(|ui| cell(ui, if i.title.is_empty() { &r.job.url } else { &i.title }));
                    row.col(|ui| {
                        ui.add(egui::ProgressBar::new(i.percent / 100.0).fill(ACCENT).desired_height(16.0)
                            .text(RichText::new(format!("{:.0}%", i.percent)).size(12.0).color(Color32::WHITE)));
                    });
                    row.col(|ui| cell(ui, &i.speed));
                    row.col(|ui| cell(ui, &i.eta));
                    row.col(|ui| {
                        let color = match i.state {
                            State::Failed => Color32::from_rgb(255, 120, 110),
                            State::Done => Color32::from_rgb(110, 210, 130),
                            _ => ui.visuals().text_color(),
                        };
                        ui.add(egui::Label::new(RichText::new(&i.status).color(color)).truncate().selectable(false));
                    });
                    drop(i);
                    let resp = row.response();
                    if resp.double_clicked() { open = Some(r.job.clone()); }
                    else if resp.clicked() { clicked = Some(n); }
                });
            });
        if let Some(n) = clicked {
            let ctrl = ui.input(|i| i.modifiers.command);
            let was = self.rows[n].selected;
            if !ctrl { self.rows.iter_mut().for_each(|r| r.selected = false); }
            self.rows[n].selected = !was;
        }
        if open.is_some() { self.details = open; }
    }

    fn details_window(&mut self, ctx: &egui::Context) {
        let Some(job) = self.details.clone() else { return };
        let mut open = true;
        egui::Window::new("Details").open(&mut open).default_size([620.0, 320.0]).show(ctx, |ui| {
            let text = {
                let i = job.info.lock().unwrap();
                let log: Vec<&str> = i.log.iter().map(String::as_str).collect();
                format!("{}\n{}\n{}\n\n{}", job.url, i.file, i.status, log.join("\n"))
            };
            if ui.button("Copy all").clicked() { ui.ctx().copy_text(text.clone()); }
            egui::ScrollArea::both().show(ui, |ui| { ui.monospace(text); });
        });
        if !open { self.details = None; }
    }
}

fn drop_counts(app: &App) -> String {
    format!("{} active   {} waiting   {} done   {} failed", app.count(State::Running), app.count(State::Queued),
        app.count(State::Done), app.count(State::Failed))
}

fn primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(Color32::WHITE).strong()).fill(ACCENT))
}

fn open_folder(path: &str) {
    let _ = std::fs::create_dir_all(path);
    let _ = std::process::Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" }).arg(path).spawn();
}

impl eframe::App for App {
    // Runs even while the window is minimised, so the queue keeps moving.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.schedule(ctx);
        if self.last_save.elapsed() > Duration::from_secs(5) {
            self.save();
            self.last_save = Instant::now();
        }
        if self.active { ctx.request_repaint_after(Duration::from_millis(500)); }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Ctrl+V anywhere outside a text box adds and starts.
        if !ctx.egui_wants_keyboard_input() {
            let (pasted, delete) = ctx.input(|i| {
                let p: String = i.events.iter().filter_map(|e| match e {
                    egui::Event::Paste(t) => Some(format!("{t}\n")),
                    _ => None,
                }).collect();
                (p, i.key_pressed(egui::Key::Delete))
            });
            if !pasted.is_empty() && self.add(&pasted) > 0 { self.start(); }
            if delete { self.remove(|r| r.selected); }
        }
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            let p = f.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")) {
                if let Ok(t) = std::fs::read_to_string(p) { self.add(&t); }
            }
        }
        egui::Panel::top("top").show(ui, |ui| self.top(ui));
        egui::Panel::bottom("bottom").show(ui, |ui| self.bottom(ui));
        egui::CentralPanel::default().show(ui, |ui| self.table(ui));
        self.details_window(&ctx);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save();
        self.rows.iter().for_each(|r| r.job.stop());
    }
}

fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
    ctx.all_styles_mut(|s| {
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.item_spacing = egui::vec2(8.0, 7.0);
        s.spacing.interact_size.y = 28.0;
        for f in s.text_styles.values_mut() { f.size *= 1.1; }
    });
    // Windows fonts: Segoe UI for the interface, the rest as fallbacks for non-Latin titles.
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let list: [&[&str]; 4] = [&["segoeui.ttf"], &["Nirmala.ttc", "Nirmala.ttf"], &["msyh.ttc"], &["seguisym.ttf"]];
    for (n, names) in list.iter().enumerate() {
        let Some((name, bytes)) = names.iter().find_map(|f| Some((*f, std::fs::read(dir.join(f)).ok()?))) else { continue };
        fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
        for family in fonts.families.values_mut() {
            if n == 0 { family.insert(0, name.into()); } else { family.push(name.into()); }
        }
    }
    ctx.set_fonts(fonts);
}

#[cfg(windows)]
fn already_open() -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = "BulkDL.SingleInstance\0".encode_utf16().collect();
    // The handle is deliberately kept until the process ends.
    unsafe {
        CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        GetLastError() == ERROR_ALREADY_EXISTS
    }
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    if already_open() { return Ok(()); }
    let icon = egui::IconData { rgba: include_bytes!("../icon.rgba").to_vec(), width: 64, height: 64 };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Bulk Video Downloader")
            .with_inner_size([960.0, 640.0])
            .with_min_inner_size([760.0, 480.0])
            .with_icon(icon),
        centered: true,
        ..Default::default()
    };
    eframe::run_native("BulkDL", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
