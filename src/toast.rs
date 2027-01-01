//! Wygląd powiadomienia i nakładki w grze. Rysowane na procesorze do zwykłego obrazu,
//! więc nie potrzebują karty graficznej, której używa gra.
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use std::sync::OnceLock;

/// Odstęp na cień wokół panelu, w jednostkach projektu (piksele przy ekranie 1080p).
pub const SHADOW: f32 = 14.0;
/// Odstęp panelu od krawędzi ekranu.
pub const EDGE: (f32, f32) = (20.0, 27.0);
/// Powiadomienie to projekt pomniejszony tyle razy; wymiary niżej są z projektu.
const SIZE: f32 = 0.65;
const H: f32 = 118.0;
const MIN_W: f32 = 530.0;
const MAX_W: f32 = 800.0;
const RADIUS: f32 = 17.0;

const PANEL: Rgb = [14, 18, 23];
const BORDER: Rgb = [52, 61, 71];
const TRACK: Rgb = [38, 45, 52];
const TEXT: Rgb = [255, 255, 255];
const MUTED: Rgb = [157, 165, 177];
pub const RED: Rgb = [255, 92, 84];
pub const GREY: Rgb = [156, 161, 173];

pub type Rgb = [u8; 3];

/// Znak po prawej stronie.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    Done,
    Fail,
    /// Znak z czcionki ikon.
    Icon(&'static str),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Toast {
    pub title: String,
    /// Pusty = sam tytuł.
    pub sub: String,
    pub mark: Mark,
}

/// Obraz RGBA z kolorem pomnożonym przez przezroczystość.
#[derive(Clone)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
    pub scale: f32,
}

struct Fonts {
    regular: FontRef<'static>,
    bold: FontRef<'static>,
    icons: FontRef<'static>,
}
fn fonts() -> &'static Fonts {
    static F: OnceLock<Fonts> = OnceLock::new();
    F.get_or_init(|| {
        let f = |b| FontRef::try_from_slice(b).expect("wbudowana czcionka");
        Fonts {
            regular: f(include_bytes!("../assets/onest-regular.ttf")),
            bold: f(include_bytes!("../assets/onest-bold.ttf")),
            icons: f(egui_phosphor::Variant::Regular.font_bytes()),
        }
    })
}

/// Znak OutSave jako sama przezroczystość.
fn logo() -> &'static (usize, usize, Vec<f32>) {
    static L: OnceLock<(usize, usize, Vec<f32>)> = OnceLock::new();
    L.get_or_init(|| {
        let (w, h, b) = crate::ui::embedded(include_bytes!("../assets/icon.png"));
        (w, h, b.chunks_exact(4).map(|p| p[3] as f32 / 255.0).collect())
    })
}

fn text_width(f: &FontRef, size: f32, s: &str) -> f32 {
    let f = f.as_scaled(PxScale::from(size));
    s.chars().map(|c| f.h_advance(f.glyph_id(c))).sum()
}

/// Odległość od zaokrąglonego prostokąta; ujemna w środku.
fn round_box(x: f32, y: f32, r: [f32; 4], radius: f32) -> f32 {
    let (cx, cy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    let (dx, dy) = ((x - cx).abs() - (r[2] - r[0]) / 2.0 + radius, (y - cy).abs() - (r[3] - r[1]) / 2.0 + radius);
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
}
fn segment(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * vx + (y - a.1) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
    (x - a.0 - vx * t).hypot(y - a.1 - vy * t)
}

impl Image {
    fn new(w: f32, h: f32, scale: f32) -> Image {
        let (w, h) = ((w * scale).ceil() as usize, (h * scale).ceil() as usize);
        Image { w, h, px: vec![0; w * h * 4], scale }
    }

    fn blend(&mut self, x: usize, y: usize, c: Rgb, a: f32) {
        if a <= 0.002 || x >= self.w || y >= self.h {
            return;
        }
        let p = &mut self.px[(y * self.w + x) * 4..][..4];
        let a = a.min(1.0);
        for (d, s) in p.iter_mut().zip([c[0], c[1], c[2], 255]) {
            *d = (s as f32 * a + *d as f32 * (1.0 - a)).round() as u8;
        }
    }

    /// Wypełnia kształt opisany odległością (w jednostkach projektu) w obszarze `r`.
    fn shape(&mut self, r: [f32; 4], c: Rgb, alpha: f32, d: impl Fn(f32, f32) -> f32) {
        let s = self.scale;
        let lo = |v: f32| (v * s - 1.0).floor().max(0.0) as usize;
        let hi = |v: f32, n: usize| ((v * s + 1.0).ceil().max(0.0) as usize).min(n);
        for y in lo(r[1])..hi(r[3], self.h) {
            for x in lo(r[0])..hi(r[2], self.w) {
                let k = 0.5 - d((x as f32 + 0.5) / s, (y as f32 + 0.5) / s) * s;
                self.blend(x, y, c, k.clamp(0.0, 1.0) * alpha);
            }
        }
    }

    fn panel(&mut self, r: [f32; 4], radius: f32, alpha: f32) {
        let s = self.scale;
        for y in 0..self.h {
            for x in 0..self.w {
                let d = round_box((x as f32 + 0.5) / s, (y as f32 + 0.5) / s - 3.0, r, radius);
                let k = (1.0 - d / (SHADOW - 3.0)).clamp(0.0, 1.0);
                self.blend(x, y, [0, 0, 0], k * k * 0.42);
            }
        }
        self.shape(r, BORDER, alpha, |x, y| round_box(x, y, r, radius));
        let i = [r[0] + 1.8, r[1] + 1.8, r[2] - 1.8, r[3] - 1.8];
        // Środek zastępuje ramkę, a nie miesza się z nią, więc krawędź pozostaje równa.
        self.shape(i, PANEL, 1.0, |x, y| round_box(x, y, i, radius - 1.8));
    }

    /// Tekst od `x`, z linią bazową na `y`. Za długi jest skracany wielokropkiem.
    fn text(&mut self, f: &FontRef, size: f32, x: f32, y: f32, room: f32, s: &str, c: Rgb) {
        let mut t = s.to_string();
        while text_width(f, size, &t) > room && t.chars().count() > 1 {
            t = t.trim_end_matches('…').to_string();
            t.pop();
            t = format!("{}…", t.trim_end());
        }
        let scale = PxScale::from(size * self.scale);
        let sf = f.as_scaled(scale);
        let mut at = x * self.scale;
        for ch in t.chars() {
            let id = sf.glyph_id(ch);
            let g = id.with_scale_and_position(scale, ab_glyph::point(at, y * self.scale));
            at += sf.h_advance(id);
            if let Some(o) = f.outline_glyph(g) {
                let b = o.px_bounds();
                o.draw(|gx, gy, k| {
                    let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                    if px >= 0 && py >= 0 {
                        self.blend(px as usize, py as usize, c, k);
                    }
                });
            }
        }
    }

    /// Znak OutSave o wysokości `h`, wyśrodkowany w (cx, cy).
    fn logo(&mut self, cx: f32, cy: f32, h: f32, c: Rgb) {
        let (lw, lh, a) = logo();
        let k = *lh as f32 / (h * self.scale); // piksele znaku na piksel ekranu
        let (w, hh) = ((*lw as f32 / k).ceil() as usize, (h * self.scale).ceil() as usize);
        let (x0, y0) = ((cx * self.scale - w as f32 / 2.0).round() as usize, (cy * self.scale - hh as f32 / 2.0).round() as usize);
        for y in 0..hh {
            for x in 0..w {
                // Średnia z całego pola, żeby zmniejszony znak był gładki.
                let (ax, bx) = ((x as f32 * k) as usize, (((x + 1) as f32 * k).ceil() as usize).min(*lw));
                let (ay, by) = ((y as f32 * k) as usize, (((y + 1) as f32 * k).ceil() as usize).min(*lh));
                let (mut sum, mut n) = (0.0, 0);
                for yy in ay..by {
                    for xx in ax..bx {
                        sum += a[yy * lw + xx];
                        n += 1;
                    }
                }
                self.blend(x0 + x, y0 + y, c, sum / n.max(1) as f32);
            }
        }
    }

    /// Gotowa klatka powiadomienia: `part` paska jeszcze zostało (0-1).
    pub fn with_bar(&self, part: f32, accent: Rgb) -> Image {
        let mut o = self.clone();
        let (w, h) = (self.w as f32 / self.scale - SHADOW, self.h as f32 / self.scale - SHADOW);
        let r = [SHADOW + 1.8, SHADOW + 1.8, w - 1.8, h - 1.8];
        let top = r[3] - 6.0;
        let end = r[0] + (r[2] - r[0]) * part.clamp(0.0, 1.0);
        let area = [r[0], top, r[2], r[3]];
        o.shape(area, TRACK, 1.0, |x, y| round_box(x, y, r, RADIUS - 1.8).max(top - y));
        if part > 0.0 {
            o.shape(area, accent, 1.0, |x, y| round_box(x, y, r, RADIUS - 1.8).max(top - y).max(x - end));
        }
        o
    }

    /// Kolejność bajtów, której oczekuje Windows.
    pub fn bgra(mut self) -> Vec<u8> {
        self.px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        self.px
    }
}

/// Powiadomienie bez paska czasu; `scale` = wysokość ekranu / 1080.
pub fn toast(t: &Toast, accent: Rgb, scale: f32) -> Image {
    let f = fonts();
    let scale = scale * SIZE;
    let need = text_width(&f.bold, 40.0, &t.title).max(text_width(&f.regular, 29.0, &t.sub)) + 140.0 + 104.0;
    let w = need.clamp(MIN_W, MAX_W);
    let o = SHADOW;
    let mut i = Image::new(w + 2.0 * o, H + 2.0 * o, scale);
    i.panel([o, o, o + w, o + H], RADIUS, 1.0);
    i.logo(o + 65.0, o + 56.0, 63.0, accent);
    let d = [o + 116.0, o + 29.0, o + 118.0, o + 87.0];
    i.shape(d, BORDER, 1.0, |x, y| round_box(x, y, d, 1.0));
    let room = w - 140.0 - 96.0;
    if t.sub.is_empty() {
        i.text(&f.bold, 40.0, o + 140.0, o + 68.5, room, &t.title, TEXT);
    } else {
        i.text(&f.bold, 40.0, o + 140.0, o + 50.0, room, &t.title, TEXT);
        i.text(&f.regular, 29.0, o + 140.0, o + 87.0, room, &t.sub, MUTED);
    }
    let (cx, cy) = (o + w - 55.0, o + 57.0);
    let c = if t.mark == Mark::Fail { RED } else { accent };
    let r = 25.5;
    i.shape([cx - r, cy - r, cx + r, cy + r], c, 1.0, |x, y| ((x - cx).hypot(y - cy) - r + 1.75).abs() - 1.75);
    let lines: &[((f32, f32), (f32, f32))] = match t.mark {
        Mark::Done => &[((-10.5, 0.5), (-3.5, 7.5)), ((-3.5, 7.5), (10.5, -6.5))],
        Mark::Fail => &[((-7.5, -7.5), (7.5, 7.5)), ((7.5, -7.5), (-7.5, 7.5))],
        Mark::Icon(_) => &[],
    };
    if !lines.is_empty() {
        i.shape([cx - r, cy - r, cx + r, cy + r], c, 1.0, |x, y| {
            lines.iter().map(|(a, b)| segment(x, y, (cx + a.0, cy + a.1), (cx + b.0, cy + b.1))).fold(f32::MAX, f32::min) - 2.0
        });
    }
    if let Mark::Icon(s) = t.mark {
        let size = 33.0;
        let sf = f.icons.as_scaled(PxScale::from(size));
        let y = cy + (sf.ascent() + sf.descent()) / 2.0;
        i.text(&f.icons, size, cx - text_width(&f.icons, size, s) / 2.0, y, 100.0, s, c);
    }
    i
}

/// Stały mały stan w rogu: kropka i krótki tekst.
pub fn chip(dot: Rgb, text: &str, scale: f32) -> Image {
    let f = fonts();
    let w = text_width(&f.bold, 19.5, text) + 52.0;
    let o = SHADOW;
    let mut i = Image::new(w + 2.0 * o, 36.0 + 2.0 * o, scale);
    i.panel([o, o, o + w, o + 36.0], 10.0, 1.0);
    let (cx, cy) = (o + 20.0, o + 18.0);
    i.shape([cx - 6.0, cy - 6.0, cx + 6.0, cy + 6.0], dot, 1.0, |x, y| (x - cx).hypot(y - cy) - 5.0);
    i.text(&f.bold, 19.5, o + 35.0, o + 24.4, 600.0, text, TEXT);
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout() {
        let make = |title: &str, sub: &str| toast(&Toast { title: title.into(), sub: sub.into(), mark: Mark::Done }, [0, 244, 208], 1.0 / SIZE);
        let a = make("Zapisano klip", "30 s  •  1080p  •  60 FPS");
        assert_eq!((a.w, a.h), (558, 146));
        assert!(make("Bildschirmaufnahme gestartet", "").w > 558);
        assert!(make(&"bardzo długi tytuł ".repeat(10), "").w <= 829);
        let at = |i: &Image, x: usize, y: usize| i.px[(y * i.w + x) * 4..][..4].to_vec();
        assert_eq!(at(&a, 0, 0)[3], 0, "róg jest przezroczysty");
        // Pasek kończy się tam, gdzie powinien, i nie wychodzi poza zaokrąglenie.
        let b = a.with_bar(0.5, [0, 244, 208]);
        assert_eq!(at(&b, 200, 127), [0, 244, 208, 255]);
        assert_eq!(at(&b, 400, 127), [38, 45, 52, 255]);
        assert_ne!(at(&b, 15, 130), [0, 244, 208, 255]);
        // Kolor pomnożony nigdy nie przekracza przezroczystości.
        assert!(b.px.chunks_exact(4).all(|p| p[..3].iter().all(|c| *c <= p[3])));
        assert_eq!(toast(&Toast { title: "x".into(), sub: String::new(), mark: Mark::Fail }, RED, 2.0 / SIZE).w, 1116);
    }

    /// Podgląd: OUTSAVE_TOAST=plik.png cargo test preview
    #[test]
    fn preview() {
        let Ok(to) = std::env::var("OUTSAVE_TOAST") else { return };
        let i = toast(&Toast { title: "Clip saved".into(), sub: "30 s  •  1080p  •  60 FPS".into(), mark: Mark::Done }, [0, 244, 208], 1.0).with_bar(0.7, [0, 244, 208]);
        let mut e = png::Encoder::new(std::fs::File::create(to).unwrap(), i.w as u32, i.h as u32);
        e.set_color(png::ColorType::Rgba);
        e.write_header().unwrap().write_image_data(&i.px).unwrap();
    }
}
