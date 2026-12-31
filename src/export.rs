//! Plan eksportu z edytora: co z czego powstaje. Samo kodowanie robi `win::transcode`.
use crate::{edit::Loaded, yuv::Nv12};

#[derive(Clone, PartialEq, Debug)]
pub struct Plan {
    /// Zachowane fragmenty źródła w sekundach, po kolei.
    pub parts: Vec<(f64, f64)>,
    pub speed: f64,
    /// Proporcje kadru; `None` = jak w źródle.
    pub aspect: Option<(u32, u32)>,
    /// Bez ponownego kodowania obrazu, jeśli się da.
    pub copy: bool,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
    pub sound: bool,
    /// Głośność ścieżek z `Loaded::stems`.
    pub gains: Vec<f32>,
}

impl Plan {
    pub fn whole(l: &Loaded) -> Plan {
        Plan {
            parts: vec![(0.0, l.clip.seconds())],
            speed: 1.0,
            aspect: None,
            copy: true,
            height: l.clip.height,
            fps: l.fps(),
            bitrate: l.bitrate(),
            sound: true,
            gains: vec![1.0; l.stems().len()],
        }
    }
    /// Obraz można skopiować bez utraty jakości tylko dla jednego fragmentu w oryginalnym kadrze i tempie.
    pub fn can_copy(&self) -> bool {
        self.parts.len() == 1 && self.speed == 1.0 && self.aspect.is_none()
    }
    pub fn copies(&self) -> bool {
        self.copy && self.can_copy()
    }
    pub fn seconds(&self) -> f64 {
        self.parts.iter().map(|p| p.1 - p.0).sum::<f64>() / self.speed
    }
    pub fn plain_sound(&self) -> bool {
        self.gains.iter().all(|g| (g - 1.0).abs() < 0.005)
    }
    /// Kadr w źródle (x, y, szer., wys.), wyśrodkowany i parzysty.
    pub fn crop(&self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let Some((a, b)) = self.aspect else { return (0, 0, w & !1, h & !1) };
        let (cw, ch) = if w * b > h * a { (h * a / b, h) } else { (w, w * b / a) };
        let (cw, ch) = (cw.max(2) & !1, ch.max(2) & !1);
        ((w - cw) / 2 & !1, (h - ch) / 2 & !1, cw, ch)
    }
    pub fn size(&self, w: u32, h: u32) -> (u32, u32) {
        let (_, _, cw, ch) = self.crop(w, h);
        let oh = self.height.min(ch).max(2) & !1;
        ((((cw as u64 * oh as u64 + ch as u64 / 2) / ch as u64) as u32 + 1) & !1, oh)
    }
    pub fn bytes(&self, l: &Loaded) -> u64 {
        let audio = if self.sound && !l.clip.audio.is_empty() { 24_000.0 } else { 0.0 };
        let video = if self.copies() { l.bitrate() } else { self.bitrate } as f64 / 8.0;
        ((audio + video) * self.seconds()) as u64
    }
    /// Ustawienia, przy których plik zmieści się w `bytes`. `None`, gdy klip jest na to za długi.
    pub fn fit(mut self, bytes: u64, w: u32, h: u32) -> Option<Plan> {
        let audio = if self.sound { 200_000.0 } else { 0.0 };
        let rate = bytes as f64 * 8.0 * 0.92 / self.seconds().max(0.5) - audio;
        if rate < 250_000.0 {
            return None;
        }
        self.copy = false;
        self.bitrate = (rate as u32).min(self.bitrate.max(1_000_000));
        // Mniej bitów wygląda lepiej w mniejszej rozdzielczości niż rozmyte w pełnej.
        let most = match self.bitrate { 0..=900_000 => 480, ..=3_500_000 => 720, _ => 1080 };
        self.height = self.height.min(most);
        if self.bitrate < 2_500_000 {
            self.fps = self.fps.min(30);
        }
        self.height = self.size(w, h).1;
        Some(self)
    }
}

/// Które klatki wyjściowe pokazać: dostaje czasy klatek źródła (w sekundach pliku wynikowego),
/// oddaje, ile razy wydać poprzednią, żeby utrzymać stałą liczbę klatek na sekundę.
pub struct Pacer {
    fps: f64,
    slack: f64,
    next: u64,
}
impl Pacer {
    /// `source`: klatki źródła na sekundę pliku wynikowego. Pół klatki źródła zapasu
    /// wystarcza na nierówne czasy, a nie opóźnia obrazu przy zmniejszaniu liczby klatek.
    pub fn new(fps: u32, source: f64) -> Pacer {
        let fps = fps as f64;
        Pacer { fps, slack: 0.5 * (fps / source).min(1.0), next: 0 }
    }
    /// Klatki wyjściowe wypadające przed `t`.
    pub fn until(&mut self, t: f64) -> std::ops::Range<u64> {
        let end = ((t * self.fps - self.slack).ceil().max(0.0) as u64).max(self.next);
        let r = self.next..end;
        self.next = end;
        r
    }
}

/// Wycina kadr i skaluje (dwuliniowo) do NV12 `w` x `h` bez odstępów między wierszami.
pub fn scale(src: &Nv12, crop: (u32, u32, u32, u32), w: usize, h: usize, out: &mut Vec<u8>) {
    let (cx, cy, cw, ch) = (crop.0 as usize, crop.1 as usize, crop.2 as usize, crop.3 as usize);
    out.clear();
    out.reserve(w * h * 3 / 2);
    let chroma = src.stride * src.rows;
    if (cw, ch) == (w, h) {
        for y in 0..h {
            out.extend_from_slice(&src.data[(cy + y) * src.stride + cx..][..w]);
        }
        for y in 0..h / 2 {
            out.extend_from_slice(&src.data[chroma + (cy / 2 + y) * src.stride + cx..][..w]);
        }
        return;
    }
    let weights = |n: usize, from: usize| -> Vec<(usize, usize, u32)> {
        (0..n)
            .map(|i| {
                let p = ((i as f64 + 0.5) * from as f64 / n as f64 - 0.5).clamp(0.0, (from - 1) as f64);
                (p as usize, (p as usize + 1).min(from - 1), (p.fract() * 256.0) as u32)
            })
            .collect()
    };
    let mut plane = |base: usize, step: usize, (pw, ph): (usize, usize), (dw, dh): (usize, usize)| {
        let (xs, ys) = (weights(dw, pw), weights(dh, ph));
        for (y0, y1, fy) in ys {
            let (a, b) = (&src.data[base + y0 * src.stride..], &src.data[base + y1 * src.stride..]);
            for &(x0, x1, fx) in &xs {
                for c in 0..step {
                    let g = |r: &[u8]| r[x0 * step + c] as u32 * (256 - fx) + r[x1 * step + c] as u32 * fx;
                    out.push(((g(a) * (256 - fy) + g(b) * fy + 32_768) >> 16) as u8);
                }
            }
        }
    };
    plane(cy * src.stride + cx, 1, (cw, ch), (w, h));
    plane(chroma + cy / 2 * src.stride + cx, 2, (cw / 2, ch / 2), (w / 2, h / 2));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(aspect: Option<(u32, u32)>, height: u32) -> Plan {
        Plan { parts: vec![(5.0, 25.0)], speed: 1.0, aspect, copy: true, height, fps: 60, bitrate: 20_000_000, sound: true, gains: vec![1.0] }
    }

    #[test]
    fn sizes() {
        let p = plan(Some((9, 16)), 1080);
        assert_eq!((p.crop(1920, 1080), p.size(1920, 1080)), ((656, 0, 606, 1080), (606, 1080)));
        assert_eq!(plan(None, 720).size(1920, 1080), (1280, 720));
        assert_eq!(plan(Some((1, 1)), 2000).size(1920, 1080), (1080, 1080));
        assert!(!p.copies() && plan(None, 1080).copies());
        let f = plan(None, 1080).fit(10_000_000, 1920, 1080).unwrap();
        assert!(f.bitrate < 3_600_000 && f.height == 720 && !f.copy, "{f:?}");
        let long = Plan { parts: vec![(0.0, 1200.0)], ..plan(None, 1080) };
        assert!(long.fit(10_000_000, 1920, 1080).is_none());
    }

    #[test]
    fn pacing() {
        let count = |src: f64, speed: f64, fps| {
            let mut p = Pacer::new(fps, src * speed);
            let n: u64 = (1..=600).map(|i| { let r = p.until(i as f64 / src / speed); r.end - r.start }).sum();
            n
        };
        assert_eq!(count(60.0, 1.0, 60), 600);
        assert_eq!(count(60.0, 1.0, 30), 300);
        assert_eq!(count(60.0, 2.0, 60), 300);
        assert_eq!(count(60.0, 0.5, 60), 1200);
        assert_eq!(count(144.0, 1.0, 60), 250);
    }

    #[test]
    fn scaling() {
        // Lewa połowa ciemna, prawa jasna; kadr bierze prawą.
        let (w, h, s) = (64usize, 32usize, 80usize);
        let mut d: Vec<u8> = (0..s * 40).map(|i| if i % s < 32 { 20 } else { 200 }).collect();
        d.extend([90u8, 160].repeat(s / 2 * 16));
        let n = Nv12 { data: &d, stride: s, rows: 40, w, h };
        let mut o = Vec::new();
        for (dw, dh) in [(32, 32), (16, 16), (24, 20)] {
            scale(&n, (32, 0, 32, 32), dw, dh, &mut o);
            assert_eq!(o.len(), dw * dh * 3 / 2);
            assert!(o[..dw * dh].iter().all(|&v| v == 200));
            assert!(o[dw * dh..].chunks(2).all(|c| c == [90, 160]));
        }
    }
}
