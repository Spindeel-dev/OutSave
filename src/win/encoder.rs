//! Koder obrazu (H.264, HEVC, AV1) przez Media Foundation: NVENC, AMD AMF albo Intel Quick Sync, zależnie od karty.
//! Gdy żaden nie działa, koder programowy Windows.
use super::{log, Event};
use crate::{codec::{self, Codec}, TICKS_PER_SEC};
use anyhow::{anyhow, bail, Context, Result};
use std::{collections::VecDeque, mem::ManuallyDrop, sync::{Arc, Mutex}};
use windows::{
    core::{implement, Interface, Ref, GUID},
    Win32::{
        Foundation::{E_NOTIMPL, LUID},
        Graphics::Direct3D11::ID3D11Device,
        Media::MediaFoundation::*,
        System::{Com::CoTaskMemFree, Variant::VARIANT},
    },
};

pub struct Encoded {
    pub pts: i64,
    pub unit: codec::AccessUnit,
}

enum Note {
    NeedInput,
    HaveOutput,
    Drained,
    Failed(windows::core::Error),
}

#[derive(Clone)]
struct Inbox {
    notes: Arc<Mutex<VecDeque<Note>>>,
    wake: Arc<Event>,
}

/// Koder sprzętowy działa asynchronicznie i zgłasza się zdarzeniami.
#[implement(IMFAsyncCallback)]
struct Listener {
    source: IMFMediaEventGenerator,
    inbox: Inbox,
}

impl IMFAsyncCallback_Impl for Listener_Impl {
    fn GetParameters(&self, _: *mut u32, _: *mut u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(&self, result: Ref<IMFAsyncResult>) -> windows::core::Result<()> {
        unsafe {
            let ev = match self.source.EndGetEvent(result.as_ref()) {
                Ok(e) => e,
                Err(e) => {
                    if e.code() != MF_E_SHUTDOWN {
                        self.inbox.post(Note::Failed(e));
                    }
                    return Ok(());
                }
            };
            let ty = MF_EVENT_TYPE(ev.GetType()? as i32);
            let status = ev.GetStatus()?;
            if status.is_err() {
                self.inbox.post(Note::Failed(status.into()));
            } else if ty == METransformNeedInput {
                self.inbox.post(Note::NeedInput);
            } else if ty == METransformHaveOutput {
                self.inbox.post(Note::HaveOutput);
            } else if ty == METransformDrainComplete {
                self.inbox.post(Note::Drained);
            }
            let me: IMFAsyncCallback = windows::core::ComObjectInterface::<IMFAsyncCallback>::as_interface_ref(self).to_owned();
            let _ = self.source.BeginGetEvent(&me, None);
            Ok(())
        }
    }
}

impl Inbox {
    fn post(&self, n: Note) {
        self.notes.lock().unwrap().push_back(n);
        self.wake.set();
    }
}

pub struct Encoder {
    pub name: String,
    pub hardware: bool,
    pub params: codec::ParamSets,
    pub wake: Arc<Event>,
    mft: IMFTransform,
    _manager: Option<IMFDXGIDeviceManager>,
    drained: bool,
    input_id: u32,
    output_id: u32,
    inbox: Inbox,
    credits: u32,
    pending: VecDeque<IMFSample>,
    own_sample: Option<IMFSample>,
    frame_len: i64,
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Ok(s) = self.mft.cast::<IMFShutdown>() {
                let _ = s.Shutdown();
            }
        }
    }
}

fn pack(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

/// Nazwy koderów sprzętowych do wyboru w ustawieniach.
pub fn names() -> Vec<String> {
    unsafe {
        if MFStartup(MF_VERSION, MFSTARTUP_LITE).is_err() {
            return vec![];
        }
        let mut v: Vec<String> = find(true, None, Codec::H264).unwrap_or_default().iter().map(|a| friendly_name(a)).collect();
        v.dedup();
        v
    }
}

pub fn subtype(c: Codec) -> GUID {
    match c {
        Codec::H264 => MFVideoFormat_H264,
        Codec::Hevc => MFVideoFormat_HEVC,
        Codec::Av1 => MFVideoFormat_AV1,
    }
}

/// Formaty, które koduje karta graficzna, i czy Windows umie je odtworzyć.
pub fn codecs() -> Vec<(Codec, bool)> {
    unsafe {
        if MFStartup(MF_VERSION, MFSTARTUP_LITE).is_err() {
            return vec![];
        }
        Codec::ALL.into_iter().filter(|&c| find(true, None, c).is_ok_and(|v| !v.is_empty())).map(|c| (c, c == Codec::H264 || decoder(c).is_ok())).collect()
    }
}

/// Dekoder z Windows. HEVC i AV1 są w osobnych rozszerzeniach ze Sklepu.
pub unsafe fn decoder(c: Codec) -> Result<IMFTransform> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    if c == Codec::H264 {
        return CoCreateInstance(&CMSH264DecoderMFT, None, CLSCTX_INPROC_SERVER).context("no H.264 decoder");
    }
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype(c) };
    let (mut list, mut n) = (std::ptr::null_mut(), 0);
    MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_LOCALMFT | MFT_ENUM_FLAG_SORTANDFILTER, Some(&input), None, &mut list, &mut n)?;
    let mut found = None;
    if !list.is_null() {
        for a in std::slice::from_raw_parts_mut(list, n as usize).iter_mut().filter_map(|a| a.take()) {
            found = found.or_else(|| a.ActivateObject::<IMFTransform>().ok());
        }
        CoTaskMemFree(Some(list as _));
    }
    found.with_context(|| crate::i18n::tf("Windows can't play {0} yet. Get its video extension in Settings > Recording.", &[c.name().into()]))
}

unsafe fn find(hardware: bool, luid: Option<LUID>, codec: Codec) -> Result<Vec<IMFActivate>> {
    let cat = MFT_CATEGORY_VIDEO_ENCODER;
    let flags = if hardware { MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER } else { MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER };
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
    let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype(codec) };
    let mut attrs = None;
    if let Some(l) = luid {
        // Tylko koder z tej karty, na której jest obraz (ważne w laptopach z dwiema kartami).
        MFCreateAttributes(&mut attrs, 1)?;
        let bytes: [u8; 8] = std::mem::transmute(l);
        attrs.as_ref().context("attributes")?.SetBlob(&MFT_ENUM_ADAPTER_LUID, &bytes)?;
    }
    let (mut list, mut n) = (std::ptr::null_mut(), 0);
    MFTEnum2(cat, flags, Some(&input), Some(&output), attrs.as_ref(), &mut list, &mut n)?;
    if list.is_null() {
        return Ok(vec![]);
    }
    let v = std::slice::from_raw_parts_mut(list, n as usize).iter_mut().filter_map(|a| a.take()).collect();
    CoTaskMemFree(Some(list as _));
    Ok(v)
}

impl Encoder {
    pub fn new(dev: &ID3D11Device, luid: LUID, size: (u32, u32), fps: u32, bitrate: u32, codec: Codec, choice: &str) -> Result<Encoder> {
        if codec != Codec::H264 && choice != "cpu" {
            // Nowsze formaty tylko na karcie; na procesorze zabrałyby grze za dużo.
            match Self::pick(Some((dev, luid)), size, fps, bitrate, codec, &[true], choice) {
                Ok(e) => return Ok(e),
                Err(e) => log(&format!("{e:#}; using H.264")),
            }
        }
        Self::pick(Some((dev, luid)), size, fps, bitrate, Codec::H264, if choice == "cpu" { &[false] } else { &[true, false] }, choice)
    }

    /// Koder przyjmujący klatki z pamięci, dla eksportu z edytora.
    pub fn for_export(size: (u32, u32), fps: u32, bitrate: u32, hardware: bool) -> Result<Encoder> {
        Self::pick(None, size, fps, bitrate, Codec::H264, &[hardware], "")
    }

    fn pick(card: Option<(&ID3D11Device, LUID)>, size: (u32, u32), fps: u32, bitrate: u32, codec: Codec, kinds: &[bool], choice: &str) -> Result<Encoder> {
        unsafe {
            let mut errors = Vec::new();
            for &hw in kinds {
                let mut list = find(hw, card.map(|c| c.1).filter(|_| hw), codec).unwrap_or_else(|e| {
                    errors.push(format!("encoder list: {e:#}"));
                    vec![]
                });
                // Wybrany w ustawieniach idzie pierwszy, pozostałe zostają jako zapas.
                // Nazwy koderów jednej firmy różnią się formatem, np. "NVIDIA HEVC Encoder MFT".
                list.sort_by_key(|a| {
                    let n = friendly_name(a);
                    (n != choice, n.get(..3) != choice.get(..3))
                });
                for act in list {
                    let name = friendly_name(&act);
                    match Self::open(&act, card.map(|c| c.0), size, fps, bitrate, codec, hw, name.clone()) {
                        Ok(e) => {
                            errors.iter().for_each(|e| log(e));
                            return Ok(e);
                        }
                        Err(e) => {
                            errors.push(format!("encoder {name} rejected: {e:#}"));
                            let _ = act.ShutdownObject();
                        }
                    }
                }
            }
            bail!("no {} encoder works. {}", codec.name(), errors.join("; "))
        }
    }

    unsafe fn open(
        act: &IMFActivate,
        dev: Option<&ID3D11Device>,
        (w, h): (u32, u32),
        fps: u32,
        bitrate: u32,
        kind: Codec,
        hardware: bool,
        name: String,
    ) -> Result<Encoder> {
        let mft: IMFTransform = act.ActivateObject()?;
        let attrs = mft.GetAttributes().ok();
        let is_async = attrs.as_ref().is_some_and(|a| a.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0);
        if let Some(a) = &attrs {
            if is_async {
                a.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            }
            let _ = a.SetUINT32(&MF_LOW_LATENCY, 1);
        }
        let mut manager = None;
        if let Some(dev) = dev {
            let mut token = 0;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let m = manager.as_ref().context("DXGI manager")?;
            m.ResetDevice(dev, token)?;
            if hardware {
                mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, m.as_raw() as usize).context("passing the device")?;
            }
        }

        let (mut i, mut o) = ([0u32], [0u32]);
        // E_NOTIMPL oznacza numerację od zera.
        if mft.GetStreamIDs(&mut i, &mut o).is_err() {
            (i, o) = ([0], [0]);
        }
        let ty = |sub: GUID| -> windows::core::Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &sub)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            Ok(t)
        };
        let out = ty(subtype(kind))?;
        out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
        out.SetUINT32(&MF_MT_MPEG2_PROFILE, match kind {
            Codec::H264 => eAVEncH264VProfile_High.0,
            Codec::Hevc => eAVEncH265VProfile_Main_420_8.0,
            Codec::Av1 => eAVEncAV1VProfile_Main_420_8.0,
        } as u32)?;

        let codec = mft.cast::<ICodecAPI>().ok();
        let set = |what: &str, key: GUID, v: VARIANT| {
            if let Some(c) = &codec {
                if let Err(e) = c.SetValue(&key, &v) {
                    log(&format!("encoder {name}: ignores {what} ({e})"));
                }
            }
        };
        // Zmienny bitrate z limitem: spokojne sceny zajmują mniej, a szybkie nie zamazują się.
        set("bitrate mode", CODECAPI_AVEncCommonRateControlMode, VARIANT::from(eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32));
        set("bitrate", CODECAPI_AVEncCommonMeanBitRate, VARIANT::from(bitrate));
        set("max bitrate", CODECAPI_AVEncCommonMaxBitRate, VARIANT::from(bitrate / 2 * 3));
        // Klatka kluczowa co sekundę: klip zaczyna się najwyżej sekundę za wcześnie.
        set("GOP", CODECAPI_AVEncMPVGOPSize, VARIANT::from(fps));
        set("B-frames", CODECAPI_AVEncMPVDefaultBPictureCount, VARIANT::from(0u32));
        set("low latency", CODECAPI_AVLowLatencyMode, VARIANT::from(true));

        mft.SetOutputType(o[0], &out, 0).with_context(|| format!("{} format", kind.name()))?;
        mft.SetInputType(i[0], &ty(MFVideoFormat_NV12)?, 0).context("NV12 format")?;

        let info = mft.GetOutputStreamInfo(o[0])?;
        let provides = (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32;
        let own_sample = if info.dwFlags & provides == 0 {
            let s = MFCreateSample()?;
            s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(w * h * 2))?)?;
            Some(s)
        } else {
            None
        };

        let wake = Arc::new(Event::new(false)?);
        let inbox = Inbox { notes: Default::default(), wake: wake.clone() };
        if is_async {
            let source: IMFMediaEventGenerator = mft.cast()?;
            let cb: IMFAsyncCallback = Listener { source: source.clone(), inbox: inbox.clone() }.into();
            source.BeginGetEvent(&cb, None)?;
        }
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        let mut e = Encoder {
            name,
            hardware: is_async,
            params: codec::ParamSets::new(kind),
            wake,
            mft,
            _manager: manager,
            drained: false,
            input_id: i[0],
            output_id: o[0],
            inbox,
            credits: 0,
            pending: VecDeque::new(),
            own_sample,
            frame_len: TICKS_PER_SEC / fps as i64,
        };
        e.read_header();
        Ok(e)
    }

    /// SPS/PPS podane poza strumieniem (część koderów nie powtarza ich w obrazie).
    unsafe fn read_header(&mut self) {
        let Ok(t) = self.mft.GetOutputCurrentType(self.output_id) else { return };
        let Ok(n) = t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) else { return };
        let mut b = vec![0u8; n as usize];
        if t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut b, None).is_ok() {
            // Dla AV1 bywa tu gotowy opis z MP4: cztery bajty i dopiero nagłówek.
            let b = if self.params.codec == Codec::Av1 && b.first() == Some(&0x81) { b.get(4..).unwrap_or(&[]) } else { &b[..] };
            codec::to_sample(b, &mut self.params);
        }
    }

    /// Zwraca `false`, gdy koder nie nadąża i klatkę trzeba pominąć.
    pub fn submit(&mut self, buf: &IMFMediaBuffer, pts: i64, out: &mut Vec<Encoded>) -> Result<bool> {
        if self.pending.len() >= 4 {
            return Ok(false);
        }
        unsafe {
            let s = MFCreateSample()?;
            s.AddBuffer(buf)?;
            s.SetSampleTime(pts)?;
            s.SetSampleDuration(self.frame_len)?;
            if self.hardware {
                self.pending.push_back(s);
                self.feed()?;
            } else {
                self.mft.ProcessInput(self.input_id, &s, 0).context("encoder: input")?;
                while self.pull(out)? {}
            }
        }
        Ok(true)
    }

    /// Klatka NV12 z pamięci; czeka, aż koder ją przyjmie.
    pub fn submit_wait(&mut self, nv12: &[u8], pts: i64, out: &mut Vec<Encoded>) -> Result<()> {
        let b = unsafe {
            let b = MFCreateMemoryBuffer(nv12.len() as u32)?;
            let mut p = std::ptr::null_mut();
            b.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), p, nv12.len());
            b.Unlock()?;
            b.SetCurrentLength(nv12.len() as u32)?;
            b
        };
        let since = std::time::Instant::now();
        self.pump(out)?;
        while !self.submit(&b, pts, out)? {
            self.wake.wait(50);
            self.pump(out)?;
            if since.elapsed().as_secs() > 10 {
                bail!("the encoder stopped accepting frames");
            }
        }
        Ok(())
    }

    /// Wypycha klatki, które koder jeszcze trzyma.
    pub fn finish(&mut self, out: &mut Vec<Encoded>) -> Result<()> {
        let since = std::time::Instant::now();
        while !self.pending.is_empty() && since.elapsed().as_secs() < 10 {
            self.wake.wait(50);
            self.pump(out)?;
        }
        unsafe { self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0).context("encoder: end")? };
        if !self.hardware {
            unsafe { while self.pull(out)? {} }
            return Ok(());
        }
        while !self.drained && since.elapsed().as_secs() < 10 {
            self.wake.wait(50);
            self.pump(out)?;
        }
        Ok(())
    }

    unsafe fn feed(&mut self) -> Result<()> {
        while self.credits > 0 {
            let Some(s) = self.pending.pop_front() else { break };
            self.mft.ProcessInput(self.input_id, &s, 0).context("encoder: input")?;
            self.credits -= 1;
        }
        Ok(())
    }

    /// Obsługuje zgłoszenia kodera (wywoływać po sygnale `wake`).
    pub fn pump(&mut self, out: &mut Vec<Encoded>) -> Result<()> {
        loop {
            let note = self.inbox.notes.lock().unwrap().pop_front();
            unsafe {
                match note {
                    None => return self.feed(),
                    Some(Note::NeedInput) => self.credits += 1,
                    Some(Note::HaveOutput) => {
                        self.pull(out)?;
                    }
                    Some(Note::Drained) => self.drained = true,
                    Some(Note::Failed(e)) => return Err(anyhow!(e)).context("the encoder stopped"),
                }
            }
        }
    }

    unsafe fn pull(&mut self, out: &mut Vec<Encoded>) -> Result<bool> {
        if let Some(s) = &self.own_sample {
            s.GetBufferByIndex(0)?.SetCurrentLength(0)?;
        }
        let mut b = [MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: self.output_id,
            pSample: ManuallyDrop::new(self.own_sample.clone()),
            dwStatus: 0,
            pEvents: ManuallyDrop::new(None),
        }];
        let mut status = 0;
        let r = self.mft.ProcessOutput(0, &mut b, &mut status);
        let [b] = b;
        let sample = ManuallyDrop::into_inner(b.pSample);
        drop(ManuallyDrop::into_inner(b.pEvents));
        match r {
            Ok(()) => {}
            Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(false),
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                let t = self.mft.GetOutputAvailableType(self.output_id, 0)?;
                self.mft.SetOutputType(self.output_id, &t, 0)?;
                self.read_header();
                // Koder asynchroniczny zgłosi gotowe dane jeszcze raz.
                return Ok(!self.hardware);
            }
            Err(e) => return Err(e).context("encoder: output"),
        }
        let sample = sample.context("the encoder returned no data")?;
        let pts = sample.GetSampleTime()?;
        let buf = sample.ConvertToContiguousBuffer()?;
        let (mut p, mut n) = (std::ptr::null_mut(), 0);
        buf.Lock(&mut p, None, Some(&mut n))?;
        let unit = codec::to_sample(std::slice::from_raw_parts(p, n as usize), &mut self.params);
        buf.Unlock()?;
        if !self.params.complete() {
            self.read_header();
        }
        out.extend(unit.map(|unit| Encoded { pts, unit }));
        Ok(true)
    }
}

unsafe fn friendly_name(a: &IMFActivate) -> String {
    let (mut p, mut n) = (windows::core::PWSTR::null(), 0);
    if a.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut p, &mut n).is_err() || p.is_null() {
        return "unnamed".into();
    }
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as _));
    s
}
