//! Strona montażu: kolejność i przycięcie klipów, przejścia, muzyka i zrobienie jednego filmu.
use super::{clock, dialogs::Work, library::{tag, Library}, media::{keys, Media}, style::*, sys, widgets::*};
use crate::{config::{safe_name, Config}, edit::{self, Loaded}, i18n::{self, t, tf}, montage::{self, Item, Transition}};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, ColorImage, Layout, Rect, RichText, Sense, StrokeKind, TextureHandle, Ui};
use egui_phosphor::regular as icon;
use std::{path::{Path, PathBuf}, sync::{Arc, Mutex}};

/// Folder na gotowe filmy.
const FOLDER: &str = "Montages";
const TILES: usize = 14;
const MIN_PART: f64 = 0.5;

struct Part {
    path: PathBuf,
    title: String,
    l: Arc<Loaded>,
    len: f64,
    part: (f64, f64),
}

#[derive(Default)]
struct Strip {
    found: Arc<Mutex<Vec<(usize, ColorImage)>>>,
    tiles: Vec<Option<TextureHandle>>,
    _alive: Arc<()>,
}

pub struct Montage {
    parts: Vec<Part>,
    picked: usize,
    media: Option<Media>,
    strip: Strip,
    drag: Option<bool>,
    transition: Transition,
    seconds: f64,
    music: Option<PathBuf>,
    music_volume: f32,
    sound: f32,
    height: u32,
    fps: u32,
    name: String,
    adding: Option<String>,
    error: Option<String>,
    work: Option<Work>,
}

pub enum Exit {
    Stay,
    Back,
    Watch(PathBuf),
}

impl Montage {
    pub fn new(ctx: &egui::Context, paths: Vec<PathBuf>, lib: &Library) -> Montage {
        let now = sys::local(std::time::SystemTime::now());
        let mut m = Montage {
            parts: vec![],
            picked: 0,
            media: None,
            strip: Default::default(),
            drag: None,
            transition: Transition::Fade,
            seconds: 0.5,
            music: None,
            music_volume: 0.35,
            sound: 1.0,
            height: 1080,
            fps: 60,
            name: tf("Montage {0}", &[i18n::date(now[2], now[1], Some(now[0]))]),
            adding: None,
            error: None,
            work: None,
        };
        for p in paths {
            m.add(&p, lib);
        }
        m.pick(ctx, 0);
        m
    }

    fn add(&mut self, p: &Path, lib: &Library) {
        match edit::load(p) {
            Ok(l) => {
                let len = l.clip.seconds();
                let title = lib.details(p).map_or_else(|| p.file_stem().unwrap_or_default().to_string_lossy().to_string(), |a| a.title);
                self.parts.push(Part { path: p.into(), title, l: Arc::new(l), len, part: (0.0, len) });
            }
            Err(e) => self.error = Some(tf("Can't open this clip: {0}", &[format!("{e:#}")])),
        }
    }

    fn pick(&mut self, ctx: &egui::Context, i: usize) {
        self.picked = i.min(self.parts.len().saturating_sub(1));
        let Some(p) = self.parts.get(self.picked) else {
            self.media = None;
            return;
        };
        let mut m = Media::open(ctx, &p.path, false);
        m.seek(p.part.0);
        self.media = Some(m);
        self.strip = Strip { tiles: vec![None; TILES], ..Default::default() };
        let (found, weak, path, len, ctx) = (self.strip.found.clone(), Arc::downgrade(&self.strip._alive), p.path.clone(), p.len, ctx.clone());
        std::thread::spawn(move || {
            sys::thread_init();
            sys::filmstrip(&path, len, TILES, |i, img| {
                found.lock().unwrap().push((i, img));
                ctx.request_repaint();
                weak.strong_count() > 0
            });
        });
    }

    fn movie(&self) -> montage::Movie {
        let base = match self.height { 0..=720 => 8.0, ..=1080 => 16.0, _ => 26.0 };
        montage::Movie {
            items: self.parts.iter().map(|p| Item { l: p.l.clone(), part: p.part }).collect(),
            transition: self.transition,
            seconds: self.seconds,
            music: self.music.clone(),
            music_volume: self.music_volume,
            sound: self.sound,
            height: self.height,
            fps: self.fps,
            bitrate: (base * if self.fps > 30 { 1.0 } else { 0.65 } * 1e6) as u32,
        }
    }

    fn toggle(&mut self) {
        let (Some(m), Some(p)) = (&mut self.media, self.parts.get(self.picked)) else { return };
        if m.playing {
            return m.pause();
        }
        if m.head < p.part.0 - 0.02 || m.head >= p.part.1 - 0.05 {
            m.seek(p.part.0);
        }
        m.play();
    }

    pub fn show(&mut self, ui: &mut Ui, lib: &mut Library, cfg: &Config) -> Exit {
        let mut exit = Exit::Stay;
        if let Some(m) = &mut self.media {
            m.update(ui.ctx());
            let end = self.parts[self.picked].part.1;
            if m.playing && m.head >= end {
                m.pause();
                m.seek(end);
            }
        }
        if self.work.is_none() && self.adding.is_none() {
            let (space, step) = keys(ui);
            if space {
                self.toggle();
            }
            if let Some(m) = self.media.as_mut().filter(|_| step != 0.0) {
                m.seek(m.head + step);
            }
        }
        let movie = self.movie();
        let length = movie.length();
        ui.horizontal(|ui| {
            ui.set_min_height(44.0);
            if ghost(ui, icon::ARROW_LEFT, t("Back to the library"), 24.0, TEXT).clicked() {
                exit = Exit::Back;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ok = !self.parts.is_empty() && length <= montage::LONGEST;
                if primary(ui, icon::FILM_REEL, t("Create movie"), ok).clicked() {
                    self.start(ui.ctx(), cfg);
                }
                ui.add_space(10.0);
                ui.label(title(16.0, clock(length.round())));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.label(title(25.0, t("Montage")));
                    ui.label(RichText::new(i18n::clips(self.parts.len())).size(17.0).color(MUTED));
                });
            });
        });
        ui.add_space(4.0);
        if let Some(e) = self.error.clone() {
            if ui.add(egui::Label::new(RichText::new(e).color(WARN)).wrap().sense(Sense::click())).clicked() {
                self.error = None;
            }
            ui.add_space(6.0);
        }
        let full = ui.available_rect_before_wrap();
        let side = 420.0f32.min(full.width() * 0.44);
        let bottom = full.bottom() - 14.0;
        let left = Rect::from_min_max(full.min, pos2(full.right() - side - 14.0, bottom));
        let right = Rect::from_min_max(pos2(full.right() - side, full.top()), pos2(full.right(), bottom));
        self.stage(&mut ui.new_child(egui::UiBuilder::new().max_rect(left).id_salt("stage")));
        self.side(&mut ui.new_child(egui::UiBuilder::new().max_rect(right).id_salt("side")), lib);
        self.adder(ui.ctx(), lib);
        if let Some(p) = self.progress(ui.ctx(), lib) {
            exit = Exit::Watch(p);
        }
        exit
    }

    fn start(&mut self, ctx: &egui::Context, cfg: &Config) {
        if let Some(m) = &mut self.media {
            m.pause();
        }
        let m = self.movie();
        let dir = sys::clips_folder(cfg).join(FOLDER);
        let to = edit::free_name(&dir, &safe_name(&self.name.replace(':', "-")));
        let _ = std::fs::create_dir_all(&dir);
        let file = to.clone();
        self.work = Some(Work::run(ctx, to, move |p| sys::movie(&m, &file, p)));
    }

    /// Okno postępu; oddaje gotowy film, gdy ktoś chce go obejrzeć.
    fn progress(&mut self, ctx: &egui::Context, lib: &mut Library) -> Option<PathBuf> {
        let w = self.work.as_ref()?;
        let result = w.result.lock().unwrap().clone();
        let (part, to) = (w.part(), w.to.clone());
        let (mut close, mut watch) = (false, false);
        dialog(ctx, "movie", 480.0, icon::FILM_REEL, t("Montage"), |ui| {
            match &result {
                None => {
                    ui.label(title(15.0, tf("Creating the movie: {0}%", &[format!("{:.0}", part * 100.0)])));
                    ui.add_space(12.0);
                    bar(ui, 480.0, 8.0, part, accent());
                    ui.add_space(20.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = button_h(ui, 42.0, Kind::Plain, "", t("Cancel"), true).clicked();
                    });
                }
                Some(Ok(())) => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon::CHECK_CIRCLE).size(26.0).color(accent_text()));
                        ui.add(egui::Label::new(title(15.0, tf("Ready: {0}", &[to.file_stem().unwrap_or_default().to_string_lossy().to_string()]))).truncate());
                    });
                    ui.add_space(20.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        watch = button_h(ui, 42.0, Kind::Main, icon::PLAY, t("Watch"), true).clicked();
                        ui.add_space(6.0);
                        if button_h(ui, 42.0, Kind::Plain, icon::FOLDER_OPEN, t("Show in folder"), true).clicked() {
                            sys::reveal(&to);
                        }
                        ui.add_space(6.0);
                        close = button_h(ui, 42.0, Kind::Plain, "", t("Close"), true).clicked();
                    });
                }
                Some(Err(e)) => {
                    ui.add(egui::Label::new(RichText::new(tf("The movie wasn't created: {0}", &[e.clone()])).color(WARN)).wrap());
                    ui.add_space(20.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = button_h(ui, 42.0, Kind::Plain, "", t("Back"), true).clicked();
                    });
                }
            }
        });
        if close || watch {
            self.work = None;
            lib.refresh();
        }
        watch.then_some(to)
    }

    fn stage(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        ui.painter().rect(full, 9.0, panel(), line(1.0, EDGE), StrokeKind::Inside);
        let Some(p) = self.parts.get(self.picked) else {
            let c = full.center();
            ui.painter().text(c - vec2(0.0, 40.0), Align2::CENTER_CENTER, icon::FILM_REEL, body(56.0), EDGE);
            ui.painter().text(c + vec2(0.0, 16.0), Align2::CENTER_CENTER, t("Join your best clips into one movie"), strong(18.0), TEXT);
            let mut u = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(c + vec2(0.0, 62.0), vec2(200.0, 42.0))).layout(Layout::top_down(Align::Center)));
            if button_h(&mut u, 42.0, Kind::Main, icon::PLUS, t("Add clips"), true).clicked() {
                self.adding = Some(String::new());
            }
            return;
        };
        let (len, part) = (p.len, p.part);
        let area = Rect::from_min_max(full.min + vec2(1.0, 1.0), pos2(full.right() - 1.0, full.bottom() - 128.0));
        let r = ui.interact(area, ui.id().with("video"), Sense::click());
        if let Some(m) = &self.media {
            m.draw(ui, area, 8.0);
        }
        let (head, playing) = self.media.as_ref().map_or((0.0, false), |m| (m.head, m.playing));
        let row = Rect::from_min_max(pos2(full.left() + 16.0, area.bottom() + 6.0), pos2(full.right() - 16.0, area.bottom() + 42.0));
        let y = row.center().y;
        ui.painter().text(pos2(row.left(), y), Align2::LEFT_CENTER, format!("{} / {}", clock(head), clock(len.round())), body(14.5), TEXT);
        ui.painter().text(pos2(row.right(), y), Align2::RIGHT_CENTER, tf("Selection: {0}", &[clock((part.1 - part.0).round())]), body(14.5), MUTED);
        let b = Rect::from_center_size(row.center(), vec2(40.0, 34.0));
        let play = ui.interact(b, ui.id().with("play"), Sense::click());
        let hint = if playing { t("Pause (Space)") } else { t("Play (Space)") };
        play.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint));
        if playing {
            for dx in [-5.0, 5.0] {
                ui.painter().rect_filled(Rect::from_center_size(b.center() + vec2(dx, 0.0), vec2(5.5, 20.0)), 1.5, TEXT);
            }
        } else {
            super::library::play_mark(ui.painter(), b.center(), 10.5, TEXT);
        }
        if play.on_hover_text(hint).clicked() || r.clicked() {
            self.toggle();
        }
        let track = Rect::from_min_max(pos2(full.left() + 22.0, full.bottom() - 74.0), pos2(full.right() - 22.0, full.bottom() - 18.0));
        self.range(ui, track, len);
    }

    /// Pasek z klatkami i dwoma uchwytami: co z klipu trafi do filmu.
    fn range(&mut self, ui: &mut Ui, track: Rect, len: f64) {
        for (i, img) in self.strip.found.lock().unwrap().drain(..) {
            self.strip.tiles[i] = Some(ui.ctx().load_texture(format!("strip{i}"), img, egui::TextureOptions::LINEAR));
        }
        let r = ui.interact(track.expand2(vec2(12.0, 4.0)), ui.id().with("range"), Sense::click_and_drag());
        let x = |v: f64| track.left() + (v / len.max(1e-3)) as f32 * track.width();
        let at = |px: f32| (((px - track.left()) / track.width()) as f64 * len).clamp(0.0, len);
        let part = &mut self.parts[self.picked].part;
        let near = |m: egui::Pos2, p: (f64, f64)| {
            let (a, b) = ((m.x - x(p.0)).abs(), (m.x - x(p.1)).abs());
            (a.min(b) <= 13.0).then_some(a <= b)
        };
        if r.drag_started() || r.clicked() {
            self.drag = ui.input(|i| i.pointer.press_origin()).and_then(|m| near(m, *part));
        }
        if let Some(m) = r.interact_pointer_pos() {
            let mut v = at(m.x);
            let least = MIN_PART.min(len);
            match self.drag {
                Some(true) => {
                    part.0 = v.min(part.1 - least).max(0.0);
                    v = part.0;
                }
                Some(false) => {
                    part.1 = v.max(part.0 + least).min(len);
                    v = part.1;
                }
                None => {}
            }
            if let Some(md) = self.media.as_mut().filter(|md| (md.head - v).abs() > 1e-4) {
                md.seek(v);
            }
        }
        if !r.is_pointer_button_down_on() {
            self.drag = None;
        }
        if r.hover_pos().is_some_and(|m| near(m, *part).is_some()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        let p = ui.painter();
        p.rect_filled(track, 7.0, well());
        let film = p.with_clip_rect(track);
        let w = track.width() / TILES as f32;
        for (i, tex) in self.strip.tiles.iter().enumerate() {
            if let Some(tex) = tex {
                let share = (w / (track.height() * 16.0 / 9.0)).min(1.0);
                let uv = Rect::from_min_max(pos2(0.5 - share / 2.0, 0.0), pos2(0.5 + share / 2.0, 1.0));
                film.image(tex.id(), Rect::from_min_size(pos2(track.left() + w * i as f32, track.top()), vec2(w, track.height())), uv, Color32::WHITE);
            }
        }
        let keep = Rect::from_min_max(pos2(x(part.0), track.top()), pos2(x(part.1), track.bottom()));
        for d in [Rect::from_min_max(track.min, pos2(keep.left(), track.bottom())), Rect::from_min_max(pos2(keep.right(), track.top()), track.max)] {
            film.rect_filled(d, 0.0, Color32::from_black_alpha(165));
        }
        p.rect_stroke(keep, 6.0, line(2.5, accent()), StrokeKind::Outside);
        for px in [keep.left(), keep.right()] {
            let g = Rect::from_center_size(pos2(px, keep.center().y), vec2(15.0, 31.0));
            p.rect_filled(g, 5.0, accent());
            for dx in [-2.5, 2.5] {
                p.vline(px + dx, g.center().y - 6.5..=g.center().y + 6.5, line(2.0, on_accent()));
            }
        }
        let hx = x(self.media.as_ref().map_or(0.0, |m| m.head));
        p.vline(hx, track.top() - 4.0..=track.bottom() + 4.0, line(2.0, Color32::WHITE));
    }

    fn side(&mut self, ui: &mut Ui, lib: &mut Library) {
        let full = ui.max_rect();
        ui.painter().rect(full, 9.0, panel(), line(1.0, EDGE), StrokeKind::Inside);
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(full.shrink2(vec2(16.0, 12.0))));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut inner, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal(|ui| {
                ui.set_min_height(38.0);
                ui.label(title(17.0, t("Clips")));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if secondary(ui, icon::PLUS, t("Add clips"), true).clicked() {
                        self.adding = Some(String::new());
                    }
                });
            });
            ui.add_space(6.0);
            self.list(ui, lib);
            ui.add_space(10.0);
            let w = (ui.available_width() * 0.56).min(230.0);
            row(ui, t("Transition"), t("How one clip changes into the next."), |ui| {
                select(ui, w, &mut self.transition, &[(Transition::Cut, t("None|transition").into()), (Transition::Fade, t("Crossfade").into()), (Transition::Black, t("Through black").into())]);
            });
            if self.transition != Transition::Cut {
                row(ui, t("Transition length"), "", |ui| {
                    let o = [0.25, 0.5, 1.0, 1.5].map(|v| (v, format!("{} s", i18n::dec(v.to_string()))));
                    select(ui, w, &mut self.seconds, &o);
                });
            }
            let music = self.music.as_ref().map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string());
            row(ui, t("Music"), "", |ui| {
                if music.is_some() && ghost(ui, icon::X, t("Remove music"), 17.0, MUTED).clicked() {
                    self.music = None;
                }
                if secondary(ui, icon::MUSIC_NOTES, if music.is_some() { t("Change") } else { t("Choose a file") }, true).clicked() {
                    if let Some(p) = sys::pick_music() {
                        self.music = Some(p);
                    }
                }
            });
            if let Some(n) = music {
                ui.add(egui::Label::new(small(n)).truncate());
                ui.add_space(4.0);
                volume_row(ui, t("Music volume"), &mut self.music_volume, 1.0);
                ui.add(egui::Label::new(small(t("Use music you have the rights to. Sites like YouTube may mute or block other music."))).wrap());
                ui.add_space(6.0);
            }
            volume_row(ui, t("Clip volume"), &mut self.sound, 1.5);
            row(ui, t("Resolution"), "", |ui| select(ui, w, &mut self.height, &[720, 1080, 1440].map(|h| (h, format!("{h}p")))));
            row(ui, t("Frame rate"), "", |ui| select(ui, w, &mut self.fps, &[30, 60].map(|f| (f, format!("{f} FPS")))));
            row(ui, t("Name"), "", |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.name).margin(egui::Margin::symmetric(12, 8)).char_limit(80).desired_width(w + 40.0));
            });
            ui.add_space(8.0);
            ui.label(small(tf("About {0}", &[super::size_text(self.movie().bytes())])));
        });
    }

    fn list(&mut self, ui: &mut Ui, lib: &mut Library) {
        let n = self.parts.len();
        let (mut pick, mut swap, mut remove) = (None, None, None);
        for (i, p) in self.parts.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
            let card = r.shrink2(vec2(0.0, 3.0));
            let c = ui.interact(card, ui.id().with(("part", i)), Sense::click());
            c.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &p.title));
            let on = i == self.picked;
            ui.painter().rect(card, 7.0, if on || c.hovered() { control() } else { Color32::TRANSPARENT }, line(if on { 1.6 } else { 1.0 }, if on { accent() } else { EDGE }), StrokeKind::Inside);
            let pic = Rect::from_min_size(card.min + vec2(5.0, 5.0), vec2(82.0, 46.0));
            ui.painter().rect_filled(pic, 5.0, well());
            if let Some(tex) = lib.thumb(&p.path) {
                egui::Image::new(&tex).corner_radius(5.0).paint_at(ui, pic);
            }
            tag(ui, pos2(pic.left() + 4.0, pic.top() + 4.0), Align2::LEFT_TOP, &(i + 1).to_string());
            let mut u = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(pic.right() + 10.0, card.top()), card.max - vec2(8.0, 0.0))).id_salt(("row", i)).layout(Layout::right_to_left(Align::Center)));
            u.spacing_mut().item_spacing.x = 4.0;
            if ghost(&mut u, icon::X, t("Remove from the movie"), 17.0, MUTED).clicked() {
                remove = Some(i);
            }
            u.add_enabled_ui(i + 1 < n, |ui| {
                if ghost(ui, icon::ARROW_DOWN, t("Move down"), 18.0, if i + 1 < n { TEXT } else { EDGE }).clicked() {
                    swap = Some((i, i + 1));
                }
            });
            u.add_enabled_ui(i > 0, |ui| {
                if ghost(ui, icon::ARROW_UP, t("Move up"), 18.0, if i > 0 { TEXT } else { EDGE }).clicked() {
                    swap = Some((i, i - 1));
                }
            });
            u.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.add_space(9.0);
                ui.add(egui::Label::new(title(14.5, &p.title)).truncate().selectable(false));
                ui.add_space(3.0);
                let whole = p.part.1 - p.part.0 > p.len - 0.01;
                let s = if whole { clock(p.len.round()) } else { format!("{} – {}", clock(p.part.0), clock(p.part.1)) };
                ui.add(egui::Label::new(small(s)).selectable(false));
            });
            if c.clicked() {
                pick = Some(i);
            }
        }
        if n == 0 {
            ui.add(egui::Label::new(muted(t("Add at least one clip."))).wrap());
        }
        if let Some((a, b)) = swap {
            self.parts.swap(a, b);
            // Wybrany klip zostaje wybrany, razem z otwartym podglądem.
            self.picked = if self.picked == a { b } else if self.picked == b { a } else { self.picked };
        } else if let Some(i) = remove {
            self.parts.remove(i);
            if i < self.picked {
                self.picked -= 1;
            } else if i == self.picked {
                self.pick(ui.ctx(), i);
            }
        } else if let Some(i) = pick.filter(|&i| i != self.picked) {
            self.pick(ui.ctx(), i);
        }
    }

    /// Wybór klipów z biblioteki.
    fn adder(&mut self, ctx: &egui::Context, lib: &mut Library) {
        let Some(mut search) = self.adding.take() else { return };
        let mut done = false;
        let was_empty = self.parts.is_empty();
        let closed = dialog(ctx, "add", 560.0, icon::PLUS_CIRCLE, t("Add clips"), |ui| {
            ui.add(egui::TextEdit::singleline(&mut search).margin(egui::Margin::symmetric(12, 9)).desired_width(560.0 - 24.0).hint_text(muted(t("Search clips..."))));
            ui.add_space(10.0);
            let q = search.trim().to_lowercase();
            let all = lib.all();
            let shown: Vec<_> = all.iter().filter(|c| q.is_empty() || format!("{} {}", c.1.title, c.1.game).to_lowercase().contains(&q)).collect();
            egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, false]).show_rows(ui, 58.0, shown.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (path, about) in &shown[range] {
                    let count = self.parts.iter().filter(|p| &p.path == path).count();
                    let (r, c) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
                    c.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &about.title));
                    if c.hovered() {
                        ui.painter().rect_filled(r, 7.0, control());
                    }
                    let pic = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(82.0, 46.0));
                    ui.painter().rect_filled(pic, 5.0, well());
                    if let Some(tex) = lib.thumb(path) {
                        egui::Image::new(&tex).corner_radius(5.0).paint_at(ui, pic);
                    }
                    let x = pic.right() + 12.0;
                    let p = ui.painter().with_clip_rect(Rect::from_min_max(pos2(x, r.top()), pos2(r.right() - 100.0, r.bottom())));
                    p.text(pos2(x, r.center().y - 10.0), Align2::LEFT_CENTER, &about.title, strong(14.5), TEXT);
                    p.text(pos2(x, r.center().y + 10.0), Align2::LEFT_CENTER, format!("{}   {}", about.game, clock(about.seconds.round())), body(13.0), MUTED);
                    let (i, color) = if count > 0 { (icon::CHECK, accent_text()) } else { (icon::PLUS, MUTED) };
                    ui.painter().text(pos2(r.right() - 20.0, r.center().y), Align2::CENTER_CENTER, i, body(19.0), color);
                    if count > 1 {
                        ui.painter().text(pos2(r.right() - 38.0, r.center().y), Align2::RIGHT_CENTER, format!("{count}×"), body(13.5), accent_text());
                    }
                    if c.clicked() {
                        self.add(path, lib);
                    }
                }
            });
            ui.add_space(16.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                done = button_h(ui, 42.0, Kind::Main, "", t("Done"), true).clicked();
                ui.add_space(10.0);
                ui.label(muted(i18n::clips(self.parts.len())));
            });
        });
        if was_empty && !self.parts.is_empty() {
            self.pick(ctx, 0);
        }
        if !done && !closed {
            self.adding = Some(search);
        }
    }
}
