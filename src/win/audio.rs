//! Dźwięk komputera, Discorda i mikrofonu na wspólnej osi czasu.
//!
//! Zwykle bierzemy wszystko, co słychać na głośnikach (loopback). Gdy Discord ma być osobno albo
//! ma być słychać samą grę, Windows 10 2004+ potrafi oddać dźwięk wybranego procesu.
use super::{aac::Aac, log, now, shell, sound::PCM, Event};
use crate::{config::Config, ring::{Packet, Ring}, telemetry::Telemetry, timeline::Timeline, AAC_FRAME, SAMPLE_RATE, SLEEP_GAP, TICKS_PER_SEC};
use anyhow::{bail, Context, Result};
use nnnoiseless::DenoiseState;
use std::{collections::VecDeque, mem::ManuallyDrop, sync::{atomic::{AtomicBool, AtomicU32, Ordering::Relaxed}, Arc, Mutex}};
use windows::{
    core::{implement, Interface, Ref, PCWSTR},
    Win32::{
        Media::Audio::*,
        System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL},
    },
};

/// Po takiej ciszy ze strony systemu uznajemy, że źródło naprawdę milczy.
const SILENT_AFTER: i64 = TICKS_PER_SEC / 5;
const REOPEN: i64 = 2 * TICKS_PER_SEC;

/// Sterowanie w trakcie nagrywania, bez ponownego uruchamiania silnika.
#[derive(Default)]
pub struct Controls {
    pub mic_muted: AtomicBool,
    pub sound_muted: AtomicBool,
    /// Proces gry; 0 = nieznany.
    pub game_pid: AtomicU32,
}

#[derive(Clone, PartialEq, Debug)]
enum Want {
    /// Domyślne urządzenie, gdy identyfikator jest pusty.
    Device(EDataFlow, String),
    Only(u32),
    Except(u32),
}

struct Stream {
    client: IAudioClient,
    cap: IAudioCaptureClient,
    want: Want,
    device_id: String,
    _event: Option<Event>,
}
impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

struct Source {
    name: &'static str,
    stream: Option<Stream>,
    check_at: i64,
    last_error: String,
    timeline: Timeline,
}

unsafe fn device(en: &IMMDeviceEnumerator, flow: EDataFlow, id: &str) -> Result<(IMMDevice, String)> {
    let chosen = (!id.is_empty()).then(|| {
        let w = super::wide(id);
        en.GetDevice(PCWSTR(w.as_ptr())).ok().filter(|d| d.GetState().is_ok_and(|s| s == DEVICE_STATE_ACTIVE))
    });
    // Odłączone słuchawki: zamiast ciszy bierzemy urządzenie domyślne.
    let dev = match chosen.flatten() {
        Some(d) => d,
        None => en.GetDefaultAudioEndpoint(flow, eConsole)?,
    };
    let p = dev.GetId()?;
    let id = p.to_string();
    CoTaskMemFree(Some(p.0 as _));
    Ok((dev, id?))
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(Arc<Event>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        self.0.set();
        Ok(())
    }
}

/// Klient WASAPI oddający dźwięk procesu z potomkami albo wszystkiego poza nim.
unsafe fn process_client(pid: u32, only: bool) -> Result<IAudioClient> {
    use windows::Win32::System::{Com::{BLOB, StructuredStorage::*}, Variant::VT_BLOB};
    let mut p = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: if only { PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE } else { PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE },
            },
        },
    };
    let v = PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 { blob: BLOB { cbSize: size_of_val(&p) as u32, pBlobData: &mut p as *mut _ as _ } },
                ..Default::default()
            }),
        },
    };
    // Pamięć BLOB-a jest na stosie, więc Windows nie może jej zwalniać.
    let v = ManuallyDrop::new(v);
    let done = Arc::new(Event::new(true)?);
    let handler: IActivateAudioInterfaceCompletionHandler = Done(done.clone()).into();
    let op = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*v), &handler)?;
    if !done.wait(3000) {
        bail!("no answer from Windows");
    }
    let (mut hr, mut unk) = (windows::core::HRESULT(0), None);
    op.GetActivateResult(&mut hr, &mut unk)?;
    hr.ok()?;
    Ok(unk.context("no audio client")?.cast()?)
}

impl Source {
    fn new(name: &'static str, t0: i64) -> Source {
        Source { name, stream: None, check_at: 0, last_error: String::new(), timeline: Timeline::new(t0) }
    }

    unsafe fn open(en: &IMMDeviceEnumerator, want: &Want) -> Result<Stream> {
        // Windows sam przelicza format karty na 48 kHz / 16 bitów / stereo.
        let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        let (client, device_id, event) = match want {
            Want::Device(flow, id) => {
                let (dev, id) = device(en, *flow, id)?;
                if *flow == eRender {
                    flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
                }
                (dev.Activate::<IAudioClient>(CLSCTX_ALL, None)?, id, None)
            }
            Want::Only(pid) | Want::Except(pid) => {
                flags |= AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
                (process_client(*pid, matches!(want, Want::Only(_)))?, String::new(), Some(Event::new(false)?))
            }
        };
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, TICKS_PER_SEC / 2, 0, &PCM, None)?;
        if let Some(e) = &event {
            client.SetEventHandle(e.raw())?;
        }
        let cap = client.GetService()?;
        client.Start()?;
        Ok(Stream { client, cap, want: want.clone(), device_id, _event: event })
    }

    /// Otwiera źródło, a co 2 s sprawdza, czy nie zmieniły się głośniki albo proces.
    /// `fallback` zastępuje źródło, którego ta wersja Windows nie potrafi otworzyć.
    unsafe fn maintain(&mut self, en: &IMMDeviceEnumerator, want: impl FnOnce() -> Option<Want>, fallback: Option<Want>) {
        let t = now();
        if t < self.check_at {
            return;
        }
        self.check_at = t + REOPEN;
        let Some(want) = want() else {
            self.stream = None;
            return;
        };
        if let Some(s) = &self.stream {
            // Pusty `device_id` ma strumień procesu; źródło zastępcze też pilnuje swojego urządzenia.
            let same = s.want == want
                && match (&want, &fallback) {
                    (Want::Device(flow, id), _) | (_, Some(Want::Device(flow, id))) if !s.device_id.is_empty() => {
                        device(en, *flow, id).is_ok_and(|d| d.1 == s.device_id)
                    }
                    _ => true,
                };
            if same {
                return;
            }
            self.stream = None;
        }
        let mut r = Self::open(en, &want);
        if let (Err(e), Some(f)) = (&r, fallback) {
            let e = format!("{e:#}");
            if e != self.last_error {
                log(&format!("audio: {} per process unavailable ({e}), recording everything", self.name));
            }
            self.last_error = e;
            // Pamiętamy, czego chcieliśmy, żeby nie próbować co 2 s i nie robić przerw w dźwięku.
            r = Self::open(en, &f).map(|mut s| {
                s.want = want.clone();
                s
            });
        }
        match r {
            Ok(s) => {
                log(&format!("audio: {} opened ({:?})", self.name, s.want));
                self.stream = Some(s);
            }
            Err(e) => {
                let e = format!("{e:#}");
                if e != self.last_error {
                    log(&format!("audio: {} unavailable: {e}", self.name));
                    self.last_error = e;
                }
            }
        }
    }

    unsafe fn poll(&mut self, peak: &AtomicU32) {
        if let Some(s) = &self.stream {
            if let Err(e) = Self::read(&s.cap, &mut self.timeline, peak) {
                log(&format!("audio: {} interrupted: {e}", self.name));
                self.stream = None;
                self.check_at = 0;
            }
        }
        self.timeline.fill_to(now() - SILENT_AFTER);
    }

    unsafe fn read(cap: &IAudioCaptureClient, tl: &mut Timeline, peak: &AtomicU32) -> windows::core::Result<()> {
        while cap.GetNextPacketSize()? > 0 {
            let (mut p, mut n, mut flags, mut time) = (std::ptr::null_mut(), 0u32, 0u32, 0u64);
            cap.GetBuffer(&mut p, &mut n, &mut flags, None, Some(&mut time))?;
            let bad_time = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 || time == 0;
            let time = if bad_time { now() - n as i64 * TICKS_PER_SEC / SAMPLE_RATE as i64 } else { time as i64 };
            // Cisza: pomijamy dane, oś czasu sama ją dopełni.
            if n > 0 && !p.is_null() && flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
                let pcm = std::slice::from_raw_parts(p as *const [i16; 2], n as usize);
                let top = pcm.iter().flatten().map(|v| v.unsigned_abs()).max().unwrap_or(0);
                peak.fetch_max(top as u32, Relaxed);
                tl.push(time, pcm);
            }
            cap.ReleaseBuffer(n)?;
        }
        Ok(())
    }
}

/// Redukcja szumów (RNNoise) na środku mikrofonu, blokami po 10 ms.
pub struct Denoiser {
    state: Box<DenoiseState<'static>>,
    first: bool,
}
impl Denoiser {
    pub fn new() -> Denoiser {
        Denoiser { state: DenoiseState::new(), first: true }
    }
    pub fn run(&mut self, from: &mut VecDeque<[i16; 2]>, to: &mut VecDeque<[i16; 2]>) {
        const N: usize = DenoiseState::FRAME_SIZE;
        while from.len() >= N {
            let mut x = [0f32; N];
            for (x, f) in x.iter_mut().zip(from.drain(..N)) {
                *x = (f[0] as f32 + f[1] as f32) / 2.0;
            }
            let mut y = [0f32; N];
            self.state.process_frame(&mut y, &x);
            // Pierwszy blok to rozbieg filtra; bez niego wynik jest równo z obrazem.
            if !std::mem::take(&mut self.first) {
                to.extend(y.iter().map(|v| [v.clamp(-32768.0, 32767.0) as i16; 2]));
            }
        }
    }
}

pub fn run(cfg: &Config, ring: &Arc<Mutex<Ring>>, stop: &Event, stats: &Telemetry, controls: &Controls) -> Result<()> {
    while !stop.wait(0) {
        session(cfg, ring, stop, stats, controls)?;
    }
    Ok(())
}

/// Kończy się przy zatrzymaniu albo po wybudzeniu komputera (nowa oś czasu).
fn session(cfg: &Config, ring: &Arc<Mutex<Ring>>, stop: &Event, stats: &Telemetry, controls: &Controls) -> Result<()> {
    let t0 = now();
    let names = cfg.tracks();
    let mut aac: Vec<Aac> = names.iter().map(|_| Aac::new()).collect::<Result<_>>()?;
    let mut done = vec![0i64; aac.len()];
    let en: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let mut system = Source::new("game sound", t0);
    let mut discord = cfg.discord.then(|| Source::new("discord", t0));
    let mut mic = cfg.mikrofon.then(|| (Source::new("microphone", t0), cfg.redukcja_szumow.then(Denoiser::new), VecDeque::new()));
    let speakers = Want::Device(eRender, cfg.wyjscie.clone());
    let discord_level = AtomicU32::new(0);

    let mut pcm = vec![vec![[0i16; 2]; AAC_FRAME]; aac.len()];
    let mut last = t0;
    while !stop.wait(10) {
        let t = now();
        if t - last > SLEEP_GAP {
            ring.lock().unwrap().clear();
            return Ok(());
        }
        last = t;
        unsafe {
            if cfg.dzwiek_systemu {
                let game = controls.game_pid.load(Relaxed);
                let want = || {
                    Some(if cfg.tylko_gra && game != 0 {
                        Want::Only(game)
                    } else if let Some(p) = cfg.discord.then(shell::discord_pid).flatten() {
                        Want::Except(p)
                    } else {
                        speakers.clone()
                    })
                };
                system.maintain(&en, want, Some(speakers.clone()));
            }
            system.poll(&stats.peak_game);
            if let Some(d) = &mut discord {
                d.maintain(&en, || shell::discord_pid().map(Want::Only), None);
                d.poll(&discord_level);
                stats.peak_game.fetch_max(discord_level.swap(0, Relaxed), Relaxed);
            }
            if let Some((m, clean, ready)) = &mut mic {
                m.maintain(&en, || Some(Want::Device(eCapture, cfg.wejscie.clone())), None);
                m.poll(&stats.peak_mic);
                stats.mic_open.store(m.stream.is_some() as u32, Relaxed);
                match clean {
                    Some(c) => c.run(&mut m.timeline.fifo, ready),
                    None => ready.append(&mut m.timeline.fifo),
                }
            }
        }
        let (quiet, no_mic) = (controls.sound_muted.load(Relaxed), controls.mic_muted.load(Relaxed));
        loop {
            let ready = [Some(system.timeline.fifo.len()), discord.as_ref().map(|d| d.timeline.fifo.len()), mic.as_ref().map(|m| m.2.len())];
            if ready.into_iter().flatten().min().unwrap_or(0) < AAC_FRAME {
                break;
            }
            for i in 0..AAC_FRAME {
                let take = |f: Option<&mut VecDeque<[i16; 2]>>, gain: f32, mute: bool| {
                    let s = f.and_then(|f| f.pop_front()).unwrap_or_default();
                    s.map(|v| if mute { 0.0 } else { v as f32 * gain })
                };
                let g = take(Some(&mut system.timeline.fifo), cfg.glosnosc_systemu, quiet);
                let d = take(discord.as_mut().map(|d| &mut d.timeline.fifo), cfg.glosnosc_discorda, quiet);
                let m = take(mic.as_mut().map(|m| &mut m.2), cfg.glosnosc_mikrofonu, no_mic);
                let own_mic = names.contains(&"Microphone");
                let own_discord = names.contains(&"Discord");
                let sum = |parts: &[[f32; 2]]| [0, 1].map(|c| parts.iter().map(|p| p[c]).sum::<f32>().clamp(-32768.0, 32767.0) as i16);
                for (t, n) in names.iter().enumerate() {
                    pcm[t][i] = match *n {
                        "Microphone" => sum(&[m]),
                        "Discord" => sum(&[d]),
                        // Bez "Mix" jest tylko ta jedna ścieżka.
                        "Game" if names.len() > 1 => sum(&[g, if own_mic { [0.0; 2] } else { m }, if own_discord { [0.0; 2] } else { d }]),
                        _ => sum(&[g, d, m]),
                    };
                }
            }
            for (t, enc) in aac.iter_mut().enumerate() {
                enc.encode(&pcm[t], |frame| {
                    let pts = t0 + done[t] * AAC_FRAME as i64 * TICKS_PER_SEC / SAMPLE_RATE as i64;
                    done[t] += 1;
                    ring.lock().unwrap().push_audio(t, Packet { pts, key: true, data: frame.into() });
                })?;
            }
        }
    }
    Ok(())
}

/// Próba mikrofonu z ustawień: nagrywa 5 s, pokazując falę, a potem to odtwarza.
pub struct MicTest {
    /// Szczyty 0-1, około 30 na sekundę.
    pub levels: Arc<Mutex<Vec<f32>>>,
    pub state: Arc<Mutex<Result<bool, String>>>,
    stop: Arc<AtomicBool>,
}
pub const TEST_SECONDS: i64 = 5;

impl MicTest {
    pub fn start(cfg: &Config) -> MicTest {
        let t = MicTest { levels: Default::default(), state: Arc::new(Mutex::new(Ok(true))), stop: Default::default() };
        let (id, clean, gain) = (cfg.wejscie.clone(), cfg.redukcja_szumow, cfg.glosnosc_mikrofonu);
        let (levels, state, stop) = (t.levels.clone(), t.state.clone(), t.stop.clone());
        std::thread::spawn(move || {
            shell::thread_init();
            let r = unsafe { mic_test(id, clean, gain, &levels, &stop) };
            *state.lock().unwrap() = r.map(|_| false).map_err(|e| format!("{e:#}"));
        });
        t
    }
}
impl Drop for MicTest {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Krótki dźwięk zapisania klipu; nie czeka na jego koniec.
pub fn clip_saved() {
    unsafe {
        let _ = PlaySoundW(PCWSTR(crate::chime::clip_saved().as_ptr() as _), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

unsafe fn mic_test(id: String, clean: bool, gain: f32, levels: &Mutex<Vec<f32>>, stop: &AtomicBool) -> Result<()> {
    let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let t0 = now();
    let mut s = Source::new("microphone test", t0);
    s.stream = Some(Source::open(&en, &Want::Device(eCapture, id))?);
    let (mut c, mut done, mut all) = (Denoiser::new(), VecDeque::new(), Vec::<[i16; 2]>::new());
    let peak = AtomicU32::new(0);
    while now() - t0 < TEST_SECONDS * TICKS_PER_SEC && !stop.load(Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(33));
        s.poll(&peak);
        if clean { c.run(&mut s.timeline.fifo, &mut done) } else { done.append(&mut s.timeline.fifo) }
        all.extend(done.drain(..).map(|f| f.map(|v| (v as f32 * gain).clamp(-32768.0, 32767.0) as i16)));
        levels.lock().unwrap().push(peak.swap(0, Relaxed) as f32 / 32768.0);
    }
    s.stream = None;
    if stop.load(Relaxed) {
        return Ok(());
    }
    let wav = crate::chime::wav(&all);
    // Synchronicznie: wątek i tak nie ma nic innego do roboty, a pamięć musi dożyć końca.
    if !PlaySoundW(PCWSTR(wav.as_ptr() as _), None, SND_MEMORY | SND_SYNC | SND_NODEFAULT).as_bool() {
        bail!("playback failed");
    }
    Ok(())
}
