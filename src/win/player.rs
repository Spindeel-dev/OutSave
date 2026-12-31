//! Odtwarzacz w edytorze. Obraz: nasz odczyt MP4 + dekoder H.264 z Windows w osobnym wątku,
//! dzięki czemu przewijanie trafia dokładnie w klatkę. Dźwięk: `sound`.
use super::sound::Output;
use crate::{edit::{self, Loaded}, h264, yuv::Nv12, TICKS_PER_SEC};
use anyhow::{Context, Result};
use eframe::egui::ColorImage;
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    mem::ManuallyDrop,
    path::Path,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};
use windows::Win32::{
        Media::MediaFoundation::*,
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
};

/// Podgląd większy niż Full HD kosztowałby więcej, niż widać w oknie.
const MAX: (usize, usize) = (1920, 1080);

pub struct Decoder {
    mft: IMFTransform,
    size: (usize, usize),
    stride: usize,
    own: Option<IMFSample>,
    scratch: Vec<u8>,
    /// Czasy klatek w dekoderze. Wychodzą w kolejności wyświetlania, więc każda dostaje najmniejszy
    /// z oczekujących. Własny czas dekodera bywa niedokładny.
    waiting: BinaryHeap<Reverse<i64>>,
}

impl Decoder {
    pub unsafe fn new(l: &Loaded) -> Result<Decoder> {
        let (w, h) = (l.clip.width, l.clip.height);
        let mft: IMFTransform = CoCreateInstance(&CMSH264DecoderMFT, None, CLSCTX_INPROC_SERVER).context("no H.264 decoder")?;
        if let Ok(a) = mft.GetAttributes() {
            // Klatka ma wyjść od razu, a nie po zebraniu kilku następnych.
            let _ = a.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
        }
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, (w as u64) << 32 | h as u64)?;
        mft.SetInputType(0, &t, 0).context("decoder: input")?;
        let mut d = Decoder { mft, size: (w as usize, h as usize), stride: w as usize, own: None, scratch: vec![], waiting: BinaryHeap::new() };
        d.choose_output()?;
        d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        Ok(d)
    }

    unsafe fn choose_output(&mut self) -> Result<()> {
        let t = (0..)
            .map_while(|i| self.mft.GetOutputAvailableType(0, i).ok())
            .find(|t| t.GetGUID(&MF_MT_SUBTYPE).is_ok_and(|g| g == MFVideoFormat_NV12))
            .context("decoder has no NV12 output")?;
        self.mft.SetOutputType(0, &t, 0).context("decoder: output")?;
        let coded = t.GetUINT64(&MF_MT_FRAME_SIZE).map_or(self.size.0, |s| (s >> 32) as usize);
        self.stride = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(coded, |s| s as usize).max(self.size.0);
        let info = self.mft.GetOutputStreamInfo(0)?;
        let provides = (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32;
        self.own = if info.dwFlags & provides == 0 {
            let s = MFCreateSample()?;
            let need = (self.stride * (self.size.1 + 32) * 3 / 2) as u32;
            s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(need))?)?;
            Some(s)
        } else {
            None
        };
        Ok(())
    }

    /// Podaje pakiet dekoderowi. `out` dostaje każdą gotową klatkę.
    pub unsafe fn feed(&mut self, l: &Loaded, i: usize, out: &mut dyn FnMut(i64, Nv12)) -> Result<()> {
        let p = &l.clip.video[i];
        let mut raw = Vec::with_capacity(p.data.len());
        p.data.write_to(&mut raw, &mut self.scratch)?;
        let bytes = h264::to_annexb(&raw, p.key.then_some(&l.clip.params));
        let b = MFCreateMemoryBuffer(bytes.len() as u32)?;
        let mut q = std::ptr::null_mut();
        b.Lock(&mut q, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), q, bytes.len());
        b.Unlock()?;
        b.SetCurrentLength(bytes.len() as u32)?;
        let s = MFCreateSample()?;
        s.AddBuffer(&b)?;
        // Ukryty początek wycinka ma ujemny czas, a dekoder oczekuje rosnących od zera.
        s.SetSampleTime(p.pts.max(0))?;
        s.SetSampleDuration(TICKS_PER_SEC / 60)?;
        match self.mft.ProcessInput(0, &s, 0) {
            Err(e) if e.code() == MF_E_NOTACCEPTING => {
                self.pull(out)?;
                self.mft.ProcessInput(0, &s, 0).context("decoder: data")?;
            }
            r => r.context("decoder: data")?,
        }
        self.waiting.push(Reverse(p.pts));
        self.pull(out)
    }

    unsafe fn pull(&mut self, out: &mut dyn FnMut(i64, Nv12)) -> Result<()> {
        loop {
            if let Some(s) = &self.own {
                s.GetBufferByIndex(0)?.SetCurrentLength(0)?;
            }
            let mut b = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(self.own.clone()), ..Default::default() }];
            let mut status = 0;
            let r = self.mft.ProcessOutput(0, &mut b, &mut status);
            let [b] = b;
            let sample = ManuallyDrop::into_inner(b.pSample);
            drop(ManuallyDrop::into_inner(b.pEvents));
            match r {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    self.choose_output()?;
                    continue;
                }
                Err(e) => return Err(e).context("decoder: frame"),
            }
            let Some(s) = sample else { continue };
            let Some(Reverse(pts)) = self.waiting.pop() else { continue };
            let buf = s.ConvertToContiguousBuffer()?;
            let (mut q, mut n) = (std::ptr::null_mut(), 0);
            buf.Lock(&mut q, None, Some(&mut n))?;
            if n > 0 {
                let data = std::slice::from_raw_parts(q, n as usize);
                // Wysokość w pamięci wynika z rozmiaru bufora: jasność + połowa na kolor.
                let rows = data.len() * 2 / 3 / self.stride;
                out(pts, Nv12 { data, stride: self.stride, rows, w: self.size.0, h: self.size.1 });
            }
            buf.Unlock()?;
        }
    }

    pub unsafe fn drain(&mut self, out: &mut dyn FnMut(i64, Nv12)) -> Result<()> {
        self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
        self.pull(out)
    }
    pub unsafe fn flush(&mut self) -> Result<()> {
        self.waiting.clear();
        self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0)?;
        self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        Ok(())
    }
}

#[derive(Default)]
struct Shared {
    frame: Option<ColorImage>,
    error: Option<String>,
    /// Chwila (s), którą trzeba pokazać po przewinięciu.
    seek: Option<f64>,
    /// Pozycja, moment startu i tempo odtwarzania.
    playing: Option<(f64, Instant, f64)>,
    quit: bool,
}
type Link = Arc<(Mutex<Shared>, Condvar)>;

fn video(l: &Loaded, link: &Link, repaint: &dyn Fn()) -> Result<()> {
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let mut d = Decoder::new(l)?;
        let start = l.clip.start;
        let half = TICKS_PER_SEC / 240;
        let n = l.clip.video.len();
        // Numer następnego pakietu i czas ostatniej pokazanej klatki.
        let (mut next, mut shown) = (0usize, i64::MIN);
        let mut last_shown = Instant::now();
        let publish = |img: Option<ColorImage>| {
            if let Some(i) = img {
                link.0.lock().unwrap().frame = Some(i);
                repaint();
            }
        };
        loop {
            let (seek, playing) = {
                let mut s = link.0.lock().unwrap();
                while !s.quit && s.seek.is_none() && (s.playing.is_none() || next >= n) {
                    s = link.1.wait(s).unwrap();
                }
                if s.quit {
                    return Ok(());
                }
                (s.seek.take(), s.playing)
            };
            if let Some(t) = seek {
                let target = start + (t * TICKS_PER_SEC as f64) as i64;
                let key = l.key_before(target + half);
                // Krótki skok do przodu: dekodujemy dalej, bez wracania do klatki kluczowej.
                if !(next > key && shown != i64::MIN && target >= shown) {
                    d.flush()?;
                    next = key;
                }
                let mut best = None;
                let mut found = false;
                while next < n && !found {
                    d.feed(l, next, &mut |pts, f| {
                        if !found && pts <= target + half {
                            // Kopiujemy tylko klatki tuż przed celem, resztę dekoder musi przejść.
                            if pts > target - TICKS_PER_SEC / 8 {
                                best = f.image(MAX.0, MAX.1);
                            }
                            shown = pts;
                        } else {
                            found = true;
                        }
                    })?;
                    next += 1;
                    found |= shown >= target - half && best.is_some();
                }
                if next >= n && !found {
                    d.drain(&mut |pts, f| {
                        if pts <= target + half {
                            best = f.image(MAX.0, MAX.1);
                            shown = pts;
                        }
                    })?;
                }
                publish(best);
                continue;
            }
            let Some((from, at, speed)) = playing else { continue };
            let clock = || start + ((from + at.elapsed().as_secs_f64() * speed) * TICKS_PER_SEC as f64) as i64;
            // Wolny komputer: zamiast coraz bardziej się spóźniać, przeskakujemy do bliższej klatki kluczowej.
            if clock() - l.clip.video[next].pts > TICKS_PER_SEC / 2 {
                let key = l.key_before(clock());
                if key > next {
                    d.flush()?;
                    next = key;
                }
            }
            let mut ready: Vec<(i64, Option<ColorImage>)> = Vec::new();
            d.feed(l, next, &mut |pts, f| {
                // Spóźnionej klatki nie warto zamieniać na RGB.
                // Co kilka klatek pokazujemy ją mimo wszystko, żeby obraz nie zamarł.
                let late = clock() - pts > TICKS_PER_SEC / 20 && last_shown.elapsed() < Duration::from_millis(120);
                ready.push((pts, if late { None } else { f.image(MAX.0, MAX.1) }));
            })?;
            next += 1;
            for (pts, img) in ready {
                shown = pts;
                let early = ((pts - clock()) as f64 / speed) as i64;
                if early > 0 {
                    std::thread::sleep(Duration::from_micros((early as u64 / 10).min(200_000)));
                }
                if img.is_some() {
                    last_shown = Instant::now();
                }
                publish(img);
            }
        }
    }
}

pub struct Player {
    link: Link,
    sound: Option<Output>,
    at: f64,
    speed: f64,
}

impl Player {
    /// `tracks`: ścieżki dźwięku odtwarzane razem.
    pub fn open(l: Arc<Loaded>, tracks: Vec<usize>, repaint: impl Fn() + Send + 'static) -> Result<Player, String> {
        let link: Link = Default::default();
        link.0.lock().unwrap().seek = Some(0.0);
        let (k, v) = (link.clone(), l.clone());
        std::thread::spawn(move || {
            super::shell::thread_init();
            if let Err(e) = video(&v, &k, &repaint) {
                let e = format!("{e:#}");
                super::log(&format!("preview: {e}"));
                k.0.lock().unwrap().error = Some(e);
                repaint();
            }
        });
        let sound = (!tracks.is_empty()).then(|| Output::new(l, tracks));
        Ok(Player { link, sound, at: 0.0, speed: 1.0 })
    }

    fn tell(&self, f: impl FnOnce(&mut Shared)) {
        f(&mut self.link.0.lock().unwrap());
        self.link.1.notify_all();
    }

    /// Nowa klatka, jeśli jest.
    pub fn frame(&mut self) -> Option<ColorImage> {
        self.link.0.lock().unwrap().frame.take()
    }

    pub fn play(&mut self) {
        let (at, speed) = (self.at, self.speed);
        if let Some(s) = &self.sound {
            s.play(at, speed);
        }
        self.tell(|s| s.playing = Some((at, Instant::now(), speed)));
    }

    pub fn pause(&mut self) {
        self.at = self.time();
        let at = self.at;
        if let Some(s) = &self.sound {
            s.pause();
        }
        self.tell(|s| {
            s.playing = None;
            s.seek = Some(at);
        });
    }

    pub fn seek(&mut self, t: f64) {
        self.at = t;
        let speed = self.speed;
        let mut on = false;
        self.tell(|s| {
            s.seek = Some(t);
            if let Some(p) = &mut s.playing {
                *p = (t, Instant::now(), speed);
                on = true;
            }
        });
        if let Some(s) = self.sound.as_ref().filter(|_| on) {
            s.play(t, speed);
        }
    }

    pub fn speed(&mut self, v: f64) {
        if v != self.speed {
            let t = self.time();
            self.speed = v;
            self.seek(t);
        }
    }

    pub fn time(&self) -> f64 {
        let mut s = self.link.0.lock().unwrap();
        let Some((from, at, speed)) = s.playing else { return self.at };
        let t = from + at.elapsed().as_secs_f64() * speed;
        // Dźwięk startuje z małym opóźnieniem i ma własny zegar, więc obraz się do niego dosuwa.
        if let Some(heard) = self.sound.as_ref().and_then(|a| a.heard()) {
            if heard > from && (0.04..0.7).contains(&(heard - t).abs()) {
                s.playing = Some((heard, Instant::now(), speed));
                return heard;
            }
        }
        t
    }

    pub fn volume(&mut self, v: f32) {
        if let Some(s) = &self.sound {
            s.volume(v);
        }
    }
    /// Głośność poszczególnych ścieżek, w kolejności podanej w `open`.
    pub fn gains(&mut self, g: &[f32]) {
        if let Some(s) = &self.sound {
            s.gains(g);
        }
    }

    pub fn error(&self) -> Option<String> {
        self.link.0.lock().unwrap().error.clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.tell(|s| s.quit = true);
    }
}

/// Obraz na kartę w bibliotece: klatka kluczowa z 1/3 klipu.
pub fn still(path: &Path) -> Option<ColorImage> {
    let l = edit::load(path).ok()?;
    let mut img = None;
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL).ok()?;
        let mut d = Decoder::new(&l).ok()?;
        let mut take = |_: i64, f: Nv12| {
            if img.is_none() {
                img = f.image(640, 360);
            }
        };
        let at = l.clip.start + (l.clip.seconds() / 3.0 * TICKS_PER_SEC as f64) as i64;
        d.feed(&l, l.key_before(at), &mut take).ok()?;
        d.drain(&mut take).ok()?;
    }
    img
}

/// Miniatury na oś czasu: same klatki kluczowe, więc idzie to szybko nawet dla 20 minut.
/// `each` zwraca `false`, gdy miniatury nie są już potrzebne.
pub fn filmstrip(path: &Path, _: f64, n: usize, mut each: impl FnMut(usize, ColorImage) -> bool) {
    let r = (|| -> Result<()> {
        let l = edit::load(path)?;
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let mut d = Decoder::new(&l)?;
            for i in 0..n {
                let t = l.clip.start + ((i as f64 + 0.5) / n as f64 * l.clip.seconds() * TICKS_PER_SEC as f64) as i64;
                let mut img = None;
                let mut take = |_: i64, f: Nv12| {
                    if img.is_none() {
                        img = f.image(160, 90);
                    }
                };
                d.feed(&l, l.key_before(t), &mut take)?;
                d.drain(&mut take)?;
                d.flush()?;
                if img.is_some_and(|img| !each(i, img)) {
                    break;
                }
            }
        }
        Ok(())
    })();
    if let Err(e) = r {
        super::log(&format!("timeline thumbnails: {e:#}"));
    }
}
