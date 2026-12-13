
#![windows_subsystem = "windows"]

mod discover;
mod player;
mod theme;
mod thumb;
mod widgets;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{Config, Display, Entry, Fit, Library, PauseMode};
use discover::{CATEGORIES, Discover, Downloads, Feed};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Image, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use theme::{ALERT, Ambient, DUSK, FOG, HAZE, PAPER, R_IMAGE, size};
use widgets::{Tile, choice, grid_layout, primary, secondary, tabs, tile, toggle};

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Library,
    Discover,
    Settings,
}

#[derive(Clone, PartialEq, Debug)]
enum Target {
    All,
    Screen(String),
}

struct Toast {
    text: String,
    error: bool,
    at: Instant,
}

struct App {
    page: Page,
    cfg: Config,
    lib: Library,
    displays: Vec<Display>,
    target: Target,
    monitor: player::Monitor,
    last_poll: Instant,
    discover: Discover,
    downloads: Downloads,
    imports: Arc<Mutex<Vec<Result<Entry, String>>>>,
    importing: Arc<Mutex<usize>>,
    heroes_ready: HashSet<String>,
    heroes_pending: HashSet<String>,
    heroes_done: Arc<Mutex<Vec<String>>>,
    sizes: Option<HashMap<String, u64>>,
    ambient: Option<Ambient>,
    toast: Option<Toast>,
    titlebar_done: bool,
}

fn hero_path(id: &str) -> PathBuf {
    common::thumbs_dir().join(format!("{id}-hero.jpg"))
}

fn file_uri(p: PathBuf) -> String {
    format!("file:///{}", p.display().to_string().replace('\\', "/"))
}

fn to_screen(n: usize) -> String {
    let suffix = match n % 10 {
        1 | 5 | 8 => "'e",
        2 | 7 => "'ye",
        3 | 4 => "'e",
        6 => "'ya",
        9 => "'a",
        _ => match n {
            10 | 30 => "'a",
            _ => "'e",
        },
    };
    format!("Ekran {n}{suffix}")
}

fn on_screen(n: usize) -> String {
    let suffix = match n % 10 {
        3 | 4 => "'te",
        5 => "'te",
        6 | 9 => "'da",
        0 => "'da",
        _ => "'de",
    };
    format!("Ekran {n}{suffix}")
}

fn pct(v: f32) -> String {
    format!("%{:.1}", v).replace('.', ",")
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        common::ensure_dirs();
        theme::install(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let lib = Library::load();
        let cfg = Config::load();
        player::set_autostart(cfg.autostart);
        let page = match std::env::args().nth(1).as_deref() {
            Some("--discover") => Page::Discover,
            Some("--settings") => Page::Settings,
            _ if lib.entries.is_empty() => Page::Discover,
            _ => Page::Library,
        };
        let mut monitor = player::Monitor::default();
        monitor.refresh();
        let heroes_ready = lib.entries.iter().filter(|e| hero_path(&e.id).exists()).map(|e| e.id.clone()).collect();
        Self {
            page,
            cfg,
            lib,
            displays: common::displays(),
            target: Target::All,
            monitor,
            last_poll: Instant::now(),
            discover: Discover::default(),
            downloads: Downloads::default(),
            imports: Arc::default(),
            importing: Arc::default(),
            heroes_ready,
            heroes_pending: HashSet::new(),
            heroes_done: Arc::default(),
            sizes: None,
            ambient: None,
            toast: None,
            titlebar_done: false,
        }
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast { text: text.into(), error, at: Instant::now() });
    }

    fn save_and_apply(&mut self) {
        if let Err(e) = self.cfg.save() {
            self.toast(format!("Ayarlar kaydedilemedi: {e}"), true);
            return;
        }
        let has_any = self.cfg.current.is_some() || !self.cfg.screens.is_empty();
        if self.cfg.enabled && has_any {
            player::apply();
        } else {
            player::stop();
        }
        self.last_poll = Instant::now() - Duration::from_secs(10);
    }

    fn screen_no(&self, key: &str) -> usize {
        self.displays.iter().position(|d| d.key == key).map(|i| i + 1).unwrap_or(0)
    }

    fn target_dative(&self) -> String {
        match &self.target {
            Target::All => "tüm ekranlara".into(),
            Target::Screen(k) => to_screen(self.screen_no(k)),
        }
    }

    fn apply_to_target(&mut self, id: &str) {
        match self.target.clone() {
            Target::All => {
                self.cfg.current = Some(id.to_string());
                self.cfg.screens.clear();
            }
            Target::Screen(key) => {
                self.cfg.screens.insert(key, id.to_string());
                if self.cfg.current.is_none() {
                    self.cfg.current = Some(id.to_string());
                }
            }
        }
        self.cfg.enabled = true;
        self.save_and_apply();
    }

    fn add_entry(&mut self, entry: Entry) -> String {
        self.lib.entries.retain(|e| e.id != entry.id);
        let id = entry.id.clone();
        self.lib.entries.push(entry);
        if let Err(e) = self.lib.save() {
            self.toast(format!("Kütüphane kaydedilemedi: {e}"), true);
        }
        self.sizes = None;
        self.apply_to_target(&id);
        self.target_dative()
    }

    fn remove_entry(&mut self, id: &str) {
        let Some(pos) = self.lib.entries.iter().position(|e| e.id == id) else { return };
        let entry = self.lib.entries.remove(pos);
        if self.cfg.uses(id) {
            self.cfg.screens.retain(|_, v| v != id);
            if self.cfg.current.as_deref() == Some(id) {
                self.cfg.current = self.cfg.screens.values().next().cloned();
            }
            self.save_and_apply();
        }
        let files = [Some(entry.video_path()), entry.thumb_path(), Some(hero_path(id))];
        std::thread::spawn(move || {
            for f in files.into_iter().flatten() {
                for _ in 0..10 {
                    if std::fs::remove_file(&f).is_ok() || !f.exists() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(300));
                }
            }
        });
        let _ = self.lib.save();
        self.sizes = None;
        self.toast(format!("“{}” kütüphaneden kaldırıldı", entry.title), false);
    }

    fn import_files(&mut self, ctx: &egui::Context) {
        let Some(files) = rfd::FileDialog::new()
            .set_title("Video seç")
            .add_filter("Video", &["mp4", "webm", "mkv", "mov", "m4v"])
            .pick_files()
        else {
            return;
        };
        *self.importing.lock().unwrap() += files.len();
        let out = self.imports.clone();
        let counter = self.importing.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            mf_init();
            for f in files {
                let r = import_one(&f);
                out.lock().unwrap().push(r);
                *counter.lock().unwrap() -= 1;
                ctx.request_repaint();
            }
        });
    }

    fn sizes(&mut self) -> &HashMap<String, u64> {
        self.sizes.get_or_insert_with(|| {
            self.lib
                .entries
                .iter()
                .map(|e| (e.id.clone(), std::fs::metadata(e.video_path()).map(|m| m.len()).unwrap_or(0)))
                .collect()
        })
    }

    fn ensure_heroes(&mut self, ctx: &egui::Context) {
        let mut wanted: Vec<String> = self.cfg.screens.values().cloned().collect();
        wanted.extend(self.cfg.current.clone());
        for id in wanted {
            if self.heroes_ready.contains(&id) || self.heroes_pending.contains(&id) {
                continue;
            }
            let Some(entry) = self.lib.get(&id).cloned() else { continue };
            self.heroes_pending.insert(id.clone());
            let done = self.heroes_done.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                mf_init();
                if thumb::extract_width(&entry.video_path(), &hero_path(&id), thumb::HERO_W).is_ok() {
                    done.lock().unwrap().push(id);
                    ctx.request_repaint();
                }
            });
        }
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        self.discover.poll();
        for r in self.downloads.take_finished() {
            match r {
                Ok(e) => {
                    let title = e.title.clone();
                    let place = self.add_entry(e);
                    self.toast(format!("“{title}” indirildi ve {place} uygulandı"), false);
                }
                Err(e) => self.toast(format!("İndirme tamamlanamadı: {e}"), true),
            }
        }
        let done: Vec<_> = std::mem::take(&mut *self.imports.lock().unwrap());
        for r in done {
            match r {
                Ok(e) => {
                    let title = e.title.clone();
                    let place = self.add_entry(e);
                    self.toast(format!("“{title}” eklendi ve {place} uygulandı"), false);
                }
                Err(e) => self.toast(format!("Video eklenemedi: {e}"), true),
            }
        }
        for id in std::mem::take(&mut *self.heroes_done.lock().unwrap()) {
            self.heroes_pending.remove(&id);
            self.heroes_ready.insert(id);
        }
        self.ensure_heroes(ctx);
        if self.last_poll.elapsed() > Duration::from_secs(2) {
            self.last_poll = Instant::now();
            self.monitor.refresh();
            let now = common::displays();
            if now != self.displays {
                if let Target::Screen(k) = &self.target {
                    if !now.iter().any(|d| &d.key == k) {
                        self.target = Target::All;
                    }
                }
                self.displays = now;
            }
        }
    }

    fn image_uri(&self, id: &str) -> Option<String> {
        if self.heroes_ready.contains(id) {
            return Some(file_uri(hero_path(id)));
        }
        self.lib.get(id)?.thumb_path().map(file_uri)
    }

    fn image_path(&self, id: &str) -> Option<PathBuf> {
        if self.heroes_ready.contains(id) {
            return Some(hero_path(id));
        }
        self.lib.get(id)?.thumb_path()
    }

    fn target_wallpaper(&self) -> Option<String> {
        match &self.target {
            Target::All => self.cfg.current.clone(),
            Target::Screen(k) => self.cfg.wallpaper_for(k).map(str::to_string),
        }
    }

    fn update_ambient(&mut self, ctx: &egui::Context) {
        let Some(id) = self.target_wallpaper().or_else(|| self.cfg.current.clone()) else {
            self.ambient = None;
            return;
        };
        let key = format!("{id}:{}", self.heroes_ready.contains(&id));
        if self.ambient.as_ref().is_some_and(|a| a.key == key) {
            return;
        }
        if let Some(path) = self.image_path(&id) {
            if let Some(a) = Ambient::from_image(ctx, &key, &path) {
                self.ambient = Some(a);
            }
        }
    }

    fn accent(&self) -> Color32 {
        self.ambient.as_ref().map(|a| a.accent).unwrap_or(theme::HORIZON)
    }
}

fn mf_init() {
    use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_FULL, MFStartup};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = MFStartup(MF_VERSION, MFSTARTUP_FULL);
    }
}

fn import_one(src: &std::path::Path) -> Result<Entry, String> {
    let id = common::new_local_id();
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_lowercase();
    let file = format!("{id}.{ext}");
    let dest = common::videos_dir().join(&file);
    std::fs::copy(src, &dest).map_err(|e| e.to_string())?;
    let thumb_name = format!("{id}.jpg");
    let thumb = thumb::extract(&dest, &common::thumbs_dir().join(&thumb_name)).ok().map(|_| thumb_name);
    let title = src
        .file_stem()
        .map(|s| s.to_string_lossy().replace(['_', '-'], " "))
        .unwrap_or_else(|| "Video".into());
    Ok(Entry { id, title, file, thumb, source: None, added: common::now_secs() })
}

const LOGO_256: &[u8] = include_bytes!("../assets/icon/lumora-256.png");

const PAD_X: f32 = 36.0;
const BAR_H: f32 = 76.0;

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.titlebar_done {
            self.titlebar_done = true;
            dark_titlebar();
        }
        self.poll_background(&ctx);
        self.update_ambient(&ctx);
        ctx.request_repaint_after(Duration::from_secs(2));

        egui::CentralPanel::no_frame().show(ui, |ui| {
            let full = ui.max_rect();
            let p = ui.painter();
            p.rect_filled(full, CornerRadius::ZERO, DUSK);
            if let Some(a) = &self.ambient {
                a.paint(p, full);
            }
            let top = Rect::from_min_size(full.min, vec2(full.width(), 160.0));
            theme::vertical_fade(p, top, Color32::from_black_alpha(110), Color32::TRANSPARENT);

            let bar = Rect::from_min_size(full.min, vec2(full.width(), BAR_H)).shrink2(vec2(PAD_X, 0.0));
            let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar));
            self.top_bar(&mut bar_ui);

            let body = Rect::from_min_max(pos2(full.left(), full.top() + BAR_H), full.max);
            let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body));
            match self.page {
                Page::Library => self.library_page(&mut body_ui),
                Page::Discover => self.discover_page(&mut body_ui),
                Page::Settings => self.settings_page(&mut body_ui),
            }
        });

        self.draw_toast(ui);
    }
}

impl App {
    fn top_bar(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let accent = self.accent();
        let mark = Rect::from_center_size(pos2(rect.left() + 13.0, rect.center().y), vec2(26.0, 26.0));
        Image::new(egui::include_image!("../assets/icon/lumora-64.png")).paint_at(ui, mark);
        let p = ui.painter();
        p.text(pos2(mark.right() + 10.0, rect.center().y), Align2::LEFT_CENTER, "Lumora", theme::bold(21.0), PAPER);

        let tabs_rect = Rect::from_min_max(pos2(rect.left() + 190.0, rect.center().y - 14.0), pos2(rect.right(), rect.bottom()));
        let mut t = ui.new_child(egui::UiBuilder::new().max_rect(tabs_rect));
        let items = [(Page::Library, "Kütüphane"), (Page::Discover, "Keşfet"), (Page::Settings, "Ayarlar")];
        if let Some(page) = tabs(&mut t, &self.page, &items, 15.0, accent) {
            self.page = page;
        }

        let u = self.monitor.usage;
        let (state, dot) = match (u.running, u.paused) {
            (true, false) => ("Oynatılıyor", accent),
            (true, true) => ("Duraklatıldı", FOG),
            _ => ("Kapalı", HAZE),
        };
        let p = ui.painter();
        let right = rect.right();
        let y = rect.center().y;
        if u.running {
            let usage = format!("{:.0} MB bellek, {} işlemci", u.memory_mb, pct(u.cpu_percent));
            p.text(pos2(right, y + 2.0), Align2::RIGHT_TOP, usage, theme::body(size::SMALL), FOG);
            let r = p.text(pos2(right, y - 1.0), Align2::RIGHT_BOTTOM, state, theme::med(13.5), PAPER);
            p.circle_filled(pos2(r.left() - 10.0, r.center().y + 1.0), 3.5, dot);
        } else {
            let r = p.text(pos2(right, y), Align2::RIGHT_CENTER, state, theme::med(13.5), FOG);
            p.circle_filled(pos2(r.left() - 10.0, r.center().y + 1.0), 3.5, dot);
        }
    }

    fn library_page(&mut self, ui: &mut Ui) {
        let accent = self.accent();
        let mut apply: Option<String> = None;
        let mut remove: Option<String> = None;
        let mut reveal: Option<PathBuf> = None;
        let mut add = false;
        let mut go_discover = false;

        ScrollArea::vertical().id_salt("library").auto_shrink(false).show(ui, |ui| {
            let inner = ui.max_rect().shrink2(vec2(PAD_X, 0.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            ui.add_space(10.0);

            if self.lib.entries.is_empty() {
                self.empty_library(&mut ui, &mut add, &mut go_discover);
                return;
            }

            self.screens_section(&mut ui);
            ui.add_space(44.0);

            let total: u64 = self.sizes().values().sum();
            let count = self.lib.entries.len();
            let importing = *self.importing.lock().unwrap();
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("Kütüphanen").font(theme::bold(size::TITLE)).color(PAPER));
                    ui.add_space(-4.0);
                    ui.label(
                        RichText::new(format!("{count} duvar kağıdı, toplam {}", widgets::size_text(total)))
                            .font(theme::body(size::BODY))
                            .color(FOG),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if importing > 0 {
                        ui.label(RichText::new("Video ekleniyor…").font(theme::body(size::BODY)).color(FOG));
                        ui.add(egui::Spinner::new().size(16.0).color(FOG));
                    } else if secondary(ui, "Video ekle").clicked() {
                        add = true;
                    }
                });
            });
            ui.add_space(18.0);

            let mut entries = self.lib.entries.clone();
            entries.sort_by(|a, b| b.added.cmp(&a.added));
            let sizes = self.sizes().clone();
            let action = format!("{} uygula", capitalize(&self.target_dative()));
            let gap_x = 22.0;
            let (cols, w) = grid_layout(ui.available_width(), 240.0, gap_x);
            for row in entries.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap_x;
                    for e in row {
                        let size_txt = widgets::size_text(*sizes.get(&e.id).unwrap_or(&0));
                        let meta = match self.usage_text(&e.id) {
                            Some(u) => format!("{u}, {size_txt}"),
                            None if e.source.is_some() => format!("Keşfet'ten, {size_txt}"),
                            None => format!("Kendi videon, {size_txt}"),
                        };
                        let in_target = self.target_wallpaper().as_deref() == Some(e.id.as_str());
                        let resp = tile(
                            ui,
                            w,
                            Tile {
                                image: e.thumb_path().map(|p| Image::from_uri(file_uri(p))),
                                title: &e.title,
                                meta,
                                action: (!in_target).then_some(action.as_str()),
                                tag: None,
                                progress: None,
                                accent,
                            },
                        );
                        if resp.clicked() && !in_target {
                            apply = Some(e.id.clone());
                        }
                        resp.context_menu(|ui| {
                            ui.set_min_width(200.0);
                            if !in_target && ui.button(&action).clicked() {
                                apply = Some(e.id.clone());
                                ui.close();
                            }
                            if ui.button("Dosya konumunu aç").clicked() {
                                reveal = Some(e.video_path());
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(RichText::new("Kütüphaneden kaldır").color(ALERT)).clicked() {
                                remove = Some(e.id.clone());
                                ui.close();
                            }
                        });
                    }
                });
                ui.add_space(22.0);
            }
            ui.add_space(20.0);
        });

        if add {
            self.import_files(ui.ctx());
        }
        if go_discover {
            self.page = Page::Discover;
        }
        if let Some(id) = apply {
            self.apply_to_target(&id);
        }
        if let Some(id) = remove {
            self.remove_entry(&id);
        }
        if let Some(p) = reveal {
            let _ = std::process::Command::new("explorer").arg(format!("/select,{}", p.display())).spawn();
        }
    }

    fn usage_text(&self, id: &str) -> Option<String> {
        let on: Vec<usize> = self
            .displays
            .iter()
            .enumerate()
            .filter(|(_, d)| self.cfg.wallpaper_for(&d.key) == Some(id))
            .map(|(i, _)| i + 1)
            .collect();
        match on.len() {
            0 => None,
            n if n == self.displays.len() && n > 1 => Some("Tüm ekranlarda".into()),
            1 => Some(on_screen(on[0])),
            _ => Some(format!(
                "Ekran {}",
                on.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(" ve ")
            ) + "'de"),
        }
    }

    fn empty_library(&mut self, ui: &mut Ui, add: &mut bool, go_discover: &mut bool) {
        ui.add_space(70.0);
        ui.label(RichText::new("Masaüstün şu an hareketsiz.").font(theme::bold(size::HERO)).color(PAPER));
        ui.add_space(4.0);
        ui.label(
            RichText::new("Keşfet'ten 4K bir duvar kağıdı indir ya da bilgisayarındaki bir videoyu ekle.")
                .font(theme::body(size::LEAD))
                .color(FOG),
        );
        ui.add_space(24.0);
        ui.horizontal(|ui| {
            if primary(ui, "Keşfet'e git").clicked() {
                *go_discover = true;
            }
            if secondary(ui, "Video ekle").clicked() {
                *add = true;
            }
        });
    }

    fn screens_section(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        let wide = width >= 860.0;
        let map_w = if wide { (width * 0.56).min(760.0) } else { width };
        let max_h = if wide { 300.0 } else { 240.0 };
        let map_h = self.map_height(map_w, max_h);
        let top = ui.cursor().min;
        let map_rect = Rect::from_min_size(top, vec2(map_w, map_h));
        ui.allocate_rect(map_rect, Sense::hover());
        if let Some(t) = self.screen_map(ui, map_rect) {
            self.target = t;
        }

        let info_rect = if wide {
            Rect::from_min_max(pos2(map_rect.right() + 44.0, top.y + 8.0), pos2(top.x + width, top.y + map_h))
        } else {
            let y = map_rect.bottom() + 20.0;
            ui.allocate_rect(Rect::from_min_size(pos2(top.x, y), vec2(width, 200.0)), Sense::hover());
            Rect::from_min_size(pos2(top.x, y), vec2(width, 200.0))
        };
        let mut info = ui.new_child(egui::UiBuilder::new().max_rect(info_rect));
        self.target_info(&mut info);
    }

    fn map_height(&self, w: f32, max_h: f32) -> f32 {
        let (mut l, mut t, mut r, mut b) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for d in &self.displays {
            l = l.min(d.rect[0]);
            t = t.min(d.rect[1]);
            r = r.max(d.rect[2]);
            b = b.max(d.rect[3]);
        }
        if self.displays.is_empty() {
            return 0.0;
        }
        let (vw, vh) = ((r - l) as f32, (b - t) as f32);
        let scale = (w / vw).min((max_h - 40.0) / vh);
        (vh * scale + 40.0).max(200.0)
    }

    fn screen_map(&mut self, ui: &mut Ui, area: Rect) -> Option<Target> {
        if self.displays.is_empty() {
            return None;
        }
        let label_h = 40.0;
        let (mut l, mut t, mut r, mut b) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for d in &self.displays {
            l = l.min(d.rect[0]);
            t = t.min(d.rect[1]);
            r = r.max(d.rect[2]);
            b = b.max(d.rect[3]);
        }
        let (vw, vh) = ((r - l) as f32, (b - t) as f32);
        let scale = (area.width() / vw).min((area.height() - label_h) / vh);
        let origin = area.left_top();
        let mut clicked = None;
        let accent = self.accent();
        let displays = self.displays.clone();
        for (i, d) in displays.iter().enumerate() {
            let rect = Rect::from_min_max(
                origin + vec2((d.rect[0] - l) as f32 * scale, (d.rect[1] - t) as f32 * scale),
                origin + vec2((d.rect[2] - l) as f32 * scale, (d.rect[3] - t) as f32 * scale),
            )
            .shrink(5.0);
            let resp = ui.interact(rect, ui.make_persistent_id(("screen", &d.key)), Sense::click());
            let selected = self.target == Target::Screen(d.key.clone());
            let r = CornerRadius::same(R_IMAGE);
            ui.painter().rect_filled(rect, r, Color32::from_black_alpha(90));
            match self.cfg.wallpaper_for(&d.key).and_then(|id| self.image_uri(id)) {
                Some(uri) => {
                    Image::from_uri(uri)
                        .uv(theme::cover_uv(16.0 / 9.0, rect.aspect_ratio()))
                        .corner_radius(r)
                        .show_loading_spinner(false)
                        .paint_at(ui, rect);
                }
                None => {
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Boş", theme::body(size::BODY), HAZE);
                }
            }
            let p = ui.painter();
            if selected {
                p.rect_stroke(rect.expand(3.0), CornerRadius::same(R_IMAGE + 2), Stroke::new(2.0, accent), StrokeKind::Outside);
            } else if resp.hovered() {
                p.rect_stroke(rect, r, Stroke::new(1.5, PAPER), StrokeKind::Inside);
            }
            let name = format!("Ekran {}", i + 1);
            let y = rect.bottom() + 12.0;
            let color = if selected { PAPER } else { FOG };
            let nr = p.text(pos2(rect.left(), y), Align2::LEFT_TOP, &name, theme::med(13.5), color);
            p.text(
                pos2(nr.right() + 8.0, y + 1.0),
                Align2::LEFT_TOP,
                format!("{} × {}", d.width(), d.height()),
                theme::body(size::SMALL),
                HAZE,
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                clicked = Some(if selected { Target::All } else { Target::Screen(d.key.clone()) });
            }
        }
        clicked
    }

    fn target_info(&mut self, ui: &mut Ui) {
        let target_name = match &self.target {
            Target::All => "Tüm ekranlar".to_string(),
            Target::Screen(k) => format!("Ekran {}", self.screen_no(k)),
        };
        let wallpaper = self.target_wallpaper();
        let differs = matches!(self.target, Target::All)
            && self.displays.iter().any(|d| self.cfg.wallpaper_for(&d.key) != self.cfg.current.as_deref());
        let title = match (&wallpaper, differs) {
            (_, true) => "Her ekranda farklı".to_string(),
            (Some(id), _) => self.lib.get(id).map(|e| e.title.clone()).unwrap_or_default(),
            (None, _) => "Duvar kağıdı yok".to_string(),
        };

        ui.label(RichText::new(&target_name).font(theme::med(size::BODY)).color(FOG));
        ui.add_space(-2.0);
        let title_font = theme::bold(36.0);
        ui.add(egui::Label::new(RichText::new(&title).font(title_font).color(PAPER)).wrap());
        if let (Some(id), false) = (&wallpaper, differs) {
            let size = widgets::size_text(*self.sizes().get(id).unwrap_or(&0));
            let from = match self.lib.get(id).and_then(|e| e.source.as_ref()) {
                Some(_) => "Keşfet'ten indirildi",
                None => "Kendi videon",
            };
            ui.label(RichText::new(format!("{from}, {size}")).font(theme::body(size::BODY)).color(FOG));
        } else if differs {
            ui.label(
                RichText::new("Bir ekrana tıklayıp ona ayrı duvar kağıdı seçebilirsin.")
                    .font(theme::body(size::BODY))
                    .color(FOG),
            );
        }
        ui.add_space(18.0);

        let mut options: Vec<(usize, String)> = vec![(0, "Tüm ekranlar".into())];
        options.extend(self.displays.iter().enumerate().map(|(i, _)| (i + 1, format!("Ekran {}", i + 1))));
        let mut sel = match &self.target {
            Target::All => 0,
            Target::Screen(k) => self.screen_no(k),
        };
        let opts: Vec<(usize, &str)> = options.iter().map(|(n, s)| (*n, s.as_str())).collect();
        if choice(ui, &mut sel, &opts) {
            self.target = if sel == 0 { Target::All } else { Target::Screen(self.displays[sel - 1].key.clone()) };
        }
        ui.add_space(8.0);
        let hint = match &self.target {
            Target::All => "Kütüphaneden seçtiğin duvar kağıdı tüm ekranlara konur.".to_string(),
            Target::Screen(k) => format!("Kütüphaneden seçtiğin duvar kağıdı yalnızca {} konur.", to_screen(self.screen_no(k))),
        };
        ui.label(RichText::new(hint).font(theme::body(size::SMALL)).color(HAZE));
        ui.add_space(16.0);

        let u = self.monitor.usage;
        let has_any = self.cfg.current.is_some() || !self.cfg.screens.is_empty();
        ui.horizontal(|ui| {
            if has_any {
                let label = if u.running { "Durdur" } else { "Başlat" };
                if secondary(ui, label).clicked() {
                    self.cfg.enabled = !u.running;
                    self.save_and_apply();
                }
            }
            if let Target::Screen(k) = self.target.clone() {
                if self.cfg.screens.contains_key(&k) && secondary(ui, "Diğer ekranlarla aynı yap").clicked() {
                    self.cfg.screens.remove(&k);
                    self.save_and_apply();
                }
            }
        });
    }

    fn discover_page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if !self.discover.started {
            self.discover.open(Feed::Popular, &ctx);
        }
        let accent = self.accent();
        let area = ui.max_rect().shrink2(vec2(PAD_X, 0.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(area.min, pos2(area.right(), ui.max_rect().bottom()))));
        ui.add_space(14.0);

        let mut search = false;
        ui.horizontal(|ui| {
            let edit = egui::TextEdit::singleline(&mut self.discover.query)
                .hint_text(RichText::new("Duvar kağıdı ara").color(HAZE))
                .font(theme::bold(size::TITLE + 4.0))
                .frame(egui::Frame::NONE)
                .desired_width((ui.available_width() - 330.0).max(240.0))
                .margin(vec2(0.0, 4.0));
            let r = ui.add(edit);
            let line_y = r.rect.bottom() + 4.0;
            let color = if r.has_focus() { accent } else { Color32::from_white_alpha(50) };
            ui.painter().hline(r.rect.x_range(), line_y, Stroke::new(if r.has_focus() { 2.0 } else { 1.0 }, color));
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                search = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.target_choice(ui);
            });
        });
        if search {
            let q = self.discover.query.trim().to_string();
            let feed = if q.is_empty() { Feed::Popular } else { Feed::Search(q) };
            self.discover.open(feed, &ctx);
        }
        ui.add_space(18.0);

        let cats: Vec<(usize, &str)> = CATEGORIES.iter().enumerate().map(|(i, (l, _))| (i, *l)).collect();
        let current = CATEGORIES.iter().position(|(_, f)| *f == self.discover.feed).unwrap_or(usize::MAX);
        ui.horizontal(|ui| {
            if let Some(i) = tabs(ui, &current, &cats, 14.5, accent) {
                self.discover.query.clear();
                self.discover.open(CATEGORIES[i].1.clone(), &ctx);
            }
            if let Feed::Search(q) = &self.discover.feed {
                ui.label(RichText::new(format!("“{q}” için sonuçlar")).font(theme::body(size::BODY)).color(FOG));
            }
        });
        ui.add_space(20.0);

        if let Some(err) = self.discover.error.clone() {
            if self.discover.items.is_empty() {
                ui.add_space(40.0);
                ui.label(RichText::new("motionbgs.com'a ulaşılamadı.").font(theme::bold(size::TITLE)).color(PAPER));
                ui.label(
                    RichText::new(format!("İnternet bağlantını kontrol edip tekrar dene. Ayrıntı: {err}"))
                        .font(theme::body(size::BODY))
                        .color(FOG),
                );
                ui.add_space(14.0);
                if secondary(&mut ui, "Tekrar dene").clicked() {
                    let f = self.discover.feed.clone();
                    self.discover.open(f, &ctx);
                }
                return;
            }
        }
        if self.discover.items.is_empty() {
            ui.add_space(40.0);
            if self.discover.loading {
                ui.add(egui::Spinner::new().size(22.0).color(FOG));
            } else {
                ui.label(RichText::new("Bu aramaya uyan duvar kağıdı yok.").font(theme::bold(size::LEAD)).color(PAPER));
                ui.label(RichText::new("Başka bir kelime dene ya da bir kategori seç.").font(theme::body(size::BODY)).color(FOG));
            }
            return;
        }

        let items = self.discover.items.clone();
        let mut start: Option<usize> = None;
        let mut apply: Option<String> = None;
        let mut more = false;
        let target_txt = capitalize(&self.target_dative());

        ScrollArea::vertical().id_salt("discover").auto_shrink(false).show(&mut ui, |ui| {
            let gap_x = 22.0;
            let (cols, w) = grid_layout(ui.available_width(), 240.0, gap_x);
            for (r, row) in items.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap_x;
                    for (c, it) in row.iter().enumerate() {
                        let source = it.source();
                        let owned = self.lib.entries.iter().find(|e| e.source.as_deref() == Some(source.as_str()));
                        let progress = self.downloads.progress(it.id);
                        let in_target = owned.is_some_and(|e| self.target_wallpaper().as_deref() == Some(e.id.as_str()));
                        let (meta, action) = match (owned, progress) {
                            (_, Some(p)) => (format!("İndiriliyor, %{:.0}", p * 100.0), None),
                            (Some(e), _) => (
                                self.usage_text(&e.id).unwrap_or_else(|| "Kütüphanende".into()),
                                (!in_target).then(|| format!("{target_txt} uygula")),
                            ),
                            (None, None) => (String::new(), Some("İndir ve uygula".to_string())),
                        };
                        let resp = tile(
                            ui,
                            w,
                            Tile {
                                image: Some(Image::from_uri(it.thumb_url.clone())),
                                title: &it.title,
                                meta,
                                action: action.as_deref(),
                                tag: Some(if it.uhd { "4K" } else { "HD" }),
                                progress,
                                accent,
                            },
                        );
                        if resp.clicked() && progress.is_none() {
                            match owned {
                                Some(e) if !in_target => apply = Some(e.id.clone()),
                                Some(_) => {}
                                None => start = Some(r * cols + c),
                            }
                        }
                    }
                });
                ui.add_space(22.0);
            }
            ui.add_space(4.0);
            if self.discover.loading {
                ui.add(egui::Spinner::new().size(18.0).color(FOG));
            } else if self.discover.has_more && secondary(ui, "Daha fazla göster").clicked() {
                more = true;
            }
            ui.add_space(14.0);
            ui.label(RichText::new("Duvar kağıtları motionbgs.com'dan indirilir.").font(theme::body(size::SMALL)).color(HAZE));
            ui.add_space(24.0);
        });

        if let Some(i) = start {
            self.downloads.start(&items[i], &ctx);
        }
        if let Some(id) = apply {
            self.apply_to_target(&id);
        }
        if more {
            self.discover.load_more(&ctx);
        }
    }

    fn target_choice(&mut self, ui: &mut Ui) {
        if self.displays.len() < 2 {
            return;
        }
        let mut options: Vec<(usize, String)> = vec![(0, "Tümü".into())];
        options.extend(self.displays.iter().enumerate().map(|(i, _)| (i + 1, format!("Ekran {}", i + 1))));
        let mut sel = match &self.target {
            Target::All => 0,
            Target::Screen(k) => self.screen_no(k),
        };
        let opts: Vec<(usize, &str)> = options.iter().map(|(n, s)| (*n, s.as_str())).collect();
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.label(RichText::new("Şuraya uygula").font(theme::body(size::SMALL)).color(FOG));
            if choice(ui, &mut sel, &opts) {
                self.target = if sel == 0 { Target::All } else { Target::Screen(self.displays[sel - 1].key.clone()) };
            }
        });
    }

    fn settings_page(&mut self, ui: &mut Ui) {
        let accent = self.accent();
        let mut changed = false;

        ScrollArea::vertical().id_salt("settings").auto_shrink(false).show(ui, |ui| {
            let inner = ui.max_rect().shrink2(vec2(PAD_X, 0.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(inner.min, vec2(inner.width().min(680.0), inner.height()))));
            let ui = &mut ui;
            ui.add_space(14.0);
            ui.label(RichText::new("Ayarlar").font(theme::bold(size::TITLE + 4.0)).color(PAPER));
            ui.add_space(22.0);

            group(ui, "Oynatma");
            changed |= row(ui, "Canlı duvar kağıdı", "Kapatınca oynatıcı tamamen kapanır, normal duvar kağıdın geri gelir.", |ui| {
                toggle(ui, &mut self.cfg.enabled, accent)
            });
            changed |= row(
                ui,
                "Ne zaman duraklasın",
                "Duraklayınca video çözülmez; işlemci ve ekran kartı boşta kalır.",
                |ui| {
                    choice(
                        ui,
                        &mut self.cfg.pause_mode,
                        &[
                            (PauseMode::Covered, "Pencere kaplayınca"),
                            (PauseMode::Fullscreen, "Tam ekranda"),
                            (PauseMode::Never, "Hiçbir zaman"),
                        ],
                    )
                },
            );
            changed |= row(ui, "Pildeyken duraklat", "Dizüstü bilgisayar prize takılı değilken.", |ui| {
                toggle(ui, &mut self.cfg.pause_on_battery, accent)
            });
            changed |= row(ui, "Görüntü", "Doldur ekranı kaplar ve taşan kenarları kırpar. Sığdır videonun tamamını gösterir.", |ui| {
                choice(ui, &mut self.cfg.fit, &[(Fit::Cover, "Doldur"), (Fit::Contain, "Sığdır")])
            });
            changed |= row(
                ui,
                "Keskinleştir",
                "4K videoyu ekranına küçültürken kaybolan ince çizgileri geri getirir. Ekran kartına çok az yük bindirir.",
                |ui| toggle(ui, &mut self.cfg.sharpen, accent),
            );

            ui.add_space(26.0);
            group(ui, "Sistem");
            let mut autostart = self.cfg.autostart;
            if row(ui, "Windows ile başlat", "Açılışta yalnızca hafif oynatıcı başlar, bu pencere açılmaz.", |ui| {
                toggle(ui, &mut autostart, accent)
            }) {
                self.cfg.autostart = autostart;
                player::set_autostart(autostart);
                let _ = self.cfg.save();
            }

            ui.add_space(26.0);
            group(ui, "Depolama");
            let total: u64 = self.sizes().values().sum();
            let count = self.lib.entries.len();
            row(ui, "Kütüphane", &format!("{count} duvar kağıdı, toplam {}", widgets::size_text(total)), |ui| {
                if secondary(ui, "Klasörü aç").clicked() {
                    let _ = std::process::Command::new("explorer").arg(common::videos_dir()).spawn();
                }
                false
            });
            ui.add_space(30.0);
        });

        if changed {
            self.save_and_apply();
        }
    }

    fn draw_toast(&mut self, ui: &mut Ui) {
        let Some(t) = &self.toast else { return };
        let age = t.at.elapsed().as_secs_f32();
        if age > 4.5 {
            self.toast = None;
            return;
        }
        let alpha = ((4.5 - age) / 0.3).clamp(0.0, 1.0);
        let screen = ui.ctx().content_rect();
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("toast")));
        let g = painter.layout(t.text.clone(), theme::body(size::BODY), PAPER.gamma_multiply(alpha), 460.0);
        let size = g.size() + vec2(36.0, 24.0);
        let rect = Rect::from_min_size(pos2(screen.left() + PAD_X, screen.bottom() - size.y - 24.0), size);
        painter.rect_filled(rect, CornerRadius::same(R_IMAGE), Color32::from_rgb(0x12, 0x14, 0x19).gamma_multiply(alpha));
        if t.error {
            let bar = Rect::from_min_size(rect.min, vec2(3.0, rect.height()));
            painter.rect_filled(bar, CornerRadius::same(1), ALERT.gamma_multiply(alpha));
        }
        painter.galley(rect.min + vec2(18.0, 12.0), g, PAPER);
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn group(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).font(theme::med(size::LEAD)).color(PAPER));
    ui.add_space(6.0);
}

fn row(ui: &mut Ui, title: &str, desc: &str, control: impl FnOnce(&mut Ui) -> bool) -> bool {
    let mut changed = false;
    egui::Sides::new().shrink_left().spacing(28.0).show(
        ui,
        |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).font(theme::med(size::BODY)).color(PAPER));
                ui.add_space(-5.0);
                ui.add(egui::Label::new(RichText::new(desc).font(theme::body(size::SMALL)).color(FOG)).wrap());
            });
        },
        |ui| changed = control(ui),
    );
    ui.add_space(4.0);
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, Color32::from_white_alpha(14)));
    ui.add_space(12.0);
    changed
}

fn dark_titlebar() {
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM};
    use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};
    use windows::core::BOOL;

    unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> BOOL {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == GetCurrentProcessId() && IsWindowVisible(hwnd).as_bool() {
                let on: i32 = 1;
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &on as *const _ as _, 4);
                let color = COLORREF(0x0014_110F);
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &color as *const _ as _, 4);
            }
            BOOL(1)
        }
    }
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(0));
    }
}

fn icon() -> egui::IconData {
    let img = image::load_from_memory(LOGO_256).expect("embedded logo decodes").to_rgba8();
    let (width, height) = img.dimensions();
    egui::IconData { rgba: img.into_raw(), width, height }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Lumora")
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([800.0, 560.0])
            .with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native("Lumora", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
