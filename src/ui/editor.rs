//! Edytor: podział i przycinanie na osi czasu, kadr, tempo i głośność ścieżek.
use super::{clock, media::{keys, Media}, style::*, sys, watch::{speed_text, SPEEDS}, widgets::*};
use crate::{export::Plan, i18n::{dec, t, tf}};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, ColorImage, Key, Layout, Rect, RichText, Sense, StrokeKind, TextureHandle, Ui};
use egui_phosphor::regular as icon;
use std::{path::{Path, PathBuf}, sync::{Arc, Mutex}};

const TILES: usize = 24;
const WAVE: usize = 1600;
const MIN_CUT: f64 = 0.2;
const ASPECTS: [(Option<(u32, u32)>, &str); 5] =
    [(None, "Original"), (Some((16, 9)), "16:9"), (Some((9, 16)), "9:16"), (Some((1, 1)), "1:1"), (Some((4, 3)), "4:3")];

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    From(usize),
    To(usize),
    Head,
}

#[derive(Clone, PartialEq)]
struct Edit {
    parts: Vec<(f64, f64)>,
    aspect: Option<(u32, u32)>,
    speed: f64,
    gains: Vec<f32>,
}

/// Dane dorabiane w tle: miniatury i fale.
#[derive(Default)]
struct Extra {
    tiles: Vec<(usize, ColorImage)>,
    wave: Vec<(usize, usize, f32)>,
}

pub struct Editor {
    pub path: PathBuf,
    media: Media,
    now: Edit,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// Stan sprzed trwającego przeciągania.
    before: Option<Edit>,
    picked: usize,
    drag: Option<Drag>,
    view: (f64, f64),
    extra: Arc<Mutex<Extra>>,
    tiles: Vec<Option<TextureHandle>>,
    waves: Vec<Vec<f32>>,
    names: Vec<String>,
    /// Trzymany tylko po to, żeby zamknięcie edytora przerwało pracę w tle.
    _alive: Arc<()>,
}

pub struct ExportJob {
    pub path: PathBuf,
    pub l: Arc<crate::edit::Loaded>,
    pub plan: Plan,
    pub preview: Option<TextureHandle>,
}

pub enum Exit {
    Stay,
    Back,
    Export(Box<ExportJob>),
}

fn precise(t: f64) -> String {
    let c = (t.max(0.0) * 100.0).round() as u64;
    dec(format!("{:02}:{:02}.{:02}", c / 6000, c / 100 % 60, c % 100))
}

/// Ikona, nazwa i kolor ścieżki. Starsze klipy mają polskie nazwy ścieżek.
fn track_look(raw: &str) -> (&'static str, String, Color32) {
    match raw {
        "Game" | "Gra" => (icon::SPEAKER_HIGH, t("Game").into(), accent()),
        "Microphone" | "Mikrofon" => (icon::MICROPHONE, t("Microphone").into(), VOICE),
        "Discord" => (icon::DISCORD_LOGO, "Discord".into(), BLURPLE),
        "Mix" | "Miks" => (icon::SPEAKER_HIGH, t("Sound").into(), accent()),
        other => (icon::SPEAKER_HIGH, other.into(), accent()),
    }
}

impl Editor {
    pub fn open(ctx: &egui::Context, path: &Path) -> Editor {
        let media = Media::open(ctx, path, true);
        let len = media.len;
        let stems = media.l.as_ref().map(|l| l.stems()).unwrap_or_default();
        let names = media.l.as_ref().map(|l| stems.iter().map(|&s| l.names[s].clone()).collect()).unwrap_or_default();
        let extra: Arc<Mutex<Extra>> = Default::default();
        let alive = Arc::new(());
        if let Ok(l) = &media.l {
            let (e, p, c, weak) = (extra.clone(), path.to_path_buf(), ctx.clone(), Arc::downgrade(&alive));
            std::thread::spawn(move || {
                sys::thread_init();
                sys::filmstrip(&p, len, TILES, |i, img| {
                    e.lock().unwrap().tiles.push((i, img));
                    c.request_repaint();
                    weak.strong_count() > 0
                });
            });
            let (e, l, c, weak, stems) = (extra.clone(), l.clone(), ctx.clone(), Arc::downgrade(&alive), stems.clone());
            std::thread::spawn(move || {
                sys::thread_init();
                sys::peaks(l, &stems, WAVE, |k, i, v| {
                    e.lock().unwrap().wave.push((k, i, v));
                    if i % 50 == 0 {
                        c.request_repaint();
                    }
                    weak.strong_count() > 0
                });
            });
        }
        Editor {
            path: path.into(),
            now: Edit { parts: vec![(0.0, len)], aspect: None, speed: 1.0, gains: vec![1.0; stems.len()] },
            undo: vec![],
            redo: vec![],
            before: None,
            picked: 0,
            drag: None,
            view: (0.0, len),
            extra,
            tiles: vec![None; TILES],
            waves: vec![vec![0.0; WAVE]; stems.len()],
            names,
            _alive: alive,
            media,
        }
    }

    /// Zapamiętuje stan przed zmianą.
    fn commit(&mut self, before: Edit) {
        if before != self.now {
            self.undo.push(before);
            self.redo.clear();
        }
    }
    fn change(&mut self, f: impl FnOnce(&mut Editor)) {
        let before = self.now.clone();
        f(self);
        self.commit(before);
        self.sync();
    }
    /// Przenosi ustawienia do odtwarzacza.
    fn sync(&mut self) {
        self.picked = self.picked.min(self.now.parts.len() - 1);
        self.media.gains(&self.now.gains);
        if self.media.speed != self.now.speed {
            self.media.set_speed(self.now.speed);
        }
    }
    fn step(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(e) = from.pop() {
            to.push(std::mem::replace(&mut self.now, e));
            self.sync();
        }
    }

    fn part_at(&self, x: f64) -> Option<usize> {
        self.now.parts.iter().position(|p| x >= p.0 && x < p.1)
    }
    fn can_split(&self) -> bool {
        self.part_at(self.media.head).is_some_and(|i| {
            let p = self.now.parts[i];
            self.media.head - p.0 >= MIN_CUT && p.1 - self.media.head >= MIN_CUT
        })
    }
    fn split(&mut self) {
        if !self.can_split() {
            return;
        }
        self.change(|e| {
            let i = e.part_at(e.media.head).unwrap();
            let (a, b) = e.now.parts[i];
            e.now.parts[i] = (a, e.media.head);
            e.now.parts.insert(i + 1, (e.media.head, b));
            e.picked = i + 1;
        });
    }
    /// Granice, w których może się poruszać fragment `i`.
    fn bounds(&self, i: usize) -> (f64, f64) {
        let p = &self.now.parts;
        (if i > 0 { p[i - 1].1 } else { 0.0 }, p.get(i + 1).map_or(self.media.len, |n| n.0))
    }
    fn trim(&mut self, start: bool) {
        self.change(|e| {
            let i = e.picked;
            let (lo, hi) = e.bounds(i);
            let h = e.media.head;
            let p = &mut e.now.parts[i];
            if start { p.0 = h.clamp(lo, p.1 - MIN_CUT) } else { p.1 = h.clamp(p.0 + MIN_CUT, hi) }
        });
    }
    fn delete(&mut self) {
        if self.now.parts.len() > 1 {
            self.change(|e| {
                e.now.parts.remove(e.picked);
            });
        }
    }

    fn toggle(&mut self) {
        if self.media.playing {
            return self.media.pause();
        }
        let h = self.media.head;
        let next = self.now.parts.iter().find(|p| p.1 > h + 0.05).copied();
        match next {
            Some(p) if h < p.0 => self.media.seek(p.0),
            Some(_) => {}
            None => self.media.seek(self.now.parts[0].0),
        }
        self.media.play();
    }

    fn update(&mut self, ui: &Ui) {
        self.media.update(ui.ctx());
        if self.media.playing {
            // Wycięte miejsca przeskakujemy, więc podgląd jest taki jak gotowy film.
            let h = self.media.head;
            if self.part_at(h).is_none() {
                match self.now.parts.iter().find(|p| p.0 > h) {
                    Some(p) => self.media.seek(p.0),
                    None => {
                        self.media.pause();
                        let end = self.now.parts.last().unwrap().1;
                        self.media.seek(end);
                    }
                }
            }
        }
        let mut e = self.extra.lock().unwrap();
        for (i, img) in e.tiles.drain(..) {
            self.tiles[i] = Some(ui.ctx().load_texture(format!("tile{i}"), img, egui::TextureOptions::LINEAR));
        }
        for (k, i, v) in e.wave.drain(..) {
            self.waves[k][i] = v;
        }
        drop(e);

        let (space, step) = keys(ui);
        if space {
            self.toggle();
        }
        if step != 0.0 {
            self.media.seek(self.media.head + step);
        }
        if ui.ctx().memory(|m| m.focused().is_some()) {
            return;
        }
        let k = |k: Key| ui.input(|i| i.key_pressed(k) && i.modifiers.is_none());
        if k(Key::I) {
            self.trim(true);
        } else if k(Key::O) {
            self.trim(false);
        } else if k(Key::S) {
            self.split();
        } else if k(Key::Delete) {
            self.delete();
        }
        let (z, y) = ui.input_mut(|i| {
            let redo = i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::Z) || i.consume_key(egui::Modifiers::COMMAND, Key::Y);
            (i.consume_key(egui::Modifiers::COMMAND, Key::Z), redo)
        });
        if z || y {
            self.step(z);
        }
    }

    fn plan(&self) -> Option<Plan> {
        let l = self.media.l.as_ref().ok()?;
        // Samo podzielenie niczego nie wycina, więc nie może wymuszać ponownego kodowania.
        let mut parts: Vec<(f64, f64)> = Vec::new();
        for &p in &self.now.parts {
            match parts.last_mut() {
                Some(l) if (p.0 - l.1).abs() < 1e-6 => l.1 = p.1,
                _ => parts.push(p),
            }
        }
        Some(Plan { parts, aspect: self.now.aspect, speed: self.now.speed, gains: self.now.gains.clone(), ..Plan::whole(l) })
    }

    pub fn show(&mut self, ui: &mut Ui, name: Option<&str>) -> Exit {
        self.update(ui);
        let mut exit = Exit::Stay;
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        ui.horizontal(|ui| {
            ui.set_min_height(44.0);
            if ghost(ui, icon::ARROW_LEFT, t("Back to the clip"), 24.0, TEXT).clicked() {
                exit = Exit::Back;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary(ui, icon::DOWNLOAD_SIMPLE, t("Export"), self.media.l.is_ok()).clicked() {
                    self.media.pause();
                    if let (Some(plan), Ok(l)) = (self.plan(), &self.media.l) {
                        exit = Exit::Export(Box::new(ExportJob { path: self.path.clone(), l: l.clone(), plan, preview: self.media.screen.clone() }));
                    }
                }
                ui.add_space(8.0);
                if icon_button(ui, icon::ARROW_BEND_UP_RIGHT, t("Redo (Ctrl+Y)"), !self.redo.is_empty()).clicked() {
                    self.step(false);
                }
                if icon_button(ui, icon::ARROW_BEND_UP_LEFT, t("Undo (Ctrl+Z)"), !self.undo.is_empty()).clicked() {
                    self.step(true);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    let room = ui.available_width() - 90.0;
                    ui.scope(|ui| {
                        ui.set_max_width(room);
                        ui.add(egui::Label::new(title(25.0, name.unwrap_or(&stem))).truncate());
                    });
                    ui.label(RichText::new(t("Editor")).size(18.0).color(MUTED));
                });
            });
        });
        ui.add_space(4.0);
        if let Err(e) = &self.media.l {
            ui.label(RichText::new(tf("Can't open this clip: {0}", &[e.clone()])).color(WARN));
            return exit;
        }
        let full = ui.available_rect_before_wrap();
        let low = 180.0 + 34.0 * self.names.len().max(1) as f32;
        let side = 402.0f32.min(full.width() * 0.4);
        let cut = full.bottom() - low - 14.0;
        let left = Rect::from_min_max(full.min, pos2(full.right() - side - 14.0, cut - 13.0));
        let right = Rect::from_min_max(pos2(full.right() - side, full.top()), pos2(full.right(), cut - 13.0));
        self.stage(&mut ui.new_child(egui::UiBuilder::new().max_rect(left).id_salt("stage")));
        self.side(&mut ui.new_child(egui::UiBuilder::new().max_rect(right).id_salt("side")));
        self.lower(&mut ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(full.left(), cut), pos2(full.right(), full.bottom() - 14.0))).id_salt("low")));
        exit
    }

    fn stage(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        ui.painter().rect(full, 9.0, panel(), line(1.0, EDGE), StrokeKind::Inside);
        let area = Rect::from_min_max(full.min + vec2(1.0, 1.0), pos2(full.right() - 1.0, full.bottom() - 62.0));
        let r = ui.interact(area, ui.id().with("video"), Sense::click());
        let pic = self.media.draw(ui, area, 8.0);
        if let Some((a, b)) = self.now.aspect.filter(|_| self.media.screen.is_some()) {
            // Część poza kadrem zostaje widoczna, ale przyciemniona.
            let want = a as f32 / b as f32;
            let size = if pic.width() / pic.height() > want { vec2(pic.height() * want, pic.height()) } else { vec2(pic.width(), pic.width() / want) };
            let keep = Rect::from_center_size(pic.center(), size);
            let dark = Color32::from_black_alpha(170);
            for r in [
                Rect::from_min_max(pic.min, pos2(keep.left(), pic.bottom())),
                Rect::from_min_max(pos2(keep.right(), pic.top()), pic.max),
                Rect::from_min_max(pic.min, pos2(pic.right(), keep.top())),
                Rect::from_min_max(pos2(pic.left(), keep.bottom()), pic.max),
            ] {
                if r.width() > 0.5 && r.height() > 0.5 {
                    ui.painter().rect_filled(r, 0.0, dark);
                }
            }
            ui.painter().rect_stroke(keep, 0.0, line(1.5, accent()), StrokeKind::Inside);
        }
        if r.clicked() {
            self.toggle();
        }
        let bar = Rect::from_min_max(pos2(full.left() + 13.0, full.bottom() - 60.0), pos2(full.right() - 13.0, full.bottom() - 36.0));
        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(bar).id_salt("seek"));
        let mut at = self.media.head as f32;
        if slider(&mut b, bar.width(), &mut at, 0.0..=self.media.len.max(0.01) as f32).changed() {
            self.media.seek(at as f64);
        }
        let row = Rect::from_min_max(pos2(full.left() + 16.0, full.bottom() - 38.0), pos2(full.right() - 12.0, full.bottom() - 3.0));
        let y = row.center().y;
        ui.painter().text(pos2(row.left(), y), Align2::LEFT_CENTER, format!("{} / {}", clock(self.media.head), clock(self.media.len.round())), body(14.5), TEXT);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(pos2(row.center().x, y), vec2(150.0, 34.0))).layout(Layout::left_to_right(Align::Center)));
        c.spacing_mut().item_spacing.x = 16.0;
        if ghost(&mut c, icon::SKIP_BACK, t("Previous cut"), 20.0, TEXT).clicked() {
            let h = self.media.head;
            let to = self.edges().into_iter().rev().find(|&e| e < h - 0.1).unwrap_or(0.0);
            self.media.seek(to);
        }
        let (r, p) = c.allocate_exact_size(vec2(36.0, 34.0), Sense::click());
        let hint = if self.media.playing { t("Pause (Space)") } else { t("Play (Space)") };
        p.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint));
        if self.media.playing {
            for dx in [-5.0, 5.0] {
                c.painter().rect_filled(Rect::from_center_size(r.center() + vec2(dx, 0.0), vec2(5.5, 20.0)), 1.5, TEXT);
            }
        } else {
            super::library::play_mark(c.painter(), r.center(), 10.5, TEXT);
        }
        if p.on_hover_text(hint).clicked() {
            self.toggle();
        }
        if ghost(&mut c, icon::SKIP_FORWARD, t("Next cut"), 20.0, TEXT).clicked() {
            let h = self.media.head;
            let to = self.edges().into_iter().find(|&e| e > h + 0.1).unwrap_or(self.media.len);
            self.media.seek(to);
        }
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)).id_salt("vol"));
        if row.width() > 470.0 {
            let mut v = self.media.volume;
            if slider(&mut c, 90.0, &mut v, 0.0..=1.0).changed() {
                self.media.set_volume(v);
            }
        }
        let quiet = self.media.volume < 0.01;
        if ghost(&mut c, if quiet { icon::SPEAKER_X } else { icon::SPEAKER_HIGH }, if quiet { t("Unmute") } else { t("Mute") }, 21.0, TEXT).clicked() {
            self.media.set_volume(if quiet { 1.0 } else { 0.0 });
        }
    }

    fn edges(&self) -> Vec<f64> {
        self.now.parts.iter().flat_map(|p| [p.0, p.1]).collect()
    }

    fn side(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        ui.painter().rect(full, 9.0, panel(), line(1.0, EDGE), StrokeKind::Inside);
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(full.shrink2(vec2(20.0, 12.0))));
        let before = self.now.clone();
        let mut held = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut inner, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.label(RichText::new(icon::SLIDERS_HORIZONTAL).size(26.0).color(accent_text()));
                ui.label(title(18.5, t("Clip settings")));
            });
            ui.add_space(4.0);
            let w = (ui.available_width() * 0.62).min(236.0);
            let line_of = |ui: &mut Ui, name: &str, f: &mut dyn FnMut(&mut Ui)| {
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 38.0), Layout::right_to_left(Align::Center), |ui| {
                    f(ui);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(name).size(14.5)).truncate()));
                });
            };
            line_of(ui, t("Format"), &mut |ui| {
                select(ui, w, &mut self.now.aspect, &ASPECTS.map(|(a, n)| (a, if a.is_none() { t("Original").into() } else { n.into() })));
            });
            line_of(ui, t("Speed"), &mut |ui| {
                select(ui, w, &mut self.now.speed, &SPEEDS.map(|v| (v, speed_text(v))));
            });
            ui.add_space(8.0);
            let y = ui.cursor().top();
            ui.painter().hline(ui.max_rect().x_range(), y, line(1.0, EDGE));
            ui.add_space(12.0);
            ui.label(title(16.0, t("Volume")));
            if self.names.is_empty() {
                ui.label(small(t("This clip has no sound.")));
            }
            for (i, n) in self.names.iter().enumerate() {
                let (ic, name, _) = track_look(n);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 38.0), Layout::right_to_left(Align::Center), |ui| {
                    let g = &mut self.now.gains[i];
                    ui.allocate_ui_with_layout(vec2(44.0, 30.0), Layout::right_to_left(Align::Center), |ui| {
                        ui.set_min_width(44.0);
                        ui.label(format!("{:.0}%", *g * 100.0));
                    });
                    let r = slider(ui, (ui.available_width() - 128.0).clamp(70.0, 200.0), g, 0.0..=1.5);
                    held |= r.dragged();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new(ic).size(22.0));
                        ui.add_space(4.0);
                        ui.add(egui::Label::new(RichText::new(name).size(14.5)).truncate());
                    });
                });
            }
        });
        // Przeciąganie suwaka to jedna zmiana, nie kilkadziesiąt kroków cofania.
        if before != self.now {
            self.before.get_or_insert(before);
            self.sync();
        }
        if !held && self.drag.is_none() {
            if let Some(b) = self.before.take() {
                self.commit(b);
            }
        }
    }

    fn lower(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        ui.painter().rect(full, 9.0, panel(), line(1.0, EDGE), StrokeKind::Inside);
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(full.shrink2(vec2(12.0, 9.0))));
        let ui = &mut inner;
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            if button_h(ui, 29.0, Kind::Plain, icon::SCISSORS, t("Split"), self.can_split()).on_hover_text(t("Cuts at the playhead (S)")).clicked() {
                self.split();
            }
            let r = button_h(ui, 29.0, Kind::Plain, icon::CROP, t("Trim"), true);
            egui::Popup::menu(&r).width(270.0).show(|ui| {
                for (i, s, start) in [(icon::BRACKETS_SQUARE, t("Start at the playhead (I)"), true), (icon::BRACKETS_SQUARE, t("End at the playhead (O)"), false)] {
                    if menu_item(ui, i, s, TEXT).clicked() {
                        self.trim(start);
                        ui.close();
                    }
                }
            });
            let many = self.now.parts.len() > 1;
            let r = button_h(ui, 29.0, Kind::Plain, icon::TRASH, "", many);
            if r.on_hover_text(if many { t("Delete the selected part (Del)") } else { t("Split the clip first, then delete a part") }).clicked() && many {
                self.delete();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Przybliżenie: 1 = cały klip, dalej wokół pozycji odtwarzania.
                let most = (self.media.len / 2.0).max(1.01) as f32;
                let mut z = (self.media.len / (self.view.1 - self.view.0).max(1e-3)) as f32;
                let was = z;
                if button_h(ui, 25.0, Kind::Plain, icon::PLUS, "", true).on_hover_text(t("Zoom in")).clicked() {
                    z *= 1.5;
                }
                let mut p = z.ln() / most.ln();
                if slider(ui, 112.0, &mut p, 0.0..=1.0).changed() {
                    z = (p * most.ln()).exp();
                }
                if button_h(ui, 25.0, Kind::Plain, icon::MINUS, "", true).on_hover_text(t("Zoom out")).clicked() {
                    z /= 1.5;
                }
                if z != was {
                    let w = self.media.len / z.clamp(1.0, most) as f64;
                    let a = (self.media.head - w / 2.0).clamp(0.0, (self.media.len - w).max(0.0));
                    self.view = (a, a + w);
                }
            });
        });
        ui.add_space(8.0);
        let y = ui.cursor().top();
        ui.painter().hline(ui.max_rect().x_range(), y, line(1.0, EDGE));
        self.timeline(ui);
        ui.add_space(6.0);
        let p = self.plan();
        ui.horizontal(|ui| {
            ui.label(tf("Selection: {0}", &[p.as_ref().map_or(String::new(), |p| precise(p.seconds()))]));
            if self.now.parts.len() > 1 {
                ui.label(muted(tf("{0} parts", &[self.now.parts.len().to_string()])));
            }
        });
    }

    fn timeline(&mut self, ui: &mut Ui) {
        let lanes = self.names.len();
        let h = 31.0 + 66.0 + lanes as f32 * 34.0;
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        // Margines mieści uchwyty na samych końcach klipu.
        let rect = rect.shrink2(vec2(8.0, 0.0));
        let track = Rect::from_min_max(pos2(rect.left(), rect.top() + 34.0), pos2(rect.right(), rect.top() + 94.0));
        let len = self.media.len;
        // Kółko myszy przybliża oś czasu wokół kursora.
        if let Some(m) = r.hover_pos() {
            let s = ui.input(|i| i.smooth_scroll_delta.y + (i.zoom_delta() - 1.0) * 300.0);
            if s != 0.0 {
                let (a, b) = self.view;
                let f = ((m.x - track.left()) / track.width()).clamp(0.0, 1.0) as f64;
                let c = a + (b - a) * f;
                let w = ((b - a) * (-s as f64 / 250.0).exp()).clamp(2.0f64.min(len), len);
                let a = (c - w * f).clamp(0.0, len - w);
                self.view = (a, a + w);
            }
        }
        let (va, vb) = self.view;
        let span = (vb - va).max(1e-3);
        let x = |t: f64| track.left() + ((t - va) / span) as f32 * track.width();
        let at = |px: f32| (va + ((px - track.left()) / track.width()) as f64 * span).clamp(0.0, len);

        let grip = |m: egui::Pos2, parts: &[(f64, f64)]| -> Option<Drag> {
            if m.y < track.top() - 2.0 || m.y > track.bottom() + 2.0 {
                return None;
            }
            let near = |v: f64| (m.x - x(v)).abs();
            parts.iter().enumerate().flat_map(|(i, p)| [(near(p.0), Drag::From(i)), (near(p.1), Drag::To(i))]).filter(|g| g.0 <= 11.0).min_by(|a, b| a.0.total_cmp(&b.0)).map(|g| g.1)
        };
        if r.drag_started() || r.clicked() {
            if let Some(m) = ui.input(|i| i.pointer.press_origin()).or(r.interact_pointer_pos()) {
                let d = grip(m, &self.now.parts).unwrap_or(Drag::Head);
                if let Drag::From(i) | Drag::To(i) = d {
                    self.picked = i;
                } else if let Some(i) = self.part_at(at(m.x)) {
                    self.picked = i;
                }
                self.before = Some(self.now.clone());
                self.drag = Some(d);
            }
        }
        if let (Some(d), Some(m)) = (self.drag, r.interact_pointer_pos()) {
            let v = at(m.x);
            let v = match d {
                Drag::From(i) => {
                    let lo = self.bounds(i).0;
                    let p = &mut self.now.parts[i];
                    p.0 = v.clamp(lo, p.1 - MIN_CUT);
                    p.0
                }
                Drag::To(i) => {
                    let hi = self.bounds(i).1;
                    let p = &mut self.now.parts[i];
                    p.1 = v.clamp(p.0 + MIN_CUT, hi);
                    p.1
                }
                Drag::Head => v,
            };
            if (v - self.media.head).abs() > 1e-4 {
                self.media.seek(v);
            }
        }
        if !r.is_pointer_button_down_on() && self.drag.take().is_some() {
            if let Some(b) = self.before.take() {
                self.commit(b);
            }
        }
        if r.hover_pos().is_some_and(|m| grip(m, &self.now.parts).is_some()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }

        let p = ui.painter().with_clip_rect(rect.expand2(vec2(9.0, 1.0)));
        // Podziałka: opisy co `step`, między nimi pięć krótkich kresek.
        let step = [0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0].into_iter().find(|s| span / s <= track.width() as f64 / 110.0).unwrap_or(1800.0);
        let mut k = (va / step * 5.0).ceil() as i64;
        while k as f64 * step / 5.0 <= vb + 1e-6 {
            let v = k as f64 * step / 5.0;
            let big = k % 5 == 0;
            let px = x(v);
            p.vline(px, rect.top() + if big { 21.0 } else { 25.0 }..=rect.top() + 30.0, line(1.0, if big { TEXT } else { EDGE }));
            if big {
                let s = if step < 1.0 { precise(v) } else { clock(v) };
                p.text(pos2(px.clamp(rect.left() + 22.0, rect.right() - 22.0), rect.top() + 11.0), Align2::CENTER_CENTER, s, body(12.5), TEXT);
            }
            k += 1;
        }
        // Klatki
        p.rect_filled(track, 7.0, well());
        let count = (track.width() / (track.height() * 16.0 / 9.0)).ceil().max(1.0) as usize;
        let w = track.width() / count as f32;
        let film = p.with_clip_rect(track);
        for i in 0..count {
            let cell = Rect::from_min_size(pos2(track.left() + w * i as f32, track.top()), vec2(w, track.height()));
            let k = (at(cell.center().x) / len.max(1e-3) * TILES as f64) as usize;
            if let Some(Some(tex)) = self.tiles.get(k.min(TILES - 1)) {
                let part = (w / (track.height() * 16.0 / 9.0)).min(1.0);
                let uv = Rect::from_min_max(pos2(0.5 - part / 2.0, 0.0), pos2(0.5 + part / 2.0, 1.0));
                film.image(tex.id(), cell, uv, Color32::WHITE);
            }
        }
        // Wycięte miejsca są przyciemnione, zachowane fragmenty mają ramkę.
        let mut from = 0.0;
        for q in self.now.parts.iter().copied().chain([(len, len)]) {
            let (a, b) = (x(from).max(track.left()), x(q.0).min(track.right()));
            if b > a {
                film.rect_filled(Rect::from_min_max(pos2(a, track.top()), pos2(b, track.bottom())), 0.0, Color32::from_black_alpha(150));
            }
            from = q.1;
        }
        for (i, &(a, b)) in self.now.parts.iter().enumerate() {
            let on = i == self.picked;
            let c = if on { accent() } else { accent().lerp_to_gamma(panel(), 0.5) };
            let sel = Rect::from_min_max(pos2(x(a), track.top()), pos2(x(b), track.bottom()));
            p.rect_stroke(sel, 6.0, line(2.5, c), StrokeKind::Outside);
            for px in [sel.left(), sel.right()] {
                let g = Rect::from_center_size(pos2(px, sel.center().y), vec2(15.0, 31.0));
                p.rect_filled(g, 5.0, c);
                for dx in [-2.5, 2.5] {
                    p.vline(px + dx, g.center().y - 6.5..=g.center().y + 6.5, line(2.0, on_accent()));
                }
            }
        }
        // Fale ścieżek
        for (k, n) in self.names.iter().enumerate() {
            let lane = Rect::from_min_size(pos2(rect.left(), track.bottom() + 8.0 + 34.0 * k as f32), vec2(rect.width(), 30.0));
            let (ic, name, c) = track_look(n);
            p.rect_filled(lane, 6.0, panel().lerp_to_gamma(c, 0.2));
            let q = p.with_clip_rect(lane);
            let wave = &self.waves[k];
            let gain = self.now.gains[k];
            let mut px = lane.left() + 1.0;
            while px < lane.right() {
                let (t0, t1) = (at(px), at(px + 2.5));
                let (i0, i1) = ((t0 / len * WAVE as f64) as usize, (t1 / len * WAVE as f64) as usize);
                let v = wave[i0.min(WAVE - 1)..=i1.clamp(i0, WAVE - 1).min(WAVE - 1)].iter().copied().fold(0.0, f32::max);
                // Pierwiastek wydobywa ciche miejsca, które w skali liniowej byłyby płaską kreską.
                let half = ((v * gain).min(1.0).sqrt() * 13.0).max(0.6);
                let kept = self.part_at((t0 + t1) / 2.0).is_some();
                q.vline(px, lane.center().y - half..=lane.center().y + half, line(1.5, if kept { c } else { c.gamma_multiply(0.35) }));
                px += 2.5;
            }
            let g = p.layout_no_wrap(name, strong(13.0), TEXT);
            let tag = Rect::from_min_size(lane.min, vec2(g.size().x + 48.0, 30.0));
            p.rect_filled(tag, 6.0, panel().lerp_to_gamma(c, 0.2));
            p.text(pos2(lane.left() + 20.0, lane.center().y), Align2::CENTER_CENTER, ic, body(18.0), TEXT);
            p.galley(pos2(lane.left() + 37.0, lane.center().y - g.size().y / 2.0), g, TEXT);
        }
        // Głowica
        let hx = x(self.media.head);
        if hx >= rect.left() - 1.0 && hx <= rect.right() + 1.0 {
            p.vline(hx, track.top() - 8.0..=rect.bottom(), line(2.0, Color32::WHITE));
            let y = track.top() - 14.0;
            p.add(egui::Shape::convex_polygon(vec![pos2(hx - 7.5, y), pos2(hx + 7.5, y), pos2(hx, y + 10.0)], accent(), line(1.0, accent())));
        }
    }
}
