//! Obraz monitora przez DXGI Desktop Duplication. Klatka nie opuszcza karty graficznej:
//! GPU video processor skaluje ją, dokleja kursor i zamienia na NV12 dla kodera.
use super::{hdr, log};
use crate::config::output_size;
use anyhow::{anyhow, bail, Context, Result};
use std::mem::ManuallyDrop;
use windows::{
    core::Interface,
    Win32::{
        Foundation::{HMODULE, LUID, RECT},
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Gdi::HMONITOR,
        },
        Media::MediaFoundation::{IMF2DBuffer, IMFMediaBuffer, MFCreateDXGISurfaceBuffer},
    },
};

#[derive(Clone, Copy, Debug)]
pub enum Target {
    Index(u32),
    /// Uchwyt HMONITOR monitora, na którym jest gra.
    Monitor(isize),
}

const POOL: usize = 12;

struct Slot {
    view: ID3D11VideoProcessorOutputView,
    buffer: IMFMediaBuffer,
}

struct Processor {
    en: ID3D11VideoProcessorEnumerator,
    vp: ID3D11VideoProcessor,
    size: (u32, u32),
    streams: u32,
}

#[derive(Default)]
struct Cursor {
    visible: bool,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    tex: Option<ID3D11Texture2D>,
    raw: Vec<u8>,
}

pub struct Capture {
    pub device: ID3D11Device,
    pub luid: LUID,
    pub adapter: String,
    pub out: (u32, u32),
    fps: u32,
    ctx: ID3D11DeviceContext,
    vdev: ID3D11VideoDevice,
    vctx: ID3D11VideoContext,
    output: IDXGIOutput1,
    dup: Option<IDXGIOutputDuplication>,
    proc_: Option<Processor>,
    copy: Option<ID3D11Texture2D>,
    /// Przeliczanie obrazu HDR; powstaje przy pierwszej takiej klatce.
    tone: Option<hdr::ToneMap>,
    light: crate::hdr::Light,
    need_copy: bool,
    slots: Vec<Slot>,
    current: Option<usize>,
    cursor: Cursor,
    draw_cursor: bool,
    retry_at: i64,
    /// Klatki pokazane na ekranie od startu.
    pub presents: u32,
    /// Zrzut ekranu do zrobienia z najbliższej klatki (od kiedy czeka).
    shot: Option<i64>,
    pub shot_done: Option<Shot>,
}

/// Surowa klatka BGRA.
pub struct Shot {
    pub w: usize,
    pub h: usize,
    pub bgra: Vec<u8>,
}

fn find_output(target: Target) -> Result<(IDXGIAdapter1, IDXGIOutput1)> {
    unsafe {
        let f: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut all = Vec::new();
        for a in (0..).map_while(|i| f.EnumAdapters1(i).ok()) {
            for o in (0..).map_while(|i| a.EnumOutputs(i).ok()) {
                let d = o.GetDesc()?;
                if d.AttachedToDesktop.as_bool() {
                    // Główny monitor zawsze zaczyna się w punkcie (0,0).
                    let primary = d.DesktopCoordinates.left == 0 && d.DesktopCoordinates.top == 0;
                    all.push((!primary, d.Monitor, a.clone(), o.cast()?));
                }
            }
        }
        all.sort_by_key(|x| x.0);
        let pick = match target {
            Target::Index(i) => i as usize,
            Target::Monitor(m) => all.iter().position(|x| x.1 == HMONITOR(m as _)).unwrap_or(0),
        };
        let n = all.len();
        let (_, _, a, o) =
            all.into_iter().nth(pick).ok_or_else(|| anyhow!("no monitor {pick} (found: {n})"))?;
        Ok((a, o))
    }
}

/// Od głównego, dalej w kolejności systemu (tak samo jak `Target::Index`).
pub fn monitors() -> Vec<String> {
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return vec![] };
        let mut v = Vec::new();
        for a in (0..).map_while(|i| f.EnumAdapters1(i).ok()) {
            for d in (0..).map_while(|i| a.EnumOutputs(i).ok()).filter_map(|o| o.GetDesc().ok()) {
                let r = d.DesktopCoordinates;
                if d.AttachedToDesktop.as_bool() {
                    v.push((r.left != 0 || r.top != 0, r.right - r.left, r.bottom - r.top));
                }
            }
        }
        v.sort_by_key(|m| m.0);
        v.iter().enumerate().map(|(i, m)| format!("{}: {}x{}{}", i + 1, m.1, m.2, if m.0 { String::new() } else { format!(" {}", crate::i18n::t("(main)")) })).collect()
    }
}

impl Capture {
    pub fn new(target: Target, max_h: u32, fps: u32, draw_cursor: bool) -> Result<Capture> {
        unsafe {
            let (adapter, output) = find_output(target)?;
            let desc = adapter.GetDesc1()?;
            let name = String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_string();
            let (mut device, mut ctx) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )
            .with_context(|| format!("D3D11 on {name}"))?;
            let (device, ctx) = (device.context("D3D11")?, ctx.context("D3D11")?);
            // Koder pracuje na tym samym urządzeniu z własnych wątków.
            let _ = ctx.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            // Gdy gra zajmuje 100% GPU, nasze drobne kopie mają wejść przed nią. Bywa odrzucane, trudno.
            let _ = device.cast::<IDXGIDevice>()?.SetGPUThreadPriority(7);
            let r = output.GetDesc()?.DesktopCoordinates;
            let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
            let mut c = Capture {
                vdev: device.cast().context("graphics card has no D3D11 video support")?,
                vctx: ctx.cast()?,
                luid: desc.AdapterLuid,
                adapter: name,
                out: output_size(w, h, max_h),
                fps,
                device,
                ctx,
                output,
                dup: None,
                proc_: None,
                copy: None,
                tone: None,
                light: Default::default(),
                need_copy: false,
                slots: vec![],
                current: None,
                cursor: Cursor::default(),
                draw_cursor,
                retry_at: 0,
                presents: 0,
                shot: None,
                shot_done: None,
            };
            // Pierwsza próba od razu, żeby stałe problemy (np. zdalny pulpit) wyszły przy starcie.
            match c.duplicate() {
                Err(e) if e.code() == DXGI_ERROR_UNSUPPORTED || e.code().0 == 0x80004001u32 as i32 => {
                    bail!("{}", crate::i18n::tf("Windows won't allow capturing this monitor ({0}). On a laptop with two graphics cards: Windows Settings > System > Display > Graphics, add outsave.exe and choose Power saving", &[e.to_string()]))
                }
                _ => {}
            }
            Ok(c)
        }
    }

    unsafe fn duplicate(&mut self) -> windows::core::Result<()> {
        self.dup = None;
        // Zwykłe podłączenie oddaje obraz HDR już spłaszczony, ze złą jasnością. Prosimy o pełny i przeliczamy go sami.
        let light = hdr::monitor(&self.output);
        let full = light.and_then(|l| {
            let o: IDXGIOutput5 = self.output.cast().ok()?;
            let d = o.DuplicateOutput1(&self.device, 0, &[DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_B8G8R8A8_UNORM]);
            if let Err(e) = &d {
                log(&format!("HDR capture: {e}; colors may look washed out"));
            }
            if l != self.light {
                log(&format!("HDR monitor: white {:.0} nits, peak {:.0} nits", l.white * 80.0, l.peak * 80.0));
                self.light = l;
            }
            d.ok()
        });
        let d = match full {
            Some(d) => d,
            None => self.output.DuplicateOutput(&self.device)?,
        };
        self.dup = Some(d);
        Ok(())
    }

    /// Pobiera najświeższą klatkę (bez czekania) i zwraca bufor NV12 do zakodowania.
    /// Gdy nic się nie zmieniło, oddaje poprzedni. `None`: nie ma jeszcze czego nagrać.
    pub fn request_shot(&mut self, now: i64) {
        self.shot = Some(now);
    }

    unsafe fn take_shot(&self, src: &ID3D11Texture2D, w: u32, h: u32, format: DXGI_FORMAT) -> Result<Shot> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut t = None;
        self.device.CreateTexture2D(&desc, None, Some(&mut t))?;
        let t = t.context("staging texture")?;
        self.ctx.CopyResource(&t, src);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        self.ctx.Map(&t, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        let (w, h) = (w as usize, h as usize);
        let mut bgra = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            bgra.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w * 4));
        }
        self.ctx.Unmap(&t, 0);
        Ok(Shot { w, h, bgra })
    }

    pub fn grab(&mut self, now: i64) -> Result<Option<IMFMediaBuffer>> {
        unsafe {
            // Nieruchomy ekran nie daje nowych klatek; nowe podłączenie zawsze oddaje aktualny obraz.
            if self.shot.is_some_and(|t| now - t > crate::TICKS_PER_SEC / 3) {
                self.shot = Some(now);
                self.dup = None;
                self.retry_at = 0;
            }
            if self.dup.is_none() && now >= self.retry_at {
                // Przełączanie trybu ekranu, ekran UAC, Alt+Tab z pełnego ekranu: próbujemy co 100 ms.
                self.retry_at = now + crate::TICKS_PER_SEC / 10;
                match self.duplicate() {
                    Err(e) if e.code() == DXGI_ERROR_DEVICE_REMOVED || e.code() == DXGI_ERROR_DEVICE_RESET => {
                        return Err(e).context("the graphics driver restarted")
                    }
                    _ => {}
                }
            }
            if let Some(dup) = self.dup.clone() {
                let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut res = None;
                match dup.AcquireNextFrame(0, &mut info, &mut res) {
                    Ok(()) => {
                        let r = self.on_frame(&dup, &info, res);
                        let _ = dup.ReleaseFrame();
                        r?;
                    }
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
                    Err(e) => {
                        if e.code() != DXGI_ERROR_ACCESS_LOST {
                            log(&format!("capture interrupted: {e}"));
                        }
                        self.dup = None;
                    }
                }
            }
            Ok(self.current.map(|i| self.slots[i].buffer.clone()))
        }
    }

    unsafe fn on_frame(
        &mut self,
        dup: &IDXGIOutputDuplication,
        info: &DXGI_OUTDUPL_FRAME_INFO,
        res: Option<IDXGIResource>,
    ) -> Result<()> {
        if self.draw_cursor {
            self.update_cursor(dup, info)?;
        }
        self.presents = self.presents.wrapping_add(if info.LastPresentTime != 0 { info.AccumulatedFrames } else { 0 });
        if self.current.is_none() && info.LastPresentTime == 0 {
            return Ok(()); // tuż po starcie system potrafi oddać pustą klatkę
        }
        let Some(res) = res else { return Ok(()) };
        let mut src: ID3D11Texture2D = res.cast()?;
        let mut d = D3D11_TEXTURE2D_DESC::default();
        src.GetDesc(&mut d);
        if d.Format == DXGI_FORMAT_R16G16B16A16_FLOAT {
            if self.tone.is_none() {
                self.tone = Some(hdr::ToneMap::new(&self.device).context("HDR conversion")?);
            }
            src = self.tone.as_mut().unwrap().apply(&self.device, &self.ctx, &src, (d.Width, d.Height), &self.light).context("HDR conversion")?;
            d.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        }
        if self.shot.is_some() && info.LastPresentTime != 0 {
            self.shot = None;
            match self.take_shot(&src, d.Width, d.Height, d.Format) {
                Ok(s) => self.shot_done = Some(s),
                Err(e) => log(&format!("screenshot: {e:#}")),
            }
        }
        if self.proc_.as_ref().is_none_or(|p| p.size != (d.Width, d.Height)) {
            self.proc_ = Some(self.make_processor(d.Width, d.Height)?);
            self.copy = None;
        }
        let Some(slot) = self.free_slot()? else { return Ok(()) };

        let mut view = if self.need_copy { None } else { self.input_view(&src).ok() };
        if view.is_none() {
            // Niektóre sterowniki nie przyjmują tekstury pulpitu wprost.
            self.need_copy = true;
            if self.copy.is_none() {
                self.copy = Some(self.texture(d.Width, d.Height, d.Format, D3D11_BIND_RENDER_TARGET.0 as u32, None)?);
            }
            let c = self.copy.clone().unwrap();
            self.ctx.CopyResource(&c, &src);
            src = c;
            view = Some(self.input_view(&src)?);
        }
        let view = view.unwrap();
        let cur = self.place_cursor(d.Width as i32, d.Height as i32);
        let with_cursor = cur.is_some();
        if let Err(e) = self.blit(slot, view.clone(), cur) {
            if !with_cursor {
                return Err(e).context("GPU image conversion");
            }
            log(&format!("driver can't draw the cursor ({e}), recording without it"));
            self.draw_cursor = false;
            self.blit(slot, view, None).context("GPU image conversion")?;
        }
        self.current = Some(slot);
        Ok(())
    }

    unsafe fn blit(
        &self,
        slot: usize,
        view: ID3D11VideoProcessorInputView,
        cursor: Option<ID3D11VideoProcessorInputView>,
    ) -> windows::core::Result<()> {
        let p = self.proc_.as_ref().unwrap();
        let stream = |v| D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(Some(v)),
            ..Default::default()
        };
        let mut s = vec![stream(view)];
        s.extend(cursor.map(stream));
        let r = self.vctx.VideoProcessorBlt(&p.vp, &self.slots[slot].view, 0, &s);
        for x in &mut s {
            ManuallyDrop::drop(&mut x.pInputSurface);
        }
        r
    }

    unsafe fn make_processor(&self, w: u32, h: u32) -> Result<Processor> {
        let rate = DXGI_RATIONAL { Numerator: self.fps, Denominator: 1 };
        let (ow, oh) = self.out;
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: w,
            InputHeight: h,
            OutputFrameRate: rate,
            OutputWidth: ow,
            OutputHeight: oh,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let en = self.vdev.CreateVideoProcessorEnumerator(&desc).context("GPU video processor")?;
        let mut caps = D3D11_VIDEO_PROCESSOR_CAPS::default();
        en.GetVideoProcessorCaps(&mut caps)?;
        let streams = caps.MaxInputStreams;
        let vp = self.vdev.CreateVideoProcessor(&en, 0)?;
        let v = &self.vctx;
        // Gdy gra zmieni proporcje w trakcie, dokładamy czarne pasy zamiast rozciągać.
        let k = (ow as f64 / w as f64).min(oh as f64 / h as f64);
        let (dw, dh) = ((w as f64 * k).round() as i32, (h as f64 * k).round() as i32);
        let (dx, dy) = ((ow as i32 - dw) / 2, (oh as i32 - dh) / 2);
        let dst = if dx <= 2 && dy <= 2 {
            RECT { left: 0, top: 0, right: ow as i32, bottom: oh as i32 }
        } else {
            RECT { left: dx, top: dy, right: dx + dw, bottom: dy + dh }
        };
        let src = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
        v.VideoProcessorSetStreamSourceRect(&vp, 0, true, Some(&src));
        v.VideoProcessorSetStreamDestRect(&vp, 0, true, Some(&dst));
        for s in 0..streams.min(2) {
            v.VideoProcessorSetStreamFrameFormat(&vp, s, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            // Bez "ulepszaczy" obrazu ze sterownika.
            v.VideoProcessorSetStreamAutoProcessingMode(&vp, s, false);
        }
        // Wejście: pełny zakres RGB; wyjście: BT.709 w zakresie telewizyjnym (tak opisany jest plik MP4).
        match v.cast::<ID3D11VideoContext1>() {
            Ok(v1) => {
                for s in 0..streams.min(2) {
                    v1.VideoProcessorSetStreamColorSpace1(&vp, s, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
                }
                v1.VideoProcessorSetOutputColorSpace1(&vp, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            }
            Err(_) => {
                // Bitfield: YCbCr_Matrix (bit 2) = BT.709, Nominal_Range (bity 4-5) = 16-235.
                let cs = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 1 << 2 | 1 << 4 };
                v.VideoProcessorSetOutputColorSpace(&vp, &cs);
            }
        }
        log(&format!("video: {w}x{h} -> {ow}x{oh}, processor streams: {streams}"));
        Ok(Processor { en, vp, size: (w, h), streams })
    }

    unsafe fn texture(
        &self,
        w: u32,
        h: u32,
        format: DXGI_FORMAT,
        bind: u32,
        data: Option<&[u8]>,
    ) -> windows::core::Result<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: bind,
            ..Default::default()
        };
        let init = data.map(|d| D3D11_SUBRESOURCE_DATA { pSysMem: d.as_ptr() as _, SysMemPitch: w * 4, SysMemSlicePitch: 0 });
        let mut t = None;
        self.device.CreateTexture2D(&desc, init.as_ref().map(|x| x as *const _), Some(&mut t))?;
        t.ok_or_else(windows::core::Error::empty)
    }

    unsafe fn input_view(&self, t: &ID3D11Texture2D) -> windows::core::Result<ID3D11VideoProcessorInputView> {
        let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 } },
        };
        let mut v = None;
        self.vdev.CreateVideoProcessorInputView(t, &self.proc_.as_ref().unwrap().en, &desc, Some(&mut v))?;
        v.ok_or_else(windows::core::Error::empty)
    }

    /// Tekstura, której nie trzyma już koder. Koder trzyma próbkę, próbka trzyma bufor,
    /// więc licznik referencji bufora mówi, czy można po nim pisać.
    unsafe fn free_slot(&mut self) -> Result<Option<usize>> {
        for i in 0..self.slots.len() {
            if Some(i) != self.current && refs(&self.slots[i].buffer) == 1 {
                return Ok(Some(i));
            }
        }
        if self.slots.len() >= POOL {
            return Ok(None);
        }
        let (w, h) = self.out;
        let rt = D3D11_BIND_RENDER_TARGET.0 as u32;
        let tex = self
            .texture(w, h, DXGI_FORMAT_NV12, rt | D3D11_BIND_VIDEO_ENCODER.0 as u32, None)
            .or_else(|_| self.texture(w, h, DXGI_FORMAT_NV12, rt, None))
            .context("NV12 texture")?;
        let desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        let mut view = None;
        self.vdev.CreateVideoProcessorOutputView(&tex, &self.proc_.as_ref().unwrap().en, &desc, Some(&mut view))?;
        let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &tex, 0, false)?;
        let len = buffer.cast::<IMF2DBuffer>()?.GetContiguousLength()?;
        buffer.SetCurrentLength(len)?;
        self.slots.push(Slot { view: view.context("NV12 view")?, buffer });
        Ok(Some(self.slots.len() - 1))
    }

    unsafe fn update_cursor(&mut self, dup: &IDXGIOutputDuplication, info: &DXGI_OUTDUPL_FRAME_INFO) -> Result<()> {
        if info.LastMouseUpdateTime != 0 {
            self.cursor.visible = info.PointerPosition.Visible.as_bool();
            self.cursor.x = info.PointerPosition.Position.x;
            self.cursor.y = info.PointerPosition.Position.y;
        }
        if info.PointerShapeBufferSize == 0 {
            return Ok(());
        }
        let n = info.PointerShapeBufferSize;
        self.cursor.raw.resize(n as usize, 0);
        let mut need = 0;
        let mut s = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
        if dup.GetFramePointerShape(n, self.cursor.raw.as_mut_ptr() as _, &mut need, &mut s).is_err() {
            return Ok(());
        }
        let mono = s.Type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32;
        let masked = s.Type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 as u32;
        let (w, h) = (s.Width, if mono { s.Height / 2 } else { s.Height });
        if let Some(px) = cursor_pixels(&self.cursor.raw, w as usize, h as usize, s.Pitch as usize, mono, masked) {
            let bind = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
            self.cursor.tex = self.texture(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, bind, Some(&px)).ok();
            (self.cursor.w, self.cursor.h) = (w as i32, h as i32);
        }
        Ok(())
    }

    /// Ustawia prostokąty kursora (przycięte do ekranu) i zwraca jego obraz.
    unsafe fn place_cursor(&self, w: i32, h: i32) -> Option<ID3D11VideoProcessorInputView> {
        let (c, p) = (&self.cursor, self.proc_.as_ref()?);
        if !self.draw_cursor || !c.visible || p.streams < 2 {
            return None;
        }
        let (l, t) = (c.x.max(0), c.y.max(0));
        let (r, b) = ((c.x + c.w).min(w), (c.y + c.h).min(h));
        let (ow, oh) = (self.out.0 as i32, self.out.1 as i32);
        let sx = |v: i32| (v as i64 * ow as i64 / w as i64) as i32;
        let sy = |v: i32| (v as i64 * oh as i64 / h as i64) as i32;
        let dst = RECT { left: sx(l), top: sy(t), right: sx(r), bottom: sy(b) };
        if r <= l || b <= t || dst.right <= dst.left || dst.bottom <= dst.top {
            return None;
        }
        let src = RECT { left: l - c.x, top: t - c.y, right: r - c.x, bottom: b - c.y };
        let view = self.input_view(c.tex.as_ref()?).ok()?;
        self.vctx.VideoProcessorSetStreamSourceRect(&p.vp, 1, true, Some(&src));
        self.vctx.VideoProcessorSetStreamDestRect(&p.vp, 1, true, Some(&dst));
        self.vctx.VideoProcessorSetStreamAlpha(&p.vp, 1, true, 1.0);
        Some(view)
    }
}

fn refs(b: &IMFMediaBuffer) -> u32 {
    let u: windows::core::IUnknown = b.clone().into();
    let raw = u.as_raw();
    unsafe {
        let vt = Interface::vtable(&u);
        (vt.AddRef)(raw);
        // Po naszym Release zostaje: właściciel (slot) + `u` + ewentualnie koder.
        (vt.Release)(raw) - 1
    }
}

/// Trzy formaty kursora Windows -> BGRA z przezroczystością.
fn cursor_pixels(raw: &[u8], w: usize, h: usize, pitch: usize, mono: bool, masked: bool) -> Option<Vec<u8>> {
    let rows = if mono { h * 2 } else { h };
    let row = if mono { w.div_ceil(8) } else { w * 4 };
    if w == 0 || h == 0 || pitch < row || raw.len() < pitch * rows {
        return None;
    }
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let out = &mut px[(y * w + x) * 4..][..4];
            if mono {
                let bit = |row: usize| raw[row * pitch + x / 8] >> (7 - x % 8) & 1 == 1;
                out.copy_from_slice(match (bit(y), bit(y + h)) {
                    (false, false) => &[0, 0, 0, 255],
                    (false, true) => &[255, 255, 255, 255],
                    (true, false) => &[0, 0, 0, 0],
                    // "Odwróć kolor tła" (np. kursor tekstowy): przybliżamy szarością.
                    (true, true) => &[128, 128, 128, 255],
                });
            } else {
                let p = &raw[y * pitch + x * 4..][..4];
                out.copy_from_slice(p);
                if masked {
                    let transparent = p[3] != 0 && p[..3] == [0, 0, 0];
                    out[3] = if transparent { 0 } else { 255 };
                }
            }
        }
    }
    Some(px)
}
