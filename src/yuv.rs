//! NV12 (BT.709, zakres 16-235) na RGB dla podglądu w edytorze.
use eframe::egui::{Color32, ColorImage};

pub struct Nv12<'a> {
    pub data: &'a [u8],
    pub stride: usize,
    /// Wysokość płaszczyzny jasności w pamięci (dekodery wyrównują ją np. do 1088).
    pub rows: usize,
    pub w: usize,
    pub h: usize,
}

impl Nv12<'_> {
    pub fn valid(&self) -> bool {
        let (s, r) = (self.stride, self.rows);
        self.w > 1 && self.h > 1 && s >= self.w && r >= self.h && self.data.len() >= s * r + s * self.h.div_ceil(2)
    }

    /// Zmniejsza do najwyżej `max_w` x `max_h`; nigdy nie powiększa.
    pub fn image(&self, max_w: usize, max_h: usize) -> Option<ColorImage> {
        if !self.valid() {
            return None;
        }
        let k = (max_w as f64 / self.w as f64).min(max_h as f64 / self.h as f64).min(1.0);
        let (w, h) = (((self.w as f64 * k) as usize).max(1), ((self.h as f64 * k) as usize).max(1));
        let xs: Vec<usize> = (0..w).map(|x| ((x * 2 + 1) * self.w / (w * 2)).min(self.w - 1)).collect();
        let chroma = self.stride * self.rows;
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            let sy = ((y * 2 + 1) * self.h / (h * 2)).min(self.h - 1);
            let l = &self.data[sy * self.stride..][..self.stride];
            let c = &self.data[chroma + sy / 2 * self.stride..][..self.stride];
            px.extend(xs.iter().map(|&x| {
                let yy = (l[x] as i32 - 16) * 1192;
                let i = (x & !1).min(self.stride - 2);
                let (u, v) = (c[i] as i32 - 128, c[i + 1] as i32 - 128);
                let f = |v: i32| (v >> 10).clamp(0, 255) as u8;
                Color32::from_rgb(f(yy + 1836 * v), f(yy - 218 * u - 546 * v), f(yy + 2163 * u))
            }));
        }
        Some(ColorImage::new([w, h], px))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        // Biel, czerń i czerwień BT.709 w obrazie 4x4 z wyrównaniem.
        for (y, u, v, rgb) in [(235, 128, 128, [255, 255, 255]), (16, 128, 128, [0, 0, 0]), (63, 102, 240, [255, 0, 0])] {
            let mut d = vec![y; 8 * 6];
            d.extend([u, v].repeat(4 * 2));
            let i = Nv12 { data: &d, stride: 8, rows: 6, w: 4, h: 4 }.image(100, 100).unwrap();
            assert_eq!(i.size, [4, 4]);
            for p in &i.pixels {
                for (a, b) in [p.r(), p.g(), p.b()].iter().zip(rgb) {
                    assert!((*a as i32 - b).abs() <= 3, "{p:?} {rgb:?}");
                }
            }
        }
        assert!(Nv12 { data: &[0; 10], stride: 8, rows: 6, w: 4, h: 4 }.image(9, 9).is_none());
    }
}
