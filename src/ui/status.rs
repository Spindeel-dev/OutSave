//! Stan nagrywarki w górnym pasku i okienko ze szczegółami.
use super::{clock, size_text, style::*, sys, widgets::*, State, Window};
use crate::i18n::{dec, t, tf};
use eframe::egui::{self, pos2, vec2, Align, Align2, Layout, RichText, Sense, Ui};
use egui_phosphor::regular as icon;
use std::{sync::atomic::Ordering::Relaxed, time::Instant};

#[derive(Default)]
pub struct Live {
    last: Option<(Instant, u64, u64)>,
    fps: f32,
    mbps: f32,
    pub game: f32,
    pub mic: f32,
    levels_at: Option<Instant>,
}

impl Live {
    /// Liczby co sekundę, poziomy dźwięku przy każdym odświeżeniu.
    pub fn update(&mut self, recording: bool) {
        let Some(t) = sys::telemetry().filter(|_| recording) else {
            *self = Live::default();
            return;
        };
        let now = Instant::now();
        let dt = self.levels_at.replace(now).map_or(0.0, |x| (now - x).as_secs_f32());
        let fall = 0.05f32.powf(dt / 0.6);
        let peak = |a: &std::sync::atomic::AtomicU32| a.swap(0, Relaxed) as f32 / 32768.0;
        self.game = peak(&t.peak_game).max(self.game * fall);
        self.mic = peak(&t.peak_mic).max(self.mic * fall);
        let (frames, bytes) = (t.encoded.load(Relaxed), t.video_bytes.load(Relaxed));
        match self.last {
            Some((at, f, b)) if (now - at).as_secs_f32() >= 1.0 => {
                let dt = (now - at).as_secs_f32();
                self.fps = frames.saturating_sub(f) as f32 / dt;
                self.mbps = bytes.saturating_sub(b) as f32 * 8.0 / 1e6 / dt;
                self.last = Some((now, frames, bytes));
            }
            None => self.last = Some((now, frames, bytes)),
            _ => {}
        }
    }
}

/// Trwające nagranie ekranu: (sekundy, czy wstrzymane).
pub fn recording() -> Option<(u32, bool)> {
    let x = sys::telemetry()?;
    let r = x.rec.load(Relaxed);
    (r != 0).then(|| (x.rec_seconds.load(Relaxed), r == 2))
}

impl Window {
    pub(super) fn status(&mut self, ui: &mut Ui) {
        let (dot, text) = match (recording(), self.state.0) {
            (Some((s, false)), _) => (REC, tf("Recording {0}", &[clock(s as f64)])),
            (Some((s, true)), _) => (WARN, tf("Paused {0}", &[clock(s as f64)])),
            (_, State::Recording | State::Saving) => (accent(), t("Buffer active").into()),
            (_, State::Waiting) => (MUTED, t("Waiting for a game").into()),
            (_, State::Paused) => (WARN, t("Buffer paused").into()),
            (_, State::Disabled) => (MUTED, t("Buffer off").into()),
            (_, State::Error) => (REC, t("Recording isn't working").into()),
            (_, State::Off) => (MUTED, t("ReClip is off").into()),
        };
        let g = ui.painter().layout_no_wrap(text.clone(), body(14.5), TEXT);
        let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 40.0, 36.0), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &text));
        if r.hovered() {
            ui.painter().rect_filled(rect, 7.0, control());
        }
        ui.painter().circle_filled(pos2(rect.left() + 14.0, rect.center().y), 4.5, dot);
        ui.painter().galley(pos2(rect.left() + 28.0, rect.center().y - g.size().y / 2.0), g, TEXT);
        egui::Popup::menu(&r).width(330.0).gap(8.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            egui::Frame::new().inner_margin(12.0).show(ui, |ui| ui.with_layout(Layout::top_down(Align::Min), |ui| self.details(ui)));
        });
    }

    fn details(&mut self, ui: &mut Ui) {
        ui.set_width(306.0);
        let on = self.recording_now();
        let (s, text) = self.state.clone();
        let head = match s {
            State::Recording => text.clone(),
            State::Saving => t("Saving clip").into(),
            State::Waiting => t("Waiting for a game").into(),
            State::Paused => t("Recording paused").into(),
            State::Disabled => t("The replay buffer is off").into(),
            State::Error => t("Recording isn't working").into(),
            State::Off => t("ReClip is off").into(),
        };
        let sub = match s {
            State::Recording => tf("{0} saves the last {1}.", &[self.saved.skrot.clone(), self.saved.length_text()]),
            State::Saving => t("Recording continues.").into(),
            State::Waiting => t("Recording starts by itself when you launch a selected game.").into(),
            State::Paused => t("The buffer stays empty until you resume.").into(),
            State::Disabled => t("Turn it on in Settings > Recording.").into(),
            State::Off => t("Turn on recording in the top bar to save clips.").into(),
            State::Error => text,
        };
        ui.label(title(17.0, head));
        ui.add(egui::Label::new(small(sub)).wrap());
        if let Some(x) = sys::telemetry().filter(|_| on) {
            ui.add_space(8.0);
            let (have, want) = (x.buffer_ms.load(Relaxed) as f32 / 1000.0, self.saved.sekundy as f32);
            bar(ui, 306.0, 7.0, have / want, accent());
            let lost = x.dropped.load(Relaxed) + x.late.load(Relaxed);
            let sent = x.frames.load(Relaxed);
            let mut room = format!("RAM {}", size_text(x.ram.load(Relaxed)));
            if x.disk.load(Relaxed) > 0 {
                room += &tf(", disk {0}", &[size_text(x.disk.load(Relaxed))]);
            }
            let facts = [
                (t("Buffer"), format!("{} / {}", clock(have.min(want) as f64), clock(want as f64))),
                (t("Memory"), room),
                (t("Video"), format!("{}x{}, {:.0} FPS", x.width.load(Relaxed), x.height.load(Relaxed), self.live.fps)),
                (t("Bitrate"), tf("{0} Mbps", &[dec(format!("{:.1}", self.live.mbps))])),
                (t("Skipped frames"), dec(format!("{lost} ({:.1}%)", lost as f64 * 100.0 / (sent + lost).max(1) as f64))),
                (t("CPU"), tf("{0}% of a core", &[dec(format!("{:.1}", x.cpu.load(Relaxed) as f64 / 10.0))])),
            ];
            for (k, v) in facts {
                ui.horizontal(|ui| {
                    ui.label(small(k));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(v).size(13.0)));
                });
            }
            let gpu = x.gpu();
            if x.hardware.load(Relaxed) != 0 {
                ui.add(egui::Label::new(small(tf("Encoded by the graphics card: {0}", &[gpu]))).wrap());
            } else if !gpu.is_empty() {
                ui.add(egui::Label::new(RichText::new(t("The graphics card isn't encoding, the CPU is. Games may slow down.")).size(13.0).color(WARN)).wrap());
            }
        }
        ui.add_space(8.0);
        match s {
            State::Paused => {
                if primary(ui, icon::PLAY, t("Resume"), true).clicked() {
                    sys::command(sys::Command::Pause);
                }
            }
            State::Off => {
                if primary(ui, icon::POWER, t("Turn on recording"), true).clicked() {
                    sys::start_recorder();
                }
            }
            State::Disabled => {}
            _ => {
                if secondary(ui, icon::PAUSE, t("Pause recording"), true).clicked() {
                    sys::command(sys::Command::Pause);
                }
            }
        }
    }
}

/// Miernik z segmentów, od -60 dB do 0 dB.
pub fn meter(ui: &mut Ui, w: f32, level: f32) {
    const N: usize = 19;
    let db = 20.0 * level.max(1e-6).log10();
    let lit = ((db + 60.0) / 60.0 * N as f32).round();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 21.0), Sense::hover());
    let step = w / N as f32;
    for i in 0..N {
        let c = if (i as f32) < lit { if i >= 17 { REC } else if i >= 11 { WARN } else { accent() } } else { TRACK };
        let r = egui::Rect::from_min_size(pos2(rect.left() + step * i as f32, rect.top()), vec2(step * 0.64, 21.0));
        ui.painter().rect_filled(r, 2.0, c);
    }
}

pub fn empty(ui: &mut Ui, i: &str, head: &str, text: &str) {
    ui.add_space((ui.available_height() * 0.28).max(20.0));
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(64.0, 60.0), Sense::hover());
        ui.painter().text(r.center(), Align2::CENTER_CENTER, i, body(50.0), EDGE);
        ui.label(title(19.0, head));
        ui.label(muted(text));
    });
}
