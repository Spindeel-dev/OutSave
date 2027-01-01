//! Przeliczanie klatek HDR na karcie graficznej: jeden trójkąt na cały ekran i krótki program z `crate::hdr`.
use crate::hdr::{Light, KNEE};
use anyhow::{bail, Context, Result};
use std::ffi::c_void;
use windows::{
    core::{s, Interface, PCSTR},
    Win32::{
        Devices::Display::*,
        Foundation::ERROR_SUCCESS,
        Graphics::{
            Direct3D::{Fxc::D3DCompile, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST},
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
};

/// Jasności monitora, jeśli ma teraz włączony HDR.
pub fn monitor(o: &IDXGIOutput1) -> Option<Light> {
    unsafe {
        let d = o.GetDesc().ok()?;
        // Stary obiekt pamięta stan sprzed przełączenia HDR, więc pytamy od nowa.
        let f: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let d = (0..)
            .map_while(|i| f.EnumAdapters1(i).ok())
            .flat_map(|a| (0..).map_while(move |i| a.EnumOutputs(i).ok()))
            .filter_map(|o| o.cast::<IDXGIOutput6>().ok()?.GetDesc1().ok())
            .find(|x| x.Monitor == d.Monitor)?;
        if d.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
            return None;
        }
        let white = white(&d.DeviceName).unwrap_or(Light::default().white);
        let peak = if d.MaxLuminance > 100.0 { d.MaxLuminance / 80.0 } else { Light::default().peak };
        Some(Light { white, peak })
    }
}

/// Jasność zwykłej bieli z ustawień Windows dla ekranu o danej nazwie.
unsafe fn white(name: &[u16; 32]) -> Option<f32> {
    let (mut np, mut nm) = (0, 0);
    if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS {
        return None;
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
    if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None) != ERROR_SUCCESS {
        return None;
    }
    paths.iter().take(np as usize).find_map(|p| {
        let mut n = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        n.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size: size_of_val(&n) as u32, adapterId: p.sourceInfo.adapterId, id: p.sourceInfo.id };
        if DisplayConfigGetDeviceInfo(&mut n.header) != 0 || n.viewGdiDeviceName != *name {
            return None;
        }
        let mut w = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
        w.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, size: size_of_val(&w) as u32, adapterId: p.targetInfo.adapterId, id: p.targetInfo.id };
        (DisplayConfigGetDeviceInfo(&mut w.header) == 0 && w.SDRWhiteLevel >= 500).then(|| w.SDRWhiteLevel as f32 / 1000.0)
    })
}

const CODE: &str = r"
cbuffer Light : register(b0) { float white; float range; float knee; float unused; };
Texture2D<float4> screen : register(t0);

float4 corner(uint i : SV_VertexID) : SV_Position {
    return float4(i == 1 ? 3.0 : -1.0, i == 2 ? -3.0 : 1.0, 0.0, 1.0);
}

float4 pixel(float4 at : SV_Position) : SV_Target {
    float3 c = max(screen.Load(int3(at.xy, 0)).rgb / white, 0.0);
    float m = max(max(c.r, c.g), max(c.b, 1e-6));
    float t = (m - knee) / (1.0 - knee);
    float top = (range - knee) / (1.0 - knee);
    float high = min(knee + (1.0 - knee) * t * (1.0 + t / (top * top)) / (1.0 + t), 1.0);
    c = min(c * ((m <= knee ? m : high) / m), 1.0);
    float3 low = c * 12.92;
    float3 rest = 1.055 * pow(max(c, 1e-6), 1.0 / 2.4) - 0.055;
    return float4(c.r <= 0.0031308 ? low.r : rest.r, c.g <= 0.0031308 ? low.g : rest.g, c.b <= 0.0031308 ? low.b : rest.b, 1.0);
}
";

pub struct ToneMap {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    numbers: ID3D11Buffer,
    sent: Option<Light>,
    out: Option<((u32, u32), ID3D11Texture2D, ID3D11RenderTargetView)>,
}

unsafe fn compile(entry: PCSTR, kind: PCSTR) -> Result<Vec<u8>> {
    let (mut code, mut error) = (None, None);
    let r = D3DCompile(CODE.as_ptr() as *const c_void, CODE.len(), None, None, None, entry, kind, 0, 0, &mut code, Some(&mut error));
    if let Err(e) = r {
        let text = error.map(|b| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize())).to_string());
        bail!("{e}: {}", text.unwrap_or_default());
    }
    let b = code.context("shader")?;
    Ok(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec())
}

impl ToneMap {
    pub fn new(dev: &ID3D11Device) -> Result<ToneMap> {
        unsafe {
            let (mut vs, mut ps, mut numbers) = (None, None, None);
            dev.CreateVertexShader(&compile(s!("corner"), s!("vs_5_0"))?, None, Some(&mut vs))?;
            dev.CreatePixelShader(&compile(s!("pixel"), s!("ps_5_0"))?, None, Some(&mut ps))?;
            let desc = D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            dev.CreateBuffer(&desc, None, Some(&mut numbers))?;
            Ok(ToneMap { vs: vs.context("shader")?, ps: ps.context("shader")?, numbers: numbers.context("buffer")?, sent: None, out: None })
        }
    }

    /// Zwraca klatkę BGRA tej samej wielkości; ta sama tekstura służy kolejnym klatkom.
    pub fn apply(&mut self, dev: &ID3D11Device, ctx: &ID3D11DeviceContext, src: &ID3D11Texture2D, size: (u32, u32), l: &Light) -> Result<ID3D11Texture2D> {
        unsafe {
            if self.out.as_ref().is_none_or(|o| o.0 != size) {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: size.0,
                    Height: size.1,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                    ..Default::default()
                };
                let (mut t, mut v) = (None, None);
                dev.CreateTexture2D(&desc, None, Some(&mut t))?;
                let t: ID3D11Texture2D = t.context("texture")?;
                dev.CreateRenderTargetView(&t, None, Some(&mut v))?;
                self.out = Some((size, t, v.context("texture")?));
            }
            if self.sent != Some(*l) {
                let n = [l.white.max(0.1), l.range(), KNEE, 0.0f32];
                ctx.UpdateSubresource(&self.numbers, 0, None, n.as_ptr() as _, 0, 0);
                self.sent = Some(*l);
            }
            let (_, tex, view) = self.out.as_ref().unwrap();
            let mut from = None;
            dev.CreateShaderResourceView(src, None, Some(&mut from))?;
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.IASetInputLayout(None);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(&self.ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.numbers.clone())]));
            ctx.PSSetShaderResources(0, Some(&[from]));
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: size.0 as f32, Height: size.1 as f32, MaxDepth: 1.0, ..Default::default() }]));
            ctx.OMSetRenderTargets(Some(&[Some(view.clone())]), None);
            ctx.Draw(3, 0);
            // Puszczamy klatkę pulpitu i wynik, zanim sięgnie po nie ktoś inny.
            ctx.OMSetRenderTargets(None, None);
            ctx.PSSetShaderResources(0, Some(&[None]));
            Ok(tex.clone())
        }
    }
}
