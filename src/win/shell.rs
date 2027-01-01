//! Działania systemowe wspólne dla okna i nagrywarki, oraz łączność między nimi.
use crate::i18n::{t, tf};
use super::{log, store_app, wide};
use crate::{config::Config, send, telemetry::Telemetry, ui::{sys::{parse_state, Command, TITLE}, State}};
use eframe::egui::ColorImage;
use std::{path::{Path, PathBuf}, sync::{Mutex, OnceLock}};
use windows::{
    core::{w, BOOL, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED},
            DataExchange::*,
            Memory::*,
            Ole::CF_HDROP,
            Registry::*,
            Threading::*,
        },
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

/// Stare nazwy zostają w środku, żeby nowa wersja, stara wersja i wtyczka Stream Decka widziały się nawzajem.
pub const RECORDER_CLASS: PCWSTR = w!("ReclipWnd");
/// Polecenia z okna; WPARAM to `Command`.
pub const WM_COMMAND_UI: u32 = WM_APP + 10;
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn config_path() -> PathBuf {
    super::config_path()
}

fn recorder() -> Option<HWND> {
    unsafe { FindWindowW(RECORDER_CLASS, None).ok().filter(|h| !h.is_invalid()) }
}

fn window_text(h: HWND) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

pub fn state() -> (State, String) {
    match recorder() {
        Some(h) => parse_state(&window_text(h)),
        None => (State::Off, t("OutSave isn't running in the background.").into()),
    }
}

pub fn command(c: Command) {
    if let Some(h) = recorder() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_COMMAND_UI, WPARAM(c as usize), LPARAM(0));
        }
    }
}

fn run(what: &str, args: Option<&str>) {
    let (what, args) = (wide(what), args.map(wide));
    unsafe {
        let a = args.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr()));
        ShellExecuteW(None, w!("open"), PCWSTR(what.as_ptr()), a, None, SW_SHOWNORMAL);
    }
}

fn run_self(arg: &str) {
    if let Ok(exe) = std::env::current_exe() {
        run(&exe.to_string_lossy(), Some(arg));
    }
}
pub fn start_recorder() {
    run_self("--tlo");
}
pub fn self_test() {
    run_self("--test");
}
pub fn show_window() {
    run_self("--okno");
}
/// Czy jest program Stream Deck i gdzie leży nasza wtyczka do niego.
pub fn stream_deck() -> (bool, Option<PathBuf>) {
    let mut k = HKEY::default();
    let app = unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, w!(".streamDeckPlugin"), None, KEY_READ, &mut k) }.is_ok();
    if app {
        unsafe {
            let _ = RegCloseKey(k);
        }
    }
    let file = std::env::current_exe().ok().map(|e| e.with_file_name("OutSave.streamDeckPlugin")).filter(|p| p.exists());
    (app, file)
}
/// Zasób dla właścicieli serwerów FiveM, obok programu.
pub fn fivem_resource() -> Option<PathBuf> {
    std::env::current_exe().ok().map(|e| e.with_file_name("OutSave-FiveM.zip")).filter(|p| p.exists())
}

fn steam() -> Option<PathBuf> {
    let mut b = [0u16; 1024];
    let mut n = size_of_val(&b) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Valve\\Steam"), w!("SteamPath"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)) }.ok().ok()?;
    let s = String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]);
    (!s.is_empty()).then(|| PathBuf::from(s))
}
/// Zakłada albo usuwa plik w folderze CS2. Oddaje (hasło, stan dla okna).
pub fn cs2_setup(on: bool) -> (String, u32) {
    use crate::cs2;
    let Some(dir) = steam() else { return (String::new(), if on { cs2::MISSING } else { cs2::OFF }) };
    if !on {
        cs2::uninstall(&dir);
        return (String::new(), cs2::OFF);
    }
    match cs2::install(&dir) {
        Ok(Some(k)) => (k, cs2::READY),
        Ok(None) => (String::new(), cs2::MISSING),
        Err(e) => {
            log(&format!("CS2: {e:#}"));
            (String::new(), cs2::MISSING)
        }
    }
}

/// Sprawdza webhook i oddaje (nazwa, numer serwera).
pub fn webhook(address: &str) -> Result<(String, String), String> {
    let a = super::http::request("GET", &format!("{}{address}", send::API), None, 1 << 20).map_err(offline)?;
    if a.status != 200 {
        return Err(send::problem(a.status));
    }
    send::about(&a.body).ok_or_else(|| send::problem(0))
}
fn offline(e: anyhow::Error) -> String {
    super::log(&format!("Discord channel: {e:#}"));
    t("Can't reach Discord. Are you online?").into()
}
/// Wysyła plik na kanał; oddaje link do wiadomości, jeśli Discord go podał.
pub fn send_clip(address: &str, file: &Path, name: &str, text: &str, progress: &(dyn Fn(f32) -> bool + Sync)) -> Result<Option<String>, String> {
    use std::io::Read;
    let (_, guild) = webhook(address)?;
    let boundary = format!("OutSave{:x}", super::now());
    let (head, tail) = send::form(&boundary, name, text);
    let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
    let length = head.len() as u64 + f.metadata().map_err(|e| e.to_string())?.len() + tail.len() as u64;
    let data = Box::new(head.as_slice().chain(f).chain(tail.as_slice()));
    let up = super::http::Upload { kind: format!("multipart/form-data; boundary={boundary}"), length, data, progress };
    let a = super::http::request("POST", &format!("{}{address}?wait=true", send::API), Some(up), 1 << 20).map_err(offline)?;
    if !(200..300).contains(&a.status) {
        super::log(&format!("Discord channel: answer {}", a.status));
        return Err(send::problem(a.status));
    }
    super::log("clip sent to a Discord channel");
    Ok(send::link(&guild, &a.body))
}
/// Miejsce na mniejszą kopię, która istnieje tylko do wysłania.
pub fn temp_clip() -> PathBuf {
    let d = super::cache_dir("send");
    let _ = std::fs::create_dir_all(&d);
    d.join(format!("{:x}.mp4", super::now()))
}
/// Wersję ze Sklepu aktualizuje Sklep.
pub fn from_store() -> bool {
    store_app::packaged()
}
/// Czy otwarte jest okno programu.
pub fn window_open() -> bool {
    unsafe { FindWindowW(None, w!("OutSave")) }.is_ok_and(|h| window_info(h).is_some_and(|i| super::ours(&i.exe)))
}
/// Ile sekund nikt nie ruszał myszy ani klawiatury.
pub fn away_seconds() -> u32 {
    let mut i = windows::Win32::UI::Input::KeyboardAndMouse::LASTINPUTINFO { cbSize: size_of::<windows::Win32::UI::Input::KeyboardAndMouse::LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !windows::Win32::UI::Input::KeyboardAndMouse::GetLastInputInfo(&mut i).as_bool() {
            return 0;
        }
        windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(i.dwTime) / 1000
    }
}
pub fn show_log() {
    run("notepad.exe", Some(&format!("\"{}\"", store_app::real_log_path().display())));
}
pub fn open(p: &Path) {
    run(&p.to_string_lossy(), None);
}
pub fn reveal(p: &Path) {
    run("explorer.exe", Some(&format!("/select,\"{}\"", p.display())));
}

pub fn thread_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

/// Zwraca `false`, gdy okno już jest otwarte (i wysuwa je na wierzch).
pub fn claim_window() -> bool {
    unsafe {
        // Uchwyt celowo zostaje otwarty do końca procesu.
        let m = CreateMutexW(None, true, w!("Local\\Reclip.okno"));
        if m.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS {
            let t = wide(TITLE);
            let mut h = None;
            while let Ok(w) = FindWindowExW(None, h, None, PCWSTR(t.as_ptr())) {
                if w.is_invalid() {
                    break;
                }
                if IsWindowVisible(w).as_bool() {
                    if IsIconic(w).as_bool() {
                        let _ = ShowWindow(w, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(w);
                    break;
                }
                h = Some(w);
            }
            return false;
        }
    }
    true
}

pub fn clips_folder(cfg: &Config) -> PathBuf {
    if !cfg.folder.trim().is_empty() {
        return PathBuf::from(cfg.folder.trim());
    }
    unsafe {
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Videos, KNOWN_FOLDER_FLAG(0), None) {
            let s = p.to_string();
            CoTaskMemFree(Some(p.0 as _));
            if let Ok(s) = s {
                return super::named(PathBuf::from(s));
            }
        }
    }
    super::named(std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join("Videos"))
}

pub fn pick_folder() -> Option<String> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(Some(GetForegroundWindow())).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// Okno "Zapisz jako" dla eksportu.
/// Muzyka do montażu.
pub fn pick_music() -> Option<PathBuf> {
    unsafe {
        thread_init();
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let (name, spec) = (wide(t("Music")), w!("*.mp3;*.m4a;*.wav;*.flac;*.aac;*.wma;*.ogg;*.opus;*.mp4"));
        d.SetFileTypes(&[Common::COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: spec }]).ok()?;
        d.Show(None).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}
pub fn movie(m: &crate::montage::Movie, to: &Path, progress: &(dyn Fn(f32) -> bool + Sync)) -> Result<(), String> {
    super::movie::run(m, to, progress).map_err(|e| {
        log(&format!("montage: {e:#}"));
        format!("{e:#}")
    })
}

pub fn pick_save(start: &Path) -> Option<PathBuf> {
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
        let types = [Common::COMDLG_FILTERSPEC { pszName: w!("MP4"), pszSpec: w!("*.mp4") }];
        d.SetFileTypes(&types).ok()?;
        d.SetDefaultExtension(w!("mp4")).ok()?;
        let name = wide(&start.file_name()?.to_string_lossy());
        d.SetFileName(PCWSTR(name.as_ptr())).ok()?;
        let dir = wide(&start.parent()?.to_string_lossy());
        if let Ok(i) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(dir.as_ptr()), None) {
            let _ = d.SetFolder(&i);
        }
        d.Show(Some(GetForegroundWindow())).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}

/// (identyfikator, nazwa) głośników albo mikrofonów.
pub fn devices(speakers: bool) -> Vec<(String, String)> {
    use windows::Win32::{Foundation::PROPERTYKEY, Media::Audio::*, System::Com::{StructuredStorage::PropVariantToStringAlloc, STGM_READ}};
    const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
    unsafe {
        thread_init();
        let r = (|| -> windows::core::Result<Vec<(String, String)>> {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let list = en.EnumAudioEndpoints(if speakers { eRender } else { eCapture }, DEVICE_STATE_ACTIVE)?;
            let text = |p: PWSTR| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as _));
                s
            };
            let mut v = Vec::new();
            for i in 0..list.GetCount()? {
                let d = list.Item(i)?;
                let name = d.OpenPropertyStore(STGM_READ)?.GetValue(&NAME)?;
                v.push((text(d.GetId()?), text(PropVariantToStringAlloc(&name)?)));
            }
            Ok(v)
        })();
        r.unwrap_or_else(|e| {
            log(&format!("audio devices: {e}"));
            vec![]
        })
    }
}

/// Główny proces Discorda (pozostałe są jego potomkami).
pub fn discord_pid() -> Option<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut v = Vec::new();
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase();
            if matches!(name.as_str(), "discord.exe" | "discordptb.exe" | "discordcanary.exe") {
                v.push((e.th32ProcessID, e.th32ParentProcessID));
            }
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
        v.iter().find(|p| !v.iter().any(|q| q.0 == p.1)).map(|p| p.0)
    }
}

pub fn codecs() -> Vec<(crate::codec::Codec, bool)> {
    super::encoder::codecs()
}
pub fn encoders() -> Vec<String> {
    super::encoder::names()
}

pub fn export(l: std::sync::Arc<crate::edit::Loaded>, plan: &crate::export::Plan, to: &Path, progress: &(dyn Fn(f32) -> bool + Sync)) -> Result<(), String> {
    super::transcode::run(l, plan, to, progress).map_err(|e| {
        log(&format!("export: {e:#}"));
        format!("{e:#}")
    })
}

pub fn screen() -> (u32, u32) {
    unsafe {
        // eframe włącza obsługę DPI dopiero przy tworzeniu okna, dlatego pytamy o tryb ekranu.
        let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        if EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut m).as_bool() && m.dmPelsHeight > 0 {
            return (m.dmPelsWidth, m.dmPelsHeight);
        }
    }
    (1920, 1080)
}

/// Miniatura z pamięci podręcznej albo świeżo zdekodowana.
pub fn thumbnail(p: &Path) -> Option<ColorImage> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let m = std::fs::metadata(p).ok()?;
    let mut h = DefaultHasher::new();
    // Nazwa pliku bez folderu nie wystarczy, a przeniesienie do kosza nie zmienia treści.
    (m.len(), crate::store::unix(m.modified().ok()?)).hash(&mut h);
    let file = super::cache_dir("thumbs").join(format!("{:016x}.png", h.finish()));
    if let Some(i) = crate::ui::read_png(&file) {
        return Some(i);
    }
    let i = fresh_thumbnail(p)?;
    let _ = std::fs::create_dir_all(file.parent()?);
    let rgb: Vec<u8> = i.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
    let _ = crate::ui::write_png(i.size[0], i.size[1], false, &rgb, &file);
    Some(i)
}

/// Usuwa miniatury i ikony; odtworzą się same. Zwraca liczbę zwolnionych bajtów.
pub fn clear_cache() -> u64 {
    let mut n = 0;
    for f in ["thumbs", "icons"].iter().flat_map(|d| std::fs::read_dir(super::cache_dir(d)).into_iter().flatten().flatten()) {
        let size = f.metadata().map_or(0, |m| m.len());
        if std::fs::remove_file(f.path()).is_ok() {
            n += size;
        }
    }
    n
}

fn icon_file(game: &str) -> PathBuf {
    super::cache_dir("icons").join(format!("{}.png", crate::config::safe_name(game)))
}
/// Ikona gry zapamiętana z jej własnego pliku .exe.
pub fn game_icon(game: &str) -> Option<ColorImage> {
    crate::ui::read_png(&icon_file(game))
}
pub fn save_game_icon(game: &str, exe: &str) {
    let to = icon_file(game);
    if to.exists() {
        return;
    }
    unsafe {
        let path = wide(exe);
        let Ok(f) = SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(PCWSTR(path.as_ptr()), None) else { return };
        let Ok(bmp) = f.GetImage(SIZE { cx: 64, cy: 64 }, SIIGBF_ICONONLY) else { return };
        // Plik bez ikony daje pusty obrazek; wtedy zostają litery gry.
        if let Some((w, h, mut px)) = bitmap_bytes(bmp).filter(|b| b.2.chunks_exact(4).any(|p| p[3] > 40)) {
            for p in px.chunks_exact_mut(4) {
                p.swap(0, 2);
                // Windows oddaje kolor pomnożony przez przezroczystość.
                if p[3] > 0 {
                    let a = p[3] as u32;
                    p[..3].iter_mut().for_each(|c| *c = (*c as u32 * 255 / a).min(255) as u8);
                }
            }
            let _ = std::fs::create_dir_all(to.parent().unwrap());
            let _ = crate::ui::write_png(w, h, true, &px, &to);
        }
        let _ = DeleteObject(bmp.into());
    }
}

/// Klatka z klipu, a dla obcych plików miniatura Eksploratora.
fn fresh_thumbnail(p: &Path) -> Option<ColorImage> {
    if let Some(i) = super::player::still(p) {
        return Some(crop_wide(i));
    }
    unsafe {
        let path = wide(&p.to_string_lossy());
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).ok()?;
        let bmp = f.GetImage(SIZE { cx: 480, cy: 270 }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let img = bitmap(bmp);
        let _ = DeleteObject(bmp.into());
        img.map(crop_wide)
    }
}

unsafe fn bitmap(bmp: HBITMAP) -> Option<ColorImage> {
    let (w, h, px) = bitmap_bytes(bmp)?;
    let rgb: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    Some(ColorImage::from_rgb([w, h], &rgb))
}

/// (szerokość, wysokość, BGRA)
unsafe fn bitmap_bytes(bmp: HBITMAP) -> Option<(usize, usize, Vec<u8>)> {
    let mut b = BITMAP::default();
    if GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _)) == 0 {
        return None;
    }
    let (w, h) = (b.bmWidth as usize, b.bmHeight as usize);
    if w == 0 || h == 0 || w * h > 4096 * 4096 {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut px = vec![0u8; w * h * 4];
    let dc = GetDC(None);
    let n = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
    ReleaseDC(None, dc);
    if n == 0 {
        return None;
    }
    Some((w, h, px))
}

/// Przycina do 16:9, żeby obraz z innego monitora nie był rozciągnięty na karcie.
fn crop_wide(i: ColorImage) -> ColorImage {
    let [w, h] = i.size;
    let (cw, ch) = if w * 9 > h * 16 { ((h * 16 / 9).max(1), h) } else { (w, (w * 9 / 16).max(1)) };
    let (x, y) = ((w - cw) / 2, (h - ch) / 2);
    ColorImage::new([cw, ch], (y..y + ch).flat_map(|r| &i.pixels[r * w + x..][..cw]).copied().collect())
}

pub struct WindowInfo {
    pub pid: u32,
    pub process: HANDLE,
    pub exe: String,
    pub path: String,
    pub class: String,
    pub title: String,
}
impl Drop for WindowInfo {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.process);
        }
    }
}

pub fn window_info(h: HWND) -> Option<WindowInfo> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid).ok()?;
        let mut i = WindowInfo { pid, process, exe: String::new(), path: String::new(), class: String::new(), title: window_text(h) };
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).ok()?;
        i.path = String::from_utf16_lossy(&b[..n as usize]);
        i.exe = i.path.rsplit('\\').next()?.to_string();
        let n = GetClassNameW(h, &mut b);
        i.class = String::from_utf16_lossy(&b[..n.max(0) as usize]);
        Some(i)
    }
}

/// (plik exe, tytuł okna) widocznych programów, bez samego OutSave i Eksploratora.
pub fn running_apps() -> Vec<(String, String)> {
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        let v = &mut *(lp.0 as *mut Vec<(String, String)>);
        if IsWindowVisible(h).as_bool() && GetWindowTextLengthW(h) > 0 {
            if let Some(i) = window_info(h) {
                let low = i.exe.to_lowercase();
                let skip = low == "explorer.exe" || super::ours(&low) || low == "applicationframehost.exe" || low == "textinputhost.exe";
                if !skip && !v.iter().any(|x| x.0 == i.exe) {
                    v.push((i.exe.clone(), i.title.clone()));
                }
            }
        }
        true.into()
    }
    let mut v: Vec<(String, String)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

pub fn autostart() -> bool {
    if store_app::packaged() {
        return store_app::autostart();
    }
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, w!("Reclip"), RRF_RT_REG_SZ, None, None, None).is_ok() }
}

/// `background`: bez okna programu.
pub fn set_autostart(on: bool, background: bool) {
    if store_app::packaged() {
        return store_app::set_autostart(on);
    }
    unsafe {
        if !on && !autostart() {
            return;
        }
        let r = if !on {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("Reclip"))
        } else if let Ok(exe) = std::env::current_exe() {
            let v = wide(&format!("\"{}\"{}", exe.display(), if background { " --tlo" } else { "" }));
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("Reclip"), REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2)
        } else {
            return;
        };
        if r.is_err() {
            log(&format!("autostart: {r:?}"));
        }
    }
}

pub fn free_space(dir: &Path) -> Option<u64> {
    let p = wide(&dir.to_string_lossy());
    let mut n = 0;
    unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(PCWSTR(p.as_ptr()), Some(&mut n), None, None).ok()?;
    }
    Some(n)
}

/// Pamięć wspólna ze statystykami. Nagrywarka ją tworzy, okno tylko otwiera.
fn map_telemetry(create: bool) -> Option<&'static Telemetry> {
    const NAME: PCWSTR = w!("Local\\Reclip.statystyki.6");
    let size = size_of::<Telemetry>();
    unsafe {
        let h = if create {
            CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, size as u32, NAME).ok()?
        } else {
            OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, NAME).ok()?
        };
        let v = MapViewOfFile(h, FILE_MAP_ALL_ACCESS, 0, 0, size);
        // Nazwa znika razem z ostatnim uchwytem, więc twórca trzyma swój do końca procesu.
        if !create {
            let _ = CloseHandle(h);
        }
        // Same liczby atomowe, a system zeruje nową pamięć, więc każda zawartość jest poprawna.
        (v.Value as *const Telemetry).as_ref()
    }
}

/// Dla okna. Po ponownym uruchomieniu nagrywarki pamięć jest nowa, dlatego trzymamy ją przy oknie nagrywarki.
pub fn telemetry() -> Option<&'static Telemetry> {
    static CACHE: Mutex<Option<(isize, &'static Telemetry)>> = Mutex::new(None);
    let h = recorder()?.0 as isize;
    let mut c = CACHE.lock().unwrap();
    if c.is_none_or(|c| c.0 != h) {
        *c = map_telemetry(false).map(|t| (h, t));
    }
    c.map(|c| c.1)
}

/// Dla nagrywarki; gdy pamięci wspólnej nie da się utworzyć, statystyki zostają u niej.
pub fn own_telemetry() -> &'static Telemetry {
    static T: OnceLock<&'static Telemetry> = OnceLock::new();
    T.get_or_init(|| map_telemetry(true).unwrap_or_else(|| Box::leak(Box::default())))
}

/// Kładzie pliki w schowku tak, jak robi to Eksplorator, więc można je wkleić w Discordzie.
pub fn copy_files(files: &[PathBuf]) -> Result<(), String> {
    let mut list: Vec<u16> = files.iter().flat_map(|p| wide(&p.to_string_lossy())).collect();
    list.push(0);
    let head = size_of::<DROPFILES>();
    let r = unsafe {
        (|| -> windows::core::Result<()> {
            let m = GlobalAlloc(GMEM_MOVEABLE, head + list.len() * 2)?;
            let p = GlobalLock(m) as *mut u8;
            if p.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            (p as *mut DROPFILES).write_unaligned(DROPFILES { pFiles: head as u32, fWide: true.into(), ..Default::default() });
            std::ptr::copy_nonoverlapping(list.as_ptr() as *const u8, p.add(head), list.len() * 2);
            let _ = GlobalUnlock(m);
            OpenClipboard(None)?;
            let r = EmptyClipboard().and_then(|_| SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(m.0))));
            let _ = CloseClipboard();
            r.map(drop)
        })()
    };
    r.map_err(|e| tf("Could not copy: {0}", &[format!("{e}")]))
}

/// Opisy monitorów w tej samej kolejności, w jakiej wybiera je nagrywarka.
pub fn monitors() -> Vec<String> {
    super::capture::monitors()
}

/// Pierwsze uruchomienie po zmianie nazwy z Klipo: zamyka starą wersję i przejmuje jej ustawienia.
/// Klipy zostają tam, gdzie były.
pub fn adopt_klipo() {
    const OLD: PCWSTR = w!("KlipoWnd");
    unsafe {
        // Otwarte okno starej wersji; po nazwie procesu, bo taki tytuł może mieć też folder.
        if let Ok(h) = FindWindowW(None, w!("Klipo")) {
            if window_info(h).is_some_and(|i| i.exe.to_lowercase().starts_with("klipo")) {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Ok(h) = FindWindowW(OLD, None) {
            let _ = PostMessageW(Some(h), WM_COMMAND_UI, WPARAM(Command::Quit as usize), LPARAM(0));
            for _ in 0..40 {
                if FindWindowW(OLD, None).is_err() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        if RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, w!("Klipo"), RRF_RT_REG_SZ, None, None, None).is_ok() {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("Klipo"));
            set_autostart(true, true);
        }
    }
    let new = config_path();
    let Some(old) = new.parent().map(|d| d.with_file_name("Klipo")) else { return };
    if new.exists() || !old.join("config.toml").exists() {
        return;
    }
    let mut c = match Config::load(&old.join("config.toml")) {
        Ok(c) => c,
        Err(e) => return log(&format!("Klipo settings skipped: {e:#}")),
    };
    if c.folder.trim().is_empty() {
        let before = clips_folder(&c).with_file_name("Klipo");
        if before.is_dir() {
            c.folder = before.to_string_lossy().to_string();
        }
    }
    match c.save(&new) {
        Ok(()) => log("adopted Klipo settings"),
        Err(e) => log(&format!("adopting Klipo settings: {e:#}")),
    }
    let _ = std::fs::copy(old.join("ulubione.txt"), new.with_file_name("ulubione.txt"));
}

pub struct Drive {
    pub root: String,
    pub free: u64,
    pub total: u64,
}

/// Dyski stałe i wymienne, bez sieciowych i napędów optycznych.
pub fn drives() -> Vec<Drive> {
    use windows::Win32::Storage::FileSystem::*;
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask >> i & 1 == 1)
        .filter_map(|i| {
            let root = format!("{}:\\", (b'A' + i) as char);
            let p = wide(&root);
            let (mut free, mut total) = (0, 0);
            unsafe {
                // 2 = wymienny, 3 = stały
                if !matches!(GetDriveTypeW(PCWSTR(p.as_ptr())), 2 | 3) {
                    return None;
                }
                GetDiskFreeSpaceExW(PCWSTR(p.as_ptr()), Some(&mut free), Some(&mut total), None).ok()?;
            }
            (total > 0).then_some(Drive { root, free, total })
        })
        .collect()
}

/// Czas lokalny: [rok, miesiąc, dzień, godzina, minuta].
pub fn local(t: std::time::SystemTime) -> [u16; 5] {
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let n = t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() / 100) as u64 + 116_444_736_000_000_000;
    let ft = FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 };
    let (mut utc, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&ft, &mut utc);
        if SystemTimeToTzSpecificLocalTime(None, &utc, &mut l).is_err() {
            l = utc;
        }
    }
    [l.wYear, l.wMonth, l.wDay, l.wHour, l.wMinute]
}

/// Nowa wersja uruchomiona z innego folderu zastępuje tę, która działa w tle.
pub fn replace_other_copy() {
    let Some(me) = std::env::current_exe().ok().map(|p| p.to_string_lossy().to_lowercase()) else { return };
    let other = |h: HWND| window_info(h).is_some_and(|i| super::ours(&i.exe) && i.path.to_lowercase() != me);
    if recorder().is_none_or(|h| !other(h)) {
        return;
    }
    log("replacing another running copy");
    close(other);
}

/// Dla instalatora i odinstalowania: zamyka okno i nagrywarkę, zapisując trwające nagranie.
pub fn quit_all() {
    log("closing for the installer");
    close(|h| window_info(h).is_some_and(|i| super::ours(&i.exe)));
}

/// Okna programu, także sprzed zmiany nazwy.
fn windows() -> Vec<HWND> {
    [w!("OutSave"), w!("ReClip")].into_iter().filter_map(|t| unsafe { FindWindowW(None, t).ok() }).collect()
}

fn close(which: impl Fn(HWND) -> bool) {
    unsafe {
        for w in windows().into_iter().filter(|w| which(*w)) {
            let _ = PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if let Some(h) = recorder().filter(|h| which(*h)) {
            let _ = PostMessageW(Some(h), WM_COMMAND_UI, WPARAM(Command::Quit as usize), LPARAM(0));
        }
    }
    // Zapis trwającego nagrania może chwilę potrwać.
    for _ in 0..100 {
        if !windows().into_iter().chain(recorder()).any(&which) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // Mutex znika dopiero z procesem, chwilę po oknie.
    std::thread::sleep(std::time::Duration::from_millis(400));
}
