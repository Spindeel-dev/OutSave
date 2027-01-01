//! Połączenia z internetem przez WinHTTP; szyfrowanie i certyfikaty sprawdza Windows.
use super::wide;
use anyhow::{bail, ensure, Context, Result};
use std::{ffi::c_void, io::Read};
use windows::{core::PCWSTR, Win32::Networking::WinHttp::*};

struct Handle(*mut c_void);
impl Handle {
    fn new(h: *mut c_void) -> Result<Handle> {
        if h.is_null() {
            return Err(windows::core::Error::from_thread().into());
        }
        Ok(Handle(h))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// Dane do wysłania, czytane po kawałku, żeby duży klip nie zajmował pamięci.
pub struct Upload<'a> {
    pub kind: String,
    pub length: u64,
    pub data: Box<dyn Read + 'a>,
    /// Wysłana część; `false` przerywa.
    pub progress: &'a (dyn Fn(f32) -> bool + Sync),
}
pub struct Answer {
    pub status: u32,
    pub body: Vec<u8>,
}

/// Błędy nie zawierają adresu: adres webhooka jest tajny.
pub fn request(method: &str, url: &str, up: Option<Upload>, most: u64) -> Result<Answer> {
    let (scheme, rest) = url.split_once("://").context("address")?;
    let (host, path) = rest.split_once('/').context("address")?;
    let secure = scheme == "https";
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h, p.parse()?),
        None => (host, if secure { 443 } else { 80 }),
    };
    let (agent, host, path, method) = (wide(&format!("OutSave/{}", env!("CARGO_PKG_VERSION"))), wide(host), wide(&format!("/{path}")), wide(method));
    unsafe {
        let s = Handle::new(WinHttpOpen(PCWSTR(agent.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        // Po wysłaniu klipu Discord odpowiada dopiero, gdy go przetworzy.
        WinHttpSetTimeouts(s.0, 15_000, 15_000, 60_000, if up.is_some() { 120_000 } else { 30_000 })?;
        let c = Handle::new(WinHttpConnect(s.0, PCWSTR(host.as_ptr()), port, 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        // Przekierowania z https na http WinHTTP domyślnie odrzuca.
        let r = Handle::new(WinHttpOpenRequest(c.0, PCWSTR(method.as_ptr()), PCWSTR(path.as_ptr()), None, None, std::ptr::null(), flags))?;
        match up {
            None => WinHttpSendRequest(r.0, None, None, 0, 0, 0)?,
            Some(mut u) => {
                ensure!(u.length < u32::MAX as u64, "file too big");
                let head: Vec<u16> = format!("Content-Type: {}\r\n", u.kind).encode_utf16().collect();
                WinHttpSendRequest(r.0, Some(&head), None, 0, u.length as u32, 0)?;
                let mut b = vec![0u8; 1 << 16];
                let mut sent = 0u64;
                loop {
                    let n = u.data.read(&mut b)?;
                    if n == 0 {
                        break;
                    }
                    let (mut at, mut w) = (0, 0);
                    while at < n {
                        WinHttpWriteData(r.0, Some(b[at..].as_ptr() as _), (n - at) as u32, &mut w)?;
                        ensure!(w > 0, "connection closed");
                        at += w as usize;
                    }
                    sent += n as u64;
                    if !(u.progress)(sent as f32 / u.length as f32) {
                        bail!("cancelled");
                    }
                }
                ensure!(sent == u.length, "the file changed");
            }
        }
        WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
        let (mut status, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut status as *mut _ as _), &mut n, std::ptr::null_mut())?;
        let mut body = Vec::new();
        let mut b = vec![0u8; 1 << 16];
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, b.as_mut_ptr() as _, b.len() as u32, &mut n)?;
            if n == 0 {
                return Ok(Answer { status, body });
            }
            body.extend_from_slice(&b[..n as usize]);
            ensure!(body.len() as u64 <= most, "answer too big");
        }
    }
}
