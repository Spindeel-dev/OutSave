//! Strona klipu: duży odtwarzacz, tytuł i działania.
use super::{clock, library::{play_mark, Library}, media::{keys, shade, Media}, size_text, style::*, sys, widgets::*};
use crate::i18n::t;
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, Key, Layout, Rect, RichText, Sense, StrokeKind, Ui};
use egui_phosphor::regular as icon;
use std::{path::{Path, PathBuf}, time::Instant};

pub const SPEEDS: [f64; 7] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
pub fn speed_text(v: f64) -> String {
    crate::i18n::dec(format!("{v}×"))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Page,
    Full,
    /// Małe okienko zawsze na wierzchu.
    Small,
}

pub enum Exit {
    Stay,
    Back,
    Edit,
    Share,
    Delete,
    Renamed(PathBuf),
}

pub struct Watch {
    pub path: PathBuf,
    pub media: Media,
    pub mode: Mode,
    was: Mode,
    moved: Instant,
    renaming: Option<String>,
}

impl Watch {
    pub fn open(ctx: &egui::Context, p: &Path) -> Watch {
        let mut media = Media::open(ctx, p, false);
        media.play();
        Watch { path: p.into(), media, mode: Mode::Page, was: Mode::Page, moved: Instant::now(), renaming: None }
    }

    pub fn mode_changed(&mut self) -> Option<(Mode, Mode)> {
        let r = (self.was, self.mode);
        self.was = self.mode;
        (r.0 != r.1).then_some(r)
    }

    fn toggle(&mut self) {
        if self.media.playing {
            self.media.pause();
        } else {
            if self.media.head >= self.media.len - 0.05 {
                self.media.seek(0.0);
            }
            self.media.play();
        }
    }

    fn update(&mut self, ui: &Ui) {
        self.media.update(ui.ctx());
        if self.media.playing && self.media.head >= self.media.len - 0.02 {
            self.media.pause();
        }
        if self.renaming.is_some() {
            return;
        }
        let (space, step) = keys(ui);
        if space {
            self.toggle();
        }
        if step != 0.0 {
            self.media.seek(self.media.head + step);
        }
        let (full, esc) = ui.input(|i| (i.key_pressed(Key::F) && i.modifiers.is_none(), i.key_pressed(Key::Escape)));
        if ui.ctx().memory(|m| m.focused().is_some()) {
            return;
        }
        if full {
            self.mode = if self.mode == Mode::Full { Mode::Page } else { Mode::Full };
        } else if esc && self.mode != Mode::Page {
            self.mode = Mode::Page;
        }
    }

    /// Odtwarzacz z przyciskami nałożonymi na obraz.
    fn stage(&mut self, ui: &mut Ui, area: Rect, radius: f32) {
        let r = ui.interact(area, ui.id().with("stage"), if self.mode == Mode::Small { Sense::click_and_drag() } else { Sense::click() });
        self.media.draw(ui, area, radius);
        if radius > 0.0 {
            ui.painter().rect_stroke(area, radius, line(1.0, EDGE), StrokeKind::Inside);
        }
        if ui.input(|i| i.pointer.delta() != vec2(0.0, 0.0)) {
            self.moved = Instant::now();
        }
        if self.mode == Mode::Small && r.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if r.double_clicked() && self.mode != Mode::Small {
            self.mode = if self.mode == Mode::Full { Mode::Page } else { Mode::Full };
        } else if r.clicked() {
            self.toggle();
        }
        // Podczas odtwarzania przyciski znikają po chwili bez ruchu myszy.
        let show = !self.media.playing || self.moved.elapsed().as_secs_f32() < 2.5 && ui.rect_contains_pointer(area);
        if !show {
            if self.mode == Mode::Full {
                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            }
            return;
        }
        let tiny = self.mode == Mode::Small;
        let pad = if tiny { 10.0 } else { 20.0 };
        shade(ui, area, if tiny { 80.0 } else { 130.0 }, radius);
        let low = Rect::from_min_max(pos2(area.left() + pad, area.bottom() - if tiny { 38.0 } else { 52.0 }), pos2(area.right() - pad, area.bottom() - if tiny { 4.0 } else { 12.0 }));
        let mut top = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(low.left() - 2.0, low.top() - 24.0), vec2(low.width() + 4.0, 26.0))));
        let mut at = self.media.head as f32;
        if slider(&mut top, low.width() + 4.0, &mut at, 0.0..=self.media.len.max(0.01) as f32).changed() {
            self.media.seek(at as f64);
        }
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(low).layout(Layout::left_to_right(Align::Center)).id_salt("low"));
        let ui = &mut row;
        let (b, pr) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
        let hint = if self.media.playing { t("Pause (Space)") } else { t("Play (Space)") };
        pr.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint));
        if self.media.playing {
            for dx in [-5.0, 5.0] {
                ui.painter().rect_filled(Rect::from_center_size(b.center() + vec2(dx, 0.0), vec2(5.0, 18.0)), 1.5, Color32::WHITE);
            }
        } else {
            play_mark(ui.painter(), b.center(), 9.0, Color32::WHITE);
        }
        if pr.on_hover_text(hint).clicked() {
            self.toggle();
        }
        ui.add_space(if tiny { 2.0 } else { 10.0 });
        ui.label(title(if tiny { 13.0 } else { 14.5 }, clock(self.media.head)));
        if !tiny {
            ui.label(RichText::new(format!("/ {}", clock(self.media.len.round()))).color(TEXT.gamma_multiply(0.75)));
            ui.add_space(14.0);
            let x = ui.cursor().left();
            ui.painter().vline(x, low.center().y - 12.0..=low.center().y + 12.0, line(1.0, Color32::from_white_alpha(90)));
            ui.add_space(14.0);
            let quiet = self.media.volume < 0.01;
            if ghost(ui, if quiet { icon::SPEAKER_X } else { icon::SPEAKER_HIGH }, if quiet { t("Unmute") } else { t("Mute") }, 24.0, Color32::WHITE).clicked() {
                self.media.set_volume(if quiet { 1.0 } else { 0.0 });
            }
            let mut v = self.media.volume;
            if slider(ui, 110.0, &mut v, 0.0..=1.0).changed() {
                self.media.set_volume(v);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = if tiny { 2.0 } else { 14.0 };
            if tiny {
                if ghost(ui, icon::ARROWS_OUT_SIMPLE, t("Back to the full window"), 20.0, Color32::WHITE).clicked() {
                    self.mode = Mode::Page;
                }
                return;
            }
            let full = self.mode == Mode::Full;
            if ghost(ui, if full { icon::CORNERS_IN } else { icon::ARROWS_OUT_SIMPLE }, if full { t("Exit full screen (Esc)") } else { t("Full screen (F)") }, 25.0, Color32::WHITE).clicked() {
                self.mode = if full { Mode::Page } else { Mode::Full };
            }
            if ghost(ui, icon::PICTURE_IN_PICTURE, t("Small window on top"), 25.0, Color32::WHITE).clicked() {
                self.mode = Mode::Small;
            }
            let (r, s) = ui.allocate_exact_size(vec2(50.0, 34.0), Sense::click());
            s.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t("Speed")));
            ui.painter().text(r.center(), Align2::CENTER_CENTER, speed_text(self.media.speed), strong(16.0), if s.hovered() { accent_text() } else { Color32::WHITE });
            egui::Popup::menu(&s).width(110.0).show(|ui| {
                for v in SPEEDS {
                    if menu_item(ui, if v == self.media.speed { icon::CHECK } else { "" }, &speed_text(v), TEXT).clicked() {
                        self.media.set_speed(v);
                        ui.close();
                    }
                }
            });
        });
    }

    /// Pełny ekran i małe okienko.
    pub fn only_video(&mut self, ui: &mut Ui) {
        self.update(ui);
        self.stage(ui, ui.max_rect(), 0.0);
    }

    pub fn show(&mut self, ui: &mut Ui, lib: &mut Library) -> Exit {
        self.update(ui);
        let about = lib.details(&self.path);
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let name = about.as_ref().map_or(stem, |a| a.title.clone());
        let mut exit = Exit::Stay;
        ui.horizontal(|ui| {
            ui.set_min_height(38.0);
            if ghost(ui, icon::ARROW_LEFT, t("Back to clips"), 24.0, TEXT).clicked() {
                exit = Exit::Back;
            }
            ui.add_space(6.0);
            let r = ui.add(egui::Label::new(RichText::new(t("Library")).size(18.5).color(if ui.is_enabled() { MUTED } else { EDGE })).sense(Sense::click()));
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                exit = Exit::Back;
            }
            ui.label(RichText::new(icon::CARET_RIGHT).size(17.0).color(TEXT));
            ui.add(egui::Label::new(title(18.5, &name)).truncate());
        });
        ui.add_space(4.0);
        let area = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), ui.available_height() - 104.0));
        ui.allocate_rect(area, Sense::hover());
        self.stage(ui, area, 11.0);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.set_min_height(72.0);
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ok = self.media.l.is_ok();
                if button_h(ui, 40.0, Kind::Main, icon::SCISSORS, t("Edit"), ok).clicked() {
                    exit = Exit::Edit;
                }
                ui.add_space(6.0);
                if button_h(ui, 40.0, Kind::Plain, icon::SHARE_NETWORK, t("Share"), true).clicked() {
                    exit = Exit::Share;
                }
                ui.add_space(6.0);
                let more = ghost(ui, icon::DOTS_THREE, t("More"), 27.0, TEXT);
                egui::Popup::menu(&more).width(250.0).show(|ui| {
                    if menu_item(ui, icon::COPY, t("Copy file"), TEXT).clicked() {
                        lib.act_copy(&[self.path.clone()]);
                        ui.close();
                    }
                    if menu_item(ui, icon::IMAGE, t("Save frame as PNG"), TEXT).clicked() {
                        lib.say(self.media.save_still(&self.path));
                        ui.close();
                    }
                    if menu_item(ui, icon::FOLDER_OPEN, t("Show in folder"), TEXT).clicked() {
                        sys::reveal(&self.path);
                        ui.close();
                    }
                    if menu_item(ui, icon::ARROW_SQUARE_OUT, t("Play in another app"), TEXT).clicked() {
                        self.media.pause();
                        sys::open(&self.path);
                        ui.close();
                    }
                    if menu_item(ui, icon::TRASH, t("Delete"), REC).clicked() {
                        exit = Exit::Delete;
                        ui.close();
                    }
                });
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.add_space(8.0);
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let room = ui.available_width() - 100.0;
                        ui.scope(|ui| {
                            ui.set_max_width(room);
                            ui.add(egui::Label::new(title(24.0, &name)).truncate());
                        });
                        if ghost(ui, icon::PENCIL_SIMPLE, t("Rename"), 21.0, TEXT).clicked() {
                            self.media.pause();
                            self.renaming = Some(name.clone());
                        }
                        let on = lib.starred(&self.path);
                        let (r, s) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                        let hint = if on { t("Remove from favorites") } else { t("Add to favorites") };
                        s.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint));
                        if on {
                            star(ui.painter(), r.center(), 11.0, accent());
                        } else {
                            ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::STAR, body(23.0), if s.hovered() { accent_text() } else { TEXT });
                        }
                        if s.on_hover_text(hint).clicked() {
                            lib.toggle_star(&self.path);
                        }
                    });
                    let mut facts = Vec::new();
                    if let Some(a) = &about {
                        facts.extend([a.game.clone(), if a.height > 0 { format!("{}p", a.height) } else { String::new() }]);
                    }
                    facts.extend(self.media.l.as_ref().ok().map(|l| format!("{} FPS", l.fps())));
                    facts.extend(about.as_ref().map(|a| size_text(a.bytes)));
                    facts.retain(|f| !f.is_empty());
                    ui.add(egui::Label::new(RichText::new(facts.join("   •   ")).size(15.0).color(MUTED)).truncate());
                });
            });
        });
        lib.info_line(ui);
        self.rename(ui, lib, exit)
    }

    fn rename(&mut self, ui: &Ui, lib: &mut Library, exit: Exit) -> Exit {
        let Some(mut text) = self.renaming.take() else { return exit };
        let (mut done, mut cancel) = (false, false);
        let closed = dialog(ui.ctx(), "rename-watch", 420.0, "", t("Rename"), |ui| {
            done = super::library::name_field(ui, &mut text, 420.0);
            ui.add_space(20.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                done |= button_h(ui, 40.0, Kind::Main, "", t("Rename"), !text.trim().is_empty()).clicked();
                cancel = button_h(ui, 40.0, Kind::Plain, "", t("Cancel"), true).clicked();
            });
        });
        if done && !text.trim().is_empty() {
            match lib.rename(&self.path, &text) {
                Ok(p) => return Exit::Renamed(p),
                Err(e) => lib.say(Err(e)),
            }
        } else if !cancel && !closed {
            self.renaming = Some(text);
        }
        exit
    }
}
