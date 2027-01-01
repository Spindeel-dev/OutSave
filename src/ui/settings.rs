//! Ustawienia: zakładki z panelami, zapis dopiero przyciskiem "Zapisz zmiany".
use super::{size_text, status::meter, style::*, sys, widgets::*, State, Window};
use crate::{
    discord, update,
    config::{self, Channel, Clean, Config, Corner, ForGame, Key, LENGTHS},
    codec::Codec, cs2, fivem, send,
    games::GAMES,
    i18n::{t, tf, LANGS},
};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, Layout, Rect, RichText, Sense, StrokeKind, Ui};
use egui_phosphor::regular as icon;
use std::sync::mpsc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    General,
    Recording,
    Sound,
    Keys,
    Storage,
    Games,
    Apps,
}

/// Listy z systemu; czytane w tle przy wejściu w ustawienia, bo bywają powolne.
#[derive(Default)]
pub struct Lists {
    speakers: Vec<(String, String)>,
    mics: Vec<(String, String)>,
    encoders: Vec<String>,
    /// Formaty z karty graficznej i czy Windows je odtworzy.
    codecs: Vec<(Codec, bool)>,
    monitors: Vec<String>,
    apps: Vec<(String, String)>,
    screen: (u32, u32),
    /// Program Stream Deck i plik naszej wtyczki.
    deck: (bool, Option<std::path::PathBuf>),
    rx: Option<mpsc::Receiver<Lists>>,
    loaded: bool,
    test: Option<sys::MicTest>,
    cache_note: Option<String>,
    hook: Hook,
}

/// Dodawanie kanału Discorda: wklejony adres i sprawdzanie go w tle.
#[derive(Default)]
struct Hook {
    text: String,
    rx: Option<mpsc::Receiver<Result<Channel, String>>>,
    error: String,
}
impl Lists {
    pub fn refresh(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.loaded = true;
        self.cache_note = None;
        std::thread::spawn(move || {
            sys::thread_init();
            let _ = tx.send(Lists {
                speakers: sys::devices(true),
                mics: sys::devices(false),
                encoders: sys::encoders(),
                codecs: sys::codecs(),
                monitors: sys::monitors(),
                apps: sys::running_apps(),
                screen: sys::screen(),
                deck: sys::stream_deck(),
                ..Default::default()
            });
        });
    }
    fn poll(&mut self) {
        if !self.loaded {
            self.refresh();
        }
        if let Some(l) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) {
            *self = Lists { loaded: true, test: self.test.take(), cache_note: self.cache_note.take(), hook: std::mem::take(&mut self.hook), ..l };
        }
    }
}

impl Window {
    pub(super) fn settings(&mut self, ui: &mut Ui) {
        self.lists.poll();
        let full = ui.available_rect_before_wrap();
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - 80.0), full.max);
        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(full.min, pos2(full.right(), foot.top()))));
        {
            let ui = &mut b;
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                ui.label(title(28.0, t("Settings")));
            });
            ui.add_space(9.0);
            let was = self.tab;
            tabs(ui, &mut self.tab, &[
                (Tab::General, icon::GEAR_SIX, t("General")),
                (Tab::Recording, icon::VIDEO_CAMERA, t("Recording")),
                (Tab::Sound, icon::SPEAKER_HIGH, t("Sound")),
                (Tab::Keys, icon::KEYBOARD, t("Shortcuts")),
                (Tab::Storage, icon::DATABASE, t("Storage")),
                (Tab::Games, icon::GAME_CONTROLLER, t("Games")),
                (Tab::Apps, icon::PLUGS_CONNECTED, t("Integrations")),
            ], false);
            if was != self.tab {
                self.stop_capture();
                self.lists.test = None;
            }
            ui.add_space(10.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(self.tab as u8).show(ui, |ui| {
                ui.add_space(6.0);
                match self.tab {
                    Tab::General => self.general(ui),
                    Tab::Recording => self.recording(ui),
                    Tab::Sound => self.sound(ui),
                    Tab::Keys => self.keys(ui),
                    Tab::Storage => self.storage(ui),
                    Tab::Games => self.games(ui),
                    Tab::Apps => self.apps(ui),
                }
                ui.add_space(14.0);
            });
        }
        ui.painter().hline(foot.x_range(), foot.top(), line(1.0, EDGE));
        let mut f = ui.new_child(egui::UiBuilder::new().max_rect(foot).layout(Layout::right_to_left(Align::Center)));
        let dirty = self.dirty();
        if button_h(&mut f, 42.0, Kind::Main, "", t("Save changes"), dirty).clicked() {
            self.save_settings();
        }
        f.add_space(8.0);
        if button_h(&mut f, 42.0, Kind::Plain, "", t("Cancel"), dirty).clicked() {
            self.drop_settings();
        }
    }

    fn general(&mut self, ui: &mut Ui) {
        let c = &mut self.cfg;
        let auto = &mut self.autostart.0;
        columns(ui, 0.49, &mut |ui, left| {
            if left {
                section(ui, icon::POWER, t("Startup"), None, |ui| {
                    toggle_row(ui, t("Start with Windows"), "", auto);
                    ui.add_enabled_ui(*auto, |ui| toggle_row(ui, t("Start in the background"), t("Without opening this window."), &mut c.start_w_tle));
                    toggle_row(ui, t("Minimize to tray"), t("When on, closing the window keeps recording. When off, it quits OutSave."), &mut c.do_zasobnika);
                });
                ui.add_space(18.0);
                section(ui, icon::GLOBE, t("Interface"), None, |ui| {
                    row(ui, t("Language"), "", |ui| select(ui, 220.0, &mut c.jezyk, &LANGS.map(|l| (l.0.to_string(), l.1.to_string()))));
                    row(ui, t("Theme"), "", |ui| select(ui, 220.0, &mut c.motyw, &THEMES.map(|l| (l.0.to_string(), t(l.1).to_string()))));
                    row(ui, t("Interface size"), "", |ui| {
                        let mut o: Vec<u32> = vec![80, 90, 100, 110, 125];
                        if !o.contains(&c.skala) {
                            o.push(c.skala);
                        }
                        select(ui, 220.0, &mut c.skala, &o.iter().map(|&v| (v, format!("{v}%"))).collect::<Vec<_>>())
                    });
                    row(ui, t("Accent color"), "", |ui| accents(ui, &mut c.akcent));
                });
            } else {
                section(ui, icon::BELL, t("Notifications"), None, |ui| {
                    toggle_row(ui, t("Clip saved|setting"), "", &mut c.powiadomienie_klip);
                    toggle_row(ui, t("Confirmation sound"), "", &mut c.dzwiek_po_zapisie);
                    toggle_row(ui, t("Low disk space"), t("When less than 10 GB is free."), &mut c.powiadomienie_dysk);
                });
                ui.add_space(18.0);
                section(ui, icon::STACK, t("In-game overlay"), None, |ui| {
                    toggle_row(ui, t("Show overlay"), t("A small status in the corner. It isn't visible in clips. Games in exclusive full screen may hide it."), &mut c.nakladka);
                    ui.add_enabled_ui(c.nakladka, |ui| {
                        row(ui, t("Position"), "", |ui| {
                            let o = [(Corner::PrawyGorny, t("Top right")), (Corner::LewyGorny, t("Top left")), (Corner::PrawyDolny, t("Bottom right")), (Corner::LewyDolny, t("Bottom left"))];
                            select(ui, 220.0, &mut c.pozycja_nakladki, &o.map(|(v, n)| (v, n.to_string())))
                        });
                        toggle_row(ui, t("Show FPS counter"), t("Counts frames shown on the monitor, so at most its refresh rate."), &mut c.licznik_fps);
                    });
                });
            }
        });
        ui.add_space(18.0);
        let default = Config { folder: self.cfg.folder.clone(), jezyk: self.cfg.jezyk.clone(), gry: self.cfg.gry.clone(), inne_gry: self.cfg.inne_gry.clone(), osobne: self.cfg.osobne.clone(), kanaly: self.cfg.kanaly.clone(), discord_id: self.cfg.discord_id.clone(), ..Default::default() };
        if !sys::from_store() {
            let get = |f: fn(&crate::telemetry::Telemetry) -> &std::sync::atomic::AtomicU32| sys::telemetry().map_or(0, |t| f(t).load(std::sync::atomic::Ordering::Relaxed));
            let (state, new, rec) = (get(|t| &t.update), update::Version::unpack(get(|t| &t.update_version)).to_string(), get(|t| &t.rec) != 0);
            section(ui, icon::ARROWS_CLOCKWISE, t("Updates"), None, |ui| {
                toggle_row(ui, t("Update automatically"), t("Asks GitHub for a new version twice a day and installs it when you aren't playing."), &mut self.cfg.aktualizacje);
                let about = match state {
                    update::CHECKING => t("Checking...").to_string(),
                    update::DOWNLOADING => tf("Downloading {0}...", &[new.clone()]),
                    update::READY if rec => tf("Version {0} is ready. Stop the recording first.", &[new.clone()]),
                    update::READY => tf("Version {0} is ready. OutSave restarts in a few seconds.", &[new.clone()]),
                    update::AVAILABLE => tf("Version {0} is available. This copy has no installer, so download it yourself.", &[new.clone()]),
                    update::NEWEST => t("You have the newest version.").to_string(),
                    update::FAILED => t("Couldn't check. Are you online?").to_string(),
                    _ => String::new(),
                };
                row(ui, &format!("OutSave {}", env!("CARGO_PKG_VERSION")), if matches!(state, update::READY | update::AVAILABLE) { &about } else { "" }, |ui| match state {
                    update::READY => {
                        if secondary(ui, icon::DOWNLOAD_SIMPLE, t("Update now"), !rec).clicked() {
                            sys::command(sys::Command::Update);
                        }
                    }
                    update::AVAILABLE => {
                        if secondary(ui, icon::ARROW_SQUARE_OUT, t("Open website"), true).clicked() {
                            sys::open(std::path::Path::new(update::PAGE));
                        }
                    }
                    _ => {
                        let free = self.state.0 != State::Off && !matches!(state, update::CHECKING | update::DOWNLOADING);
                        if secondary(ui, "", t("Check now"), free).clicked() {
                            sys::command(sys::Command::CheckUpdate);
                        }
                        if !about.is_empty() {
                            ui.add_space(10.0);
                            ui.label(RichText::new(&about).size(14.0).color(MUTED));
                        }
                    }
                });
            });
            ui.add_space(18.0);
        }
        section(ui, icon::LIFEBUOY, t("Help"), None, |ui| {
            row(ui, t("Recording test"), t("Records the screen for 8 s and shows whether video and audio work."), |ui| {
                if secondary(ui, icon::PLAY, t("Run test"), true).clicked() {
                    sys::self_test();
                }
            });
            row(ui, t("Log"), t("Useful when something isn't working."), |ui| {
                if secondary(ui, "", t("Show"), true).clicked() {
                    sys::show_log();
                }
            });
            row(ui, t("Default settings"), t("Keeps your clip folder, games and language."), |ui| {
                if secondary(ui, "", t("Restore|settings"), self.cfg != default).clicked() {
                    self.cfg = default;
                }
            });
            row(ui, t("Quit OutSave"), t("Stops recording and closes OutSave completely."), |ui| {
                if secondary(ui, "", t("Quit"), self.state.0 != State::Off).clicked() {
                    sys::command(sys::Command::Quit);
                }
            });
        });
    }

    fn apps(&mut self, ui: &mut Ui) {
        let link = sys::telemetry().map_or(discord::OFF, |t| t.discord.load(std::sync::atomic::Ordering::Relaxed));
        let active = !self.saved.discord_app().is_empty();
        let c = &mut self.cfg;
        let Lists { deck, hook, .. } = &mut self.lists;
        let cs2_state = (self.saved.cs2, sys::telemetry().map_or(cs2::OFF, |t| t.cs2.load(std::sync::atomic::Ordering::Relaxed)));
        let server = (self.saved.fivem, sys::telemetry().map_or(fivem::OFF, |t| t.fivem.load(std::sync::atomic::Ordering::Relaxed)));
        columns(ui, 0.505, &mut |ui, left| {
            if left {
                let mut on = c.profil_discord;
                section(ui, icon::DISCORD_LOGO, t("Discord profile"), Some(&mut on), |ui| {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(muted(t("While OutSave is recording, your profile shows OutSave and how long you've been playing. OutSave passes this to the Discord app on this PC, and Discord shows it to others."))).wrap());
                    ui.add_space(6.0);
                    ui.add_enabled_ui(c.profil_discord, |ui| {
                        toggle_row(ui, t("Show the game's name"), "", &mut c.profil_gra);
                        toggle_row(ui, t("Download button"), t("Others can get OutSave from your profile. Discord shows the button to them, but not to you."), &mut c.profil_link);
                        if discord::APP_ID.is_empty() {
                            row(ui, t("Application ID"), t("From your app at discord.com/developers."), |ui| {
                                let e = egui::TextEdit::singleline(&mut c.discord_id).margin(egui::Margin::symmetric(12, 8)).char_limit(20).desired_width(176.0);
                                if ui.add(e.hint_text("1234567890123456789")).changed() {
                                    c.discord_id.retain(|x| x.is_ascii_digit());
                                }
                            });
                            row(ui, t("Create the app"), t("Free, done once. Name it OutSave."), |ui| {
                                if secondary(ui, icon::ARROW_SQUARE_OUT, t("Open website"), true).clicked() {
                                    sys::open(std::path::Path::new("https://discord.com/developers/applications"));
                                }
                            });
                        }
                    });
                    if c.profil_discord {
                        let (text, color) = match link {
                            _ if discord::APP_ID.is_empty() && !discord::valid_id(&c.discord_id) => (t("Enter the application ID (17-20 digits)."), MUTED),
                            _ if !active => (t("Save changes to connect."), MUTED),
                            discord::CONNECTED => (t("Connected to Discord."), accent_text()),
                            discord::BAD_ID => (t("Discord doesn't know this application ID."), REC),
                            discord::SEARCHING => (t("Waiting for the Discord app on this PC."), MUTED),
                            _ => (t("Connects when recording starts."), MUTED),
                        };
                        ui.add_space(4.0);
                        ui.label(RichText::new(text).size(14.0).color(color));
                    }
                    ui.add_space(8.0);
                });
                c.profil_discord = on;
                ui.add_space(18.0);
                section(ui, icon::HASH, t("Discord channels"), None, |ui| channels(ui, &mut c.kanaly, hook));
            } else {
                section(ui, icon::SQUARES_FOUR, "Stream Deck", None, |ui| {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(muted(t("Buttons for saving clips, screen recording, pausing, muting and screenshots. They show what OutSave is doing."))).wrap());
                    ui.add_space(6.0);
                    let hint = match deck {
                        (false, _) => t("Install Elgato's Stream Deck app first."),
                        (_, None) => t("OutSave.streamDeckPlugin should be in the same folder as outsave.exe."),
                        _ => t("Stream Deck opens and asks you to confirm."),
                    };
                    row(ui, t("OutSave plugin"), hint, |ui| {
                        if let (true, Some(p)) = (deck.0, &deck.1) {
                            if secondary(ui, icon::DOWNLOAD_SIMPLE, t("Install"), true).clicked() {
                                sys::open(p);
                            }
                        }
                    });
                });
                ui.add_space(18.0);
                let mut on = c.fivem;
                section(ui, icon::GAME_CONTROLLER, "FiveM", Some(&mut on), |ui| {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(muted(t("The server you play on can save a clip for you, for example after a kill or a robbery. It only says when. The clip stays on your PC."))).wrap());
                    ui.add_space(6.0);
                    if c.fivem {
                        let (text, color) = match server {
                            (false, _) => (t("Save changes to turn it on."), MUTED),
                            (_, fivem::HEARD) => (t("Connected. The server has the OutSave resource."), accent_text()),
                            (_, fivem::READY) => (t("Ready. Join a server with the OutSave resource."), MUTED),
                            (_, fivem::BUSY) => (t("Another app is using OutSave's connection (port 47650)."), REC),
                            _ => (t("Works while OutSave is running."), MUTED),
                        };
                        ui.label(RichText::new(text).size(14.0).color(color));
                        ui.add_space(8.0);
                    }
                    row(ui, t("For server owners"), t("A free resource for your server, with instructions inside."), |ui| {
                        if let Some(p) = sys::fivem_resource() {
                            if secondary(ui, icon::FOLDER_OPEN, t("Show file"), true).clicked() {
                                sys::reveal(&p);
                            }
                        }
                    });
                });
                c.fivem = on;
                ui.add_space(18.0);
                let mut on = c.cs2;
                section(ui, icon::CROSSHAIR, "Counter-Strike 2", Some(&mut on), |ui| {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(muted(t("Saves your best rounds by itself. OutSave uses game data that Valve offers for this and doesn't touch the game."))).wrap());
                    ui.add_space(6.0);
                    ui.add_enabled_ui(c.cs2, |ui| {
                        row(ui, t("Save a round with"), t("All your kills in a round go into one clip, if they fit in the clip length."), |ui| {
                            let o = [1, 2, 3, 4, 5].map(|n| (n, match n { 1 => t("any kill").to_string(), 5 => t("an ace").into(), _ => tf("{0} kills or more", &[n.to_string()]) }));
                            select(ui, 214.0, &mut c.cs2_od, &o);
                        });
                    });
                    if c.cs2 {
                        let (text, color) = match cs2_state {
                            (false, _) => (t("Save changes to turn it on."), MUTED),
                            (_, cs2::HEARD) => (t("Connected to CS2."), accent_text()),
                            (_, cs2::READY) => (t("Ready. If CS2 is running, restart it once."), MUTED),
                            (_, cs2::MISSING) => (t("CS2 wasn't found in your Steam library."), WARN),
                            _ => (t("Works while OutSave is running."), MUTED),
                        };
                        ui.add_space(4.0);
                        ui.label(RichText::new(text).size(14.0).color(color));
                    }
                    ui.add_space(8.0);
                });
                c.cs2 = on;
            }
        });
    }

    fn recording(&mut self, ui: &mut Ui) {
        let screen = if self.lists.screen.1 > 0 { self.lists.screen } else { (1920, 1080) };
        let (w, h) = config::output_size(screen.0, screen.1, self.cfg.max_wysokosc);
        let newest = self.library.newest();
        let tex = newest.and_then(|p| self.library.thumb(&p));
        let c = &mut self.cfg;
        let lists = &self.lists;
        let mut go_keys = false;
        columns(ui, 0.505, &mut |ui, left| {
            if left {
                section(ui, icon::CLOCK_COUNTER_CLOCKWISE, t("Capture"), None, |ui| {
                    toggle_row(ui, t("Replay buffer"), t("Keeps the last moments ready to save. When off, only screen recordings work."), &mut c.bufor);
                    row(ui, t("Source"), t("Active game: records only while a selected game is running."), |ui| {
                        let mut o = vec![(u32::MAX, t("Active game").to_string())];
                        o.extend((0..lists.monitors.len().max(1)).map(|i| (i as u32, tf("Monitor {0}", &[lists.monitors.get(i).cloned().unwrap_or((i + 1).to_string())]))));
                        let mut v = if c.zawsze { c.monitor } else { u32::MAX };
                        if select(ui, 242.0, &mut v, &o) {
                            c.zawsze = v != u32::MAX;
                            c.monitor = if c.zawsze { v } else { 0 };
                        }
                    });
                    row(ui, t("Clip length"), t("Applies right away and keeps the current buffer."), |ui| ui.label(title(15.0, c.length_text())));
                    segments(ui, "len", 0.0, &mut c.sekundy, &LENGTHS);
                    ui.add_space(10.0);
                });
                ui.add_space(18.0);
                section(ui, icon::SLIDERS_HORIZONTAL, t("Video quality"), None, |ui| {
                    row(ui, t("Resolution"), t("Smaller screens are never upscaled."), |ui| {
                        let o = [720, 1080, 1440, 2160, 0].map(|m| {
                            let s = config::output_size(screen.0, screen.1, m);
                            let n = match m {
                                0 => tf("Screen ({0} × {1})", &[s.0.to_string(), s.1.to_string()]),
                                _ => format!("{} × {m}", if m <= screen.1 { s.0 } else { m * 16 / 9 }),
                            };
                            (m, n)
                        });
                        select(ui, 242.0, &mut c.max_wysokosc, &o);
                    });
                    row(ui, t("Frame rate"), "", |ui| {
                        let mut o = vec![(30, "30"), (60, "60"), (120, "120")];
                        let other = c.fps.to_string();
                        if !o.iter().any(|x| x.0 == c.fps) {
                            o.push((c.fps, &other));
                        }
                        segments(ui, "fps", 242.0, &mut c.fps, &o);
                    });
                    row(ui, t("Bitrate"), t("Higher is sharper but takes more space."), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.allocate_ui_with_layout(vec2(70.0, 30.0), Layout::right_to_left(Align::Center), |ui| {
                            ui.set_min_width(70.0);
                            ui.label(RichText::new(tf("{0} Mbps", &[(c.bitrate(w, h) as f64 / 1e6).round().to_string()])).size(14.5));
                        });
                        let mut v = c.bitrate(w, h) as f32 / 1e6;
                        if slider(ui, 210.0, &mut v, 2.0..=60.0).changed() {
                            c.bitrate_mbps = v.round() as u32;
                        }
                        if c.bitrate_mbps > 0 && ghost(ui, icon::ARROW_COUNTER_CLOCKWISE, t("Match to resolution automatically"), 17.0, MUTED).clicked() {
                            c.bitrate_mbps = 0;
                        }
                    });
                    row(ui, t("Codec"), t("HEVC and AV1 look sharper at the same file size. H.264 plays everywhere."), |ui| {
                        let mut o = vec![(Codec::H264, t("H.264 (plays everywhere)").to_string())];
                        o.extend(lists.codecs.iter().filter(|x| x.0 != Codec::H264).map(|x| (x.0, if x.0 == Codec::Av1 { t("AV1 (sharpest)") } else { t("HEVC (sharper)") }.to_string())));
                        if !o.iter().any(|x| x.0 == c.kodek) {
                            o.push((c.kodek, c.kodek.name().into()));
                        }
                        ui.add_enabled_ui(c.koder != "cpu", |ui| select(ui, 242.0, &mut c.kodek, &o)).response.on_disabled_hover_text(t("The processor records only in H.264."));
                    });
                    if c.koder != "cpu" && lists.codecs.contains(&(c.kodek, false)) {
                        row(ui, &tf("{0} extension missing", &[c.kodek.name().into()]), t("Recording works, but OutSave needs this extension to show the clips."), |ui| {
                            if secondary(ui, icon::ARROW_SQUARE_OUT, t("Get the extension"), true).clicked() {
                                let id = if c.kodek == Codec::Av1 { "9MVZQVXJBQ9V" } else { "9NMZLZ57R3T7" };
                                sys::open(std::path::Path::new(&format!("ms-windows-store://pdp/?ProductId={id}")));
                            }
                        });
                    }
                    row(ui, t("Encoder"), t("The graphics card is the lightest for games."), |ui| {
                        let mut o = vec![(String::new(), t("Automatic").to_string())];
                        o.extend(lists.encoders.iter().map(|e| (e.clone(), e.clone())));
                        if !c.koder.is_empty() && c.koder != "cpu" && !lists.encoders.contains(&c.koder) {
                            o.push((c.koder.clone(), c.koder.clone()));
                        }
                        o.push(("cpu".into(), t("Processor (slower)").into()));
                        select(ui, 242.0, &mut c.koder, &o);
                    });
                    toggle_row(ui, t("Mouse cursor"), t("Useful in games with menus and inventories."), &mut c.kursor);
                });
            } else {
                section(ui, icon::MONITOR, t("Preview"), None, |ui| {
                    let size = vec2(ui.available_width(), (ui.available_width() * 0.548).round());
                    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
                    ui.painter().rect_filled(r, 9.0, control());
                    match &tex {
                        Some(t) => {
                            let cut = (1.0 - 0.548 * 16.0 / 9.0) / 2.0;
                            egui::Image::new(t).uv(Rect::from_min_max(pos2(0.0, cut), pos2(1.0, 1.0 - cut))).corner_radius(9.0).fit_to_exact_size(size).paint_at(ui, r);
                        }
                        None => drop(ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::MONITOR_PLAY, body(54.0), EDGE)),
                    }
                    ui.painter().rect_stroke(r, 9.0, line(1.0, EDGE), StrokeKind::Inside);
                    let g = ui.painter().layout_no_wrap(format!("{h}p   •   {} FPS", c.fps), body(14.0), TEXT);
                    let chip = Rect::from_min_size(r.left_bottom() + vec2(11.0, -39.0), g.size() + vec2(40.0, 10.0));
                    ui.painter().rect_filled(chip, 7.0, Color32::from_black_alpha(190));
                    ui.painter().circle_filled(pos2(chip.left() + 14.0, chip.center().y), 4.5, accent());
                    ui.painter().galley(pos2(chip.left() + 27.0, chip.center().y - g.size().y / 2.0), g, TEXT);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.set_min_height(38.0);
                        ui.label(RichText::new(tf("Clip size ({0})", &[c.length_text()])).size(15.0));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(title(16.5, format!("~{}", size_text(c.clip_bytes(w, h))))));
                    });
                });
                ui.add_space(18.0);
                framed(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_min_height(38.0);
                        ui.spacing_mut().item_spacing.x = 16.0;
                        ui.label(RichText::new(icon::KEYBOARD).size(28.0));
                        ui.label(title(16.0, t("Save shortcut")));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let r = ui.scope(|ui| keycaps(ui, &c.skrot)).response.interact(Sense::click());
                            go_keys = r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                        });
                    });
                });
            }
        });
        if go_keys {
            self.tab = Tab::Keys;
        }
    }

    fn sound(&mut self, ui: &mut Ui) {
        let rec = self.recording_now();
        let level = self.live.mic;
        let c = &mut self.cfg;
        let lists = &mut self.lists;
        let named = |list: &[(String, String)], now: &str| {
            let mut o = vec![(String::new(), t("Windows default").to_string())];
            o.extend(list.iter().cloned());
            if !o.iter().any(|x| x.0 == now) {
                o.push((now.into(), t("Disconnected device").into()));
            }
            o
        };
        columns(ui, 0.49, &mut |ui, left| {
            if left {
                let mut on = c.dzwiek_systemu;
                section(ui, icon::SPEAKER_HIGH, t("System sound"), Some(&mut on), |ui| {
                    ui.add_enabled_ui(c.dzwiek_systemu, |ui| {
                        let o = named(&lists.speakers, &c.wyjscie);
                        row(ui, t("Output"), "", |ui| {
                            ui.add_enabled_ui(!c.tylko_gra && !c.discord, |ui| select(ui, 253.0, &mut c.wyjscie, &o))
                                .response
                                .on_disabled_hover_text(t("With Discord or game-only sound, Windows picks sound by app, not by device."));
                        });
                        volume_row(ui, t("Volume"), &mut c.glosnosc_systemu, 1.5);
                        toggle_row(ui, t("Game sound only"), t("Without music, browser and other apps. Needs Windows 10 2004 or newer."), &mut c.tylko_gra);
                    });
                });
                c.dzwiek_systemu = on;
                ui.add_space(18.0);
                let mut on = c.discord;
                section(ui, icon::DISCORD_LOGO, "Discord", Some(&mut on), |ui| {
                    ui.add_enabled_ui(c.discord, |ui| {
                        volume_row(ui, t("Volume"), &mut c.glosnosc_discorda, 1.5);
                        toggle_row(ui, t("Separate track"), t("Lets you change its volume later in the editor. Needs Windows 10 2004 or newer."), &mut c.discord_osobno);
                    });
                });
                c.discord = on;
            } else {
                let mut on = c.mikrofon;
                section(ui, icon::MICROPHONE, t("Microphone"), Some(&mut on), |ui| {
                    ui.add_enabled_ui(c.mikrofon, |ui| {
                        let o = named(&lists.mics, &c.wejscie);
                        row(ui, t("Input"), "", |ui| select(ui, 253.0, &mut c.wejscie, &o));
                        volume_row(ui, t("Volume"), &mut c.glosnosc_mikrofonu, 2.0);
                        let testing = lists.test.as_ref().and_then(|x| x.state.lock().unwrap().clone().ok()).unwrap_or(false);
                        row(ui, t("Signal level"), if rec || testing { "" } else { t("Works while recording or during the microphone test.") }, |ui| {
                            let v = if testing { lists.test.as_ref().and_then(|x| x.levels.lock().unwrap().last().copied()).unwrap_or(0.0) } else { level };
                            meter(ui, 292.0f32.min(ui.available_width() - 130.0), v);
                        });
                        toggle_row(ui, t("Noise reduction"), t("Removes fans, keyboard and hum."), &mut c.redukcja_szumow);
                        toggle_row(ui, t("Separate track"), t("Lets you change its volume later in the editor."), &mut c.osobne_sciezki);
                    });
                });
                c.mikrofon = on;
                ui.add_space(18.0);
                section(ui, icon::HEADPHONES, t("Microphone test"), None, |ui| {
                    let state = lists.test.as_ref().map(|x| x.state.lock().unwrap().clone());
                    let busy = matches!(state, Some(Ok(true)));
                    row(ui, "", "", |ui| {
                        if button_h(ui, 40.0, Kind::Plain, if busy { icon::STOP } else { icon::PLAY }, if busy { t("Stop test") } else { t("Start test") }, true).clicked() {
                            lists.test = (!busy).then(|| sys::MicTest::start(c));
                        }
                        ui.add_space(10.0);
                        let v = lists.test.as_ref().map(|x| x.levels.lock().unwrap().clone()).unwrap_or_default();
                        let (r, _) = ui.allocate_exact_size(vec2((ui.available_width() - 6.0).max(80.0), 44.0), Sense::hover());
                        wave(ui, r, &v);
                    });
                    match state {
                        Some(Err(e)) => drop(ui.add(egui::Label::new(RichText::new(e).size(13.0).color(WARN)).wrap())),
                        _ => drop(ui.add(egui::Label::new(small(t("Speak for 5 s, then you'll hear the recording."))).wrap())),
                    }
                    if busy {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
                    }
                });
            }
        });
    }

    fn keys(&mut self, ui: &mut Ui) {
        let mut start = None;
        let mut clear = None;
        let capture = self.capture_key;
        let c = &self.cfg;
        let mut line_of = |ui: &mut Ui, k: Key, name: &str| {
            row(ui, name, "", |ui| {
                let waiting = capture == Some(k);
                if ghost(ui, if waiting { icon::X } else { icon::PENCIL_SIMPLE }, if waiting { t("Cancel") } else { t("Change shortcut") }, 21.0, TEXT).clicked() {
                    start = Some(k);
                }
                if k != Key::Save && !c.key(k).is_empty() && !waiting && ghost(ui, icon::PROHIBIT, t("Turn off this shortcut"), 17.0, EDGE).clicked() {
                    clear = Some(k);
                }
                let r = ui
                    .scope(|ui| {
                        if waiting {
                            ui.label(title(14.5, t("Press a key")).color(accent_text()));
                        } else if c.key(k).is_empty() {
                            ui.label(muted(t("Not set")));
                        } else {
                            keycaps(ui, c.key(k));
                        }
                    })
                    .response
                    .interact(Sense::click());
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    start = Some(k);
                }
            });
        };
        columns(ui, 0.487, &mut |ui, left| {
            if left {
                section(ui, icon::VIDEO_CAMERA, t("Recording"), None, |ui| {
                    for (k, n) in [
                        (Key::Save, t("Save clip")),
                        (Key::Start, t("Start screen recording")),
                        (Key::Stop, t("Stop screen recording")),
                        (Key::Pause, t("Pause or resume")),
                        (Key::Shot, t("Take a screenshot")),
                    ] {
                        line_of(ui, k, n);
                    }
                });
            } else {
                section(ui, icon::MICROPHONE, t("Sound"), None, |ui| {
                    line_of(ui, Key::Mic, t("Mute microphone"));
                    line_of(ui, Key::Sound, t("Mute game sound"));
                });
                ui.add_space(16.0);
                section(ui, icon::STACK, t("Interface"), None, |ui| {
                    line_of(ui, Key::Overlay, t("Show overlay"));
                    line_of(ui, Key::Library, t("Open library"));
                });
            }
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let d = Config::default();
                let same = Key::ALL.iter().all(|k| self.cfg.key(*k) == d.key(*k));
                if button_h(ui, 42.0, Kind::Plain, icon::ARROW_COUNTER_CLOCKWISE, t("Restore defaults"), !same).clicked() {
                    for k in Key::ALL {
                        *self.cfg.key_mut(k) = d.key(k).into();
                    }
                }
                ui.add_space(12.0);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.add_space(2.0);
                    ui.label(RichText::new(t("Click a shortcut to change it.")).size(14.5).color(MUTED));
                    let two = [self.cfg.skrot.clone(), self.cfg.skrot_start.clone()];
                    ui.add(egui::Label::new(small(tf("{0} and {1} work everywhere. The others work only in games and while recording the screen, so they don't block other apps.", &two))).wrap());
                });
            });
        });
        if let Some(k) = clear {
            self.cfg.key_mut(k).clear();
        }
        if let Some(k) = start {
            if capture == Some(k) {
                self.stop_capture();
            } else {
                self.capture_key = Some(k);
                sys::command(sys::Command::HotkeyOff);
            }
        }
        let Some(k) = capture else { return };
        match read_hotkey(ui.ctx()) {
            Some(None) => self.stop_capture(),
            Some(Some(text)) => match config::parse_hotkey(&text) {
                Ok(_) => {
                    // Ten sam klawisz nie może robić dwóch rzeczy, więc poprzednia czynność go traci.
                    if let Some(old) = self.cfg.key_taken(k, &text) {
                        if old == Key::Save {
                            self.error = Some(t("This key already saves clips. Change that shortcut first.").into());
                            return self.stop_capture();
                        }
                        self.cfg.key_mut(old).clear();
                    }
                    *self.cfg.key_mut(k) = text;
                    self.error = None;
                    self.stop_capture();
                }
                Err(e) => self.error = Some(format!("{e:#}")),
            },
            None => {}
        }
    }

    fn storage(&mut self, ui: &mut Ui) {
        let folder = sys::clips_folder(&self.cfg);
        let used = self.library.counts().bytes;
        let free = sys::free_space(&folder).or_else(|| sys::free_space(folder.parent()?));
        let c = &mut self.cfg;
        let lists = &mut self.lists;
        let mut thumbs_gone = false;
        columns(ui, 0.505, &mut |ui, left| {
            if left {
                section(ui, icon::FOLDER, t("File location"), None, |ui| {
                    row(ui, t("Clip folder"), t("If you change the folder, existing clips stay in the old one."), |ui| {
                        if secondary(ui, icon::FOLDER, t("Change"), true).clicked() {
                            if let Some(p) = sys::pick_folder() {
                                c.folder = p;
                            }
                        }
                        let w = (ui.available_width() - 124.0).clamp(90.0, 200.0);
                        let (r, s) = ui.allocate_exact_size(vec2(w, 35.0), Sense::click());
                        ui.painter().rect_stroke(r, 7.0, line(1.0, EDGE), StrokeKind::Inside);
                        // Koniec ścieżki mówi więcej niż początek, więc skracamy z przodu.
                        let text = shorten(ui, &folder.display().to_string(), w - 24.0);
                        ui.painter().text(pos2(r.left() + 13.0, r.center().y), Align2::LEFT_CENTER, text, body(14.0), TEXT);
                        if s.on_hover_text(format!("{}\n{}", folder.display(), t("Click to open"))).clicked() {
                            let _ = std::fs::create_dir_all(&folder);
                            sys::open(&folder);
                        }
                    });
                    toggle_row(ui, t("Group by game"), t("Each game gets its own folder."), &mut c.grupuj);
                });
                ui.add_space(18.0);
                section(ui, icon::TRASH, t("Automatic cleanup"), None, |ui| {
                    toggle_row(ui, t("Delete the oldest clips"), t("They are deleted permanently, without going to the Trash. Items in the Trash go first."), &mut c.czyszczenie);
                    ui.add_enabled_ui(c.czyszczenie, |ui| {
                        row(ui, t("When"), "", |ui| {
                            let o = [(Clean::Limit, t("After reaching the limit")), (Clean::Dysk, t("Under 10 GB of free space")), (Clean::Wiek, t("Older than 30 days"))];
                            select(ui, 264.0, &mut c.kiedy_czyscic, &o.map(|(v, n)| (v, n.to_string())));
                        });
                        toggle_row(ui, t("Protect favorites"), "", &mut c.chron_ulubione);
                    });
                });
            } else {
                section(ui, icon::DATABASE, t("Storage use"), None, |ui| {
                    let y = ui.cursor().top();
                    ui.painter().hline(ui.max_rect().x_range(), y, line(1.0, LINE));
                    ui.add_space(12.0);
                    ring(ui, used, c.limit_gb);
                    ui.add_space(8.0);
                    row(ui, t("Free disk space"), "", |ui| ui.label(title(17.5, free.map_or("–".into(), size_text))));
                    row(ui, t("Storage limit"), if c.czyszczenie { "" } else { t("Only shows how much is used until you turn on automatic cleanup.") }, |ui| limit(ui, &mut c.limit_gb));
                    let y = ui.cursor().top();
                    ui.painter().hline(ui.max_rect().x_range(), y, line(1.0, LINE));
                    ui.add_space(16.0);
                    let (r, b) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
                    let text = lists.cache_note.clone().unwrap_or_else(|| t("Clear cache").into());
                    b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &text));
                    ui.painter().rect(r, 7.0, if b.hovered() { control() } else { Color32::TRANSPARENT }, line(1.2, TEXT.gamma_multiply(0.8)), StrokeKind::Inside);
                    let g = ui.painter().layout_no_wrap(text, strong(15.0), TEXT);
                    let x = r.center().x - g.size().x / 2.0 + 16.0;
                    ui.painter().text(pos2(x - 22.0, r.center().y), Align2::CENTER_CENTER, icon::BROOM, body(25.0), TEXT);
                    ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, TEXT);
                    focus_ring(ui, &b, 7.0);
                    if b.on_hover_text(t("Removes thumbnails and game icons. They come back by themselves.")).clicked() {
                        lists.cache_note = Some(tf("Cleared {0}", &[size_text(sys::clear_cache())]));
                        thumbs_gone = true;
                    }
                    ui.add_space(8.0);
                });
            }
        });
        if thumbs_gone {
            self.library.refresh();
        }
    }

    fn games(&mut self, ui: &mut Ui) {
        if self.cfg.zawsze {
            ui.label(muted(t("You are recording a whole monitor, so this list has no effect. Change the source in Recording.")));
            ui.add_space(10.0);
        }
        let mut refresh = false;
        let icons: Vec<_> = GAMES.iter().map(|g| self.library.icon(ui.ctx(), g.name)).collect();
        let c = &mut self.cfg;
        let apps = &self.lists.apps;
        let mut open = None;
        columns(ui, 0.505, &mut |ui, left| {
            if left {
                section(ui, icon::GAME_CONTROLLER, t("Detected games"), None, |ui| {
                    for (g, tex) in GAMES.iter().zip(&icons) {
                        let mut on = c.gry.iter().any(|x| x == g.id);
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 47.0), Sense::hover());
                        ui.painter().hline(r.x_range(), r.top(), line(1.0, LINE));
                        let b = Rect::from_center_size(pos2(r.left() + 15.0, r.center().y), vec2(27.0, 27.0));
                        match tex {
                            Some(t) => egui::Image::new(t).paint_at(ui, b),
                            None => letters(ui, b, g.name),
                        }
                        ui.painter().text(pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, g.name, body(15.0), TEXT);
                        let mut u = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(g.id).layout(Layout::right_to_left(Align::Center)));
                        u.spacing_mut().item_spacing.x = 10.0;
                        if toggle(&mut u, g.name, &mut on) {
                            c.gry.retain(|x| x != g.id);
                            if on {
                                c.gry.push(g.id.into());
                            }
                        }
                        if on && !c.zawsze && own_button(&mut u, c, g.id) {
                            open = Some((g.id.to_string(), g.name.to_string()));
                        }
                    }
                });
            } else {
                section(ui, icon::PLUS_CIRCLE, t("Added by you"), None, |ui| {
                    let mut remove = None;
                    if c.inne_gry.is_empty() {
                        row(ui, t("Nothing here yet"), "", |_| {});
                    }
                    for (i, g) in c.inne_gry.iter().enumerate() {
                        row(ui, g, "", |ui| {
                            if ghost(ui, icon::TRASH, t("Remove from the list"), 19.0, REC).clicked() {
                                remove = Some(i);
                            }
                            let key = g.trim().to_lowercase();
                            if !c.zawsze && own_button(ui, c, &key) {
                                open = Some((key, g.clone()));
                            }
                        });
                    }
                    if let Some(i) = remove {
                        let g = c.inne_gry.remove(i);
                        c.osobne.remove(&g.trim().to_lowercase());
                    }
                });
                ui.add_space(18.0);
                section(ui, icon::APP_WINDOW, t("Open apps"), None, |ui| {
                    row(ui, t("A game must be running to show up here."), "", |ui| refresh = secondary(ui, icon::ARROWS_CLOCKWISE, t("Refresh"), true).clicked());
                    for (exe, name) in apps {
                        let known = c.inne_gry.contains(exe) || crate::games::identify(exe, "", "").is_some();
                        row(ui, name, exe, |ui| {
                            if secondary(ui, if known { icon::CHECK } else { icon::PLUS }, if known { t("Added|game") } else { t("Add") }, !known).clicked() {
                                c.inne_gry.push(exe.clone());
                            }
                        });
                    }
                });
            }
        });
        if refresh {
            self.lists.refresh();
        }
        if open.is_some() {
            self.game = open;
        }
    }

    /// Ustawienia jednej gry. Puste pole bierze wartość z zakładki Nagrywanie.
    pub(super) fn game_dialog(&mut self, ctx: &egui::Context) {
        let Some((key, name)) = self.game.clone() else { return };
        let screen = if self.lists.screen.1 > 0 { self.lists.screen } else { (1920, 1080) };
        let c = &mut self.cfg;
        let mut g = c.osobne.get(&key).copied().unwrap_or_default();
        let mut done = false;
        let closed = dialog(ctx, "game", 520.0, icon::SLIDERS_HORIZONTAL, &name, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add(egui::Label::new(muted(t("These apply only in this game. The rest comes from the Recording tab."))).wrap());
            ui.add_space(12.0);
            let list = |now: String, v: Vec<(u32, String)>| -> Vec<(Option<u32>, String)> {
                [(None, tf("Same as usual ({0})", &[now]))].into_iter().chain(v.into_iter().map(|(a, b)| (Some(a), b))).collect()
            };
            let size = |m: u32| { let s = config::output_size(screen.0, screen.1, m); if m == 0 { tf("Screen ({0} × {1})", &[s.0.to_string(), s.1.to_string()]) } else { format!("{m}p") } };
            let mbps = |v: u32| tf("{0} Mbps", &[v.to_string()]);
            row(ui, t("Clip length"), "", |ui| select(ui, 262.0, &mut g.sekundy, &list(c.length_text(), LENGTHS.map(|l| (l.0, l.1.to_string())).into())));
            row(ui, t("Resolution"), t("Smaller screens are never upscaled."), |ui| select(ui, 262.0, &mut g.max_wysokosc, &list(size(c.max_wysokosc), [720, 1080, 1440, 2160, 0].map(|m| (m, size(m))).into())));
            row(ui, t("Frame rate"), "", |ui| select(ui, 262.0, &mut g.fps, &list(format!("{} FPS", c.fps), [30, 60, 120].map(|f| (f, format!("{f} FPS"))).into())));
            row(ui, t("Bitrate"), t("Higher is sharper but takes more space."), |ui| {
                let usual = if c.bitrate_mbps > 0 { mbps(c.bitrate_mbps) } else { t("Automatic").to_lowercase() };
                let mut v = list(usual, [8, 12, 16, 24, 32, 50].map(|m| (m, mbps(m))).into());
                if c.bitrate_mbps > 0 {
                    v.insert(1, (Some(0), t("Automatic").into()));
                }
                select(ui, 262.0, &mut g.bitrate_mbps, &v)
            });
            ui.add_space(20.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                done = button_h(ui, 42.0, Kind::Main, "", t("Done"), true).clicked();
                ui.add_space(8.0);
                if button_h(ui, 42.0, Kind::Plain, icon::ARROW_COUNTER_CLOCKWISE, t("Same as usual"), g != ForGame::default()).clicked() {
                    g = ForGame::default();
                }
            });
        });
        // Gra bez własnych wartości nie zostawia pustego wpisu w pliku.
        if g == ForGame::default() {
            c.osobne.remove(&key);
        } else {
            c.osobne.insert(key, g);
        }
        if closed || done {
            self.game = None;
        }
    }
}

/// Przycisk ustawień gry; w kolorze, gdy gra ma własne.
fn own_button(ui: &mut Ui, c: &Config, key: &str) -> bool {
    let own = c.osobne.get(key);
    let r = ghost(ui, icon::SLIDERS_HORIZONTAL, t("Settings for this game"), 21.0, if own.is_some() { accent_text() } else { MUTED });
    if let Some(g) = own {
        let mut v: Vec<String> = g.sekundy.map(config::length_text).into_iter().collect();
        v.extend(g.max_wysokosc.filter(|m| *m > 0).map(|m| format!("{m}p")));
        v.extend(g.fps.map(|f| format!("{f} FPS")));
        ui.label(small(v.join(" • ")));
    }
    r.clicked()
}

fn channels(ui: &mut Ui, list: &mut Vec<Channel>, hook: &mut Hook) {
    if let Some(r) = hook.rx.as_ref().and_then(|r| r.try_recv().ok()) {
        hook.rx = None;
        match r {
            Ok(c) => {
                hook.text.clear();
                list.push(c);
            }
            Err(e) => hook.error = e,
        }
    }
    ui.add_space(4.0);
    ui.add(egui::Label::new(muted(t("Send clips to your server from the Share window."))).wrap());
    ui.add_space(8.0);
    let mut remove = None;
    for (i, c) in list.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            row(ui, "", "", |ui| {
                if ghost(ui, icon::TRASH, t("Remove from the list"), 19.0, REC).clicked() {
                    remove = Some(i);
                }
                let w = ui.available_width();
                ui.add(egui::TextEdit::singleline(&mut c.nazwa).margin(egui::Margin::symmetric(12, 8)).char_limit(40).desired_width(w - 24.0).hint_text(muted(t("Channel name"))));
            });
        });
    }
    if let Some(i) = remove {
        list.remove(i);
    }
    let busy = hook.rx.is_some();
    row(ui, "", "", |ui| {
        let ready = !busy && !hook.text.trim().is_empty() && list.len() < 20;
        let mut go = secondary(ui, icon::PLUS, if busy { t("Checking...") } else { t("Add") }, ready).clicked();
        let w = ui.available_width();
        let e = ui.add_enabled(!busy, egui::TextEdit::singleline(&mut hook.text).margin(egui::Margin::symmetric(12, 8)).desired_width(w - 24.0).hint_text(muted("https://discord.com/api/webhooks/...")));
        if e.changed() {
            hook.error.clear();
        }
        go |= ready && e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if !go {
            return;
        }
        let Some(a) = send::parse(&hook.text) else {
            hook.error = t("This isn't a Discord webhook address.").into();
            return;
        };
        if list.iter().any(|c| c.adres == a) {
            hook.error = t("This channel is already on the list.").into();
            return;
        }
        hook.error.clear();
        let (tx, rx) = mpsc::channel();
        hook.rx = Some(rx);
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            let _ = tx.send(sys::webhook(&a).map(|(nazwa, _)| Channel { nazwa, adres: a, limit: send::LIMITS[0] }));
            ctx.request_repaint();
        });
    });
    ui.add_space(4.0);
    if hook.error.is_empty() {
        ui.add(egui::Label::new(small(t("In Discord: channel settings > Integrations > Webhooks > New webhook > Copy webhook URL. Keep the address private, anyone who has it can post there."))).wrap());
    } else {
        ui.add(egui::Label::new(RichText::new(&hook.error).size(14.0).color(WARN)).wrap());
    }
    ui.add_space(8.0);
}

/// Dwie kolumny o podanym udziale lewej; każda ma własną wysokość.
fn columns(ui: &mut Ui, part: f32, f: &mut dyn FnMut(&mut Ui, bool)) {
    let full = ui.available_rect_before_wrap();
    let gap = 20.0;
    let w = ((full.width() - gap) * part).round();
    let mut bottom = full.top();
    for left in [true, false] {
        let (x0, x1) = if left { (full.left() + 1.0, full.left() + w) } else { (full.left() + w + gap, full.right() - 1.0) };
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(x0, full.top()), pos2(x1, full.top() + 10_000.0))).id_salt(left));
        c.spacing_mut().item_spacing.y = 0.0;
        f(&mut c, left);
        bottom = bottom.max(c.min_rect().bottom());
    }
    ui.allocate_rect(Rect::from_min_max(full.min, pos2(full.right(), bottom)), Sense::hover());
}

fn accents(ui: &mut Ui, now: &mut String) {
    ui.spacing_mut().item_spacing.x = 3.0;
    for (id, name, color, dark) in ACCENTS.iter().rev() {
        let (r, s) = ui.allocate_exact_size(vec2(29.0, 32.0), Sense::click());
        let on = now == id;
        s.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, t(name)));
        ui.painter().circle_filled(r.center(), 10.5, *color);
        if on {
            ui.painter().circle_stroke(r.center(), 13.5, line(1.5, TEXT));
            ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::CHECK, body(12.0), if *dark { Color32::BLACK } else { Color32::WHITE });
        }
        if s.on_hover_text(t(name)).clicked() {
            *now = id.to_string();
        }
    }
}

/// Fala z testu mikrofonu; przed testem spokojny wzór.
fn wave(ui: &Ui, r: Rect, v: &[f32]) {
    let n = (r.width() / 7.0) as usize;
    for i in 0..n {
        let h = if v.is_empty() {
            0.03
        } else {
            let (a, b) = (i * v.len() / n, ((i + 1) * v.len() / n).max(i * v.len() / n + 1));
            v[a..b.min(v.len())].iter().copied().fold(0.03f32, f32::max).sqrt()
        };
        let x = r.left() + 3.0 + 7.0 * i as f32;
        let b = Rect::from_center_size(pos2(x, r.center().y), vec2(3.0, (r.height() * h).max(4.0)));
        ui.painter().rect_filled(b, 1.5, if v.is_empty() { EDGE } else { accent() });
    }
}

/// Pierścień zajętości.
fn ring(ui: &mut Ui, used: u64, limit_gb: u32) {
    let d = 207.0f32.min(ui.available_width());
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), d), Sense::hover());
    let part = (used as f32 / (limit_gb as f32 * 1e9)).clamp(0.0, 1.0);
    let (c, mid, w) = (r.center(), d / 2.0 - 15.0, 29.0);
    ui.painter().circle_stroke(c, mid, line(w, TRACK));
    if part > 0.002 {
        let n = ((part * 120.0).ceil() as usize).max(2);
        let pts = (0..=n)
            .map(|i| {
                let x = std::f32::consts::TAU * part * i as f32 / n as f32 - std::f32::consts::FRAC_PI_2;
                c + vec2(x.cos(), x.sin()) * mid
            })
            .collect();
        ui.painter().add(egui::Shape::line(pts, line(w, if part > 0.95 { WARN } else { accent() })));
    }
    ui.painter().text(c - vec2(0.0, 10.0), Align2::CENTER_CENTER, size_text(used), strong(25.0), TEXT);
    ui.painter().text(c + vec2(0.0, 18.0), Align2::CENTER_CENTER, tf("of {0} GB", &[limit_gb.to_string()]), body(14.5), MUTED);
}

/// Limit w GB: minus, wartość do wpisania, plus.
fn limit(ui: &mut Ui, v: &mut u32) {
    let (r, _) = ui.allocate_exact_size(vec2(200.0, 33.0), Sense::hover());
    ui.painter().rect_stroke(r, 7.0, line(1.0, EDGE), StrokeKind::Inside);
    for (x, i, hint, up) in [(r.left(), icon::MINUS, t("Less"), false), (r.right() - 46.0, icon::PLUS, t("More|limit"), true)] {
        let b = Rect::from_min_size(pos2(x, r.top()), vec2(46.0, 33.0));
        let s = ui.interact(b, ui.id().with(("limit", up)), Sense::click());
        s.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint));
        if s.hovered() {
            ui.painter().rect_filled(b.shrink(1.5), 6.0, control());
        }
        ui.painter().text(b.center(), Align2::CENTER_CENTER, i, body(16.0), TEXT);
        ui.painter().vline(if up { b.left() } else { b.right() }, b.y_range(), line(1.0, EDGE));
        if s.clicked() {
            let step = if *v >= 500 { 100 } else if *v >= 100 { 50 } else { 10 };
            *v = if up { (*v + step).min(100_000) } else { v.saturating_sub(step).max(10) };
        }
    }
    let mid = Rect::from_min_max(pos2(r.left() + 48.0, r.top() + 2.0), pos2(r.right() - 48.0, r.bottom() - 2.0));
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.bg_stroke = egui::Stroke::NONE;
        w.hovered.bg_stroke = egui::Stroke::NONE;
        ui.put(mid, egui::DragValue::new(v).range(1..=100_000).suffix(" GB").speed(1.0));
    });
}

fn shorten(ui: &Ui, s: &str, w: f32) -> String {
    let fits = |s: &str| ui.painter().layout_no_wrap(s.into(), body(14.0), TEXT).size().x <= w;
    if fits(s) {
        return s.into();
    }
    let v: Vec<(usize, char)> = s.char_indices().collect();
    v.iter().map(|&(i, _)| format!("…{}", &s[i..])).find(|x| fits(x)).unwrap_or_default()
}

/// `Some(None)` = anulowano, `Some(Some(..))` = wciśnięto klawisz.
fn read_hotkey(ctx: &egui::Context) -> Option<Option<String>> {
    ctx.input(|i| {
        i.events.iter().find_map(|e| {
            let egui::Event::Key { key, pressed: true, modifiers: m, .. } = e else { return None };
            if *key == egui::Key::Escape {
                return Some(None);
            }
            let mut s = String::new();
            for (on, n) in [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")] {
                if on {
                    s += n;
                }
            }
            Some(Some(s + key.name()))
        })
    })
}
