//! Biblioteka: karty i lista klipów. Czytanie folderu i miniatur odbywa się w osobnym wątku.
use super::{clock, size_text, status, style::*, sys, widgets::*, Open};
use crate::i18n::{self, t, tf};
use crate::{config::safe_name, mp4, store};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, ColorImage, Layout, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui};
use egui_phosphor::regular as icon;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, PartialEq)]
struct Clip {
    path: PathBuf,
    /// Tytuł nadany przez użytkownika; pusty przy automatycznej nazwie pliku.
    name: String,
    game: String,
    screen: bool,
    /// Czas lokalny [rok, miesiąc, dzień, godzina, minuta].
    at: [u16; 5],
    bytes: u64,
    seconds: f64,
    height: u32,
    modified: SystemTime,
}
impl Clip {
    fn title(&self) -> String {
        let time = format!("{}:{:02}", self.at[3], self.at[4]);
        match (self.name.is_empty(), self.screen) {
            (false, _) => self.name.clone(),
            (_, true) => tf("Recording {0}", &[time]),
            _ => tf("Clip {0}", &[time]),
        }
    }
    fn below(&self) -> String {
        let first = if self.screen || self.game.is_empty() { size_text(self.bytes) } else { self.game.clone() };
        format!("{first}  ·  {}", i18n::ago(self.modified))
    }
}

/// Opis klipu dla innych stron.
#[derive(Clone)]
pub struct About {
    pub title: String,
    pub game: String,
    pub bytes: u64,
    pub seconds: f64,
    pub height: u32,
}

#[derive(Clone, PartialEq, Default)]
pub enum Filter {
    #[default]
    All,
    Stars,
    Screens,
    Game(String),
}

/// Liczby do menu bocznego.
#[derive(Default)]
pub struct Counts {
    pub games: Vec<(String, usize)>,
    pub bytes: u64,
}

enum Job {
    Scan(PathBuf),
    Thumb(PathBuf),
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Newest,
    Oldest,
    Largest,
    Longest,
}
const SORTS: [(Sort, &str); 4] = [(Sort::Newest, "Newest"), (Sort::Oldest, "Oldest"), (Sort::Largest, "Largest"), (Sort::Longest, "Longest")];

#[derive(Clone, Copy, PartialEq, Default)]
struct Narrow {
    /// 0 = wszystko, inaczej tyle ostatnich dni.
    days: u32,
    /// 0 = wszystko, 1 = do minuty, 2 = 1-5 min, 3 = dłuższe.
    length: u32,
}

enum Action {
    Open,
    Edit,
    Play,
    Reveal,
    Copy,
    Share,
    Rename,
    Star,
    Delete,
    Select,
    /// Od ostatnio zaznaczonego do tego.
    Range,
}

type Scan = (Vec<Clip>, u64);

pub struct Library {
    jobs: mpsc::Sender<Job>,
    scanned: Option<Instant>,
    /// Klipy i bajty w koszu.
    clips: Arc<Mutex<Option<Scan>>>,
    images: Arc<Mutex<Vec<(PathBuf, Option<ColorImage>)>>>,
    thumbs: HashMap<PathBuf, Option<TextureHandle>>,
    icons: HashMap<String, (Option<TextureHandle>, Instant)>,
    stars: BTreeSet<String>,
    stars_file: PathBuf,
    pub filter: Filter,
    pub search: String,
    sort: Sort,
    narrow: Narrow,
    list: bool,
    selected: BTreeSet<PathBuf>,
    /// Tryb zaznaczania; kliknięcie zaznacza zamiast otwierać.
    picking: bool,
    /// Ostatnio zaznaczony, początek zakresu dla Shift.
    anchor: Option<PathBuf>,
    /// Otworzyć montaż z zaznaczonych klipów.
    montage: bool,
    deleting: Vec<PathBuf>,
    renaming: Option<(PathBuf, String)>,
    message: Option<(String, bool, Instant)>,
}

/// Data z automatycznej nazwy: "Gra 2026-12-30 13-45-12 dopisek" -> (gra, czas, dopisek).
fn stamp(stem: &str) -> Option<(&str, [u16; 5], &str)> {
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit() || b == b'-');
    let (i, _) = stem.match_indices(' ').find(|(i, _)| {
        let r = &stem[i + 1..];
        r.len() >= 19 && r.is_char_boundary(19) && r.is_char_boundary(10) && r.is_char_boundary(11) && r.as_bytes()[10] == b' ' && digits(&r[..10]) && digits(&r[11..19])
    })?;
    let r = &stem[i + 1..];
    let n = |s: &str| s.parse().unwrap_or(1);
    let at = [n(&r[..4]), n(&r[5..7]), n(&r[8..10]), n(&r[11..13]), n(&r[14..16])];
    Some((&stem[..i], at, r[19..].trim()))
}

/// (gra, tytuł użytkownika albo pusty, czas) z podfolderu i nazwy pliku.
fn describe(folder: &str, stem: &str, modified: SystemTime) -> (String, String, [u16; 5]) {
    match stamp(stem) {
        Some((game, at, extra)) => {
            let game = if folder.is_empty() { game } else { folder };
            (game.into(), extra.into(), at)
        }
        None => (folder.into(), stem.into(), sys::local(modified)),
    }
}

fn scan(dir: &Path, known: &[Clip]) -> Scan {
    let old: HashMap<&Path, &Clip> = known.iter().map(|c| (c.path.as_path(), c)).collect();
    let mut v = Vec::new();
    for (sub, path) in store::clips(dir) {
        let Ok(m) = std::fs::metadata(&path) else { continue };
        let modified = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        // Niezmienionego pliku nie otwieramy drugi raz, więc duża biblioteka nie męczy dysku.
        if let Some(c) = old.get(path.as_path()).filter(|c| c.modified == modified && c.bytes == m.len() && c.height > 0) {
            v.push((*c).clone());
            continue;
        }
        let (seconds, height) = std::fs::File::open(&path).ok().and_then(|mut f| mp4::probe(&mut f)).unwrap_or((0.0, 0));
        let screen = sub == store::SCREENS;
        let (game, name, at) = describe(&sub, &path.file_stem().unwrap_or_default().to_string_lossy(), modified);
        v.push(Clip { path, name, game: if screen { String::new() } else { game }, screen, at, bytes: m.len(), seconds, height, modified });
    }
    let trash = store::trashed(dir).iter().filter_map(|t| std::fs::metadata(&t.path).ok()).map(|m| m.len()).sum();
    (v, trash)
}

impl Library {
    pub fn new(ctx: egui::Context) -> Library {
        let (jobs, rx) = mpsc::channel();
        let clips: Arc<Mutex<Option<Scan>>> = Default::default();
        let images: Arc<Mutex<Vec<_>>> = Default::default();
        let (c, i) = (clips.clone(), images.clone());
        std::thread::spawn(move || {
            sys::thread_init();
            while let Ok(j) = rx.recv() {
                match j {
                    Job::Scan(d) => {
                        let old = c.lock().unwrap().as_ref().map(|s: &Scan| s.0.clone()).unwrap_or_default();
                        let v = scan(&d, &old);
                        let mut c = c.lock().unwrap();
                        if c.as_ref() != Some(&v) {
                            *c = Some(v);
                            ctx.request_repaint();
                        }
                    }
                    Job::Thumb(p) => {
                        let img = sys::thumbnail(&p);
                        i.lock().unwrap().push((p, img));
                        ctx.request_repaint();
                    }
                }
            }
        });
        let stars_file = sys::config_path().with_file_name("ulubione.txt");
        Library {
            jobs,
            scanned: None,
            clips,
            images,
            thumbs: HashMap::new(),
            icons: HashMap::new(),
            stars: store::load_stars(&stars_file),
            stars_file,
            filter: Filter::All,
            search: String::new(),
            sort: Sort::Newest,
            narrow: Narrow::default(),
            list: false,
            selected: BTreeSet::new(),
            picking: false,
            anchor: None,
            montage: false,
            deleting: vec![],
            renaming: None,
            message: None,
        }
    }

    pub fn refresh(&mut self) {
        self.scanned = None;
    }

    pub fn poll(&mut self, ctx: &egui::Context, folder: &Path) {
        if self.scanned.is_none_or(|t| t.elapsed() > Duration::from_millis(1500)) {
            self.scanned = Some(Instant::now());
            let _ = self.jobs.send(Job::Scan(folder.to_path_buf()));
        }
        for (p, img) in self.images.lock().unwrap().drain(..) {
            let t = img.map(|i| ctx.load_texture(p.to_string_lossy(), i, egui::TextureOptions::LINEAR));
            self.thumbs.insert(p, t);
        }
    }

    pub fn say(&mut self, r: Result<String, String>) {
        let ok = r.is_ok();
        self.message = Some((r.unwrap_or_else(|e| e), ok, Instant::now()));
    }

    fn save_stars(&mut self) {
        let text: String = self.stars.iter().map(|s| format!("{s}\n")).collect();
        if let Err(e) = std::fs::write(&self.stars_file, text) {
            self.say(Err(tf("Could not save favorites: {0}", &[format!("{e}")])));
        }
    }
    pub fn starred(&self, p: &Path) -> bool {
        self.stars.contains(&store::star_key(p))
    }
    pub fn toggle_star(&mut self, p: &Path) {
        let k = store::star_key(p);
        if !self.stars.remove(&k) {
            self.stars.insert(k);
        }
        self.save_stars();
    }

    pub fn counts(&self) -> Counts {
        let g = self.clips.lock().unwrap();
        let Some((v, trash)) = g.as_ref() else { return Counts::default() };
        let mut games: BTreeMap<&str, usize> = BTreeMap::new();
        for c in v.iter().filter(|c| !c.screen && !c.game.is_empty()) {
            *games.entry(&c.game).or_default() += 1;
        }
        let mut games: Vec<_> = games.into_iter().map(|(g, n)| (g.to_string(), n)).collect();
        games.sort_by_key(|g| std::cmp::Reverse(g.1));
        Counts { games, bytes: v.iter().map(|c| c.bytes).sum::<u64>() + trash }
    }

    /// Klipy po filtrach, w wybranej kolejności.
    fn shown(&self) -> Vec<Clip> {
        let q = self.search.trim().to_lowercase();
        let now = SystemTime::now();
        let mut v: Vec<Clip> = self
            .clips
            .lock()
            .unwrap()
            .iter()
            .flat_map(|s| &s.0)
            .filter(|c| match &self.filter {
                Filter::All => !c.screen,
                Filter::Stars => self.starred(&c.path),
                Filter::Screens => c.screen,
                Filter::Game(g) => !c.screen && &c.game == g,
            })
            .filter(|c| q.is_empty() || format!("{} {}", c.title(), c.game).to_lowercase().contains(&q))
            .filter(|c| self.narrow.days == 0 || now.duration_since(c.modified).map_or(true, |d| d.as_secs() < self.narrow.days as u64 * 86_400))
            .filter(|c| match self.narrow.length {
                1 => c.seconds <= 60.5,
                2 => c.seconds > 60.5 && c.seconds <= 300.0,
                3 => c.seconds > 300.0,
                _ => true,
            })
            .cloned()
            .collect();
        match self.sort {
            Sort::Newest => v.sort_by_key(|c| std::cmp::Reverse(c.modified)),
            Sort::Oldest => v.sort_by_key(|c| c.modified),
            Sort::Largest => v.sort_by_key(|c| std::cmp::Reverse(c.bytes)),
            Sort::Longest => v.sort_by(|a, b| b.seconds.total_cmp(&a.seconds)),
        }
        v
    }

    /// Najnowszy klip, do podglądu w ustawieniach.
    pub fn newest(&self) -> Option<PathBuf> {
        self.clips.lock().unwrap().iter().flat_map(|s| &s.0).filter(|c| !c.screen).max_by_key(|c| c.modified).map(|c| c.path.clone())
    }

    pub fn ask_delete(&mut self, p: PathBuf) {
        self.deleting = vec![p];
    }

    pub fn details(&self, p: &Path) -> Option<About> {
        let g = self.clips.lock().unwrap();
        let c = g.iter().flat_map(|s| &s.0).find(|c| c.path == p)?;
        Some(About { title: c.title(), game: c.game.clone(), bytes: c.bytes, seconds: c.seconds, height: c.height })
    }

    /// Wszystkie klipy i nagrania, od najnowszego.
    pub fn all(&self) -> Vec<(PathBuf, About)> {
        let g = self.clips.lock().unwrap();
        let mut v: Vec<&Clip> = g.iter().flat_map(|s| &s.0).collect();
        v.sort_by_key(|c| std::cmp::Reverse(c.modified));
        v.into_iter().map(|c| (c.path.clone(), About { title: c.title(), game: c.game.clone(), bytes: c.bytes, seconds: c.seconds, height: c.height })).collect()
    }

    pub fn thumb(&mut self, p: &Path) -> Option<TextureHandle> {
        if let Some(t) = self.thumbs.get(p) {
            return t.clone();
        }
        self.thumbs.insert(p.to_path_buf(), None);
        let _ = self.jobs.send(Job::Thumb(p.to_path_buf()));
        None
    }

    /// Ikona gry; nieznaną sprawdzamy ponownie co 10 s, bo pojawia się po pierwszym uruchomieniu gry.
    pub fn icon(&mut self, ctx: &egui::Context, game: &str) -> Option<TextureHandle> {
        if self.icons.get(game).is_none_or(|(t, at)| t.is_none() && at.elapsed() > Duration::from_secs(10)) {
            let o = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
            let tex = sys::game_icon(game).map(|i| ctx.load_texture(format!("icon {game}"), i, o));
            self.icons.insert(game.into(), (tex, Instant::now()));
        }
        self.icons[game].0.clone()
    }

    pub fn show(&mut self, ui: &mut Ui, hotkey: &str) -> Option<Open> {
        if self.clips.lock().unwrap().is_none() {
            return None;
        }
        if let Filter::Game(g) = &self.filter {
            if !self.counts().games.iter().any(|x| &x.0 == g) {
                self.filter = Filter::All;
            }
        }
        let shown = self.shown();
        self.selected.retain(|p| shown.iter().any(|c| &c.path == p));
        self.header(ui, shown.len());
        ui.add_space(8.0);
        self.select_keys(ui, &shown);
        self.select_bar(ui, &shown);
        self.info_line(ui);
        if std::mem::take(&mut self.montage) {
            // Od najstarszego, czyli w kolejności, w jakiej się wydarzyły.
            let mut v: Vec<&Clip> = shown.iter().filter(|c| self.selected.contains(&c.path)).collect();
            v.sort_by_key(|c| c.modified);
            let v = v.into_iter().map(|c| c.path.clone()).collect();
            self.unselect();
            return Some(Open::Montage(v));
        }
        if shown.is_empty() {
            let filtered = !self.search.trim().is_empty() || self.narrow != Narrow::default();
            match &self.filter {
                _ if filtered => {
                    status::empty(ui, icon::MAGNIFYING_GLASS, t("Nothing matches your search"), t("Try other words or clear the filters."));
                    ui.vertical_centered(|ui| {
                        ui.add_space(8.0);
                        if secondary(ui, "", t("Clear search and filters"), true).clicked() {
                            self.search.clear();
                            self.narrow = Narrow::default();
                        }
                    });
                }
                Filter::Stars => status::empty(ui, icon::STAR, t("No favorites yet"), t("Click the star on a clip to add it here.")),
                Filter::Screens => status::empty(ui, icon::MONITOR, t("No screen recordings yet"), t("Start one with the button above. It has no length limit.")),
                _ => status::empty(ui, icon::FILM_STRIP, t("No clips yet"), &tf("Start a game and press {0} when something worth keeping happens.", &[hotkey.into()])),
            }
            return None;
        }
        let act = if self.list { self.rows(ui, &shown) } else { self.grid(ui, &shown) };
        let (c, a) = act?;
        if let Action::Range = a {
            let at = |p: &Path| shown.iter().position(|x| x.path == p);
            let (to, from) = (at(&c.path)?, self.anchor.as_deref().and_then(at));
            let from = from.unwrap_or(to);
            self.selected.extend(shown[from.min(to)..=from.max(to)].iter().map(|x| x.path.clone()));
            self.anchor.get_or_insert(c.path);
            return None;
        }
        self.act(&c, a)
    }

    fn header(&mut self, ui: &mut Ui, n: usize) {
        let name = match &self.filter {
            Filter::All => t("Library").to_string(),
            Filter::Stars => t("Favorites").into(),
            Filter::Screens => t("Screen recordings").into(),
            Filter::Game(g) => g.clone(),
        };
        ui.horizontal(|ui| {
            ui.set_min_height(48.0);
            ui.add_space(4.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(4.0);
                self.view_switch(ui);
                ui.add_space(8.0);
                let options = SORTS.map(|(s, n)| (s, t(n).to_string()));
                let now = options.iter().find(|o| o.0 == self.sort).unwrap().1.clone();
                let r = select_box(ui, 158.0, icon::SORT_ASCENDING, &now);
                egui::Popup::menu(&r).width(158.0).gap(4.0).show(|ui| {
                    for (s, n) in &options {
                        if menu_item(ui, if *s == self.sort { icon::CHECK } else { "" }, n, TEXT).clicked() {
                            self.sort = *s;
                            ui.close();
                        }
                    }
                });
                ui.add_space(8.0);
                if self.filter == Filter::Screens {
                    record_button(ui);
                } else {
                    self.filters(ui);
                }
                if !self.choosing() {
                    ui.add_space(8.0);
                    let pick = if ui.available_width() > 420.0 { secondary(ui, icon::CHECK_SQUARE, t("Select"), n > 0) } else { icon_button(ui, icon::CHECK_SQUARE, t("Select"), n > 0) };
                    if pick.on_hover_text(t("Select several clips to delete, copy or join")).clicked() {
                        self.picking = true;
                    }
                    ui.add_space(8.0);
                    if secondary(ui, icon::FILM_REEL, t("Montage"), true).on_hover_text(t("Joins several clips into one movie")).clicked() {
                        self.montage = true;
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    ui.add(egui::Label::new(title(28.0, name)).truncate());
                    ui.label(RichText::new(n.to_string()).size(23.0).family(bold()).color(MUTED));
                });
            });
        });
    }

    /// Siatka albo lista, w jednej ramce.
    fn view_switch(&mut self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(83.0, 35.0), Sense::hover());
        ui.painter().rect_stroke(rect, 7.0, line(1.0, EDGE), StrokeKind::Inside);
        for (k, (i, hint)) in [(icon::SQUARES_FOUR, t("Show thumbnails")), (icon::LIST_BULLETS, t("Show list"))].into_iter().enumerate() {
            let cell = Rect::from_min_size(rect.min + vec2(41.5 * k as f32, 0.0), vec2(41.5, 35.0));
            let r = ui.interact(cell, ui.id().with(("view", k)), Sense::click());
            let on = self.list == (k == 1);
            r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, hint));
            if on {
                ui.painter().rect_filled(cell, 7.0, accent());
            }
            ui.painter().text(cell.center(), Align2::CENTER_CENTER, i, body(22.0), if on { on_accent() } else { TEXT });
            focus_ring(ui, &r, 7.0);
            if r.on_hover_text(hint).clicked() {
                self.list = k == 1;
            }
        }
    }

    fn filters(&mut self, ui: &mut Ui) {
        let used = (self.narrow.days != 0) as usize + (self.narrow.length != 0) as usize;
        let text = if used > 0 { format!("{} ({used})", t("Filters")) } else { t("Filters").into() };
        let r = secondary(ui, icon::SLIDERS_HORIZONTAL, &text, true);
        egui::Popup::menu(&r).width(400.0).gap(4.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            egui::Frame::new().inner_margin(10.0).show(ui, |ui| {
                ui.label(small(t("Added")));
                segments(ui, "days", 380.0, &mut self.narrow.days, &[(0, t("Any time")), (1, t("Today")), (7, t("7 days")), (30, t("30 days"))]);
                ui.add_space(8.0);
                ui.label(small(t("Length")));
                segments(ui, "len", 380.0, &mut self.narrow.length, &[(0, t("Any")), (1, t("Up to 1 min")), (2, "1-5 min"), (3, t("Over 5 min"))]);
                ui.add_space(8.0);
                if secondary(ui, "", t("Clear filters"), used > 0).clicked() {
                    self.narrow = Narrow::default();
                }
            });
        });
    }

    fn choosing(&self) -> bool {
        self.picking || !self.selected.is_empty()
    }
    pub fn unselect(&mut self) {
        self.selected.clear();
        self.picking = false;
        self.anchor = None;
    }

    /// Ctrl+A, Delete i Esc.
    fn select_keys(&mut self, ui: &Ui, shown: &[Clip]) {
        if ui.memory(|m| m.focused().is_some()) || !self.deleting.is_empty() || self.renaming.is_some() {
            return;
        }
        let (all, del, esc) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::COMMAND, egui::Key::A), i.key_pressed(egui::Key::Delete), i.key_pressed(egui::Key::Escape)));
        if all {
            self.picking = true;
            self.selected = shown.iter().map(|c| c.path.clone()).collect();
        }
        if esc {
            self.unselect();
        }
        if del && !self.selected.is_empty() {
            self.deleting = self.selected.iter().cloned().collect();
        }
    }

    fn select_bar(&mut self, ui: &mut Ui, shown: &[Clip]) {
        if !self.choosing() {
            return;
        }
        let picked: Vec<PathBuf> = self.selected.iter().cloned().collect();
        let (some, all) = (!picked.is_empty(), picked.len() == shown.len() && !shown.is_empty());
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
        ui.painter().rect(bar, 8.0, panel(), line(1.0, accent()), StrokeKind::Inside);
        let mut u = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(12.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
        let ui = &mut u;
        ui.spacing_mut().item_spacing.x = 8.0;
        if secondary(ui, if all { icon::CHECK_SQUARE } else { icon::SQUARE }, if all { t("Deselect all") } else { t("Select all") }, !shown.is_empty()).clicked() {
            self.selected = if all { BTreeSet::new() } else { shown.iter().map(|c| c.path.clone()).collect() };
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ghost(ui, icon::X, t("Cancel selecting (Esc)"), 20.0, TEXT).clicked() {
                self.unselect();
            }
            if button_h(ui, 37.0, Kind::Danger, icon::TRASH, t("Delete"), some).clicked() {
                self.deleting.clone_from(&picked);
            }
            if secondary(ui, icon::COPY, t("Copy"), some).clicked() {
                self.act_copy(&picked);
            }
            if secondary(ui, icon::FILM_REEL, t("Montage"), some).clicked() {
                self.montage = true;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(6.0);
                let bytes: u64 = shown.iter().filter(|c| self.selected.contains(&c.path)).map(|c| c.bytes).sum();
                let s = if some { format!("{}   ·   {}", tf("Selected: {0}", &[i18n::clips(picked.len())]), size_text(bytes)) } else { t("Click the clips you want").into() };
                ui.add(egui::Label::new(title(14.5, s)).truncate());
            });
        });
        ui.add_space(8.0);
    }

    pub fn info_line(&mut self, ui: &mut Ui) {
        if self.message.as_ref().is_some_and(|(_, ok, at)| at.elapsed() > Duration::from_secs(if *ok { 4 } else { 15 })) {
            self.message = None;
        }
        if self.message.is_none() {
            return;
        }
        ui.horizontal(|ui| {
            ui.set_min_height(42.0);
            ui.add_space(4.0);
            if let Some((m, ok, _)) = &self.message {
                let (i, c) = if *ok { (icon::CHECK, accent_text()) } else { (icon::WARNING, WARN) };
                ui.label(RichText::new(i).size(18.0).color(c));
                ui.label(RichText::new(m).color(if *ok { TEXT } else { WARN }));
            }
        });
        ui.add_space(4.0);
    }

    /// Karty; rysowane są tylko te, które widać.
    fn grid(&mut self, ui: &mut Ui, shown: &[Clip]) -> Option<(Clip, Action)> {
        let gap = 16.0;
        let full = ui.available_width();
        let cols = ((full + gap) / (290.0 + gap)).floor().clamp(1.0, 8.0) as usize;
        let w = (full - gap * (cols - 1) as f32) / cols as f32;
        let h = (w * 9.0 / 16.0).round() + 52.0;
        let rows = shown.len().div_ceil(cols);
        let mut act = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_viewport(ui, |ui, view| {
            ui.set_height(rows as f32 * (h + 9.0) + 14.0);
            let top = ui.max_rect().min;
            for (i, c) in shown.iter().enumerate() {
                let y = (i / cols) as f32 * (h + 9.0);
                if y + h < view.top() || y > view.bottom() {
                    continue;
                }
                let r = Rect::from_min_size(pos2(top.x + (i % cols) as f32 * (w + gap), top.y + y + 2.0), vec2(w, h));
                if let Some(a) = self.card(ui, c, r) {
                    act = Some((c.clone(), a));
                }
            }
        });
        act
    }

    fn click(&self, ui: &Ui, r: &egui::Response) -> Option<Action> {
        let m = ui.input(|i| i.modifiers);
        r.clicked().then(|| if m.shift { Action::Range } else if self.choosing() || m.command { Action::Select } else { Action::Open })
    }

    /// Pole wyboru na miniaturze; widać je pod kursorem i zawsze w trakcie zaznaczania.
    fn check(&self, ui: &mut Ui, pic: Rect, c: &Clip, over: bool) -> Option<Action> {
        let on = self.selected.contains(&c.path);
        if !on && !over && !self.choosing() {
            return None;
        }
        let b = Rect::from_min_size(pic.min + vec2(8.0, 8.0), vec2(24.0, 24.0));
        let r = ui.interact(b.expand(5.0), ui.id().with((&c.path, "check")), Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, t("Select")));
        let edge = if on { accent() } else { Color32::WHITE };
        ui.painter().rect(b, 6.0, if on { accent() } else { Color32::from_black_alpha(150) }, line(1.6, edge), StrokeKind::Inside);
        if on {
            ui.painter().text(b.center(), Align2::CENTER_CENTER, icon::CHECK, body(16.0), on_accent());
        }
        focus_ring(ui, &r, 6.0);
        r.clicked().then(|| if ui.input(|i| i.modifiers.shift) { Action::Range } else { Action::Select })
    }

    fn card(&mut self, ui: &mut Ui, c: &Clip, rect: Rect) -> Option<Action> {
        let w = rect.width();
        let pic = Rect::from_min_size(rect.min, vec2(w, (w * 9.0 / 16.0).round()));
        let r = ui.interact(rect, ui.id().with(&c.path), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tf("Open {0} {1}", &[c.title(), i18n::ago(c.modified)])));
        let mut act = self.click(ui, &r);
        r.context_menu(|ui| act = self.menu(ui, c).or(act.take()));
        let over = r.contains_pointer() || r.has_focus();
        let picked = self.selected.contains(&c.path);

        ui.painter().rect_filled(pic, 9.0, control());
        if let Some(t) = self.thumb(&c.path) {
            egui::Image::new(&t).corner_radius(9.0).fit_to_exact_size(pic.size()).paint_at(ui, pic);
        } else {
            ui.painter().text(pic.center(), Align2::CENTER_CENTER, icon::FILM_STRIP, body(34.0), EDGE);
        }
        if c.screen {
            // Obok pola wyboru, gdy jest widoczne.
            let x = if over || picked || self.choosing() { 40.0 } else { 8.0 };
            tag(ui, pic.min + vec2(x, 8.0), Align2::LEFT_TOP, &format!("{}  {}p", icon::MONITOR, c.height));
        }
        if c.seconds > 0.0 {
            tag(ui, pic.right_bottom() - vec2(8.0, 8.0), Align2::RIGHT_BOTTOM, &clock(c.seconds.round()));
        }
        if over && !self.choosing() {
            ui.painter().circle(pic.center(), 25.0, Color32::from_black_alpha(120), line(1.5, Color32::WHITE));
            play_mark(ui.painter(), pic.center(), 11.0, Color32::WHITE);
        }
        if over || picked {
            ui.painter().rect_stroke(pic, 9.0, line(2.5, accent()), StrokeKind::Inside);
        }
        act = self.check(ui, pic, c, over).or(act);
        let starred = self.starred(&c.path);
        if starred || over {
            let b = Rect::from_center_size(pos2(pic.right() - 21.0, pic.top() + 13.0 + 1.0), vec2(26.0, 26.0));
            let s = ui.interact(b, ui.id().with((&c.path, "star")), Sense::click());
            let hint = if starred { t("Remove from favorites") } else { t("Add to favorites") };
            s.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint));
            ui.painter().circle_filled(b.center(), 11.5, Color32::from_black_alpha(190));
            if starred {
                star(ui.painter(), b.center(), 7.5, accent());
            } else {
                ui.painter().text(b.center(), Align2::CENTER_CENTER, icon::STAR, body(15.0), Color32::WHITE);
            }
            focus_ring(ui, &s, 12.0);
            if s.on_hover_text(hint).clicked() {
                act = Some(Action::Star);
            }
        }

        let clip = ui.painter().with_clip_rect(Rect::from_min_max(pos2(rect.left(), pic.bottom()), pos2(rect.right() - 36.0, rect.bottom())));
        clip.text(pos2(rect.left() + 2.0, pic.bottom() + 5.0), Align2::LEFT_TOP, c.title(), strong(15.5), TEXT);
        clip.text(pos2(rect.left() + 2.0, pic.bottom() + 26.0), Align2::LEFT_TOP, c.below(), body(12.8), MUTED);
        let more = Rect::from_center_size(pos2(rect.right() - 18.0, pic.bottom() + 18.0), vec2(32.0, 30.0));
        self.more(ui, more, c, &mut act);
        act
    }

    fn more(&self, ui: &mut Ui, rect: Rect, c: &Clip, act: &mut Option<Action>) {
        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt((&c.path, "more")));
        let r = ghost(&mut b, icon::DOTS_THREE, t("More"), 22.0, TEXT);
        egui::Popup::menu(&r).show(|ui| *act = self.menu(ui, c).or(act.take()));
    }

    fn menu(&self, ui: &mut Ui, c: &Clip) -> Option<Action> {
        ui.set_width(236.0);
        let starred = self.starred(&c.path);
        let picked = self.selected.contains(&c.path);
        let mut act = None;
        for (i, name, a) in [
            (icon::PLAY, t("Open"), Action::Open),
            (icon::SCISSORS, t("Edit"), Action::Edit),
            (icon::SHARE_NETWORK, t("Share"), Action::Share),
            (icon::COPY, t("Copy file"), Action::Copy),
            (icon::STAR, if starred { t("Remove from favorites") } else { t("Add to favorites") }, Action::Star),
            (icon::PENCIL_SIMPLE, t("Rename"), Action::Rename),
            (icon::CHECK_SQUARE, if picked { t("Deselect") } else { t("Select") }, Action::Select),
            (icon::FOLDER_OPEN, t("Show in folder"), Action::Reveal),
            (icon::ARROW_SQUARE_OUT, t("Play in another app"), Action::Play),
            (icon::TRASH, t("Delete"), Action::Delete),
        ] {
            let color = if matches!(a, Action::Delete) { REC } else { TEXT };
            if menu_item(ui, i, name, color).clicked() {
                act = Some(a);
                ui.close();
            }
        }
        act
    }

    fn rows(&mut self, ui: &mut Ui, shown: &[Clip]) -> Option<(Clip, Action)> {
        let h = 64.0;
        let full = ui.available_width();
        // Kolumny od prawej: menu, rozmiar, długość, dodano, gra.
        let cols = [full - 44.0, full - 134.0, full - 224.0, full - 364.0, if full < 900.0 { full - 364.0 } else { full - 540.0 }];
        let wide = full >= 900.0; // w wąskim oknie nazwa jest ważniejsza niż gra
        let (head, _) = ui.allocate_exact_size(vec2(full, 30.0), Sense::hover());
        for (x, label) in [(118.0, t("Name")), (cols[4], t("Game")), (cols[3], t("Added")), (cols[2], t("Length")), (cols[1], t("Size"))] {
            if !wide && label == t("Game") {
                continue;
            }
            ui.painter().text(pos2(head.left() + x, head.center().y), Align2::LEFT_CENTER, label, strong(13.5), MUTED);
        }
        ui.painter().hline(head.x_range(), head.bottom(), line(1.0, EDGE.gamma_multiply(0.7)));
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut act = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, h, shown.len(), |ui, rows| {
            for c in &shown[rows] {
                let (rect, r) = ui.allocate_exact_size(vec2(full, h), Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tf("Open {0} {1}", &[c.title(), i18n::ago(c.modified)])));
                let mut a = self.click(ui, &r);
                r.context_menu(|ui| a = self.menu(ui, c).or(a.take()));
                let picked = self.selected.contains(&c.path);
                if picked || r.contains_pointer() {
                    ui.painter().rect_filled(rect, 7.0, if picked { accent_soft() } else { panel() });
                }
                ui.painter().hline(rect.x_range(), rect.bottom(), line(1.0, LINE));
                focus_ring(ui, &r, 7.0);
                let pic = Rect::from_min_size(rect.min + vec2(6.0, 7.0), vec2(89.0, 50.0));
                ui.painter().rect_filled(pic, 6.0, control());
                if let Some(t) = self.thumb(&c.path) {
                    egui::Image::new(&t).corner_radius(6.0).fit_to_exact_size(pic.size()).paint_at(ui, pic);
                }
                a = self.check(ui, Rect::from_min_size(pic.min - vec2(3.0, 3.0), pic.size()), c, r.contains_pointer()).or(a);
                let y = rect.center().y;
                let cell = |x: f32, end: f32, t: String, f, c| {
                    let clip = Rect::from_min_max(pos2(rect.left() + x, rect.top()), pos2(rect.left() + end - 10.0, rect.bottom()));
                    ui.painter().with_clip_rect(clip).text(pos2(rect.left() + x, y), Align2::LEFT_CENTER, t, f, c);
                };
                let mut x = 118.0;
                if self.starred(&c.path) {
                    star(ui.painter(), pos2(rect.left() + x + 7.0, y), 7.5, accent());
                    x += 23.0;
                }
                cell(x, cols[4], c.title(), strong(15.0), TEXT);
                if wide {
                    cell(cols[4], cols[3], c.game.clone(), body(14.0), MUTED);
                }
                cell(cols[3], cols[2], i18n::ago(c.modified), body(14.0), MUTED);
                cell(cols[2], cols[1], clock(c.seconds.round()), body(14.0), TEXT);
                cell(cols[1], cols[0], size_text(c.bytes), body(14.0), TEXT);
                self.more(ui, Rect::from_center_size(pos2(rect.right() - 22.0, y), vec2(34.0, 34.0)), c, &mut a);
                if let Some(a) = a {
                    act = Some((c.clone(), a));
                }
            }
        });
        act
    }

    pub fn act_copy(&mut self, v: &[PathBuf]) {
        let r = sys::copy_files(v).map(|_| t("Copied. Paste it in Discord, for example.").to_string());
        self.say(r);
    }

    fn act(&mut self, c: &Clip, a: Action) -> Option<Open> {
        let p = c.path.clone();
        match a {
            Action::Open => return Some(Open::Watch(p)),
            Action::Edit => return Some(Open::Edit(p)),
            Action::Share => return Some(Open::Share(p)),
            Action::Play => sys::open(&p),
            Action::Reveal => sys::reveal(&p),
            Action::Copy => self.act_copy(&[p]),
            Action::Delete => self.deleting = vec![p],
            Action::Rename => self.renaming = Some((p, c.title())),
            Action::Star => self.toggle_star(&p),
            Action::Select => {
                self.picking = true;
                self.anchor = Some(p.clone());
                if !self.selected.remove(&p) {
                    self.selected.insert(p);
                }
            }
            // Zakres wymaga kolejności na ekranie, więc obsługuje go `show`.
            Action::Range => {}
        }
        None
    }

    pub fn rename(&mut self, from: &Path, to: &str) -> Result<PathBuf, String> {
        let name = safe_name(to);
        let new = from.with_file_name(format!("{name}.mp4"));
        if new == from {
            return Ok(new);
        }
        if new.exists() {
            return Err(t("A clip with this name already exists.").into());
        }
        std::fs::rename(from, &new).map_err(|e| tf("Could not rename: {0}", &[format!("{e}")]))?;
        if self.stars.remove(&store::star_key(from)) {
            self.stars.insert(store::star_key(&new));
            self.save_stars();
        }
        self.refresh();
        Ok(new)
    }

    pub fn dialogs(&mut self, ctx: &egui::Context, folder: &Path) {
        if let Some((path, mut text)) = self.renaming.take() {
            let (mut done, mut cancel) = (false, false);
            let closed = dialog(ctx, "rename", 420.0, "", t("Rename"), |ui| {
                done = name_field(ui, &mut text, 420.0);
                ui.add_space(20.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    done |= button_h(ui, 40.0, Kind::Main, "", t("Rename"), !text.trim().is_empty()).clicked();
                    cancel = button_h(ui, 40.0, Kind::Plain, "", t("Cancel"), true).clicked();
                });
            });
            if done && !text.trim().is_empty() {
                let r = self.rename(&path, &text).map(|_| t("Renamed.").to_string());
                self.say(r);
            } else if !cancel && !closed {
                self.renaming = Some((path, text));
            }
        }
        if !self.deleting.is_empty() {
            let head = if self.deleting.len() == 1 { t("Delete this clip?").into() } else { tf("Delete {0}?", &[i18n::clips(self.deleting.len())]) };
            let text = if self.deleting.len() == 1 { t("It goes to the Trash. You can restore it for 30 days.") } else { t("They go to the Trash. You can restore them for 30 days.") };
            match ask(ctx, "delete", &head, text, t("Move to Trash"), t("Cancel"), Kind::Danger) {
                Some(true) => {
                    let v = std::mem::take(&mut self.deleting);
                    let bad = v.iter().filter_map(|p| store::trash(folder, p).err()).next();
                    self.unselect();
                    self.refresh();
                    self.say(match bad {
                        None => Ok(tf("Moved to Trash: {0}", &[i18n::clips(v.len())])),
                        Some(e) => Err(format!("{} {e:#}", t("Could not delete the clip. It may be open in another app."))),
                    });
                }
                Some(false) => self.deleting.clear(),
                None => {}
            }
        }
    }
}

/// Pole nazwy; `true` po wciśnięciu Enter.
pub fn name_field(ui: &mut Ui, text: &mut String, w: f32) -> bool {
    let e = ui.add(egui::TextEdit::singleline(text).margin(egui::Margin::symmetric(12, 9)).desired_width(w - 24.0));
    if !ui.memory(|m| m.focused().is_some()) {
        e.request_focus();
    }
    e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// "Nagraj ekran", a w trakcie nagrania zatrzymanie i pauza.
fn record_button(ui: &mut Ui) {
    let off = sys::state().0 == super::State::Off;
    match status::recording() {
        None => {
            if primary(ui, icon::RECORD, t("Record screen"), !off).on_disabled_hover_text(t("OutSave is off")).clicked() {
                sys::command(sys::Command::RecordStart);
            }
        }
        Some((s, paused)) => {
            if button_h(ui, 37.0, Kind::Danger, icon::STOP, &tf("Stop {0}", &[clock(s as f64)]), true).clicked() {
                sys::command(sys::Command::RecordStop);
            }
            let (i, h) = if paused { (icon::PLAY, t("Resume")) } else { (icon::PAUSE, t("Pause")) };
            if icon_button(ui, i, h, true).clicked() {
                sys::command(sys::Command::RecordPause);
            }
        }
    }
}

/// Trójkąt odtwarzania z lekko przesuniętym środkiem, żeby wyglądał na wyśrodkowany.
pub fn play_mark(p: &egui::Painter, c: egui::Pos2, r: f32, color: Color32) {
    let c = c + vec2(r * 0.18, 0.0);
    let pts = vec![c + vec2(-r * 0.7, -r), c + vec2(r, 0.0), c + vec2(-r * 0.7, r)];
    p.add(egui::Shape::convex_polygon(pts, color, Stroke::new(2.0_f32, color)));
}

pub fn tag(ui: &Ui, at: egui::Pos2, align: Align2, text: &str) {
    let g = ui.painter().layout_no_wrap(text.into(), strong(12.5), Color32::WHITE);
    let b = align.anchor_size(at, g.size() + vec2(13.0, 7.0));
    ui.painter().rect_filled(b, 5.0, Color32::from_black_alpha(205));
    ui.painter().galley(b.min + vec2(6.5, 3.5), g, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let now = SystemTime::now();
        let at = [2026, 12, 30, 13, 45];
        let d = |f: &str, s: &str| describe(f, s, now);
        assert_eq!(d("FiveM", "FiveM 2026-12-30 13-45-12"), ("FiveM".into(), "".into(), at));
        assert_eq!(d("", "Counter-Strike 2 2026-12-30 13-45-12"), ("Counter-Strike 2".into(), "".into(), at));
        assert_eq!(d("FiveM", "FiveM 2026-12-30 13-45-12 cut").1, "cut");
        assert_eq!(d("FiveM", "Ucieczka żółtym autem").1, "Ucieczka żółtym autem");
        assert_eq!(d("FiveM", "FiveM ąęśćżźłó ąęśćżźłó ąęśćżźłó").1, "FiveM ąęśćżźłó ąęśćżźłó ąęśćżźłó");
        assert_eq!(d("", "x").0, "");
    }
}
