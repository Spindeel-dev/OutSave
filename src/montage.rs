//! Montaż: kilka klipów w jednym filmie, z przejściami i muzyką. Tu jest układ i mieszanie, a kodowanie w `win::movie`.
use crate::{edit::Loaded, SAMPLE_RATE};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Transition {
    Cut,
    /// Jeden klip przechodzi w drugi.
    Fade,
    /// Przez czarny ekran.
    Black,
}

#[derive(Clone)]
pub struct Item {
    pub l: Arc<Loaded>,
    /// Zachowany kawałek w sekundach.
    pub part: (f64, f64),
}

#[derive(Clone)]
pub struct Movie {
    pub items: Vec<Item>,
    pub transition: Transition,
    /// Długość przejścia w sekundach.
    pub seconds: f64,
    pub music: Option<PathBuf>,
    pub music_volume: f32,
    /// Głośność dźwięku z klipów.
    pub sound: f32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
}

/// Dłuższy film nie zmieściłby dźwięku w rozsądnej pamięci.
pub const LONGEST: f64 = 3600.0;

/// Miejsce klipu w filmie, w klatkach.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Seg {
    pub start: usize,
    pub n: usize,
    /// Klatki wejścia i wyjścia objęte przejściem.
    pub head: usize,
    pub tail: usize,
}

pub fn layout(lens: &[usize], t: Transition, frames: usize) -> Vec<Seg> {
    let mut v: Vec<Seg> = Vec::new();
    for &n in lens {
        let (mut start, mut head) = (0, 0);
        if let Some(p) = v.last_mut() {
            // Przejście zajmuje najwyżej połowę krótszego klipu, więc dwa nigdy na siebie nie zachodzą.
            head = if t == Transition::Cut { 0 } else { frames.min(p.n / 2).min(n / 2) };
            p.tail = head;
            start = p.start + p.n - if t == Transition::Fade { head } else { 0 };
        }
        v.push(Seg { start, n, head, tail: 0 });
    }
    v
}

impl Movie {
    pub fn segs(&self) -> Vec<Seg> {
        let lens: Vec<usize> = self.items.iter().map(|i| (((i.part.1 - i.part.0) * self.fps as f64 + 1e-6) as usize).max(1)).collect();
        layout(&lens, self.transition, (self.seconds * self.fps as f64).round() as usize)
    }
    pub fn length(&self) -> f64 {
        self.segs().last().map_or(0.0, |s| (s.start + s.n) as f64 / self.fps as f64)
    }
    /// Kadr całego filmu ma proporcje pierwszego klipu.
    pub fn size(&self) -> (u32, u32) {
        let (w, h) = self.items.first().map_or((16, 9), |i| (i.l.clip.width.max(2), i.l.clip.height.max(2)));
        let w = (self.height as u64 * w as u64 + h as u64 / 2) / h as u64;
        ((w as u32 + 1) & !1, self.height & !1)
    }
    pub fn bytes(&self) -> u64 {
        ((self.bitrate as f64 / 8.0 + 24_000.0) * self.length()) as u64
    }
}

fn blend(a: &mut [u8], b: &[u8], w: u32) {
    for (x, &y) in a.iter_mut().zip(b) {
        *x = ((*x as u32 * (256 - w) + y as u32 * w + 128) >> 8) as u8;
    }
}
/// Przyciemnia obraz NV12; `w` = 256 zostawia go bez zmian.
fn dim(f: &mut [u8], w: u32) {
    let luma = f.len() / 3 * 2;
    for (i, x) in f.iter_mut().enumerate() {
        let black = if i < luma { 16 } else { 128 };
        *x = ((black * (256 - w) + *x as u32 * w + 128) >> 8) as u8;
    }
}

/// Skleja klatki kolejnych klipów. Trzyma w pamięci tylko końcówkę potrzebną do przejścia.
pub struct Joiner {
    segs: Vec<Seg>,
    t: Transition,
    i: usize,
    k: usize,
    last: Vec<u8>,
    /// Końcówka poprzedniego i bieżącego klipu.
    before: Vec<Vec<u8>>,
    tail: Vec<Vec<u8>>,
}
impl Joiner {
    pub fn new(segs: Vec<Seg>, t: Transition) -> Joiner {
        Joiner { segs, t, i: 0, k: 0, last: vec![], before: vec![], tail: vec![] }
    }

    /// Klatka bieżącego klipu; nadmiarowe pomija. Gotowe klatki filmu dostaje `sink`.
    pub fn push<E>(&mut self, frame: &[u8], sink: &mut dyn FnMut(&[u8]) -> Result<(), E>) -> Result<(), E> {
        let s = self.segs[self.i];
        let k = self.k;
        if k >= s.n {
            return Ok(());
        }
        self.k += 1;
        self.last.clear();
        self.last.extend_from_slice(frame);
        let share = |a: usize, n: usize| (a * 256 / (n + 1)) as u32;
        match self.t {
            Transition::Fade if k < s.head && k < self.before.len() => {
                let mut f = std::mem::take(&mut self.before[k]);
                blend(&mut f, frame, share(k + 1, s.head));
                sink(&f)
            }
            Transition::Fade if k >= s.n - s.tail => {
                self.tail.push(frame.to_vec());
                Ok(())
            }
            Transition::Black if k < s.head || k >= s.n - s.tail => {
                let w = if k < s.head { share(k + 1, s.head) } else { share(s.n - k, s.tail) };
                let mut f = frame.to_vec();
                dim(&mut f, w);
                sink(&f)
            }
            _ => sink(frame),
        }
    }

    /// Koniec klipu. Brakujące klatki zastępuje ostatnia. `false`, gdy klip nie dał żadnego obrazu.
    pub fn next<E>(&mut self, sink: &mut dyn FnMut(&[u8]) -> Result<(), E>) -> Result<bool, E> {
        if self.k == 0 {
            return Ok(false);
        }
        let last = std::mem::take(&mut self.last);
        while self.k < self.segs[self.i].n {
            self.push(&last, sink)?;
        }
        self.last.clear();
        self.before = std::mem::take(&mut self.tail);
        self.i += 1;
        self.k = 0;
        Ok(true)
    }
}

type Frame = [i16; 2];

fn samples(frames: usize, fps: u32) -> usize {
    (frames as u64 * SAMPLE_RATE as u64 / fps as u64) as usize
}

/// Cały dźwięk filmu. `clip(i, n)` oddaje dźwięk klipu, `music` jest już w 48 kHz stereo.
pub fn soundtrack<E>(m: &Movie, music: &[Frame], mut clip: impl FnMut(usize, usize) -> Result<Vec<Frame>, E>) -> Result<Vec<Frame>, E> {
    let segs = m.segs();
    let total = segs.last().map_or(0, |s| samples(s.start + s.n, m.fps));
    let mut out = vec![[0i16; 2]; total];
    let add = |to: &mut Frame, v: Frame, g: f32| {
        for c in 0..2 {
            to[c] = (to[c] as f32 + v[c] as f32 * g).clamp(-32768.0, 32767.0) as i16;
        }
    };
    if m.sound > 0.0 {
        for (i, s) in segs.iter().enumerate() {
            let at = samples(s.start, m.fps);
            let n = samples(s.n, m.fps).min(total - at);
            let (head, tail) = (samples(s.head, m.fps), samples(s.tail, m.fps));
            let pcm = clip(i, n)?;
            for (k, &v) in pcm.iter().take(n).enumerate() {
                let mut g = m.sound;
                if k < head {
                    g *= (k as f32 / head as f32).sqrt();
                }
                if k >= n - tail.min(n) {
                    g *= ((n - k) as f32 / tail as f32).min(1.0).sqrt();
                }
                add(&mut out[at + k], v, g);
            }
        }
    }
    if !music.is_empty() && m.music_volume > 0.0 {
        // Krótsza muzyka zaczyna się od nowa, a na końcu filmu cichnie.
        let end = (2 * SAMPLE_RATE as usize).min(total / 3).max(1);
        for (k, o) in out.iter_mut().enumerate() {
            let g = ((total - k) as f32 / end as f32).min(1.0);
            add(o, music[k % music.len()], m.music_volume * g);
        }
    }
    Ok(out)
}

/// Dźwięk z pliku o dowolnej częstotliwości i liczbie kanałów na 48 kHz stereo.
pub struct Resampler {
    rate: u32,
    channels: usize,
    /// Trzy poprzednie próbki, do gładkiej krzywej.
    past: [[f32; 2]; 3],
    at: f64,
    started: bool,
}
impl Resampler {
    pub fn new(rate: u32, channels: usize) -> Resampler {
        Resampler { rate: rate.max(1), channels: channels.max(1), past: Default::default(), at: 0.0, started: false }
    }
    pub fn push(&mut self, data: &[f32], out: &mut Vec<Frame>) {
        let step = self.rate as f64 / SAMPLE_RATE as f64;
        for f in data.chunks_exact(self.channels) {
            let x = match f {
                [m] => [*m, *m],
                // Przód lewy i prawy są zawsze pierwsze; środek (głos) dokładamy do obu.
                [l, r, c, _, ..] if self.channels >= 5 => [l * 0.8 + c * 0.5, r * 0.8 + c * 0.5],
                [l, r, ..] => [*l, *r],
                [] => return,
            };
            if !std::mem::replace(&mut self.started, true) {
                self.past = [x; 3];
            }
            let [a, b, c] = self.past;
            while self.at < 1.0 {
                let t = self.at as f32;
                // Catmull-Rom między b i c.
                let v = |i: usize| {
                    let (p0, p1, p2, p3) = (a[i], b[i], c[i], x[i]);
                    p1 + 0.5 * t * (p2 - p0 + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0)))
                };
                out.push([v(0), v(1)].map(|v| (v * 32767.0).clamp(-32768.0, 32767.0) as i16));
                self.at += step;
            }
            self.at -= 1.0;
            self.past = [b, c, x];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{codec::ParamSets, ring::{Clip, Packet}, TICKS_PER_SEC};

    fn run(lens: &[usize], given: &[usize], t: Transition, frames: usize) -> Vec<u8> {
        let segs = layout(lens, t, frames);
        let end = segs.last().map(|s| s.start + s.n).unwrap();
        let mut j = Joiner::new(segs, t);
        let mut out = vec![];
        let mut sink = |f: &[u8]| -> Result<(), ()> {
            out.push(f[0]);
            Ok(())
        };
        for (i, &n) in given.iter().enumerate() {
            for _ in 0..n {
                j.push(&[(i as u8 + 1) * 50; 6], &mut sink).unwrap();
            }
            assert_eq!(j.next(&mut sink).unwrap(), n > 0);
        }
        assert_eq!(out.len(), end);
        out
    }

    #[test]
    fn joins_frames() {
        assert_eq!(run(&[3, 2], &[3, 2], Transition::Cut, 5), [50, 50, 50, 100, 100]);
        // Za dużo albo za mało klatek z dekodera nie psuje długości.
        assert_eq!(run(&[3, 2], &[5, 1], Transition::Cut, 5), [50, 50, 50, 100, 100]);
        let f = run(&[10, 10], &[10, 8], Transition::Fade, 4);
        assert_eq!(f.len(), 16);
        assert!(f[5] == 50 && f[10] == 100 && f[6..10].windows(2).all(|w| w[0] < w[1]), "{f:?}");
        let b = run(&[10, 10], &[10, 10], Transition::Black, 4);
        assert!(b.len() == 20 && b[9] < 25 && b[10] < 35 && b[5] == 50 && b[14] == 100, "{b:?}");
        // Bardzo krótki klip w środku.
        for t in [Transition::Fade, Transition::Black] {
            run(&[30, 1, 3, 30], &[30, 1, 3, 30], t, 15);
        }
    }

    fn movie(parts: &[(f64, f64)], t: Transition) -> Movie {
        let video = vec![Packet { pts: 0, key: true, data: vec![0u8; 4].into() }, Packet { pts: 20 * TICKS_PER_SEC, key: false, data: vec![0u8; 4].into() }];
        let clip = Clip { start: 0, video, audio: vec![], params: ParamSets::default(), width: 2580, height: 1080 };
        let l = Arc::new(Loaded { clip, names: vec![] });
        Movie { items: parts.iter().map(|&part| Item { l: l.clone(), part }).collect(), transition: t, seconds: 0.5, music: None, music_volume: 0.5, sound: 1.0, height: 720, fps: 60, bitrate: 8_000_000 }
    }

    #[test]
    fn sound_follows_picture() {
        let m = movie(&[(1.0, 3.0), (0.0, 4.0)], Transition::Fade);
        assert_eq!((m.length(), m.size()), (5.5, (1720, 720)));
        let s = soundtrack(&m, &[], |i, n| Ok::<_, ()>(vec![[if i == 0 { 1000 } else { -1000 }; 2]; n])).unwrap();
        assert_eq!(s.len(), (5.5 * 48_000.0) as usize);
        assert_eq!((s[0][0], s[48_000][0], s[48_000 * 7 / 4][0].abs() < 30, s[48_000 * 3][0]), (1000, 1000, true, -1000));
        let s = soundtrack(&m, &[[2000, 2000]; 100], |_, n| Ok::<_, ()>(vec![[0, 0]; n])).unwrap();
        assert_eq!((s[0][0], s[48_000 * 3][0]), (1000, 1000));
        assert!(s.last().unwrap()[0] < 5);
    }

    #[test]
    fn resamples() {
        for (rate, ch) in [(44_100, 2), (48_000, 1), (96_000, 6), (8_000, 1)] {
            let data: Vec<f32> = (0..rate).flat_map(|i| std::iter::repeat_n((i as f32 * 300.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5, ch)).collect();
            let (mut r, mut o) = (Resampler::new(rate, ch), vec![]);
            // Kawałkami, jak z pliku.
            data.chunks(ch * 777).for_each(|c| r.push(c, &mut o));
            assert!((o.len() as i64 - 48_000).abs() <= 6, "{rate}: {}", o.len());
            let ups = o.windows(2).filter(|w| w[0][0] < 0 && w[1][0] >= 0).count();
            assert!((298..=301).contains(&ups), "{rate}: {ups}");
            // Skoki większe niż w samej fali to trzaski.
            let most = o.windows(2).map(|w| (w[1][0] as i32 - w[0][0] as i32).abs()).max().unwrap();
            assert!(most < 1000, "{rate}: {most}");
        }
    }
}
