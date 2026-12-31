//! Dźwięk klipu: dekoder AAC, miksowanie ścieżek i odtwarzanie w edytorze.
use super::{log, shell::thread_init};
use crate::{edit::Loaded, stretch::Stretch, AAC_FRAME, SAMPLE_RATE, TICKS_PER_SEC};
use anyhow::{Context, Result};
use std::{
    collections::VecDeque,
    mem::ManuallyDrop,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};
use windows::Win32::{
    Media::{Audio::*, MediaFoundation::*},
    System::Com::{CoCreateInstance, CLSCTX_ALL, CLSCTX_INPROC_SERVER},
};

type Frame = [i16; 2];

struct Decoder {
    mft: IMFTransform,
    out: IMFSample,
    buf: IMFMediaBuffer,
    channels: usize,
}

impl Decoder {
    unsafe fn new() -> Result<Decoder> {
        let mft: IMFTransform = CoCreateInstance(&CMSAACDecMFT, None, CLSCTX_INPROC_SERVER).context("Windows has no AAC decoder")?;
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        t.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
        t.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0xFE)?;
        // Koniec HEAACWAVEINFO (typ, profil, zera) i AudioSpecificConfig: AAC-LC 48 kHz stereo.
        t.SetBlob(&MF_MT_USER_DATA, &[0, 0, 0xFE, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x11, 0x90])?;
        mft.SetInputType(0, &t, 0).context("AAC decoder: input")?;
        let o = (0..)
            .map_while(|i| mft.GetOutputAvailableType(0, i).ok())
            .find(|t| t.GetGUID(&MF_MT_SUBTYPE).is_ok_and(|g| g == MFAudioFormat_PCM) && t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2) == 2)
            .context("AAC decoder has no PCM output")?;
        mft.SetOutputType(0, &o, 0).context("AAC decoder: output")?;
        let info = mft.GetOutputStreamInfo(0)?;
        let buf = MFCreateMemoryBuffer(info.cbSize.max(32_768))?;
        let out = MFCreateSample()?;
        out.AddBuffer(&buf)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        Ok(Decoder { mft, out, buf, channels: 2 })
    }

    /// `at`: numer pierwszej próbki pakietu, liczony od początku pliku.
    unsafe fn feed(&mut self, data: &[u8], at: i64, out: &mut dyn FnMut(i64, &[Frame])) -> Result<()> {
        let b = MFCreateMemoryBuffer(data.len() as u32)?;
        let mut p = std::ptr::null_mut();
        b.Lock(&mut p, None, None)?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        b.Unlock()?;
        b.SetCurrentLength(data.len() as u32)?;
        let s = MFCreateSample()?;
        s.AddBuffer(&b)?;
        let time = |n: i64| (n as i128 * TICKS_PER_SEC as i128 / SAMPLE_RATE as i128) as i64;
        s.SetSampleTime(time(at))?;
        s.SetSampleDuration(time(AAC_FRAME as i64))?;
        self.mft.ProcessInput(0, &s, 0).context("AAC decoder: data")?;
        loop {
            self.buf.SetCurrentLength(0)?;
            let mut o = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(Some(self.out.clone())), ..Default::default() }];
            let mut status = 0;
            let r = self.mft.ProcessOutput(0, &mut o, &mut status);
            let [o] = o;
            drop(ManuallyDrop::into_inner(o.pSample));
            drop(ManuallyDrop::into_inner(o.pEvents));
            match r {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    let t = self.mft.GetOutputAvailableType(0, 0)?;
                    self.channels = t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2) as usize;
                    self.mft.SetOutputType(0, &t, 0)?;
                    continue;
                }
                Err(e) => return Err(e).context("AAC decoder: output"),
            }
            let from = self.out.GetSampleTime().map_or(at, |t| (t as i128 * SAMPLE_RATE as i128 / TICKS_PER_SEC as i128 + 1) as i64);
            let (mut p, mut n) = (std::ptr::null_mut(), 0);
            self.buf.Lock(&mut p, None, Some(&mut n))?;
            if n >= 4 && self.channels == 2 {
                out(from, std::slice::from_raw_parts(p as *const Frame, n as usize / 4));
            }
            self.buf.Unlock()?;
        }
    }

    unsafe fn flush(&self) -> Result<()> {
        self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0)?;
        self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        Ok(())
    }
}

/// Jedna ścieżka jako ciągły dźwięk z możliwością przewijania. Czas 0 = widoczny początek klipu.
pub struct Reader {
    l: Arc<Loaded>,
    track: usize,
    dec: Decoder,
    next: usize,
    /// Próbki od pozycji `at`.
    fifo: VecDeque<Frame>,
    at: i64,
}

impl Reader {
    pub fn new(l: Arc<Loaded>, track: usize) -> Result<Reader> {
        Ok(Reader { l, track, dec: unsafe { Decoder::new()? }, next: 0, fifo: VecDeque::new(), at: 0 })
    }

    fn sample(&self, i: usize) -> i64 {
        let pts = self.l.clip.audio[self.track][i].pts - self.l.clip.start;
        (pts as i128 * SAMPLE_RATE as i128 / TICKS_PER_SEC as i128) as i64
    }

    pub fn seek(&mut self, to: i64) -> Result<()> {
        let n = self.l.clip.audio[self.track].len();
        let (mut lo, mut hi) = (0, n);
        while lo < hi {
            let m = (lo + hi) / 2;
            if self.sample(m) <= to { lo = m + 1 } else { hi = m }
        }
        // Dekoder potrzebuje poprzednich pakietów, żeby pierwszy był czysty.
        self.next = lo.saturating_sub(3);
        self.fifo.clear();
        self.at = to;
        unsafe { self.dec.flush() }
    }

    /// Dopisuje do `out` kolejne `n` próbek; poza ścieżką jest cisza.
    pub fn take(&mut self, n: usize, out: &mut Vec<Frame>) -> Result<()> {
        let l = self.l.clone();
        let packets = &l.clip.audio[self.track];
        let mut raw = Vec::new();
        while self.fifo.len() < n && self.next < packets.len() {
            raw.clear();
            packets[self.next].data.write_to(&mut raw, &mut Vec::new())?;
            // Przesunięcie, żeby czas podawany dekoderowi nigdy nie był ujemny.
            const LEAD: i64 = 480_000;
            let at = self.sample(self.next) + LEAD;
            self.next += 1;
            let (fifo, begin) = (&mut self.fifo, self.at);
            unsafe {
                self.dec.feed(&raw, at, &mut |from, pcm| {
                    let from = from - LEAD;
                    let have = begin + fifo.len() as i64;
                    if from > have + 64 {
                        fifo.extend(std::iter::repeat_n([0, 0], ((from - have) as usize).min(48_000 * 60)));
                    }
                    let have = begin + fifo.len() as i64;
                    // Drobne zaokrąglenia czasu ignorujemy, żeby nie było trzasków.
                    let skip = if have - from > 64 { (have - from) as usize } else { 0 };
                    fifo.extend(pcm.iter().skip(skip));
                })?;
            }
        }
        for _ in 0..n {
            out.push(self.fifo.pop_front().unwrap_or_default());
        }
        self.at += n as i64;
        Ok(())
    }
}

/// Kilka ścieżek zmiksowanych z własną głośnością.
pub struct Mixer {
    readers: Vec<Reader>,
    tmp: Vec<Frame>,
}
impl Mixer {
    pub fn new(l: &Arc<Loaded>, tracks: &[usize]) -> Result<Mixer> {
        Ok(Mixer { readers: tracks.iter().map(|&t| Reader::new(l.clone(), t)).collect::<Result<_>>()?, tmp: vec![] })
    }
    pub fn seek(&mut self, to: i64) -> Result<()> {
        self.readers.iter_mut().try_for_each(|r| r.seek(to))
    }
    pub fn take(&mut self, n: usize, gains: &[f32], out: &mut Vec<Frame>) -> Result<()> {
        let mut sum = vec![[0f32; 2]; n];
        for (i, r) in self.readers.iter_mut().enumerate() {
            self.tmp.clear();
            r.take(n, &mut self.tmp)?;
            let g = gains.get(i).copied().unwrap_or(1.0);
            for (s, p) in sum.iter_mut().zip(&self.tmp) {
                s[0] += p[0] as f32 * g;
                s[1] += p[1] as f32 * g;
            }
        }
        out.extend(sum.iter().map(|s| s.map(|v| v.clamp(-32768.0, 32767.0) as i16)));
        Ok(())
    }
}

/// Fale na oś czasu: `each(ścieżka, numer słupka, szczyt 0-1)`; `false` przerywa.
pub fn peaks(l: Arc<Loaded>, tracks: &[usize], n: usize, mut each: impl FnMut(usize, usize, f32) -> bool) {
    let r = (|| -> Result<()> {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL)? };
        let total = l.clip.seconds() * SAMPLE_RATE as f64;
        for (k, &t) in tracks.iter().enumerate() {
            let mut r = Reader::new(l.clone(), t)?;
            r.seek(0)?;
            let (mut done, mut pcm) = (0usize, Vec::new());
            for i in 0..n {
                let end = (total * (i + 1) as f64 / n as f64) as usize;
                pcm.clear();
                r.take(end - done, &mut pcm)?;
                done = end;
                let top = pcm.iter().flatten().map(|v| v.unsigned_abs()).max().unwrap_or(0);
                if !each(k, i, top as f32 / 32768.0) {
                    return Ok(());
                }
            }
        }
        Ok(())
    })();
    if let Err(e) = r {
        log(&format!("waveform: {e:#}"));
    }
}

pub const PCM: WAVEFORMATEX = WAVEFORMATEX {
    wFormatTag: WAVE_FORMAT_PCM as u16,
    nChannels: 2,
    nSamplesPerSec: SAMPLE_RATE,
    nAvgBytesPerSec: SAMPLE_RATE * 4,
    nBlockAlign: 4,
    wBitsPerSample: 16,
    cbSize: 0,
};

#[derive(Default)]
struct Shared {
    /// (skąd, tempo); licznik `turn` zmienia się przy każdym starcie i przewinięciu.
    play: Option<(f64, f64)>,
    turn: u64,
    gains: Vec<f32>,
    volume: f32,
    /// Usłyszana pozycja dla danego `turn`.
    heard: Option<(u64, f64)>,
    failed: bool,
    quit: bool,
}

/// Odtwarzanie na domyślnych głośnikach, z zegarem do dosuwania obrazu.
pub struct Output {
    link: Arc<(Mutex<Shared>, Condvar)>,
}

impl Output {
    pub fn new(l: Arc<Loaded>, tracks: Vec<usize>) -> Output {
        let link: Arc<(Mutex<Shared>, Condvar)> = Default::default();
        {
            let mut s = link.0.lock().unwrap();
            s.gains = vec![1.0; tracks.len()];
            s.volume = 1.0;
        }
        let k = link.clone();
        std::thread::spawn(move || {
            thread_init();
            if let Err(e) = play(l, &tracks, &k) {
                log(&format!("preview audio: {e:#}"));
                k.0.lock().unwrap().failed = true;
            }
        });
        Output { link }
    }
    fn tell(&self, f: impl FnOnce(&mut Shared)) {
        f(&mut self.link.0.lock().unwrap());
        self.link.1.notify_all();
    }
    pub fn play(&self, from: f64, speed: f64) {
        self.tell(|s| (s.play, s.turn, s.heard) = (Some((from, speed)), s.turn + 1, None));
    }
    pub fn pause(&self) {
        self.tell(|s| (s.play, s.turn) = (None, s.turn + 1));
    }
    pub fn gains(&self, g: &[f32]) {
        self.tell(|s| s.gains = g.to_vec());
    }
    pub fn volume(&self, v: f32) {
        self.tell(|s| s.volume = v);
    }
    /// Pozycja w klipie, którą właśnie słychać.
    pub fn heard(&self) -> Option<f64> {
        let s = self.link.0.lock().unwrap();
        s.heard.filter(|h| h.0 == s.turn && !s.failed).map(|h| h.1)
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        self.tell(|s| s.quit = true);
    }
}

fn play(l: Arc<Loaded>, tracks: &[usize], link: &(Mutex<Shared>, Condvar)) -> Result<()> {
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let mut mix = Mixer::new(&l, tracks)?;
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        loop {
            let (turn, from, speed) = {
                let mut s = link.0.lock().unwrap();
                while !s.quit && s.play.is_none() {
                    s = link.1.wait(s).unwrap();
                }
                if s.quit {
                    return Ok(());
                }
                let (f, v) = s.play.unwrap();
                (s.turn, f, v)
            };
            let client: IAudioClient = en.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
            let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, TICKS_PER_SEC / 5, 0, &PCM, None)?;
            let size = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            let mut stretch = Stretch::new(speed);
            let (mut ready, mut raw) = (VecDeque::<Frame>::new(), Vec::new());
            mix.seek((from * SAMPLE_RATE as f64) as i64)?;
            let (mut written, mut started) = (0u64, false);
            loop {
                let (gains, volume) = {
                    let s = link.0.lock().unwrap();
                    if s.quit || s.turn != turn {
                        break;
                    }
                    (s.gains.clone(), s.volume)
                };
                let queued = client.GetCurrentPadding()?;
                let room = (size - queued) as usize;
                while ready.len() < room {
                    raw.clear();
                    mix.take(2048, &gains, &mut raw)?;
                    let mut out = Vec::new();
                    stretch.push(&raw, &mut out);
                    ready.extend(out);
                }
                if room > 0 {
                    let p = render.GetBuffer(room as u32)? as *mut Frame;
                    for (i, f) in ready.drain(..room).enumerate() {
                        p.add(i).write(f.map(|v| (v as f32 * volume) as i16));
                    }
                    render.ReleaseBuffer(room as u32, 0)?;
                    written += room as u64;
                }
                if !started {
                    client.Start()?;
                    started = true;
                }
                let played = written.saturating_sub(client.GetCurrentPadding()? as u64);
                let mut s = link.0.lock().unwrap();
                if s.turn == turn {
                    s.heard = Some((turn, from + played as f64 / SAMPLE_RATE as f64 * speed));
                }
                let _ = link.1.wait_timeout(s, Duration::from_millis(15)).unwrap();
            }
            let _ = client.Stop();
        }
    }
}
