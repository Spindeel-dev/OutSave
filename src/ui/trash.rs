//! Kosz: przywracanie i trwałe usuwanie.
use super::{clock, library::{tag, Library}, size_text, status, style::*, widgets::*};
use crate::i18n::{self, t, tf};
use crate::{mp4, store::{self, Trashed}};
use eframe::egui::{self, pos2, vec2, Align, Align2, Layout, Rect, Sense, StrokeKind, Ui};
use egui_phosphor::regular as icon;
use std::{collections::BTreeSet, path::{Path, PathBuf}, time::{Instant, SystemTime}};

struct Item {
    t: Trashed,
    bytes: u64,
    seconds: f64,
}

#[derive(Default)]
pub struct Trash {
    items: Vec<Item>,
    at: Option<Instant>,
    picked: BTreeSet<PathBuf>,
    /// Pliki czekające na potwierdzenie trwałego usunięcia.
    erasing: Vec<PathBuf>,
}

impl Trash {
    pub fn refresh(&mut self) {
        self.at = None;
    }

    pub fn show(&mut self, ui: &mut Ui, lib: &mut Library, folder: &Path) {
        if self.at.is_none_or(|a| a.elapsed().as_secs() >= 5) {
            self.at = Some(Instant::now());
            self.items = store::trashed(folder)
                .into_iter()
                .map(|t| Item {
                    bytes: std::fs::metadata(&t.path).map_or(0, |m| m.len()),
                    seconds: std::fs::File::open(&t.path).ok().and_then(|mut f| mp4::probe(&mut f)).map_or(0.0, |p| p.0),
                    t,
                })
                .collect();
            self.picked.retain(|p| self.items.iter().any(|i| &i.t.path == p));
        }
        let q = lib.search.trim().to_lowercase();
        let shown: Vec<usize> = (0..self.items.len())
            .filter(|&i| q.is_empty() || format!("{} {}", self.items[i].t.stem, self.items[i].t.game).to_lowercase().contains(&q))
            .collect();
        let some = !self.picked.is_empty();
        let mut restore: Vec<usize> = vec![];
        let chosen: Vec<usize> = shown.iter().copied().filter(|&i| !some || self.picked.contains(&self.items[i].t.path)).collect();

        ui.horizontal(|ui| {
            ui.set_min_height(48.0);
            ui.add_space(4.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(4.0);
                let any = !chosen.is_empty();
                if button_h(ui, 38.0, Kind::Danger, icon::TRASH, if some { t("Delete selected") } else { t("Empty trash") }, any).clicked() {
                    self.erasing = chosen.iter().map(|&i| self.items[i].t.path.clone()).collect();
                }
                ui.add_space(8.0);
                if button_h(ui, 38.0, Kind::Plain, icon::ARROW_COUNTER_CLOCKWISE, if some { t("Restore selected") } else { t("Restore all") }, any).clicked() {
                    restore = chosen.clone();
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    ui.label(title(28.0, t("Trash")));
                    ui.label(egui::RichText::new(shown.len().to_string()).size(23.0).family(bold()).color(MUTED));
                });
            });
        });
        ui.add_space(8.0);
        lib.info_line(ui);
        if shown.is_empty() {
            status::empty(ui, icon::TRASH, t("The trash is empty"), t("Deleted clips wait here for 30 days."));
            return self.confirm(ui.ctx(), lib);
        }
        let full = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(full, 43.0), Sense::hover());
        ui.painter().rect(r, 8.0, panel(), line(1.0, EDGE), StrokeKind::Inside);
        ui.painter().text(pos2(r.left() + 29.0, r.center().y), Align2::CENTER_CENTER, icon::CLOCK, body(24.0), TEXT);
        ui.painter().text(pos2(r.left() + 54.0, r.center().y), Align2::LEFT_CENTER, t("Files are permanently deleted after 30 days."), body(14.5), TEXT);

        // W wąskim oknie przywracanie to sama ikona, a miejsce dostaje nazwa.
        let slim = full < 960.0;
        let cols = if slim { [full - 336.0, full - 236.0, full - 116.0] } else { [full - 480.0, full - 350.0, full - 212.0] };
        let (h, _) = ui.allocate_exact_size(vec2(full, 44.0), Sense::hover());
        for (x, s) in [(54.0, t("Name")), (cols[0], t("Size")), (cols[1], t("Deleted in")), (cols[2], t("Actions"))] {
            ui.painter().text(pos2(h.left() + x, h.center().y + 4.0), Align2::LEFT_CENTER, s, strong(14.0), MUTED);
        }
        ui.painter().hline(h.x_range(), h.bottom(), line(1.0, EDGE));
        let now = store::unix(SystemTime::now());
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 105.0, shown.len(), |ui, rows| {
            for &i in &shown[rows] {
                let Item { t: x, bytes, seconds } = &self.items[i];
                let (rect, r) = ui.allocate_exact_size(vec2(full, 105.0), Sense::click());
                let y = rect.center().y;
                ui.painter().hline(rect.x_range(), rect.bottom(), line(1.0, EDGE));
                let on = self.picked.contains(&x.path);
                r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, &x.stem));
                let b = Rect::from_center_size(pos2(rect.left() + 21.0, y), vec2(21.0, 21.0));
                ui.painter().rect(b, 5.0, if on { accent() } else { egui::Color32::TRANSPARENT }, line(1.5, if on { accent() } else { TEXT }), StrokeKind::Inside);
                if on {
                    ui.painter().text(b.center(), Align2::CENTER_CENTER, icon::CHECK, body(15.0), on_accent());
                }
                focus_ring(ui, &r, 6.0);
                if r.clicked() && !self.picked.remove(&x.path) {
                    self.picked.insert(x.path.clone());
                }
                let pic = Rect::from_min_size(pos2(rect.left() + 56.0, y - 41.0), vec2(162.0, 82.0));
                ui.painter().rect_filled(pic, 8.0, control());
                if let Some(t) = lib.thumb(&x.path) {
                    // Karta jest niższa niż 16:9, więc przycinamy górę i dół.
                    let cut = (1.0 - 82.0 / (162.0 * 9.0 / 16.0)) / 2.0;
                    egui::Image::new(&t).uv(Rect::from_min_max(pos2(0.0, cut), pos2(1.0, 1.0 - cut))).corner_radius(8.0).fit_to_exact_size(pic.size()).paint_at(ui, pic);
                }
                if *seconds > 0.0 {
                    tag(ui, pic.right_bottom() - vec2(6.0, 6.0), Align2::RIGHT_BOTTOM, &clock(seconds.round()));
                }
                let p = ui.painter().with_clip_rect(Rect::from_min_max(rect.min, pos2(rect.left() + cols[0] - 10.0, rect.bottom())));
                p.text(pos2(pic.right() + 18.0, y - 2.0), Align2::LEFT_BOTTOM, &x.stem, strong(16.0), TEXT);
                let place = if x.game == store::SCREENS { t("Screen recordings") } else { &x.game };
                p.text(pos2(pic.right() + 18.0, y + 5.0), Align2::LEFT_TOP, place, body(14.0), MUTED);
                let left = x.days_left(now);
                ui.painter().text(pos2(rect.left() + cols[0], y), Align2::LEFT_CENTER, size_text(*bytes), body(14.5), TEXT);
                ui.painter().text(pos2(rect.left() + cols[1], y), Align2::LEFT_CENTER, i18n::days(left), if left <= 3 { strong(14.5) } else { body(14.5) }, if left <= 3 { REC } else { TEXT });
                let act = Rect::from_min_max(pos2(rect.left() + cols[2], y - 20.0), pos2(rect.right() - 6.0, y + 20.0));
                let mut c = ui.new_child(egui::UiBuilder::new().max_rect(act).id_salt(&x.path).layout(Layout::right_to_left(Align::Center)));
                if button_h(&mut c, 39.0, Kind::Danger, icon::TRASH, "", true).on_hover_text(t("Delete permanently")).clicked() {
                    self.erasing = vec![x.path.clone()];
                }
                c.add_space(10.0);
                if button_h(&mut c, 39.0, Kind::Plain, icon::ARROW_COUNTER_CLOCKWISE, if slim { "" } else { t("Restore") }, true).on_hover_text(t("Restore")).clicked() {
                    restore = vec![i];
                }
            }
        });
        if !restore.is_empty() {
            let bad = restore.iter().filter_map(|&i| self.items[i].t.restore(folder).err()).next();
            lib.say(bad.map_or(Ok(tf("Restored: {0}", &[i18n::clips(restore.len())])), |e| Err(format!("{e:#}"))));
            self.picked.clear();
            self.refresh();
            lib.refresh();
        }
        self.confirm(ui.ctx(), lib);
    }

    fn confirm(&mut self, ctx: &egui::Context, lib: &mut Library) {
        if self.erasing.is_empty() {
            return;
        }
        let head = tf("Delete {0} permanently?", &[i18n::clips(self.erasing.len())]);
        match ask(ctx, "erase", &head, t("This can't be undone."), t("Delete permanently"), t("Cancel"), Kind::Danger) {
            Some(true) => {
                let v = std::mem::take(&mut self.erasing);
                let bad = v.iter().filter_map(|p| std::fs::remove_file(p).err()).next();
                lib.say(bad.map_or(Ok(tf("Deleted: {0}", &[i18n::clips(v.len())])), |e| Err(e.to_string())));
                self.picked.clear();
                self.refresh();
                lib.refresh();
            }
            Some(false) => self.erasing.clear(),
            None => {}
        }
    }
}
