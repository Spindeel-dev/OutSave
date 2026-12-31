//! Wtyczka do Stream Decka: połączenie z jego programem (WebSocket na tym komputerze) i wygląd przycisków.
//! Sterowanie samą nagrywarką jest w `bin/streamdeck.rs`.
use crate::ui::{sys::Command, State};
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::{io::{Read, Write}, net::TcpStream, time::{SystemTime, UNIX_EPOCH}};

pub const PREFIX: &str = "com.reclip.recorder.";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Save,
    Record,
    Pause,
    Buffer,
    Mic,
    Sound,
    Shot,
    Open,
}
impl Action {
    pub fn parse(id: &str) -> Option<Action> {
        Some(match id.strip_prefix(PREFIX)? {
            "save" => Action::Save,
            "record" => Action::Record,
            "pause" => Action::Pause,
            "buffer" => Action::Buffer,
            "mic" => Action::Mic,
            "sound" => Action::Sound,
            "screenshot" => Action::Shot,
            "open" => Action::Open,
            _ => return None,
        })
    }
}

/// Co teraz robi nagrywarka.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Now {
    pub state: State,
    /// Jak w `Telemetry`: 0 = brak, 1 = trwa, 2 = wstrzymane.
    pub rec: u32,
    pub rec_seconds: u32,
    pub mic_muted: bool,
    pub sound_muted: bool,
    /// Liczniki udanych i nieudanych zapisów.
    pub done: u32,
    pub failed: u32,
}

/// Obrazek przycisku (0 albo 1) i napis, jeśli ma być inny niż ustawiony przez użytkownika.
pub fn look(a: Action, n: &Now) -> (u32, Option<String>) {
    let time = (n.rec > 0).then(|| {
        let s = n.rec_seconds;
        if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
    });
    match a {
        Action::Record => ((n.rec > 0) as u32, time),
        Action::Pause => ((n.rec == 2) as u32, None),
        Action::Buffer => (matches!(n.state, State::Paused | State::Disabled | State::Off) as u32, None),
        Action::Mic => (n.mic_muted as u32, None),
        Action::Sound => (n.sound_muted as u32, None),
        Action::Save | Action::Shot | Action::Open => (0, None),
    }
}

#[derive(Debug, PartialEq)]
pub enum Do {
    Send(Command),
    /// Wysłać i poczekać na wynik zapisu.
    Wait(Command),
    Open,
    /// Już jest tak, jak ma być.
    Nothing,
    Alert,
}

/// `want`: stan wybrany w akcji wielokrotnej Stream Decka.
pub fn press(a: Action, n: &Now, want: Option<u32>) -> Do {
    if a == Action::Open {
        return Do::Open;
    }
    if n.state == State::Off || a == Action::Pause && n.rec == 0 || a == Action::Buffer && n.state == State::Disabled {
        return Do::Alert;
    }
    if want.is_some_and(|w| w == look(a, n).0) && !matches!(a, Action::Save | Action::Shot) {
        return Do::Nothing;
    }
    match a {
        Action::Save => Do::Wait(Command::Save),
        Action::Shot => Do::Wait(Command::Shot),
        Action::Record => Do::Send(if n.rec > 0 { Command::RecordStop } else { Command::RecordStart }),
        Action::Pause => Do::Send(Command::RecordPause),
        Action::Buffer => Do::Send(Command::Pause),
        Action::Mic => Do::Send(Command::Mic),
        Action::Sound => Do::Send(Command::Sound),
        Action::Open => Do::Open,
    }
}

pub fn set_state(context: &str, state: u32) -> Value {
    json!({"event": "setState", "context": context, "payload": {"state": state}})
}
pub fn set_title(context: &str, title: Option<&str>) -> Value {
    // Bez "title" wraca napis użytkownika.
    json!({"event": "setTitle", "context": context, "payload": title.map_or(json!({}), |t| json!({"title": t}))})
}
pub fn simple(event: &str, context: &str) -> Value {
    json!({"event": event, "context": context})
}

/// Najmniejszy potrzebny WebSocket: tylko tekst i tylko 127.0.0.1.
pub struct Socket(TcpStream);
impl Socket {
    pub fn connect(port: u16) -> Result<Socket> {
        let mut s = TcpStream::connect(("127.0.0.1", port))?;
        s.set_nodelay(true)?;
        // Jednym zapisem, żeby prośba nie przyszła w kawałkach.
        s.write_all(format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: UmVDbGlwIFN0cmVhbURlY2s=\r\nSec-WebSocket-Version: 13\r\n\r\n").as_bytes())?;
        let mut head = vec![];
        let mut b = [0];
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut b)?;
            head.push(b[0]);
            if head.len() > 8192 {
                bail!("bad answer");
            }
        }
        if !head.starts_with(b"HTTP/1.1 101") {
            bail!("refused: {}", String::from_utf8_lossy(&head).lines().next().unwrap_or(""));
        }
        Ok(Socket(s))
    }

    pub fn copy(&self) -> Result<Socket> {
        Ok(Socket(self.0.try_clone()?))
    }

    fn frame(&mut self, op: u8, data: &[u8]) -> Result<()> {
        // Program musi maskować to, co wysyła; na jednym komputerze wystarczy maska z zegara.
        let mask = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.subsec_nanos()).to_le_bytes();
        let mut b = vec![0x80 | op];
        match data.len() {
            n if n < 126 => b.push(0x80 | n as u8),
            n if n < 65536 => {
                b.push(0x80 | 126);
                b.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                b.push(0x80 | 127);
                b.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        b.extend_from_slice(&mask);
        b.extend(data.iter().zip(mask.iter().cycle()).map(|(d, m)| d ^ m));
        self.0.write_all(&b)?;
        Ok(())
    }

    pub fn send(&mut self, v: &Value) -> Result<()> {
        self.frame(1, v.to_string().as_bytes())
    }

    /// Następna wiadomość; błąd oznacza koniec połączenia.
    pub fn read(&mut self) -> Result<Value> {
        let mut text = vec![];
        loop {
            let mut h = [0; 2];
            self.0.read_exact(&mut h)?;
            let mut n = (h[1] & 127) as u64;
            if n == 126 {
                let mut b = [0; 2];
                self.0.read_exact(&mut b)?;
                n = u16::from_be_bytes(b) as u64;
            } else if n == 127 {
                let mut b = [0; 8];
                self.0.read_exact(&mut b)?;
                n = u64::from_be_bytes(b);
            }
            if h[1] & 128 != 0 || n + text.len() as u64 > 16 << 20 {
                bail!("bad frame");
            }
            let mut b = vec![0; n as usize];
            self.0.read_exact(&mut b)?;
            match h[0] & 15 {
                0 | 1 => {
                    text.extend(b);
                    if h[0] & 128 != 0 {
                        return Ok(serde_json::from_slice(&text)?);
                    }
                }
                8 => bail!("closed"),
                9 => self.frame(10, &b)?,
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Now = Now { state: State::Recording, rec: 0, rec_seconds: 0, mic_muted: false, sound_muted: true, done: 0, failed: 0 };

    #[test]
    fn buttons() {
        let rec = Now { rec: 1, rec_seconds: 65, ..NOW };
        assert_eq!(look(Action::Record, &rec), (1, Some("1:05".into())));
        assert_eq!(look(Action::Record, &Now { rec_seconds: 3700, ..rec }).1.unwrap(), "1:01:40");
        assert_eq!((look(Action::Record, &NOW), look(Action::Sound, &NOW)), ((0, None), (1, None)));
        assert_eq!(press(Action::Record, &NOW, None), Do::Send(Command::RecordStart));
        assert_eq!(press(Action::Record, &rec, Some(1)), Do::Nothing);
        assert_eq!(press(Action::Record, &rec, Some(0)), Do::Send(Command::RecordStop));
        assert_eq!(press(Action::Save, &NOW, Some(0)), Do::Wait(Command::Save));
        assert_eq!(press(Action::Pause, &NOW, None), Do::Alert);
        let off = Now { state: State::Off, ..NOW };
        assert_eq!((press(Action::Save, &off, None), press(Action::Open, &off, None)), (Do::Alert, Do::Open));
    }

    /// Każda akcja z manifestu ma być znana programowi i mieć swoje obrazki.
    #[test]
    fn manifest() {
        let dir = std::path::Path::new("packaging/streamdeck/com.reclip.recorder.sdPlugin");
        let v: Value = serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
        let list = v["Actions"].as_array().unwrap();
        assert_eq!(list.len(), 8);
        let there = |p: &Value| [".png", "@2x.png"].iter().all(|e| dir.join(format!("{}{e}", p.as_str().unwrap())).exists());
        assert!(there(&v["Icon"]) && there(&v["CategoryIcon"]));
        for a in list {
            assert!(Action::parse(a["UUID"].as_str().unwrap()).is_some(), "{}", a["UUID"]);
            assert!(there(&a["Icon"]) && a["States"].as_array().unwrap().iter().all(|s| there(&s["Image"])), "{}", a["UUID"]);
        }
    }

    #[test]
    fn socket() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0; 1024];
            let n = s.read(&mut b).unwrap();
            assert!(b[..n].ends_with(b"\r\n\r\n"));
            // Odpowiedź, PING i wiadomość w dwóch kawałkach.
            s.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n\x89\x01x\x01\x05{\"a\":\x80\x02 1").unwrap();
            s.write_all(b"\x81\x02{}").unwrap();
            let mut r = [0; 7];
            s.read_exact(&mut r).unwrap();
            assert_eq!((r[0], r[1], r[6] ^ r[2]), (0x8A, 0x81, b'x'), "PONG");
        });
        let mut s = Socket::connect(port).unwrap();
        let _ = s.read(); // "{\"a\":" + " 1" bez nawiasu: błąd JSON, ale połączenie żyje
        assert_eq!(s.read().unwrap(), json!({}));
        t.join().unwrap();
        assert!(s.read().is_err());
    }
}
