//! Okna eksportu i udostępniania.
use super::{clock, editor::ExportJob, library::{tag, About}, size_text, style::*, sys, widgets::*};
use crate::{codec::Codec, config::{safe_name, Channel}, edit::{self, Loaded}, export::Plan, i18n::{t, tf}, send};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, Layout, Rect, RichText, Sense, StrokeKind, TextureHandle, Ui};
use egui_phosphor::regular as icon;
use std::{
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, AtomicU32, Ordering::Relaxed}, Arc, Mutex},
};

/// Kodowanie w tle z postępem i przerwaniem.
pub struct Work {
    done: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    pub result: Arc<Mutex<Option<Result<(), String>>>>,
    pub to: PathBuf,
}
impl Work {
    fn start(ctx: &egui::Context, l: Arc<Loaded>, plan: Plan, to: PathBuf) -> Work {
        let file = to.clone();
        Work::run(ctx, to, move |p| sys::export(l, &plan, &file, p))
    }
    /// Dowolna praca z postępem; `f` dostaje funkcję, która zwraca `false` po przerwaniu.
    pub fn run(ctx: &egui::Context, to: PathBuf, f: impl FnOnce(&(dyn Fn(f32) -> bool + Sync)) -> Result<(), String> + Send + 'static) -> Work {
        let w = Work { done: Default::default(), stop: Default::default(), result: Default::default(), to };
        let (d, s, r, ctx) = (w.done.clone(), w.stop.clone(), w.result.clone(), ctx.clone());
        std::thread::spawn(move || {
            sys::thread_init();
            let x = f(&|p| {
                d.store((p * 1000.0) as u32, Relaxed);
                ctx.request_repaint();
                !s.load(Relaxed)
            });
            *r.lock().unwrap() = Some(x);
            ctx.request_repaint();
        });
        w
    }
    pub fn part(&self) -> f32 {
        self.done.load(Relaxed) as f32 / 1000.0
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Zmniejszenie pliku, jeśli trzeba, i wysłanie go na kanał.
struct Sending {
    /// Promile; zmniejszanie liczone od zera, wysyłka od 1000.
    done: Arc<AtomicU32>,
    small: bool,
    stop: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Result<Option<String>, String>>>>,
}
impl Sending {
    fn start(ctx: &egui::Context, address: String, path: PathBuf, plan: Option<(Arc<Loaded>, Plan)>, name: String, text: String) -> Sending {
        let w = Sending { done: Default::default(), small: plan.is_some(), stop: Default::default(), result: Default::default() };
        let (d, s, r, ctx) = (w.done.clone(), w.stop.clone(), w.result.clone(), ctx.clone());
        std::thread::spawn(move || {
            sys::thread_init();
            let tell = |base: u32, p: f32| {
                d.store(base + (p * 999.0) as u32, Relaxed);
                ctx.request_repaint();
                !s.load(Relaxed)
            };
            let x = match plan {
                None => sys::send_clip(&address, &path, &name, &text, &|p| tell(1000, p)),
                Some((l, p)) => {
                    let to = sys::temp_clip();
                    let x = sys::export(l, &p, &to, &|p| tell(0, p)).and_then(|_| sys::send_clip(&address, &to, &name, &text, &|p| tell(1000, p)));
                    let _ = std::fs::remove_file(&to);
                    x
                }
            };
            *r.lock().unwrap() = Some(x);
            ctx.request_repaint();
        });
        w
    }
    /// (czy jeszcze zmniejsza, postęp)
    fn now(&self) -> (bool, f32) {
        let d = self.done.load(Relaxed);
        (self.small && d < 1000, (d % 1000) as f32 / 1000.0)
    }
}
impl Drop for Sending {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

fn percent(p: f32) -> String {
    format!("{:.0}", p * 100.0)
}

/// Rozmiary plików przyjmowane przez serwery Discorda.
pub fn limits() -> Vec<(u32, String)> {
    send::LIMITS.iter().map(|&m| {
        let n = m.to_string();
        (m, match m {
            50 => tf("Up to {0} MB (boost level {1})", &[n, "2".into()]),
            100 => tf("Up to {0} MB (boost level {1})", &[n, "3".into()]),
            _ => tf("Up to {0} MB", &[n]),
        })
    }).collect()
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
    discord: bool,
    /// Wybrany kanał, wiadomość i trwająca wysyłka.
    channel: usize,
    text: String,
    sending: Option<Sending>,
    sent: Option<Result<Option<String>, String>>,
    /// Użytkownik chce dodać kanał w ustawieniach.
    pub settings: bool,
    /// 0 = bez zmniejszania, inaczej MB.
    limit: u64,
    loaded: Option<Result<Arc<Loaded>, String>>,
    work: Option<Work>,
    note: Option<Result<String, String>>,
}

impl Share {
    pub fn new(path: PathBuf, discord: bool) -> Share {
        Share { path, discord: discord || std::env::var_os("OUTSAVE_LINK").is_some(), channel: 0, text: String::new(), sending: None, sent: None, settings: false, limit: 0, loaded: None, work: None, note: None }
    }

    pub fn show(&mut self, ctx: &egui::Context, about: Option<About>, tex: Option<TextureHandle>, channels: &mut [Channel]) -> bool {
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
            ui.add_enabled_ui(self.sending.is_none() && self.work.is_none(), |ui| tabs(ui, &mut self.discord, &[(true, icon::DISCORD_LOGO, "Discord"), (false, icon::FILE, t("File"))], true));
            ui.add_space(12.0);
            open = if self.discord {
                let name = about.as_ref().map_or_else(|| self.path.file_stem().unwrap_or_default().to_string_lossy().to_string(), |a| format!("{} {}", a.game, a.title));
                self.discord_tab(ui, l, channels, name.trim())
            } else {
                self.file_tab(ui, l)
            };
        });
        open && !(closed && self.work.is_none() && self.sending.is_none())
    }

    fn discord_tab(&mut self, ui: &mut Ui, l: Result<Arc<Loaded>, String>, channels: &mut [Channel], name: &str) -> bool {
        let mut open = true;
        ui.spacing_mut().item_spacing.y = 0.0;
        if let Some(r) = self.sending.as_ref().and_then(|s| s.result.lock().unwrap().take()) {
            self.sending = None;
            self.sent = Some(r);
        }
        let Some(c) = channels.get(self.channel).cloned() else {
            ui.add_space(4.0);
            ui.add(egui::Label::new(muted(t("Send clips to a channel on your Discord server with one click. Add the channel once in settings."))).wrap());
            ui.add_space(20.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button_h(ui, 42.0, Kind::Main, icon::PLUS, t("Add channel"), true).clicked() {
                    self.settings = true;
                    open = false;
                }
                ui.add_space(6.0);
                if button_h(ui, 42.0, Kind::Plain, "", t("Close"), true).clicked() {
                    open = false;
                }
            });
            return open;
        };
        let idle = self.sending.is_none();
        ui.add_enabled_ui(idle, |ui| {
            option(ui, icon::HASH, t("Channel"), |ui| {
                let o: Vec<_> = channels.iter().enumerate().map(|(i, c)| (i, c.nazwa.clone())).collect();
                if select(ui, 262.0, &mut self.channel, &o) {
                    self.sent = None;
                }
            });
            option(ui, icon::FILE_VIDEO, t("File size"), |ui| {
                if select(ui, 262.0, &mut channels[self.channel.min(channels.len() - 1)].limit, &limits()) {
                    self.sent = None;
                }
            });
            ui.add_space(8.0);
            let e = egui::TextEdit::multiline(&mut self.text).desired_rows(2).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(13, 10)).char_limit(send::TEXT);
            ui.add(e.hint_text(muted(t("Message (optional)"))));
        });
        let limit = c.limit as u64 * 1_000_000;
        let mut plan = None;
        let mut ok = l.is_ok();
        let hint = match &l {
            Err(e) => e.clone(),
            Ok(l) => {
                let whole = Plan::whole(l);
                let bytes = std::fs::metadata(&self.path).map_or(0, |m| m.len());
                let new = l.clip.params.codec != Codec::H264;
                if bytes <= limit && !new {
                    tf("Sends the original file ({0}).", &[size_text(bytes)])
                } else if let Some(p) = whole.fit(limit, l.clip.width, l.clip.height) {
                    let mut s = tf("Sends a smaller copy: {0}p, {1} FPS.", &[p.height.to_string(), p.fps.to_string()]);
                    if new {
                        s += &format!(" {}", t("It's converted to H.264, so it plays for everyone."));
                    }
                    plan = Some((l.clone(), p));
                    s
                } else {
                    ok = false;
                    t("This clip is too long for that size. Trim it first.").into()
                }
            }
        };
        ui.add_space(12.0);
        match (&self.sending, &self.sent) {
            (Some(s), _) => {
                let (small, part) = s.now();
                ui.label(muted(if small { tf("Making the file smaller: {0}%", &[percent(part)]) } else { tf("Sending: {0}%", &[percent(part)]) }));
                ui.add_space(12.0);
                bar(ui, 572.0, 8.0, part, accent());
            }
            (_, Some(Ok(_))) => drop(ui.label(RichText::new(format!("{}  {}", icon::CHECK, tf("Sent to {0}.", &[c.nazwa.clone()]))).color(accent_text()))),
            (_, Some(Err(e))) => drop(ui.add(egui::Label::new(RichText::new(e).color(WARN)).wrap())),
            _ => drop(ui.add(egui::Label::new(muted(hint)).wrap())),
        }
        ui.add_space(24.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !idle {
                if button_h(ui, 42.0, Kind::Plain, "", t("Cancel"), true).clicked() {
                    self.sending = None;
                }
                return;
            }
            if let Some(Ok(link)) = &self.sent {
                if button_h(ui, 42.0, Kind::Main, "", t("Done"), true).clicked() {
                    open = false;
                }
                if let Some(u) = link {
                    ui.add_space(6.0);
                    if button_h(ui, 42.0, Kind::Plain, icon::LINK, t("Copy message link"), true).clicked() {
                        ui.ctx().copy_text(u.clone());
                    }
                }
                return;
            }
            if button_h(ui, 42.0, Kind::Main, icon::PAPER_PLANE_RIGHT, t("Send"), ok).clicked() {
                self.sent = None;
                self.sending = Some(Sending::start(ui.ctx(), c.adres.clone(), self.path.clone(), plan, name.to_string(), self.text.clone()));
            }
            ui.add_space(6.0);
            if button_h(ui, 42.0, Kind::Plain, "", t("Close"), true).clicked() {
                open = false;
            }
        });
        open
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
                    (10, tf("Up to {0} MB", &["10".into()])),
                    (20, t("Up to 20 MB (free Discord)").into()),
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
