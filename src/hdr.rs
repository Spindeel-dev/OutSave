//! Obraz HDR na zwykły. Windows składa go w scRGB: liniowo, 1.0 = 80 nitów, a zwykła biel jest tak jasna,
//! jak ustawiono suwakiem w systemie. To samo liczenie robi karta graficzna w `win::hdr`.

/// Jasności monitora, w jednostkach scRGB (80 nitów).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Light {
    /// Zwykła biel, np. tło okna.
    pub white: f32,
    /// Najjaśniejszy punkt, jaki monitor umie pokazać.
    pub peak: f32,
}
impl Default for Light {
    fn default() -> Self {
        Light { white: 2.5, peak: 12.5 }
    }
}
impl Light {
    /// Ile razy szczyt jest jaśniejszy od bieli. Dolna granica chroni przed monitorami, które podają bzdury.
    pub fn range(&self) -> f32 {
        (self.peak / self.white.max(0.1)).clamp(1.5, 50.0)
    }
}

/// Do tej jasności (1.0 = zwykła biel) obraz się nie zmienia, wyżej jest łagodnie ściskany.
pub const KNEE: f32 = 0.8;

/// Jasność po przeliczeniu; `range` daje dokładnie 1.
pub fn curve(x: f32, range: f32) -> f32 {
    if x <= KNEE {
        return x;
    }
    let (t, top) = ((x - KNEE) / (1.0 - KNEE), (range - KNEE) / (1.0 - KNEE));
    (KNEE + (1.0 - KNEE) * t * (1.0 + t / (top * top)) / (1.0 + t)).min(1.0)
}

/// Piksel scRGB na sRGB 0-1. Wzorzec dla programu na karcie.
pub fn map(c: [f32; 3], l: &Light) -> [f32; 3] {
    let c = c.map(|v| (v / l.white).max(0.0));
    let m = c[0].max(c[1]).max(c[2]).max(1e-6);
    // Wspólny mnożnik dla trzech kolorów zachowuje odcień.
    let k = curve(m, l.range()) / m;
    c.map(|v| {
        let v = (v * k).min(1.0);
        if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_normal_picture_and_squeezes_highlights() {
        let l = Light { white: 2.5, peak: 12.5 };
        let grey = |v: f32| map([v * 2.5; 3], &l)[0] * 255.0;
        // Zwykła szarość wychodzi taka sama, jak bez HDR.
        assert!((grey(0.214) - 127.5).abs() < 1.0, "{}", grey(0.214));
        assert!((240.0..250.0).contains(&grey(1.0)), "{}", grey(1.0));
        assert!((grey(5.0) - 255.0).abs() < 0.1 && grey(40.0) <= 255.0);
        let v: Vec<f32> = (0..=500).map(|i| curve(i as f32 / 100.0, l.range())).collect();
        assert!(v.windows(2).all(|w| w[1] > w[0] && w[1] - w[0] < 0.0101), "rosnąco i bez skoków");
        let c = map([12.0, 6.0, -0.5], &l);
        assert!(c[0] > c[1] && c[1] > 0.5 && c[2] == 0.0);
        assert!(Light { white: 0.0, peak: 0.0 }.range() >= 1.5);
    }
}
