//! Nagranie ekranu od startu do zatrzymania: pakiety idą prosto do pliku, a spis treści
//! (moov) dopisujemy na końcu, więc długość ogranicza tylko dysk.
use crate::{codec::ParamSets, mp4, ring::{Clip, Packet}, spool::Data, AAC_FRAME, SAMPLE_RATE, TICKS_PER_SEC};
use anyhow::{Context, Result};
use std::{fs::File, io::{BufWriter, Seek, SeekFrom, Write}, path::{Path, PathBuf}, sync::{mpsc::{Receiver, RecvTimeoutError}, Arc}, time::{Duration, Instant}};

pub enum Msg {
    Video(Packet),
    Audio(usize, Packet),
    Params(ParamSets, u32, u32),
    Pause(bool),
    /// Komputer był uśpiony.
    Gap,
    Finish,
}

const FRAME: i64 = AAC_FRAME as i64 * TICKS_PER_SEC / SAMPLE_RATE as i64;
/// Cicha ramka AAC-LC stereo.
const SILENCE: [u8; 9] = [0x21, 0x00, 0x49, 0x90, 0x02, 0x19, 0x00, 0x23, 0x80];

/// Ciągły odcinek nagrania między pauzami, w czasie zegara. `shift` cofa go na oś pliku.
struct Part {
    from: i64,
    to: i64,
    shift: i64,
}

struct Writer {
    out: BufWriter<File>,
    seg: Arc<File>,
    at: u64,
    clip: Clip,
    parts: Vec<Part>,
    /// Czekamy na klatkę kluczową, żeby zacząć nowy odcinek.
    waiting: bool,
}

impl Writer {
    fn new(tmp: &Path, tracks: usize) -> Result<Writer> {
        let f = File::options().read(true).write(true).create_new(true).open(tmp)?;
        let mut w = Writer {
            seg: Arc::new(f.try_clone()?),
            out: BufWriter::with_capacity(1 << 20, f),
            at: 0,
            clip: Clip { start: 0, video: vec![], audio: vec![vec![]; tracks], params: Default::default(), width: 0, height: 0 },
            parts: vec![],
            waiting: true,
        };
        let h = mp4::stream_header();
        w.out.write_all(&h)?;
        w.at = h.len() as u64;
        Ok(w)
    }

    fn store(&mut self, pts: i64, key: bool, d: &Data) -> Result<Packet> {
        let len = d.len() as u32;
        d.write_to(&mut self.out, &mut Vec::new())?;
        let p = Packet { pts, key, data: Data::Disk { seg: self.seg.clone(), at: self.at, len } };
        self.at += len as u64;
        Ok(p)
    }

    fn video(&mut self, p: Packet) -> Result<()> {
        if self.waiting {
            if !p.key {
                return Ok(());
            }
            let shift = match (self.clip.video.last(), self.clip.video.iter().rev().nth(1)) {
                (Some(l), Some(k)) => p.pts - (l.pts + (l.pts - k.pts).max(1)),
                (Some(l), None) => p.pts - l.pts - TICKS_PER_SEC / 60,
                _ => 0,
            };
            if self.clip.video.is_empty() {
                self.clip.start = p.pts;
            }
            self.parts.push(Part { from: p.pts, to: i64::MAX, shift });
            self.waiting = false;
        }
        let shift = self.parts.last().map_or(0, |s| s.shift);
        let p = self.store(p.pts - shift, p.key, &p.data)?;
        self.clip.video.push(p);
        Ok(())
    }

    fn audio(&mut self, track: usize, p: Packet) -> Result<()> {
        // Dźwięk przychodzi z opóźnieniem, więc może należeć jeszcze do poprzedniego odcinka.
        let Some(s) = self.parts.iter().rev().take(4).find(|s| p.pts > s.from - FRAME && p.pts < s.to) else { return Ok(()) };
        let pts = p.pts - s.shift;
        let end = |w: &Writer| w.clip.audio[track].last().map(|l| l.pts + FRAME);
        if end(self).is_some_and(|e| pts < e - FRAME / 2) {
            return Ok(());
        }
        // W pliku ścieżka nie ma dziur, więc brakujące miejsce zajmuje cisza.
        while let Some(e) = end(self).filter(|e| pts > e + FRAME / 2) {
            let q = self.store(e, true, &Data::from(&SILENCE[..]))?;
            self.clip.audio[track].push(q);
        }
        let p = self.store(end(self).unwrap_or(pts), true, &p.data)?;
        self.clip.audio[track].push(p);
        Ok(())
    }

    fn close_part(&mut self) {
        if let Some(l) = self.clip.video.last() {
            let p = self.parts.last_mut().unwrap();
            if p.to == i64::MAX {
                p.to = l.pts + p.shift + FRAME;
            }
        }
        self.waiting = true;
    }

    fn finish(mut self, names: &[&str], unix: u64) -> Result<f64> {
        anyhow::ensure!(!self.clip.video.is_empty() && self.clip.params.complete(), "nothing was recorded");
        self.out.flush()?;
        let mut f = self.out.into_inner().map_err(|e| e.into_error())?;
        f.seek(SeekFrom::Start(self.at))?;
        f.write_all(&mp4::stream_footer(&self.clip, names, unix, self.at))?;
        f.seek(SeekFrom::Start(mp4::STREAM_SIZE_AT))?;
        f.write_all(&(self.at - mp4::STREAM_MDAT_AT).to_be_bytes())?;
        f.sync_all()?;
        Ok(self.clip.seconds())
    }
}

/// Działa we własnym wątku, aż przyjdzie `Finish` albo zniknie nadawca.
/// Zwraca długość w sekundach.
pub fn run(rx: Receiver<Msg>, path: &Path, names: &[&str]) -> Result<f64> {
    std::fs::create_dir_all(path.parent().context("folder")?)?;
    let tmp: PathBuf = path.with_extension("tmp");
    let mut w = Writer::new(&tmp, names.len())?;
    let (mut paused, mut until) = (false, None::<Instant>);
    let r = (|| -> Result<()> {
        loop {
            let left = until.map_or(Duration::from_secs(3600), |u| u.saturating_duration_since(Instant::now()));
            if until.is_some() && left.is_zero() {
                return Ok(());
            }
            match rx.recv_timeout(left) {
                Ok(Msg::Video(p)) if !paused && until.is_none() => w.video(p)?,
                Ok(Msg::Video(_)) => {}
                Ok(Msg::Audio(t, p)) => w.audio(t, p)?,
                Ok(Msg::Params(p, x, y)) => {
                    if !w.clip.video.is_empty() && w.clip.params.complete() && (&w.clip.params != &p || (w.clip.width, w.clip.height) != (x, y)) {
                        return Ok(()); // inny strumień nie zmieści się w tym samym pliku
                    }
                    (w.clip.params, w.clip.width, w.clip.height) = (p, x, y);
                }
                Ok(Msg::Pause(on)) => {
                    paused = on;
                    w.close_part();
                }
                Ok(Msg::Gap) => w.close_part(),
                // Czekamy jeszcze chwilę na końcówkę dźwięku.
                Ok(Msg::Finish) => {
                    w.close_part();
                    until.get_or_insert(Instant::now() + Duration::from_millis(400));
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    })();
    // Po błędzie zapisu (np. pełny dysk) próbujemy jeszcze zamknąć to, co jest.
    let unix = crate::store::unix(std::time::SystemTime::now());
    let done = w.finish(names, unix);
    match (r, done) {
        (_, Ok(s)) => {
            std::fs::rename(&tmp, path)?;
            Ok(s)
        }
        (Err(e), Err(_)) => Err(e).with_context(|| format!("unfinished file: {}", tmp.display())),
        (Ok(()), Err(e)) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_and_late_audio() {
        let dir = std::env::temp_dir().join(format!("outsave-rec-{}", std::process::id()));
        let path = dir.join("a.mp4");
        let (tx, rx) = std::sync::mpsc::channel();
        let f = TICKS_PER_SEC / 60;
        let base = 77 * TICKS_PER_SEC;
        tx.send(Msg::Params(ParamSets { sps: vec![0x67, 1, 2, 3], pps: vec![0x68], ..Default::default() }, 64, 64)).unwrap();
        let mut audio = 0i64;
        for i in 0..1200i64 {
            // Pauza od 5 do 10 s, dźwięk spóźnia się o 200 ms.
            if i == 300 { tx.send(Msg::Pause(true)).unwrap(); }
            if i == 600 { tx.send(Msg::Pause(false)).unwrap(); }
            tx.send(Msg::Video(Packet { pts: base + i * f, key: i % 60 == 30, data: vec![i as u8; 30].into() })).unwrap();
            while audio * FRAME < i * f - TICKS_PER_SEC / 5 {
                tx.send(Msg::Audio(0, Packet { pts: base + audio * FRAME, key: true, data: vec![7u8; 12].into() })).unwrap();
                audio += 1;
            }
        }
        tx.send(Msg::Finish).unwrap();
        let sec = run(rx, &path, &["Mix"]).unwrap();
        // 0,5 s czekania na klatkę kluczową na początku i po pauzie.
        assert!((sec - 14.0).abs() < 0.05, "{sec}");
        let (d, h) = mp4::probe(&mut File::open(&path).unwrap()).unwrap();
        assert!((d - sec).abs() < 0.05 && h == 64, "{d} {h}");
        let l = crate::edit::load(&path).unwrap();
        assert!((l.clip.seconds() - sec).abs() < 0.05);
        let a = &l.clip.audio[0];
        let silent = a.iter().filter(|p| p.data.len() == SILENCE.len()).count();
        assert!(silent <= 12, "{silent}");
        let end = a.last().unwrap().pts as f64 / TICKS_PER_SEC as f64;
        assert!((13.6..14.1).contains(&end), "{end}");
        let mut b = Vec::new();
        l.clip.video[299].data.write_to(&mut b, &mut vec![]).unwrap();
        assert_eq!(b.len(), 30);
        assert!(!path.with_extension("tmp").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
