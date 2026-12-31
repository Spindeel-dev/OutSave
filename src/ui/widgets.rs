use super::style::*;
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, Label, Layout, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui,
    WidgetInfo, WidgetType,
};
use egui_phosphor::regular as icon;

pub fn line(w: f32, c: Color32) -> Stroke {
    Stroke::new(w, c)
}
pub fn focus_ring(ui: &Ui, r: &Response, radius: f32) {
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.expand(2.0), radius + 2.0, line(2.0, TEXT), StrokeKind::Outside);
    }
}

pub fn title(size: f32, text: impl Into<String>) -> RichText {
    RichText::new(text).size(size).family(bold()).color(TEXT)
}
pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).color(MUTED)
}
pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(13.0).color(MUTED)
}

/// Wypełniona gwiazdka ulubionych.
pub fn star(p: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    let pt = |i: usize, r: f32| {
        let a = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
        c + vec2(a.cos(), a.sin()) * r
    };
    let inner = r * 0.48;
    for i in (0..10).step_by(2) {
        p.add(Shape::convex_polygon(vec![pt(i, r), pt(i + 1, inner), c, pt(i + 9, inner)], color, line(1.0, color)));
    }
}

pub enum Mark<'a> {
    Icon(&'a str),
    Image(&'a egui::TextureHandle),
    /// Pierwsze litery gry, której ikony jeszcze nie znamy.
    Letters(&'a str),
}

pub fn letters(ui: &Ui, rect: Rect, name: &str) {
    // Stały kolor z nazwy, żeby gry dało się odróżnić na pierwszy rzut oka.
    let h = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    let color: Color32 = egui::ecolor::Hsva::new((h % 360) as f32 / 360.0, 0.75, 0.2, 1.0).into();
    ui.painter().rect_filled(rect, rect.width() * 0.2, color);
    let s: String = name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, s, strong(rect.width() * 0.42), Color32::WHITE);
}

pub fn nav(ui: &mut Ui, mark: Mark, name: &str, on: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 41.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, name));
    if on || r.hovered() {
        ui.painter().rect_filled(rect, 7.0, if on { accent_soft() } else { control() });
    }
    let at = pos2(rect.left() + 29.0, rect.center().y);
    match mark {
        Mark::Icon(i) => drop(ui.painter().text(at, Align2::CENTER_CENTER, i, body(24.0), if on { accent_text() } else { TEXT })),
        Mark::Image(t) => egui::Image::new(t).paint_at(ui, Rect::from_center_size(at, vec2(25.0, 25.0))),
        Mark::Letters(n) => letters(ui, Rect::from_center_size(at, vec2(25.0, 25.0)), n),
    }
    let p = ui.painter().with_clip_rect(rect.shrink2(vec2(6.0, 0.0)));
    p.text(pos2(rect.left() + 58.0, at.y), Align2::LEFT_CENTER, name, body(15.0), TEXT);
    focus_ring(ui, &r, 7.0);
    r
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Main,
    Plain,
    Danger,
}

/// Przycisk z opcjonalną ikoną. `h` pasuje do miejsca: 37 w paskach, 42 w oknach dialogowych.
pub fn button_h(ui: &mut Ui, h: f32, kind: Kind, i: &str, text: &str, enabled: bool) -> Response {
    let font = strong(14.5);
    let main = kind == Kind::Main;
    let (fg, edge) = match kind {
        Kind::Main => (on_accent(), Color32::TRANSPARENT),
        Kind::Plain => (TEXT, EDGE),
        Kind::Danger => (REC, REC),
    };
    let g = ui.painter().layout_no_wrap(text.into(), if main { font } else { body(14.5) }, fg);
    let iw = if i.is_empty() { 0.0 } else if text.is_empty() { 20.0 } else { 28.0 };
    let pad = if text.is_empty() { (h - iw) / 2.0 } else { 16.0 };
    let w = g.size().x + iw + pad * 2.0;
    let (rect, r) = ui.allocate_exact_size(vec2(w, h), if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    let hover = enabled && r.hovered();
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.4) };
    let fill = match (main, hover) {
        (true, false) => fade(accent()),
        (true, true) => accent().lerp_to_gamma(Color32::WHITE, 0.25),
        (false, true) => control(),
        _ => Color32::TRANSPARENT,
    };
    ui.painter().rect(rect, 7.0, fill, line(1.0, fade(edge)), StrokeKind::Inside);
    let mut x = rect.left() + pad;
    if !i.is_empty() {
        ui.painter().text(pos2(x + 10.0, rect.center().y), Align2::CENTER_CENTER, i, body(20.0), fade(fg));
        x += iw;
    }
    let y = rect.center().y - g.size().y / 2.0;
    ui.painter().galley_with_override_text_color(pos2(x, y), g, fade(fg));
    focus_ring(ui, &r, 7.0);
    r
}
pub fn primary(ui: &mut Ui, i: &str, text: &str, enabled: bool) -> Response {
    button_h(ui, 37.0, Kind::Main, i, text, enabled)
}
pub fn secondary(ui: &mut Ui, i: &str, text: &str, enabled: bool) -> Response {
    button_h(ui, 37.0, Kind::Plain, i, text, enabled)
}

/// Kwadratowy przycisk z samą ikoną.
pub fn icon_button(ui: &mut Ui, i: &str, hint: &str, enabled: bool) -> Response {
    let r = button_h(ui, 37.0, Kind::Plain, i, "", enabled);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, hint));
    r.on_hover_text(hint)
}

/// Ikona bez ramki.
pub fn ghost(ui: &mut Ui, i: &str, hint: &str, size: f32, color: Color32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(size + 12.0, size + 12.0), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), hint));
    let c = if !ui.is_enabled() { color.gamma_multiply(0.4) } else if r.hovered() { accent_text() } else { color };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, i, body(size), c);
    focus_ring(ui, &r, 7.0);
    r.on_hover_text(hint)
}

/// Pole wyboru z rozwijaną listą. Zwraca `true`, gdy coś wybrano.
pub fn select<T: PartialEq + Clone>(ui: &mut Ui, w: f32, value: &mut T, options: &[(T, String)]) -> bool {
    let now = options.iter().find(|o| o.0 == *value).map_or("", |o| o.1.as_str()).to_string();
    let r = select_box(ui, w, "", &now);
    let mut changed = false;
    egui::Popup::menu(&r).width(w).gap(4.0).show(|ui| {
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (v, name) in options {
                let on = v == value;
                if menu_item(ui, if on { icon::CHECK } else { "" }, name, TEXT).clicked() {
                    changed |= !on;
                    *value = v.clone();
                    ui.close();
                }
            }
        });
    });
    changed
}

/// Sama ramka pola wyboru, z ikoną po lewej.
pub fn select_box(ui: &mut Ui, w: f32, i: &str, text: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(w, 35.0), if ui.is_enabled() { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, ui.is_enabled(), text));
    let fade = |c: Color32| if ui.is_enabled() { c } else { c.gamma_multiply(0.45) };
    ui.painter().rect(rect, 7.0, if r.hovered() && ui.is_enabled() { control() } else { Color32::TRANSPARENT }, line(1.0, fade(EDGE)), StrokeKind::Inside);
    let mut x = rect.left() + 15.0;
    if !i.is_empty() {
        ui.painter().text(pos2(x + 9.0, rect.center().y), Align2::CENTER_CENTER, i, body(20.0), fade(TEXT));
        x += 30.0;
    }
    let clip = Rect::from_min_max(rect.min, pos2(rect.right() - 30.0, rect.bottom()));
    ui.painter().with_clip_rect(clip).text(pos2(x, rect.center().y), Align2::LEFT_CENTER, text, body(14.5), fade(TEXT));
    ui.painter().text(pos2(rect.right() - 20.0, rect.center().y), Align2::CENTER_CENTER, icon::CARET_DOWN, body(15.0), fade(TEXT));
    focus_ring(ui, &r, 7.0);
    r
}

pub fn menu_item(ui: &mut Ui, i: &str, text: &str, color: Color32) -> Response {
    let g = ui.painter().layout_no_wrap(text.into(), body(14.5), color);
    let w = (g.size().x + 56.0).max(ui.available_width());
    let (rect, r) = ui.allocate_exact_size(vec2(w, 33.0), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, text));
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, 6.0, control());
    }
    ui.painter().text(pos2(rect.left() + 20.0, rect.center().y), Align2::CENTER_CENTER, i, body(17.0), if color == TEXT { MUTED } else { color });
    let y = rect.center().y - g.size().y / 2.0;
    ui.painter().galley(pos2(rect.left() + 38.0, y), g, color);
    r
}

/// Rząd pól w jednej ramce, z których wybrane jest jedno. `w` 0 = na całą szerokość.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, id: &str, w: f32, value: &mut T, options: &[(T, &str)]) {
    let w = if w == 0.0 { ui.available_width() } else { w };
    let (rect, _) = ui.allocate_exact_size(vec2(w, 33.0), Sense::hover());
    let cw = w / options.len() as f32;
    ui.painter().rect_stroke(rect, 7.0, line(1.0, EDGE), StrokeKind::Inside);
    for (i, (v, name)) in options.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(rect.left() + cw * i as f32, rect.top()), vec2(cw, rect.height()));
        let r = ui.interact(cell, ui.id().with((id, i)), Sense::click());
        if r.clicked() {
            *value = *v;
        }
        let on = *value == *v;
        r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, *name));
        if on {
            ui.painter().rect_filled(cell, 7.0, accent());
        } else {
            if r.hovered() {
                ui.painter().rect_filled(cell.shrink(1.5), 6.0, control());
            }
            if i > 0 && options[i - 1].0 != *value {
                ui.painter().vline(cell.left(), cell.y_range(), line(1.0, EDGE));
            }
        }
        let (f, c) = if on { (strong(14.0), on_accent()) } else { (body(14.0), TEXT) };
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, name, f, c);
        focus_ring(ui, &r, 6.0);
    }
}

pub fn toggle(ui: &mut Ui, name: &str, on: &mut bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(50.0, 32.0), Sense::click());
    let clicked = r.clicked() && ui.is_enabled();
    if clicked {
        *on = !*on;
    }
    let v = *on;
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), v, name));
    let t = ui.ctx().animate_bool_with_time(r.id, v, 0.12);
    let track = Rect::from_center_size(rect.center(), vec2(50.0, 27.0));
    let fill = TRACK.lerp_to_gamma(accent(), t);
    let k = if ui.is_enabled() { 1.0 } else { 0.4 };
    ui.painter().rect_filled(track, 13.5, fill.gamma_multiply(k));
    let x = egui::lerp(track.left() + 13.5..=track.right() - 13.5, t);
    ui.painter().circle_filled(pos2(x, track.center().y), 10.5, Color32::WHITE.gamma_multiply(k));
    focus_ring(ui, &r, 14.0);
    clicked
}

/// Suwak: tor, wypełnienie akcentem i biała gałka. Strzałki działają, gdy jest zaznaczony.
pub fn slider(ui: &mut Ui, w: f32, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> Response {
    let (a, b) = (*range.start(), *range.end());
    let (rect, mut r) = ui.allocate_exact_size(vec2(w, 26.0), if ui.is_enabled() { Sense::click_and_drag() } else { Sense::hover() });
    let (l, rr) = (rect.left() + 8.0, rect.right() - 8.0);
    let before = *value;
    if let Some(p) = r.interact_pointer_pos() {
        *value = egui::remap_clamp(p.x, l..=rr, a..=b);
    }
    if r.has_focus() {
        let n = ui.input(|i| i.num_presses(egui::Key::ArrowRight) as f32 - i.num_presses(egui::Key::ArrowLeft) as f32);
        *value = (*value + n * (b - a) / 50.0).clamp(a, b);
    }
    if *value != before {
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::slider(ui.is_enabled(), *value as f64, ""));
    let k = if ui.is_enabled() { 1.0 } else { 0.4 };
    let x = egui::remap_clamp(*value, a..=b, l..=rr);
    let y = rect.center().y;
    let track = |x0: f32, x1: f32, c: Color32| {
        if x1 > x0 {
            ui.painter().rect_filled(Rect::from_min_max(pos2(x0, y - 2.5), pos2(x1, y + 2.5)), 2.5, c.gamma_multiply(k));
        }
    };
    track(rect.left(), rect.right(), TRACK);
    track(rect.left(), x, accent());
    ui.painter().circle_filled(pos2(x, y), if r.hovered() || r.dragged() { 9.0 } else { 8.0 }, Color32::WHITE.gamma_multiply(k));
    focus_ring(ui, &r, 8.0);
    r
}

pub fn bar(ui: &mut Ui, w: f32, h: f32, part: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.painter().rect_filled(rect, h / 2.0, TRACK);
    let w = rect.width() * part.clamp(0.0, 1.0);
    if w >= 1.0 {
        let fill = Rect::from_min_size(rect.min, vec2(w, h));
        ui.painter().rect_filled(fill, (h / 2.0).min(w / 2.0), color);
    }
}

/// Panel z ramką.
pub fn framed<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(panel())
        .corner_radius(9.0)
        .stroke(line(1.0, EDGE.gamma_multiply(0.75)))
        .inner_margin(egui::Margin { left: 20, right: 17, top: 12, bottom: 10 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            body(ui)
        })
        .inner
}

/// Panel z nagłówkiem: ikona, nazwa i opcjonalny przełącznik całej sekcji.
pub fn section(ui: &mut Ui, i: &str, name: &str, on: Option<&mut bool>, body: impl FnOnce(&mut Ui)) {
    framed(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(34.0);
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.label(RichText::new(i).size(28.0).color(accent_text()));
            ui.label(title(19.5, name));
            if let Some(on) = on {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| toggle(ui, name, on));
            }
        });
        ui.add_space(9.0);
        body(ui);
    });
}

/// Wiersz panelu: kreska u góry, nazwa po lewej, sterowanie po prawej.
pub fn row<R>(ui: &mut Ui, name: &str, hint: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    let h = 49.0;
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.top(), line(1.0, LINE));
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(name).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 8.0;
    let out = control(&mut right);
    let room = (right.min_rect().left() - rect.left() - 12.0).max(40.0);
    let text = Rect::from_min_size(rect.min, vec2(room, h));
    let mut left = ui.new_child(egui::UiBuilder::new().max_rect(text).layout(Layout::left_to_right(Align::Center)));
    let color = if ui.is_enabled() { TEXT } else { MUTED };
    left.add(Label::new(RichText::new(name).size(15.0).color(color)).truncate());
    if !hint.is_empty() {
        let i = left.label(RichText::new(icon::INFO).size(16.0).color(MUTED));
        i.on_hover_text(hint);
    }
    r.on_disabled_hover_text(hint);
    out
}

pub fn toggle_row(ui: &mut Ui, name: &str, hint: &str, on: &mut bool) -> bool {
    row(ui, name, hint, |ui| toggle(ui, name, on))
}

/// Głośność w procentach na suwaku.
pub fn volume_row(ui: &mut Ui, name: &str, v: &mut f32, max: f32) -> bool {
    row(ui, name, "", |ui| {
        let w = (ui.available_width() - 160.0).clamp(90.0, 240.0);
        ui.allocate_ui_with_layout(vec2(44.0, 30.0), Layout::right_to_left(Align::Center), |ui| {
            ui.set_min_width(44.0);
            ui.label(RichText::new(format!("{:.0}%", *v * 100.0)).size(14.5));
        });
        slider(ui, w, v, 0.0..=max).changed()
    })
}

/// Zakładki z ikonami i podkreśleniem.
pub fn tabs<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str, &str)], fill: bool) {
    let full = ui.available_rect_before_wrap();
    let h = 45.0;
    let w: Vec<f32> = options.iter().map(|o| ui.painter().layout_no_wrap(o.2.into(), body(15.0), TEXT).size().x + 32.0).collect();
    // Odstęp dopasowuje się do szerokości, żeby długie tłumaczenia też się zmieściły.
    let gap = if fill { 0.0 } else { ((full.width() - w.iter().sum::<f32>()) / options.len() as f32).clamp(14.0, 46.0) };
    let mut x = full.left();
    ui.allocate_exact_size(vec2(full.width(), h), Sense::hover());
    ui.painter().hline(full.x_range(), full.top() + h, line(1.0, EDGE.gamma_multiply(0.7)));
    for (k, (v, i, name)) in options.iter().enumerate() {
        let cw = if fill { full.width() / options.len() as f32 } else { w[k] + gap };
        let cell = Rect::from_min_size(pos2(x, full.top()), vec2(cw, h));
        x += cw;
        let r = ui.interact(cell, ui.id().with(("tab", k)), Sense::click());
        if r.clicked() {
            *value = *v;
        }
        let on = *value == *v;
        r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, *name));
        let c = if on { accent_text() } else if r.hovered() { TEXT } else { c_soft() };
        let left = cell.center().x - w[k] / 2.0;
        ui.painter().text(pos2(left + 11.0, cell.center().y), Align2::CENTER_CENTER, i, body(22.0), c);
        ui.painter().text(pos2(left + 32.0, cell.center().y), Align2::LEFT_CENTER, name, if on { strong(15.0) } else { body(15.0) }, c);
        if on {
            ui.painter().rect_filled(Rect::from_min_max(pos2(cell.left(), cell.bottom() - 2.5), pos2(cell.right(), cell.bottom() + 0.5)), 1.5, accent());
        }
        focus_ring(ui, &r, 4.0);
    }
}
fn c_soft() -> Color32 {
    TEXT.lerp_to_gamma(MUTED, 0.45)
}

/// Klawisze skrótu jako osobne kwadraty z plusami.
pub fn keycaps(ui: &mut Ui, keys: &str) {
    let parts: Vec<&str> = keys.split('+').map(str::trim).collect();
    // Układ wiersza biegnie od prawej, więc rysujemy od ostatniego klawisza.
    for (i, k) in parts.iter().enumerate().rev() {
        let g = ui.painter().layout_no_wrap(k.to_string(), strong(14.5), TEXT);
        let w = (g.size().x + 26.0).max(if parts.len() == 1 { 74.0 } else { 46.0 });
        let (r, _) = ui.allocate_exact_size(vec2(w, 35.0), Sense::hover());
        ui.painter().rect_stroke(r, 7.0, line(1.5, TEXT.gamma_multiply(0.8)), StrokeKind::Inside);
        ui.painter().galley(r.center() - g.size() / 2.0, g, TEXT);
        if i > 0 {
            ui.label(title(15.0, "+"));
        }
    }
}

/// Okno dialogowe. Zwraca `true`, gdy trzeba je zamknąć (X, Esc, kliknięcie obok).
pub fn dialog(ctx: &egui::Context, id: &str, w: f32, i: &str, head: &str, body: impl FnOnce(&mut Ui)) -> bool {
    let frame = egui::Frame::new().fill(panel()).corner_radius(14.0).inner_margin(egui::Margin::symmetric(28, 20)).stroke(line(1.0, EDGE));
    let mut x = false;
    let m = egui::Modal::new(egui::Id::new(id)).backdrop_color(Color32::from_black_alpha(170)).frame(frame).show(ctx, |ui| {
        ui.set_width(w);
        ui.horizontal(|ui| {
            ui.set_min_height(38.0);
            ui.spacing_mut().item_spacing.x = 16.0;
            if !i.is_empty() {
                ui.label(RichText::new(i).size(32.0).color(accent_text()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                x = ghost(ui, icon::X, crate::i18n::t("Close"), 20.0, TEXT).clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(Label::new(title(23.0, head)).truncate()));
            });
        });
        ui.add_space(12.0);
        body(ui);
    });
    x || m.should_close()
}

/// Pytanie z dwoma przyciskami: `Some(true)` = zgoda, `Some(false)` = rezygnacja.
pub fn ask(ctx: &egui::Context, id: &str, head: &str, text: &str, yes: &str, no: &str, kind: Kind) -> Option<bool> {
    let mut out = None;
    let closed = dialog(ctx, id, 430.0, "", head, |ui| {
        ui.add(Label::new(muted(text)).wrap());
        ui.add_space(20.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if button_h(ui, 40.0, kind, "", yes, true).clicked() {
                out = Some(true);
            }
            if button_h(ui, 40.0, Kind::Plain, "", no, true).clicked() {
                out = Some(false);
            }
        });
    });
    out.or(closed.then_some(false))
}
