//! Okno programu. Działa jako osobny proces, więc po zamknięciu nie zajmuje pamięci w trakcie gry.
mod dialogs;
mod editor;
mod library;
mod media;
mod movie;
mod settings;
mod status;
mod style;
pub mod sys;
mod trash;
mod watch;
mod widgets;

use crate::i18n::{self, t, tf};
use crate::config::Config;
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, ColorImage, Layout, Rect, RichText, Sense, Stroke, Ui, ViewportCommand};
use egui_phosphor::regular as icon;
use std::{path::{Path, PathBuf}, time::Duration};
use library::Filter;
pub use settings::Tab;
use style::*;
use widgets::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Clips,
    Trash,
    Settings,
}

/// Stan nagrywarki odczytany z drugiego procesu.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Off,
    Waiting,
    Recording,
    Paused,
    /// Bufor powtórek wyłączony w ustawieniach.
    Disabled,
    Saving,
    Error,
}

/// Co otworzyć z biblioteki.
pub enum Open {
    Watch(PathBuf),
    Edit(PathBuf),
    Share(PathBuf),
    Montage(Vec<PathBuf>),
}

/// Dokąd chciał przejść użytkownik, gdy zatrzymały go niezapisane ustawienia.
#[derive(Clone)]
enum Go {
    Clips(Filter),
    Trash,
    Quit,
}

pub struct Window {
    page: Page,
    pub tab: Tab,
    cfg: Config,
    saved: Config,
    error: Option<String>,
    library: library::Library,
    trash: trash::Trash,
    watch: Option<watch::Watch>,
    editor: Option<editor::Editor>,
    montage: Option<movie::Montage>,
    pub export: Option<dialogs::Export>,
    pub share: Option<dialogs::Share>,
    live: status::Live,
    state: (State, String),
    /// Czynność, dla której czekamy na nowy skrót.
    capture_key: Option<crate::config::Key>,
    autostart: (bool, bool),
    ask_leave: Option<Go>,
    /// Gra, której własne ustawienia są otwarte: (klucz, nazwa).
    pub game: Option<(String, String)>,
    lists: settings::Lists,
    logo: egui::TextureHandle,
    /// Rozmiar okna sprzed trybu małego okienka.
    small: Option<egui::Vec2>,
}

pub fn run() -> eframe::Result {
    let opt = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(sys::TITLE)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size(MIN)
            // Pasek tytułu rysujemy sami, razem ze stanem nagrywania.
            .with_decorations(false)
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native("OutSave", opt, Box::new(|cc| Ok(Box::new(Window::new(&cc.egui_ctx, Page::Clips)))))
}
const MIN: egui::Vec2 = vec2(1040.0, 660.0);

/// Obraz PNG wbudowany w program.
pub fn embedded(png: &[u8]) -> (usize, usize, Vec<u8>) {
    decode_png(png).expect("wbudowany obraz")
}
/// (szerokość, wysokość, RGBA)
fn decode_png(b: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut r = png::Decoder::new(b).read_info().ok()?;
    let mut b = vec![0; r.output_buffer_size()];
    let i = r.next_frame(&mut b).ok()?;
    if i.color_type == png::ColorType::Rgb {
        b = b.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    }
    (b.len() == i.width as usize * i.height as usize * 4).then_some((i.width as usize, i.height as usize, b))
}
pub fn read_png(p: &Path) -> Option<ColorImage> {
    let (w, h, px) = decode_png(&std::fs::read(p).ok()?)?;
    Some(ColorImage::from_rgba_unmultiplied([w, h], &px))
}
pub fn write_png(w: usize, h: usize, alpha: bool, px: &[u8], to: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let f = std::io::BufWriter::new(std::fs::File::create(to)?);
    let mut e = png::Encoder::new(f, w as u32, h as u32);
    e.set_color(if alpha { png::ColorType::Rgba } else { png::ColorType::Rgb });
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    let mut w = e.write_header()?;
    w.write_image_data(px)?;
    w.finish()?;
    Ok(())
}

fn app_icon() -> egui::IconData {
    let (w, h, rgba) = embedded(include_bytes!("../../assets/icon.png"));
    egui::IconData { rgba, width: w as u32, height: h as u32 }
}

fn logo(ctx: &egui::Context) -> egui::TextureHandle {
    let (w, h, rgba) = embedded(include_bytes!("../../assets/logo.png"));
    // Mipmapy, bo logo jest rysowane mniejsze niż w pliku.
    let o = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
    ctx.load_texture("logo", ColorImage::from_rgba_unmultiplied([w, h], &rgba), o)
}

/// Kolor programu do nakładki w grze, w odcieniu czytelnym na ciemnym tle.
pub fn accent_rgb(id: &str) -> [u8; 3] {
    let a = ACCENTS.iter().find(|a| a.0 == id).unwrap_or(&ACCENTS[0]);
    let c = if a.3 { a.2 } else { a.2.lerp_to_gamma(Color32::WHITE, 0.25) };
    [c.r(), c.g(), c.b()]
}

pub fn size_text(b: u64) -> String {
    let (v, u) = if b >= 1_000_000_000_000 { (b as f64 / 1e12, "TB") } else if b >= 1_000_000_000 { (b as f64 / 1e9, "GB") } else { (b as f64 / 1e6, "MB") };
    if v < 10.0 || u == "GB" && v < 100.0 { i18n::dec(format!("{v:.1} {u}")) } else { format!("{v:.0} {u}") }
}
/// "02:05", a od godziny "1:02:05".
pub fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

impl Window {
    pub fn new(ctx: &egui::Context, page: Page) -> Window {
        style::apply(ctx);
        let (cfg, error) = match Config::load(&sys::config_path()) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(tf("The settings file has an error, showing defaults. {0}", &[format!("{e:#}")]))),
        };
        i18n::set(&cfg.jezyk);
        style::set_look(ctx, &cfg.akcent, &cfg.motyw);
        ctx.set_zoom_factor(cfg.skala as f32 / 100.0);
        let auto = sys::autostart();
        Window {
            page,
            tab: Tab::General,
            saved: cfg.clone(),
            cfg,
            error,
            library: library::Library::new(ctx.clone()),
            trash: Default::default(),
            watch: None,
            editor: None,
            montage: None,
            export: None,
            share: None,
            live: Default::default(),
            state: sys::state(),
            capture_key: None,
            autostart: (auto, auto),
            ask_leave: None,
            game: None,
            lists: Default::default(),
            logo: logo(ctx),
            small: None,
        }
    }

    pub fn filter(&mut self, name: &str) {
        self.library.filter = match name {
            "Stars" => Filter::Stars,
            "Screens" => Filter::Screens,
            _ => Filter::All,
        };
    }

    pub fn open(&mut self, ctx: &egui::Context, o: Open) {
        match o {
            Open::Montage(v) => {
                (self.watch, self.editor) = (None, None);
                self.montage = Some(movie::Montage::new(ctx, v, &self.library));
            }
            Open::Watch(p) => {
                self.editor = None;
                self.watch = Some(watch::Watch::open(ctx, &p));
            }
            Open::Edit(p) => {
                self.watch = None;
                self.editor = Some(editor::Editor::open(ctx, &p));
            }
            Open::Share(p) => self.share = Some(dialogs::Share::new(p, !self.saved.kanaly.is_empty())),
        }
        self.page = Page::Clips;
    }

    /// Długość klipu w bieżącej grze; gra może mieć własną.
    fn clip_length(&self) -> String {
        let n = sys::telemetry().map_or(0, |t| t.seconds.load(std::sync::atomic::Ordering::Relaxed));
        crate::config::length_text(if n > 0 { n } else { self.saved.sekundy })
    }

    fn recording_now(&self) -> bool {
        matches!(self.state.0, State::Recording | State::Saving)
    }

    fn dirty(&self) -> bool {
        self.cfg != self.saved || self.autostart.0 != self.autostart.1
    }

    fn save_settings(&mut self) {
        match self.cfg.save(&sys::config_path()) {
            Ok(()) => {
                self.saved = self.cfg.clone();
                self.error = None;
                sys::set_autostart(self.autostart.0, self.cfg.start_w_tle);
                let on = sys::autostart();
                self.autostart = (on, on);
                self.library.refresh();
                sys::command(sys::Command::Reload);
            }
            Err(e) => self.error = Some(tf("Could not save settings: {0}", &[format!("{e:#}")])),
        }
    }
    fn drop_settings(&mut self) {
        self.cfg = self.saved.clone();
        self.autostart.0 = self.autostart.1;
    }

    fn stop_capture(&mut self) {
        if self.capture_key.take().is_some() {
            sys::command(sys::Command::HotkeyOn);
        }
    }

    fn window_buttons(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, hint, k) in [
            (icon::X, if self.saved.do_zasobnika { t("Close the window, recording continues") } else { t("Quit OutSave") }, 0),
            (if maxed { icon::COPY_SIMPLE } else { icon::SQUARE }, if maxed { t("Restore|window") } else { t("Maximize") }, 1),
            (icon::MINUS, t("Minimize"), 2),
        ] {
            let (r, b) = ui.allocate_exact_size(vec2(43.0, 36.0), Sense::click());
            b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint));
            if b.hovered() {
                ui.painter().rect_filled(r, 6.0, if k == 0 { Color32::from_rgb(200, 52, 50) } else { control() });
            }
            ui.painter().text(r.center(), Align2::CENTER_CENTER, i, body(19.0), TEXT);
            if b.on_hover_text(hint).clicked() {
                match k {
                    0 if self.dirty() => self.ask_leave = Some(Go::Quit),
                    0 => self.quit(&ctx),
                    1 => ctx.send_viewport_cmd(ViewportCommand::Maximized(!maxed)),
                    _ => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                }
            }
        }
    }

    fn quit(&self, ctx: &egui::Context) {
        if !self.saved.do_zasobnika {
            sys::command(sys::Command::Quit);
        }
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn drag_window(ui: &Ui, rect: Rect) {
        let ctx = ui.ctx();
        let r = ui.interact(rect, ui.id().with("drag"), Sense::click_and_drag());
        if r.double_clicked() {
            let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maxed));
        } else if r.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }

    /// Górny pasek: wyszukiwarka, stan bufora, zapis klipu i przyciski okna.
    fn top(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        Self::drag_window(ui, full);
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(full).layout(Layout::right_to_left(Align::Center)));
        let ui = &mut row;
        self.window_buttons(ui);
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_space(16.0);
        self.save_button(ui);
        ui.add_space(12.0);
        self.status(ui);
        ui.add_space(12.0);
        let w = (ui.max_rect().right() - (ui.max_rect().right() - ui.cursor().right()) - full.left()).min(458.0);
        let rect = Rect::from_min_size(pos2(full.left(), full.center().y - 19.0), vec2(w, 38.0));
        let was = self.library.search.clone();
        let id = ui.id().with("search");
        let has = ui.memory(|m| m.has_focus(id));
        ui.painter().rect(rect, 8.0, panel(), Stroke::new(1.0_f32, if has { accent_text() } else { EDGE }), egui::StrokeKind::Inside);
        ui.painter().text(pos2(rect.left() + 22.0, rect.center().y), Align2::CENTER_CENTER, icon::MAGNIFYING_GLASS, body(21.0), TEXT);
        let inner = Rect::from_min_max(pos2(rect.left() + 44.0, rect.top() + 8.0), pos2(rect.right() - 34.0, rect.bottom() - 6.0));
        let e = egui::TextEdit::singleline(&mut self.library.search)
            .id(id)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .hint_text(RichText::new(t("Search clips...")).color(MUTED))
            .desired_width(inner.width());
        ui.put(inner, e.vertical_align(Align::Center));
        if !self.library.search.is_empty() {
            let x = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(26.0, 26.0));
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(x));
            if ghost(&mut c, icon::X, t("Clear search"), 14.0, MUTED).clicked() {
                self.library.search.clear();
            }
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        // Pisanie w wyszukiwarce zawsze prowadzi do listy klipów.
        if was != self.library.search && !self.library.search.is_empty() && (self.page != Page::Clips || self.watch.is_some() || self.editor.is_some() || self.montage.is_some()) {
            let f = if self.page == Page::Clips { self.library.filter.clone() } else { Filter::All };
            self.leave(Go::Clips(f));
        }
    }

    fn save_button(&mut self, ui: &mut Ui) {
        if self.state.0 == State::Off {
            if primary(ui, icon::POWER, t("Turn on recording"), true).clicked() {
                sys::start_recorder();
            }
            return;
        }
        // Jak w projekcie: ikona, nazwa i klawisz w ramce.
        let on = self.state.0 == State::Recording;
        let label = ui.painter().layout_no_wrap(t("Save clip").into(), strong(14.5), on_accent());
        let key = ui.painter().layout_no_wrap(self.saved.skrot.clone(), strong(12.0), on_accent());
        let w = 47.0 + label.size().x + 12.0 + key.size().x + 14.0 + 13.0;
        let (rect, r) = ui.allocate_exact_size(vec2(w, 38.0), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, on, t("Save clip")));
        let k = if on { 1.0 } else { 0.55 };
        let fill = if r.hovered() && on { accent().lerp_to_gamma(Color32::WHITE, 0.25) } else { accent() };
        ui.painter().rect_filled(rect, 8.0, fill.gamma_multiply(k));
        ui.painter().text(pos2(rect.left() + 25.0, rect.center().y), Align2::CENTER_CENTER, icon::ARROW_COUNTER_CLOCKWISE, body(21.0), on_accent());
        let ly = rect.center().y - label.size().y / 2.0;
        let x = rect.left() + 44.0 + label.size().x + 12.0;
        ui.painter().galley(pos2(rect.left() + 44.0, ly), label, on_accent());
        let cap = Rect::from_min_size(pos2(x, rect.center().y - 10.5), vec2(key.size().x + 14.0, 21.0));
        ui.painter().rect_stroke(cap, 5.0, Stroke::new(1.2_f32, on_accent()), egui::StrokeKind::Inside);
        ui.painter().galley(cap.center() - key.size() / 2.0, key, on_accent());
        focus_ring(ui, &r, 8.0);
        let hint = if on { tf("Saves the last {0}", &[self.clip_length()]) } else { self.state.1.clone() };
        if r.on_hover_text(hint).clicked() && on {
            sys::command(sys::Command::Save);
        }
    }

    /// Bez systemowej ramki brzegi do zmiany rozmiaru obsługujemy sami.
    fn edges(&self, ctx: &egui::Context) {
        use egui::{CursorIcon as C, ResizeDirection as D};
        if ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)) {
            return;
        }
        let Some(m) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let r = ctx.screen_rect();
        let near = |a: f32, b: f32| (a - b).abs() < 5.0;
        let (l, rr, t, b) = (near(m.x, r.left()), near(m.x, r.right()), near(m.y, r.top()), near(m.y, r.bottom()));
        let (d, c) = match (l, rr, t, b) {
            (true, _, true, _) => (D::NorthWest, C::ResizeNwSe),
            (_, true, _, true) => (D::SouthEast, C::ResizeNwSe),
            (_, true, true, _) => (D::NorthEast, C::ResizeNeSw),
            (true, _, _, true) => (D::SouthWest, C::ResizeNeSw),
            (true, ..) => (D::West, C::ResizeHorizontal),
            (_, true, ..) => (D::East, C::ResizeHorizontal),
            (_, _, true, _) => (D::North, C::ResizeVertical),
            (_, _, _, true) => (D::South, C::ResizeVertical),
            _ => return,
        };
        ctx.set_cursor_icon(c);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
        }
    }

    fn leave(&mut self, to: Go) {
        if self.page == Page::Settings && self.dirty() {
            self.ask_leave = Some(to);
        } else {
            self.go(to);
        }
    }
    fn go(&mut self, to: Go) {
        self.stop_capture();
        self.library.unselect();
        self.watch = None;
        self.editor = None;
        self.montage = None;
        match to {
            Go::Clips(f) => {
                self.library.filter = f;
                self.page = Page::Clips;
            }
            Go::Trash => {
                self.trash.refresh();
                self.page = Page::Trash;
            }
            Go::Quit => {}
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let full = ui.max_rect();
        let head = Rect::from_min_size(full.min, vec2(full.width(), 70.0));
        Self::drag_window(ui, head);
        let size = self.logo.size_vec2() * (39.0 / self.logo.size_vec2().y);
        let r = Rect::from_min_size(pos2(full.left() + 13.0, full.top() + 17.0), size);
        ui.interact(r, ui.id().with("logo"), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, "OutSave"));
        egui::Image::new(&self.logo).fit_to_exact_size(size).paint_at(ui, r);
        ui.add_space(92.0);

        let clips = self.page == Page::Clips;
        let at = |w: &Window, f: &Filter| clips && &w.library.filter == f;
        let mut go = None;
        for (f, i, name) in [
            (Filter::All, icon::FILM_STRIP, t("Library")),
            (Filter::Stars, icon::STAR, t("Favorites")),
            (Filter::Screens, icon::MONITOR, t("Screen recordings")),
        ] {
            if nav(ui, Mark::Icon(i), name, at(self, &f)).clicked() {
                go = Some(Go::Clips(f));
            }
        }
        if nav(ui, Mark::Icon(icon::TRASH), t("Trash"), self.page == Page::Trash).clicked() {
            go = Some(Go::Trash);
        }
        ui.add_space(13.0);
        let y = ui.cursor().top();
        ui.painter().hline(full.left() + 5.0..=full.right() - 5.0, y, Stroke::new(1.0_f32, EDGE));
        ui.add_space(22.0);

        let n = self.library.counts();
        use std::sync::atomic::Ordering::Relaxed;
        let ready = sys::telemetry().filter(|t| t.update.load(Relaxed) == crate::update::READY && t.rec.load(Relaxed) == 0).map(|t| crate::update::Version::unpack(t.update_version.load(Relaxed)));
        let bottom = full.bottom() - if ready.is_some() { 166.0 } else { 116.0 };
        if !n.games.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(15.0);
                ui.label(RichText::new(t("Games").to_uppercase()).size(12.5).family(bold()).color(MUTED));
            });
            ui.add_space(8.0);
            let list = Rect::from_min_max(ui.cursor().min, pos2(full.right(), bottom - 8.0));
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(list).id_salt("games"));
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut c, |ui| {
                for (g, _) in &n.games {
                    let f = Filter::Game(g.clone());
                    let on = at(self, &f);
                    let tex = self.library.icon(ui.ctx(), g);
                    let mark = tex.as_ref().map_or(Mark::Letters(g), Mark::Image);
                    if nav(ui, mark, g, on).clicked() {
                        go = Some(Go::Clips(f));
                    }
                }
            });
        }

        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(full.left(), bottom), full.max)).id_salt("bottom"));
        if let Some(v) = ready {
            if nav(&mut b, Mark::Icon(icon::DOWNLOAD_SIMPLE), &tf("Update to {0}", &[v.to_string()]), true).clicked() {
                sys::command(sys::Command::Update);
            }
            b.add_space(8.0);
        }
        let limit = self.saved.limit_gb as u64 * 1_000_000_000;
        let part = n.bytes as f32 / limit as f32;
        let (r, resp) = b.allocate_exact_size(vec2(full.width(), 44.0), Sense::click());
        let g = b.painter().text(pos2(r.left() + 12.0, r.top() + 10.0), Align2::LEFT_CENTER, size_text(n.bytes), strong(13.5), TEXT);
        b.painter().text(pos2(g.right() + 5.0, r.top() + 10.0), Align2::LEFT_CENTER, format!("/ {} GB", self.saved.limit_gb), body(13.5), TEXT.lerp_to_gamma(MUTED, 0.4));
        let mut c = b.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.left() + 12.0, r.top() + 26.0), vec2(r.width() - 24.0, 8.0))));
        bar(&mut c, r.width() - 24.0, 7.0, part, if part > 0.95 { WARN } else { accent() });
        if resp.on_hover_text(t("Space used by clips. Click for storage settings.")).clicked() {
            self.go_settings(Tab::Storage);
        }
        let y = b.cursor().top() + 7.0;
        b.painter().hline(full.left() + 5.0..=full.right() - 5.0, y, Stroke::new(1.0_f32, EDGE));
        b.add_space(16.0);
        let on = self.page == Page::Settings;
        if nav(&mut b, Mark::Icon(icon::GEAR_SIX), t("Settings"), on).clicked() && !on {
            self.go_settings(self.tab);
        }
        if let Some(g) = go {
            self.leave(g);
        }
    }

    fn go_settings(&mut self, tab: Tab) {
        if self.page != Page::Settings {
            self.watch = None;
            self.editor = None;
            self.montage = None;
            self.lists.refresh();
        }
        self.page = Page::Settings;
        self.tab = tab;
    }

    pub fn draw(&mut self, ctx: &egui::Context) {
        self.state = sys::state();
        self.live.update(self.recording_now());
        let folder = sys::clips_folder(&self.saved);
        self.library.poll(ctx, &folder);
        self.edges(ctx);
        let bare = |c| egui::Frame::new().fill(c);

        // Pełny ekran i małe okienko pokazują sam film.
        if let Some(w) = self.watch.as_mut().filter(|w| w.mode != watch::Mode::Page) {
            egui::CentralPanel::default().frame(bare(Color32::BLACK)).show(ctx, |ui| w.only_video(ui));
            self.apply_mode(ctx);
            ctx.request_repaint_after(Duration::from_millis(500));
            return;
        }

        egui::SidePanel::left("nav")
            .exact_width(230.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(bare(nav_bg()).inner_margin(egui::Margin { left: 8, right: 8, top: 0, bottom: 14 }))
            .show(ctx, |ui| self.sidebar(ui));
        egui::TopBottomPanel::top("top")
            .exact_height(60.0)
            .show_separator_line(false)
            .frame(bare(bg()).inner_margin(egui::Margin { left: 16, right: 6, top: 0, bottom: 0 }))
            .show(ctx, |ui| self.top(ui));
        let margin = egui::Margin { left: 18, right: 17, top: 6, bottom: 0 };
        egui::CentralPanel::default().frame(bare(bg()).inner_margin(margin)).show(ctx, |ui| {
            if let Some(e) = self.error.clone() {
                egui::Frame::new().fill(Color32::from_rgb(52, 42, 16)).corner_radius(8.0).inner_margin(12.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if ui.add(egui::Label::new(RichText::new(e).color(WARN)).wrap().sense(Sense::click())).clicked() {
                        self.error = None;
                    }
                });
                ui.add_space(10.0);
            }
            match self.page {
                Page::Clips if self.editor.is_some() => self.editor_page(ui),
                Page::Clips if self.watch.is_some() => self.watch_page(ui),
                Page::Clips if self.montage.is_some() => match self.montage.as_mut().unwrap().show(ui, &mut self.library, &self.saved) {
                    movie::Exit::Stay => {}
                    movie::Exit::Back => self.montage = None,
                    movie::Exit::Watch(p) => {
                        self.montage = None;
                        self.open(ctx, Open::Watch(p));
                    }
                },
                Page::Clips => {
                    if let Some(o) = self.library.show(ui, &self.saved.skrot) {
                        self.open(ctx, o);
                    }
                }
                Page::Trash => self.trash.show(ui, &mut self.library, &folder),
                Page::Settings => self.settings(ui),
            }
        });
        self.apply_mode(ctx);
        self.library.dialogs(ctx, &folder);
        self.dialogs(ctx);

        i18n::set(&self.cfg.jezyk);
        style::set_look(ctx, &self.cfg.akcent, &self.cfg.motyw);
        let zoom = self.cfg.skala as f32 / 100.0;
        if (ctx.zoom_factor() - zoom).abs() > 0.001 && !ctx.input(|i| i.pointer.any_down()) {
            ctx.set_zoom_factor(zoom);
        }
        // Mierniki dźwięku potrzebują płynności, reszta okna odświeża się co sekundę.
        let meters = self.page == Page::Settings && self.tab == Tab::Sound && self.recording_now();
        ctx.request_repaint_after(Duration::from_millis(if meters { 40 } else { 1000 }));
    }

    fn watch_page(&mut self, ui: &mut Ui) {
        let w = self.watch.as_mut().unwrap();
        let p = w.path.clone();
        match w.show(ui, &mut self.library) {
            watch::Exit::Stay => {}
            watch::Exit::Back => self.watch = None,
            watch::Exit::Edit => self.open(ui.ctx(), Open::Edit(p)),
            watch::Exit::Share => {
                w.media.pause();
                self.share = Some(dialogs::Share::new(p, !self.saved.kanaly.is_empty()));
            }
            watch::Exit::Delete => {
                // Zamykamy odtwarzacz, żeby plik nie był zajęty podczas usuwania.
                self.watch = None;
                self.library.ask_delete(p);
            }
            watch::Exit::Renamed(p) => {
                self.library.refresh();
                self.open(ui.ctx(), Open::Watch(p));
            }
        }
    }

    fn editor_page(&mut self, ui: &mut Ui) {
        let e = self.editor.as_mut().unwrap();
        let p = e.path.clone();
        let about = self.library.details(&p);
        match e.show(ui, about.as_ref().map(|a| a.title.as_str())) {
            editor::Exit::Stay => {}
            editor::Exit::Back => self.open(ui.ctx(), Open::Watch(p)),
            editor::Exit::Export(x) => self.export = Some(dialogs::Export::new(*x, about)),
        }
    }

    /// Przełącza okno między stroną, pełnym ekranem i małym okienkiem na wierzchu.
    fn apply_mode(&mut self, ctx: &egui::Context) {
        let Some(w) = &mut self.watch else { return };
        let Some((from, to)) = w.mode_changed() else { return };
        let level = |top| ViewportCommand::WindowLevel(if top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal });
        match from {
            watch::Mode::Full => ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false)),
            watch::Mode::Small => {
                ctx.send_viewport_cmd(level(false));
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(MIN));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.small.take().unwrap_or(vec2(1280.0, 800.0))));
            }
            watch::Mode::Page => {}
        }
        match to {
            watch::Mode::Full => ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true)),
            watch::Mode::Small => {
                self.small = Some(ctx.screen_rect().size());
                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(280.0, 158.0)));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(448.0, 252.0)));
                ctx.send_viewport_cmd(level(true));
            }
            watch::Mode::Page => {}
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(e) = &mut self.export {
            if !e.show(ctx) {
                self.export = None;
                self.library.refresh();
            }
        }
        if let Some(s) = &mut self.share {
            let about = self.library.details(&s.path);
            let tex = self.library.thumb(&s.path);
            let before = self.saved.kanaly.clone();
            let open = s.show(ctx, about, tex, &mut self.saved.kanaly);
            let settings = s.settings;
            if !open {
                self.share = None;
            }
            // Zapamiętany rozmiar pliku dla kanału. Okno jest otwarte tylko poza ustawieniami, więc `cfg` nie ma zmian.
            if before != self.saved.kanaly {
                self.cfg.kanaly = self.saved.kanaly.clone();
                let _ = self.saved.save(&sys::config_path());
            }
            if settings {
                self.go_settings(Tab::Apps);
            }
        }
        self.game_dialog(ctx);
        if let Some(to) = self.ask_leave.clone() {
            let head = t("Save changes?");
            let (mut save, mut discard) = (false, false);
            let closed = dialog(ctx, "leave", 430.0, "", head, |ui| {
                ui.add(egui::Label::new(muted(t("You changed the settings but haven't saved them."))).wrap());
                ui.add_space(20.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    save = button_h(ui, 40.0, Kind::Main, "", t("Save changes"), true).clicked();
                    discard = button_h(ui, 40.0, Kind::Plain, "", t("Don't save"), true).clicked();
                });
            });
            if save {
                self.save_settings();
            } else if discard {
                self.drop_settings();
            }
            if save || discard {
                self.ask_leave = None;
                if self.error.is_none() {
                    if let Go::Quit = to {
                        self.quit(ctx);
                    } else {
                        self.go(to);
                    }
                }
            } else if closed {
                self.ask_leave = None;
            }
        }
    }
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.draw(ctx);
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.stop_capture();
    }
}
