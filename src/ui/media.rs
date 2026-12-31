//! Wczytany klip z odtwarzaczem, wspólny dla strony klipu i edytora.
use super::sys;
use crate::{edit::{self, Loaded}, i18n::{t, tf}};
use eframe::egui::{self, pos2, Color32, ColorImage, Key, Rect, TextureHandle, Ui};
use std::{path::{Path, PathBuf}, sync::Arc};

pub struct Media {
    pub l: Result<Arc<Loaded>, String>,
    player: Result<sys::Player, String>,
    pub screen: Option<TextureHandle>,
    /// Ostatnia klatka, do zapisania jako PNG.
    pub still: Option<ColorImage>,
    pub len: f64,
    pub head: f64,
    pub playing: bool,
    pub volume: f32,
    pub speed: f64,
}

impl Media {
    /// `stems`: składniki dźwięku osobno (edytor), inaczej gotowy miks.
    pub fn open(ctx: &egui::Context, path: &Path, stems: bool) -> Media {
        let l = edit::load(path).map(Arc::new).map_err(|e| format!("{e:#}"));
        let player = l.clone().and_then(|l| {
            let c = ctx.clone();
            let tracks = if stems { l.stems() } else if l.clip.audio.is_empty() { vec![] } else { vec![0] };
            sys::Player::open(l, tracks, move || c.request_repaint())
        });
        let len = l.as_ref().map_or(0.0, |l| l.clip.seconds());
        Media { l, player, screen: None, still: None, len, head: 0.0, playing: false, volume: 1.0, speed: 1.0 }
    }

    pub fn seek(&mut self, t: f64) {
        self.head = t.clamp(0.0, self.len);
        if let Ok(p) = &mut self.player {
            p.seek(self.head);
        }
    }
    pub fn play(&mut self) {
        self.playing = self.player.is_ok();
        if let Ok(p) = &mut self.player {
            p.play();
        }
    }
    pub fn pause(&mut self) {
        if std::mem::take(&mut self.playing) {
            if let Ok(p) = &mut self.player {
                p.pause();
            }
        }
    }
    pub fn set_volume(&mut self, v: f32) {
        self.volume = v;
        if let Ok(p) = &mut self.player {
            p.volume(v);
        }
    }
    pub fn set_speed(&mut self, v: f64) {
        self.speed = v;
        if let Ok(p) = &mut self.player {
            p.speed(v);
        }
    }
    pub fn gains(&mut self, g: &[f32]) {
        if let Ok(p) = &mut self.player {
            p.gains(g);
        }
    }

    /// Odbiera nową klatkę i pozycję.
    pub fn update(&mut self, ctx: &egui::Context) {
        let Ok(p) = &mut self.player else { return };
        if let Some(img) = p.frame() {
            self.still = Some(img.clone());
            match &mut self.screen {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => self.screen = Some(ctx.load_texture("preview", img, egui::TextureOptions::LINEAR)),
            }
        }
        if self.playing {
            self.head = p.time().min(self.len);
            ctx.request_repaint();
        }
    }

    /// Obraz wpasowany w `area`; zwraca zajęty prostokąt.
    pub fn draw(&self, ui: &Ui, area: Rect, radius: f32) -> Rect {
        ui.painter().rect_filled(area, radius, Color32::BLACK);
        if let Some(t) = &self.screen {
            let k = (area.width() / t.size_vec2().x).min(area.height() / t.size_vec2().y);
            let pic = Rect::from_center_size(area.center(), t.size_vec2() * k);
            // Zaokrąglenie tylko wtedy, gdy obraz dochodzi do rogów ramki.
            let r = if (pic.width() - area.width()).abs() < 2.0 && (pic.height() - area.height()).abs() < 2.0 { radius } else { 0.0 };
            egui::Image::new(t).corner_radius(r).fit_to_exact_size(pic.size()).paint_at(ui, pic);
            return pic;
        }
        let e = match (&self.l, &self.player) {
            (Err(e), _) => Some(tf("Can't open this clip: {0}", &[e.clone()])),
            (_, Err(e)) => Some(e.clone()),
            (_, Ok(p)) => p.error().map(|e| tf("Preview isn't working ({0}). Editing still works.", &[e])),
        };
        let text = e.unwrap_or_else(|| t("Loading preview").into());
        let g = ui.painter().layout(text, super::style::body(14.5), super::style::MUTED, area.width() - 60.0);
        ui.painter().galley(pos2(area.center().x - g.size().x / 2.0, area.center().y - g.size().y / 2.0), g, super::style::MUTED);
        area
    }

    pub fn save_still(&self, clip: &Path) -> Result<String, String> {
        let Some(i) = &self.still else { return Err(t("Loading preview").into()) };
        let stem = clip.file_stem().unwrap_or_default().to_string_lossy();
        let ms = (self.head * 100.0).round() as u64;
        let to: PathBuf = clip.with_file_name(format!("{stem} {} {}-{:02}-{:02}.png", t("frame"), ms / 6000, ms / 100 % 60, ms % 100));
        let rgb: Vec<u8> = i.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
        super::write_png(i.size[0], i.size[1], false, &rgb, &to)
            .map(|_| t("Frame saved next to the clip.").to_string())
            .map_err(|e| tf("Frame not saved: {0}", &[format!("{e}")]))
    }
}

/// Spacja i strzałki: (przełącz odtwarzanie, przesunięcie w sekundach).
pub fn keys(ui: &Ui) -> (bool, f64) {
    if ui.ctx().memory(|m| m.focused().is_some()) {
        return (false, 0.0);
    }
    ui.input(|k| {
        let d = if k.modifiers.shift { 1.0 / 60.0 } else { 1.0 };
        let n = k.num_presses(Key::ArrowRight) as f64 - k.num_presses(Key::ArrowLeft) as f64;
        (k.key_pressed(Key::Space), n * d)
    })
}

/// Czarne przejście od dołu pod przyciskami.
pub fn shade(ui: &Ui, rect: Rect, height: f32, radius: f32) {
    let mut m = egui::Mesh::default();
    let mid = rect.bottom() - radius;
    for (y, a) in [(rect.bottom() - height, 0), (rect.bottom() - height * 0.45, 110), (mid, 190)] {
        let i = m.vertices.len() as u32;
        m.colored_vertex(pos2(rect.left(), y), Color32::from_black_alpha(a));
        m.colored_vertex(pos2(rect.right(), y), Color32::from_black_alpha(a));
        if i > 0 {
            m.add_triangle(i - 2, i - 1, i);
            m.add_triangle(i - 1, i, i + 1);
        }
    }
    ui.painter().add(egui::Shape::mesh(m));
    if radius > 0.0 {
        let r = radius as u8;
        let c = egui::CornerRadius { sw: r, se: r, nw: 0, ne: 0 };
        ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left(), mid), rect.max), c, Color32::from_black_alpha(190));
    }
}
