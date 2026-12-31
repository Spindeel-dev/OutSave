//! Zmiana tempa dźwięku bez zmiany wysokości (metoda SOLA): sklejamy fragmenty źródła
//! w miejscach, w których fale najlepiej do siebie pasują.
const PART: usize = 1920;
const FADE: usize = 480;
const SEARCH: usize = 480;

type Frame = [i16; 2];

pub struct Stretch {
    speed: f64,
    input: Vec<Frame>,
    /// Miejsce w `input`, od którego (nominalnie) bierzemy następny fragment.
    at: f64,
    tail: Vec<Frame>,
}

impl Stretch {
    pub fn new(speed: f64) -> Stretch {
        Stretch { speed, input: vec![], at: SEARCH as f64, tail: vec![] }
    }

    pub fn push(&mut self, pcm: &[Frame], out: &mut Vec<Frame>) {
        if (self.speed - 1.0).abs() < 1e-3 {
            out.extend_from_slice(pcm);
            return;
        }
        if self.input.is_empty() && self.tail.is_empty() {
            self.input.resize(SEARCH, [0, 0]);
        }
        self.input.extend_from_slice(pcm);
        while self.at as usize + SEARCH + PART <= self.input.len() {
            let mid = self.at as usize;
            let best = if self.tail.is_empty() { mid } else { self.best(mid) };
            let part = &self.input[best..best + PART];
            for (i, t) in self.tail.iter().enumerate() {
                let k = i as f32 / FADE as f32;
                let m = |c: usize| (t[c] as f32 * (1.0 - k) + part[i][c] as f32 * k) as i16;
                out.push([m(0), m(1)]);
            }
            out.extend_from_slice(&part[self.tail.len()..PART - FADE]);
            self.tail = part[PART - FADE..].to_vec();
            self.at += (PART - FADE) as f64 * self.speed;
            let cut = (self.at as usize).saturating_sub(SEARCH).min(self.input.len());
            self.input.drain(..cut);
            self.at -= cut as f64;
        }
    }

    fn best(&self, mid: usize) -> usize {
        let score = |from: usize| {
            let (mut dot, mut energy) = (0f32, 1f32);
            for i in (0..FADE).step_by(4) {
                let a = self.tail[i][0] as f32 + self.tail[i][1] as f32;
                let b = self.input[from + i][0] as f32 + self.input[from + i][1] as f32;
                dot += a * b;
                energy += b * b;
            }
            dot / energy.sqrt()
        };
        let mut top = (f32::MIN, mid);
        for from in (mid - SEARCH.min(mid)..=mid + SEARCH).step_by(6) {
            let s = score(from);
            if s > top.0 {
                top = (s, from);
            }
        }
        top.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_pitch_and_changes_length() {
        let src: Vec<Frame> = (0..96_000).map(|i| [((i as f64 * 440.0 * std::f64::consts::TAU / 48_000.0).sin() * 9000.0) as i16; 2]).collect();
        for speed in [0.5, 0.75, 1.0, 1.5, 2.0] {
            let mut s = Stretch::new(speed);
            let mut out = Vec::new();
            src.chunks(1000).for_each(|c| s.push(c, &mut out));
            let want = 96_000.0 / speed;
            assert!((out.len() as f64 - want).abs() < 6000.0, "{speed}: {} {want}", out.len());
            // Liczba przejść przez zero = wysokość dźwięku; głośność bez dołków na sklejeniach.
            let body = &out[2000..out.len() - 2000];
            let cross = body.windows(2).filter(|w| (w[0][0] < 0) != (w[1][0] < 0)).count() as f64;
            let hz = cross / 2.0 / (body.len() as f64 / 48_000.0);
            assert!((hz - 440.0).abs() < 9.0, "{speed}: {hz}");
            let quiet = body.chunks(480).map(|c| c.iter().map(|f| f[0].unsigned_abs()).max().unwrap()).min().unwrap();
            assert!(quiet > 7000, "{speed}: {quiet}");
        }
    }
}
