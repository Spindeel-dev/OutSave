//! Okna eksportu i udostępniania.
use super::{clock, editor::ExportJob, library::{tag, About}, size_text, style::*, sys, widgets::*};
use crate::{config::safe_name, edit::{self, Loaded}, export::Plan, i18n::{t, tf}};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, Layout, Rect, RichText, Sense, StrokeKind, TextureHandle, Ui};
use egui_phosphor::regular as icon;
use std::{
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, AtomicU32, Ordering::Relaxed}, Arc, Mutex},
};

/// Kodowanie w tle z postępem i przerwaniem.
struct Work {
    done: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Result<(), String>>>>,
    to: PathBuf,
}
impl Work {
    fn start(ctx: &egui::Context, l: Arc<Loaded>, plan: Plan, to: PathBuf) -> Work {
        let w = Work { done: Default::default(), stop: Default::default(), result: Default::default(), to };
        let (d, s, r, to, ctx) = (w.done.clone(), w.stop.clone(), w.result.clone(), w.to.clone(), ctx.clone());
        std::thread::spawn(move || {
            sys::thread_init();
            let x = sys::export(l, &plan, &to, &|p| {
                d.store((p * 1000.0) as u32, Relaxed);
                ctx.request_repaint();
                !s.load(Relaxed)
            });
            *r.lock().unwrap() = Some(x);
            ctx.request_repaint();
        });
        w
    }
    fn part(&self) -> f32 {
        self.done.load(Relaxed) as f32 / 1000.0
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

fn picture(ui: &mut Ui, size: egui::Vec2, tex: Option<&TextureHandle>, time: f64, aspect: Option<(u32, u32)>) {
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(r, 9.0, Color32::BLACK);
    if let Some(t) = tex {
        let s = t.size_vec2();
        // Wycinamy środek obrazu do kadru, a potem wpasowujemy go w ramkę.
        let want = aspect.map_or(s.x / s.y, |a| a.0 as f32 / a.1 as f32);
        let uv = if s.x / s.y > want { vec2(want * s.y / s.x, 1.0) } else { vec2(1.0, s.x / s.y / want) };
        let k = (size.x / want).min(size.y);
        let pic = Rect::from_center_size(r.center(), vec2(k * want, k));
        let radius = if (pic.width() - size.x).abs() < 3.0 { 9.0 } else { 0.0 };
        egui::Image::new(t).uv(Rect::from_center_size(pos2(0.5, 0.5), uv)).corner_radius(radius).fit_to_exact_size(pic.size()).paint_at(ui, pic);
    }
    tag(ui, pos2(r.right() - 8.0, r.top() + 8.0), Align2::RIGHT_TOP, &clock(time.round()));
}

fn field(ui: &mut Ui, name: &str, f: impl FnOnce(&mut Ui, f32)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 47.0), Layout::left_to_right(Align::Center), |ui| {
        ui.allocate_ui_with_layout(vec2(138.0, 40.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(138.0);
            ui.add(egui::Label::new(title(14.5, name)).truncate());
        });
        let w = ui.available_width();
        f(ui, w);
    });
}

pub struct Export {
    job: ExportJob,
    about: Option<About>,
    to: String,
    work: Option<Work>,
}

impl Export {
    pub fn new(job: ExportJob, about: Option<About>) -> Export {
        let stem = job.path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let base = about.as_ref().map_or(stem, |a| safe_name(&a.title.replace(':', "-")));
        let to = edit::free_name(job.path.parent().unwrap_or(Path::new("")), &format!("{base} {}", t("edit"))).display().to_string();
        let mut job = job;
        job.plan.copy = job.plan.can_copy();
        let size = job.plan.size(job.l.clip.width, job.l.clip.height);
        job.plan.height = size.1;
        job.plan.fps = job.plan.fps.min(120);
        job.plan.bitrate = job.plan.bitrate.clamp(1_000_000, 60_000_000);
        Export { job, about, to, work: None }
    }

    /// Zwraca `false`, gdy okno trzeba zamknąć.
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        let mut open = true;
        let closed = dialog(ctx, "export", 842.0, icon::DOWNLOAD_SIMPLE, t("Export clip"), |ui| {
            let busy = self.work.is_some();
            let result = self.work.as_ref().and_then(|w| w.result.lock().unwrap().clone());
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(364.0);
                    self.left(ui);
                });
                ui.add_space(14.0);
                let x = ui.cursor().left();
                let top = ui.cursor().top();
                ui.painter().vline(x, top - 4.0..=top + 338.0, line(1.0, EDGE));
                ui.add_space(20.0);
                ui.add_enabled_ui(!busy, |ui| ui.vertical(|ui| self.right(ui)));
            });
            ui.add_space(14.0);
            let y = ui.cursor().top();
            ui.painter().hline(ui.max_rect().x_range(), y, line(1.0, EDGE));
            ui.add_space(14.0);
            match (&self.work, result) {
                (None, _) => open = self.save_row(ui),
                (Some(w), None) => {
                    let part = w.part();
                    ui.horizontal(|ui| {
                        ui.set_min_height(40.0);
                        ui.label(title(15.0, tf("Exporting: {0}%", &[format!("{:.0}", part * 100.0)])));
                    });
                    bar(ui, 842.0, 8.0, part, accent());
                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button_h(ui, 42.0, Kind::Plain, "", t("Cancel"), true).clicked() {
                            self.work = None;
                        }
                    });
                }
                (Some(w), Some(Ok(()))) => {
                    let to = w.to.clone();
                    ui.horizontal(|ui| {
                        ui.set_min_height(40.0);
                        ui.label(RichText::new(icon::CHECK_CIRCLE).size(26.0).color(accent_text()));
                        ui.label(title(15.0, t("Exported")));
                        ui.add(egui::Label::new(muted(to.file_name().unwrap_or_default().to_string_lossy().to_string())).truncate());
                    });
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button_h(ui, 42.0, Kind::Main, "", t("Done"), true).clicked() {
                            open = false;
                        }
                        if button_h(ui, 42.0, Kind::Plain, icon::COPY, t("Copy file"), true).clicked() {
                            let _ = sys::copy_files(&[to.clone()]);
                        }
                        if button_h(ui, 42.0, Kind::Plain, icon::FOLDER_OPEN, t("Show in folder"), true).clicked() {
                            sys::reveal(&to);
                        }
                    });
                }
                (Some(_), Some(Err(e))) => {
                    ui.add(egui::Label::new(RichText::new(tf("Export failed: {0}", &[e])).color(WARN)).wrap());
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button_h(ui, 42.0, Kind::Plain, "", t("Back"), true).clicked() {
                            self.work = None;
                        }
                    });
                }
            }
        });
        // Kliknięcie obok nie przerywa trwającego eksportu.
        let running = self.work.as_ref().is_some_and(|w| w.result.lock().unwrap().is_none());
        open && (!closed || running)
    }

    fn left(&mut self, ui: &mut Ui) {
        let p = &self.job.plan;
        picture(ui, vec2(364.0, 205.0), self.job.preview.as_ref(), p.seconds(), p.aspect);
        ui.add_space(8.0);
        let name = self.about.as_ref().map_or_else(|| self.job.path.file_stem().unwrap_or_default().to_string_lossy().to_string(), |a| a.title.clone());
        ui.add(egui::Label::new(title(18.5, name)).truncate());
        if let Some(a) = self.about.as_ref().filter(|a| !a.game.is_empty()) {
            ui.label(RichText::new(&a.game).size(15.0).color(MUTED));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            ui.label(RichText::new(icon::SCISSORS).size(27.0).color(accent_text()));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(title(14.5, t("Selected part")));
                let (a, b) = (p.parts[0].0, p.parts.last().unwrap().1);
                let mut s = format!("{} – {}", clock(a), clock(b.round()));
                if p.parts.len() > 1 {
                    s += &format!(", {}", tf("{0} parts", &[p.parts.len().to_string()]));
                }
                ui.label(RichText::new(s).color(MUTED));
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            ui.label(RichText::new(icon::INFO).size(25.0));
            ui.label(title(14.5, t("Estimated size")));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(title(16.0, format!("~{}", size_text(p.bytes(&self.job.l))))));
        });
    }

    fn right(&mut self, ui: &mut Ui) {
        let (l, p) = (self.job.l.clone(), &mut self.job.plan);
        let (w, h) = (l.clip.width, l.clip.height);
        ui.spacing_mut().item_spacing.y = 1.0;
        field(ui, t("Codec"), |ui, fw| {
            let mut o = vec![(false, "H.264".to_string())];
            if p.can_copy() {
                o.insert(0, (true, t("Original (no quality loss)").into()));
            }
            select(ui, fw, &mut p.copy, &o);
        });
        let copy = p.copies();
        ui.add_enabled_ui(!copy, |ui| {
            field(ui, t("Resolution"), |ui, fw| {
                let top = p.crop(w, h).3;
                let mut o = vec![top];
                o.extend([1440, 1080, 720, 480].into_iter().filter(|&x| x < top));
                let o: Vec<_> = o.into_iter().map(|x| { let s = Plan { height: x, ..p.clone() }.size(w, h); (s.1, format!("{} × {}", s.0, s.1)) }).collect();
                if copy {
                    p.height = top;
                }
                select(ui, fw, &mut p.height, &o);
            });
            field(ui, t("Frame rate"), |ui, fw| {
                let mut o: Vec<u32> = [30, 60, 120].into_iter().filter(|&x| x < l.fps()).collect();
                o.push(l.fps().min(120));
                if copy {
                    p.fps = l.fps().min(120);
                }
                select(ui, fw, &mut p.fps, &o.iter().map(|&x| (x, x.to_string())).collect::<Vec<_>>());
            });
            field(ui, t("Bitrate"), |ui, fw| {
                let mut v = p.bitrate as f32 / 1e6;
                if slider(ui, fw - 82.0, &mut v, 1.0..=60.0).changed() {
                    p.bitrate = (v.round().max(1.0) * 1e6) as u32;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(if copy { size_rate(l.bitrate()) } else { size_rate(p.bitrate) })
                });
            });
        });
        let has = !l.clip.audio.is_empty();
        ui.add_enabled_ui(has, |ui| {
            field(ui, t("Sound"), |ui, _| {
                let mut on = p.sound && has;
                if toggle(ui, t("Sound"), &mut on) {
                    p.sound = on;
                }
            });
        });
        if !p.can_copy() {
            ui.add(egui::Label::new(small(t("Cuts in the middle, a new format or speed need the video to be encoded again."))).wrap());
        }
    }

    fn save_row(&mut self, ui: &mut Ui) -> bool {
        let mut open = true;
        ui.horizontal(|ui| {
            ui.set_min_height(40.0);
            ui.label(title(14.5, t("Save as")));
            ui.add_space(20.0);
            let w = ui.available_width();
            let (r, _) = ui.allocate_exact_size(vec2(w, 37.0), Sense::hover());
            ui.painter().rect_stroke(r, 7.0, line(1.0, EDGE), StrokeKind::Inside);
            let e = egui::TextEdit::singleline(&mut self.to).frame(false).margin(egui::Margin::ZERO).vertical_align(Align::Center);
            ui.put(Rect::from_min_max(r.min + vec2(15.0, 7.0), r.max - vec2(58.0, 7.0)), e.desired_width(w - 73.0));
            let b = Rect::from_min_max(pos2(r.right() - 46.0, r.top()), r.max);
            ui.painter().vline(b.left(), b.y_range(), line(1.0, EDGE));
            let c = ui.interact(b, ui.id().with("pick"), Sense::click());
            c.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t("Change folder")));
            ui.painter().text(b.center(), Align2::CENTER_CENTER, icon::FOLDER, body(22.0), if c.hovered() { accent_text() } else { TEXT });
            if c.clicked() {
                if let Some(p) = sys::pick_save(Path::new(&self.to)) {
                    self.to = p.display().to_string();
                }
            }
        });
        let mut to = PathBuf::from(self.to.trim());
        if to.extension().is_none_or(|e| !e.eq_ignore_ascii_case("mp4")) {
            to.as_mut_os_string().push(".mp4");
        }
        let absolute = to.is_absolute() && to.file_stem().is_some();
        let own = to == self.job.path;
        let taken = to.exists();
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if !absolute {
                ui.label(RichText::new(t("Choose a folder and a file name.")).color(WARN));
            } else if taken {
                ui.label(RichText::new(if own { t("The original can't be replaced. Choose another name.") } else { t("A file with this name already exists. Choose another name.") }).color(WARN));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button_h(ui, 42.0, Kind::Main, icon::DOWNLOAD_SIMPLE, t("Export"), absolute && !taken).clicked() {
                    self.work = Some(Work::start(ui.ctx(), self.job.l.clone(), self.job.plan.clone(), to));
                }
                ui.add_space(6.0);
                if button_h(ui, 42.0, Kind::Plain, "", t("Cancel"), true).clicked() {
                    open = false;
                }
            });
        });
        open
    }
}

fn size_rate(b: u32) -> String {
    tf("{0} Mbps", &[format!("{:.0}", (b as f64 / 1e6).max(1.0))])
}

pub struct Share {
    pub path: PathBuf,
    link: bool,
    /// 0 = bez zmniejszania, inaczej MB.
    limit: u64,
    loaded: Option<Result<Arc<Loaded>, String>>,
    work: Option<Work>,
    note: Option<Result<String, String>>,
}

impl Share {
    pub fn new(path: PathBuf) -> Share {
        Share { path, link: std::env::var_os("RECLIP_LINK").is_some(), limit: 0, loaded: None, work: None, note: None }
    }

    pub fn show(&mut self, ctx: &egui::Context, about: Option<About>, tex: Option<TextureHandle>, _folder: &Path) -> bool {
        if let Some(w) = &self.work {
            let done = w.result.lock().unwrap().take();
            if let Some(r) = done {
                let to = w.to.clone();
                self.work = None;
                self.note = Some(r.and_then(|_| sys::copy_files(&[to])).map(|_| t("The smaller file is copied. Paste it in Discord, for example.").into()));
            }
        }
        let l = self.loaded.get_or_insert_with(|| edit::load(&self.path).map(Arc::new).map_err(|e| format!("{e:#}"))).clone();
        let mut open = true;
        let closed = dialog(ctx, "share", 572.0, icon::SHARE_NETWORK, t("Share clip"), |ui| {
            ui.horizontal(|ui| {
                picture(ui, vec2(220.0, 124.0), tex.as_ref(), about.as_ref().map_or(0.0, |a| a.seconds), None);
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.add_space(12.0);
                    let name = about.as_ref().map_or_else(|| self.path.file_stem().unwrap_or_default().to_string_lossy().to_string(), |a| a.title.clone());
                    ui.add(egui::Label::new(title(21.0, name)).truncate());
                    if let Some(a) = &about {
                        ui.label(RichText::new(&a.game).size(15.5).color(TEXT.lerp_to_gamma(MUTED, 0.6)));
                        let mut f = vec![format!("{}p", a.height)];
                        f.extend(l.as_ref().ok().map(|l| format!("{} FPS", l.fps())));
                        f.push(size_text(a.bytes));
                        ui.label(RichText::new(f.join("   •   ")).size(14.5).color(TEXT.lerp_to_gamma(MUTED, 0.6)));
                    }
                });
            });
            ui.add_space(14.0);
            let y = ui.cursor().top();
            ui.painter().hline(ui.max_rect().x_range(), y, line(1.0, EDGE));
            ui.add_space(4.0);
            tabs(ui, &mut self.link, &[(true, icon::LINK, t("Link")), (false, icon::FILE, t("File"))], true);
            ui.add_space(12.0);
            open = if self.link { link_tab(ui) } else { self.file_tab(ui, l) };
        });
        open && !(closed && self.work.is_none())
    }

    fn file_tab(&mut self, ui: &mut Ui, l: Result<Arc<Loaded>, String>) -> bool {
        let mut open = true;
        let ui = &mut *ui;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut plan = None;
        ui.add_enabled_ui(l.is_ok() && self.work.is_none(), |ui| {
            option(ui, icon::FILE_VIDEO, t("File size"), |ui| {
                let o = [
                    (0, t("Original").to_string()),
                    (10, t("Up to 10 MB (free Discord)").into()),
                    (25, tf("Up to {0} MB", &["25".into()])),
                    (50, tf("Up to {0} MB", &["50".into()])),
                    (100, tf("Up to {0} MB", &["100".into()])),
                ];
                if select(ui, 262.0, &mut self.limit, &o) {
                    self.note = None;
                }
            });
        });
        let mut hint = t("Copies the file so you can paste it in Discord or an e-mail.").to_string();
        let mut ok = true;
        if let (true, Ok(l)) = (self.limit > 0, &l) {
            let (w, h) = (l.clip.width, l.clip.height);
            let whole = Plan::whole(l);
            if whole.bytes(l) <= self.limit * 1_000_000 {
                hint = t("The original already fits in this size.").into();
            } else if let Some(p) = whole.fit(self.limit * 1_000_000, w, h) {
                hint = tf("Makes a smaller copy next to the clip: {0}p, {1} FPS.", &[p.height.to_string(), p.fps.to_string()]);
                plan = Some((l.clone(), p));
            } else {
                hint = t("This clip is too long for that size. Trim it first.").into();
                ok = false;
            }
        }
        ui.add_space(12.0);
        match &self.note {
            Some(Ok(s)) => ui.label(RichText::new(format!("{}  {s}", icon::CHECK)).color(accent_text())),
            Some(Err(e)) => ui.add(egui::Label::new(RichText::new(e).color(WARN)).wrap()),
            None => ui.add(egui::Label::new(muted(hint)).wrap()),
        };
        ui.add_space(12.0);
        if let Some(w) = &self.work {
            bar(ui, 572.0, 8.0, w.part(), accent());
        }
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if self.work.is_some() {
                if button_h(ui, 42.0, Kind::Plain, "", t("Cancel"), true).clicked() {
                    self.work = None;
                }
                return;
            }
            if button_h(ui, 42.0, Kind::Main, icon::COPY, t("Copy file"), ok).clicked() {
                if let Some((l, p)) = plan {
                    let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
                    let to = edit::free_name(self.path.parent().unwrap_or(Path::new("")), &format!("{stem} {} MB", self.limit));
                    self.note = None;
                    self.work = Some(Work::start(ui.ctx(), l, p, to));
                } else {
                    self.note = Some(sys::copy_files(&[self.path.clone()]).map(|_| t("Copied. Paste it in Discord, for example.").into()));
                }
            }
            ui.add_space(6.0);
            if button_h(ui, 42.0, Kind::Plain, icon::FOLDER_OPEN, t("Show in folder"), true).clicked() {
                sys::reveal(&self.path);
            }
            ui.add_space(6.0);
            if button_h(ui, 42.0, Kind::Plain, "", t("Close"), true).clicked() {
                open = false;
            }
        });
        open
    }
}

fn option(ui: &mut Ui, i: &str, name: &str, f: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 49.0), Layout::right_to_left(Align::Center), |ui| {
        f(ui);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            ui.label(RichText::new(i).size(25.0));
            ui.add(egui::Label::new(RichText::new(name).size(15.0)).truncate());
        });
    });
}

/// Linki wymagają serwera, na który trafi klip. Dopóki go nie ma, pola są nieaktywne.
fn link_tab(ui: &mut Ui) -> bool {
    let mut open = true;
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_enabled_ui(false, |ui| {
        option(ui, icon::GLOBE, t("Access"), |ui| drop(select_box(ui, 224.0, "", t("Anyone with the link"))));
        option(ui, icon::CLOCK, t("Link expires"), |ui| drop(select_box(ui, 224.0, "", t("7 days"))));
        option(ui, icon::DOWNLOAD_SIMPLE, t("Allow downloading"), |ui| {
            toggle(ui, t("Allow downloading"), &mut true);
        });
    });
    ui.add_space(8.0);
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, line(1.0, EDGE));
    ui.add_space(12.0);
    ui.add(egui::Label::new(muted(t("Links aren't available yet, because they need a server for the clips. Use the File tab."))).wrap());
    ui.add_space(16.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        button_h(ui, 42.0, Kind::Main, icon::LINK, t("Create link"), false);
        ui.add_space(6.0);
        if button_h(ui, 42.0, Kind::Plain, "", t("Close"), true).clicked() {
            open = false;
        }
    });
    open
}
