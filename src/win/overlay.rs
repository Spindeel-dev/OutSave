//! Powiadomienia i mały stan w rogu ekranu gry. Zwykłe okno zawsze na wierzchu, bez wstrzykiwania
//! się do gry, ukryte przed przechwytywaniem, więc nie ma go na klipach.
use crate::{config::Corner, toast::{self, Image, Rgb, Toast}};
use std::{cell::RefCell, time::Instant};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
};

const SECONDS: f32 = 3.0;
const FADE: f32 = 0.2;
/// O tyle powiadomienie wjeżdża z boku.
const SLIDE: f32 = 36.0;

#[derive(Clone, Copy, PartialEq)]
pub struct Place {
    pub monitor: RECT,
    pub corner: Corner,
}

#[derive(Clone, PartialEq)]
struct Chip {
    dot: Rgb,
    text: String,
    place: Place,
}

struct Shown {
    image: Image,
    accent: Rgb,
    place: Place,
    since: Instant,
}

#[derive(Default)]
struct State {
    chip: Option<Chip>,
    toast: Option<Shown>,
}
// Okno i program działają w tym samym wątku.
thread_local!(static STATE: RefCell<State> = RefCell::new(State::default()));

pub struct Overlay {
    hwnd: HWND,
    /// Czy system potrafi ukryć okno przed nagrywaniem (Windows 10 2004+).
    hidden: bool,
}

fn scale(p: &Place) -> f32 {
    // Rozmiar z projektu dotyczy ekranu 1080p; w grze liczy się wysokość obrazu, nie skala Windows.
    ((p.monitor.bottom - p.monitor.top) as f32 / 1080.0).clamp(0.6, 4.0)
}

unsafe fn put(hwnd: HWND, i: Image, p: &Place, shift: f32, alpha: f32) {
    let k = scale(p);
    let (w, h) = (i.w as i32, i.h as i32);
    let (mx, my) = ((toast::EDGE.0 * k - toast::SHADOW * i.scale) as i32, (toast::EDGE.1 * k - toast::SHADOW * i.scale) as i32);
    let left = matches!(p.corner, Corner::LewyGorny | Corner::LewyDolny);
    let top = matches!(p.corner, Corner::LewyGorny | Corner::PrawyGorny);
    let shift = (shift * k) as i32;
    let x = if left { p.monitor.left + mx - shift } else { p.monitor.right - mx - w + shift };
    let y = if top { p.monitor.top + my } else { p.monitor.bottom - my - h };
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let dc = CreateCompatibleDC(None);
    let mut bits = std::ptr::null_mut();
    if let Ok(bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
        let px = i.bgra();
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
        let old = SelectObject(dc, bmp.into());
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (alpha.clamp(0.0, 1.0) * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
        let (at, size, from) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT::default());
        let _ = UpdateLayeredWindow(hwnd, None, Some(&at), Some(&size), Some(dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
        SelectObject(dc, old);
        let _ = DeleteObject(bmp.into());
    }
    let _ = DeleteDC(dc);
}

unsafe fn raise(hwnd: HWND) {
    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
}

/// Rysuje to, co ma być teraz widać: powiadomienie, a pod jego nieobecność stały stan.
unsafe fn draw(hwnd: HWND) {
    STATE.with_borrow_mut(|s| {
        if let Some(t) = &s.toast {
            let now = t.since.elapsed().as_secs_f32();
            if now < SECONDS + FADE {
                let ease = 1.0 - (1.0 - (now / FADE).min(1.0)).powi(3);
                let alpha = ease * (1.0 - ((now - SECONDS) / FADE).max(0.0));
                put(hwnd, t.image.with_bar(1.0 - now / SECONDS, t.accent), &t.place, SLIDE * (1.0 - ease), alpha);
                return;
            }
            s.toast = None;
            let _ = KillTimer(Some(hwnd), 1);
        }
        match &s.chip {
            Some(c) => put(hwnd, toast::chip(c.dot, &c.text, scale(&c.place)), &c.place, 0.0, 0.92),
            None => {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    })
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_TIMER {
        draw(h);
        return LRESULT(0);
    }
    DefWindowProcW(h, m, wp, lp)
}

impl Overlay {
    pub fn new() -> Option<Overlay> {
        unsafe {
            let inst = GetModuleHandleW(None).ok()?;
            let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: w!("OutSaveOverlay"), ..Default::default() };
            RegisterClassW(&class);
            let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            let hwnd = CreateWindowExW(ex, w!("OutSaveOverlay"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, Some(inst.into()), None).ok()?;
            let hidden = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok();
            if !hidden {
                super::log("overlay: this Windows can't hide it from recordings, so only short notifications are shown");
            }
            Some(Overlay { hwnd, hidden })
        }
    }

    /// Stały stan w rogu; `None` go chowa. Bez ukrywania przed nagrywaniem byłby na każdym klipie, więc wtedy go nie ma.
    pub fn chip(&mut self, look: Option<(Rgb, String)>, place: Place) {
        let c = look.filter(|_| self.hidden).map(|(dot, text)| Chip { dot, text, place });
        let changed = STATE.with_borrow_mut(|s| {
            let new = s.chip != c;
            s.chip = c;
            new && s.toast.is_none()
        });
        if changed {
            unsafe {
                draw(self.hwnd);
                if STATE.with_borrow(|s| s.chip.is_some()) {
                    raise(self.hwnd);
                }
            }
        }
    }

    pub fn toast(&mut self, t: &Toast, accent: Rgb, place: Place) {
        // Przy błędzie także pasek czasu jest czerwony.
        let bar = if t.mark == toast::Mark::Fail { toast::RED } else { accent };
        let image = toast::toast(t, accent, scale(&place));
        STATE.with_borrow_mut(|s| s.toast = Some(Shown { image, accent: bar, place, since: Instant::now() }));
        unsafe {
            draw(self.hwnd);
            raise(self.hwnd);
            SetTimer(Some(self.hwnd), 1, 16, None);
        }
    }
}
impl Drop for Overlay {
    fn drop(&mut self) {
        STATE.with_borrow_mut(|s| *s = State::default());
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
