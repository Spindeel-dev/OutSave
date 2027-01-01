//! Kolory, czcionki i ogólny wygląd według projektu OutSave.
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};
use std::sync::{atomic::{AtomicUsize, Ordering::Relaxed}, Arc};

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

struct Theme {
    bg: Color32,
    nav: Color32,
    panel: Color32,
    well: Color32,
    control: Color32,
}
pub const THEMES: [(&str, &str); 2] = [("ciemny", "Dark"), ("czarny", "Black (OLED)")];
const PALETTE: [Theme; 2] = [
    Theme { bg: c(11, 13, 17), nav: c(18, 22, 28), panel: c(16, 20, 25), well: c(8, 10, 13), control: c(27, 32, 39) },
    Theme { bg: c(0, 0, 0), nav: c(6, 8, 10), panel: c(8, 10, 12), well: c(0, 0, 0), control: c(20, 24, 29) },
];
static THEME: AtomicUsize = AtomicUsize::new(0);
fn theme() -> &'static Theme {
    &PALETTE[THEME.load(Relaxed)]
}
pub fn bg() -> Color32 {
    theme().bg
}
pub fn nav_bg() -> Color32 {
    theme().nav
}
pub fn panel() -> Color32 {
    theme().panel
}
/// Zagłębienia: tory pasków, oś czasu.
pub fn well() -> Color32 {
    theme().well
}
/// Podświetlenie pod kursorem.
pub fn control() -> Color32 {
    theme().control
}

pub const TRACK: Color32 = c(58, 64, 73);
pub const EDGE: Color32 = c(73, 80, 91);
pub const LINE: Color32 = c(38, 44, 52);
pub const TEXT: Color32 = c(243, 246, 248);
pub const MUTED: Color32 = c(152, 160, 173);
pub const REC: Color32 = c(255, 92, 84);
pub const WARN: Color32 = c(250, 212, 38);
pub const VOICE: Color32 = c(168, 108, 246);
pub const BLURPLE: Color32 = c(112, 134, 250);

/// (kod, nazwa, kolor, czy tekst na nim ma być ciemny)
pub const ACCENTS: [(&str, &str, Color32, bool); 7] = [
    ("mietowy", "Mint", c(0, 244, 208), true),
    ("niebieski", "Blue", c(47, 111, 235), false),
    ("fioletowy", "Purple", c(124, 84, 240), false),
    ("morski", "Teal", c(14, 124, 134), false),
    ("zielony", "Green", c(28, 128, 80), false),
    ("pomaranczowy", "Orange", c(194, 88, 20), false),
    ("rozowy", "Pink", c(208, 58, 120), false),
];
static ACCENT: AtomicUsize = AtomicUsize::new(0);

pub fn set_look(ctx: &egui::Context, accent_id: &str, theme_id: &str) {
    let i = ACCENTS.iter().position(|a| a.0 == accent_id).unwrap_or(0);
    let k = THEMES.iter().position(|a| a.0 == theme_id).unwrap_or(0);
    ACCENT.store(i, Relaxed);
    THEME.store(k, Relaxed);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        // Na zaznaczeniu leży jasny tekst, więc jasny akcent trzeba przyciemnić.
        v.selection.bg_fill = accent_soft();
        v.panel_fill = bg();
        v.window_fill = panel();
        v.extreme_bg_color = bg();
        v.window_stroke = Stroke::new(1.0_f32, EDGE);
        for (w, bg, edge) in [
            (&mut v.widgets.inactive, Color32::TRANSPARENT, EDGE),
            (&mut v.widgets.hovered, control(), EDGE),
            (&mut v.widgets.active, control(), accent_text()),
            (&mut v.widgets.open, control(), EDGE),
        ] {
            w.bg_fill = bg;
            w.weak_bg_fill = bg;
            w.bg_stroke = Stroke::new(1.0_f32, edge);
            w.corner_radius = CornerRadius::same(7);
            w.expansion = 0.0;
        }
    });
}
pub fn accent() -> Color32 {
    ACCENTS[ACCENT.load(Relaxed)].2
}
/// Tekst i ikony leżące na akcencie.
pub fn on_accent() -> Color32 {
    if ACCENTS[ACCENT.load(Relaxed)].3 { c(4, 20, 18) } else { Color32::WHITE }
}
/// Akcent do ikon i tekstu na ciemnym tle.
pub fn accent_text() -> Color32 {
    if ACCENTS[ACCENT.load(Relaxed)].3 { accent() } else { accent().lerp_to_gamma(Color32::WHITE, 0.38) }
}
/// Tło wybranej pozycji menu.
pub fn accent_soft() -> Color32 {
    nav_bg().lerp_to_gamma(accent(), 0.24)
}

pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}
pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn strong(size: f32) -> FontId {
    FontId::new(size, bold())
}

pub fn apply(ctx: &egui::Context) {
    // Bez czcionek domyślnych egui: licencja jednej z nich (Ubuntu) nie jest zatwierdzona przez OSI.
    let mut f = FontDefinitions::empty();
    f.font_data.insert("phosphor".into(), Arc::new(egui_phosphor::Variant::Regular.font_data()));
    f.font_data.insert("onest".into(), Arc::new(FontData::from_static(include_bytes!("../../assets/onest-regular.ttf"))));
    f.font_data.insert("onest-bold".into(), Arc::new(FontData::from_static(include_bytes!("../../assets/onest-bold.ttf"))));
    // Znaki spoza Onest (np. cyrylica w nazwach klipów) dostarcza czcionka Windows.
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let system = std::fs::read(dir.join("segoeui.ttf")).ok().map(|b| {
        f.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(b)));
        "segoe".to_string()
    });
    let chain = |first: &str| [first.to_string()].into_iter().chain(["phosphor".to_string()]).chain(system.clone()).collect::<Vec<_>>();
    f.families.insert(bold(), chain("onest-bold"));
    f.families.insert(FontFamily::Proportional, chain("onest"));
    f.families.insert(FontFamily::Monospace, chain("onest"));
    ctx.set_fonts(f);

    ctx.set_theme(egui::Theme::Dark);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(TextStyle::Body, body(14.5));
        s.text_styles.insert(TextStyle::Button, body(14.5));
        s.text_styles.insert(TextStyle::Small, body(13.0));
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.menu_margin = egui::Margin::same(6);
        s.spacing.scroll.floating = true;
        s.interaction.selectable_labels = false;
        s.visuals.menu_corner_radius = CornerRadius::same(9);
        s.visuals.override_text_color = Some(TEXT);
        s.visuals.text_cursor.stroke.color = TEXT;
    });
}
