//! Status na profilu Discorda: treść i ramki protokołu. Rozmowa idzie tylko z programem
//! Discord na tym samym komputerze (`win::discord`); dalej wysyła ją już sam Discord.
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::io::{Read, Write};

/// Numer aplikacji OutSave z discord.com/developers. Nie jest tajny. Pusty = użytkownik wpisuje własny w ustawieniach.
pub const APP_ID: &str = "1587952968509038705";

/// Najwyżej 31 bajtów. Po angielsku, bo czytają go inni.
const BUTTON: &str = "Download OutSave";

/// Stan połączenia dla okna ustawień.
pub const OFF: u32 = 0;
pub const SEARCHING: u32 = 1;
pub const CONNECTED: u32 = 2;
pub const BAD_ID: u32 = 3;

const HELLO: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    /// Pierwszy wiersz, np. gra. Pusty = bez niego.
    pub details: String,
    pub state: String,
    /// Początek licznika czasu, sekundy od 1970.
    pub start: u64,
    /// Przycisk do strony pobierania. Widzą go inni, właściciel profilu nie.
    pub link: bool,
}

pub fn valid_id(s: &str) -> bool {
    (17..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

/// Discord przyjmuje 2-128 znaków.
fn line(s: &str) -> Option<String> {
    let s: String = s.trim().chars().take(128).collect();
    (s.chars().count() >= 2).then_some(s)
}

fn send(io: &mut impl Write, op: u32, v: &Value) -> Result<()> {
    let text = v.to_string();
    let mut b = Vec::with_capacity(8 + text.len());
    b.extend_from_slice(&op.to_le_bytes());
    b.extend_from_slice(&(text.len() as u32).to_le_bytes());
    b.extend_from_slice(text.as_bytes());
    // Jednym zapisem: ramka nie może przyjść w kawałkach.
    io.write_all(&b)?;
    Ok(())
}

/// Czeka na odpowiedź, po drodze odpowiadając na sprawdzanie połączenia.
fn answer(io: &mut (impl Read + Write)) -> Result<Value> {
    loop {
        let mut h = [0; 8];
        io.read_exact(&mut h)?;
        let (op, n) = (u32::from_le_bytes(h[..4].try_into()?), u32::from_le_bytes(h[4..].try_into()?));
        if n > 1 << 20 {
            bail!("answer too long");
        }
        let mut b = vec![0; n as usize];
        io.read_exact(&mut b)?;
        let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
        match op {
            FRAME => return Ok(v),
            PING => send(io, PONG, &v)?,
            CLOSE => bail!("closed {}: {}", v["code"], v["message"].as_str().unwrap_or("")),
            _ => {}
        }
    }
}

/// `Ok(false)` = Discord nie zna tego numeru aplikacji.
pub fn hello(io: &mut (impl Read + Write), id: &str) -> Result<bool> {
    send(io, HELLO, &json!({"v": 1, "client_id": id}))?;
    match answer(io) {
        Ok(v) if v["evt"] == "READY" => Ok(true),
        Ok(v) => bail!("unexpected answer: {}", v["evt"]),
        Err(e) if e.to_string().starts_with("closed 4000") => Ok(false),
        Err(e) => Err(e),
    }
}

/// Ustawia status; `None` go usuwa.
pub fn show(io: &mut (impl Read + Write), a: Option<&Activity>, n: u64) -> Result<()> {
    let activity = a.map(|a| {
        let mut v = json!({
            "timestamps": {"start": a.start * 1000},
            "assets": {"large_image": "logo", "large_text": "OutSave"},
            "instance": false,
        });
        for (k, s) in [("details", &a.details), ("state", &a.state)] {
            if let Some(s) = line(s) {
                v[k] = s.into();
            }
        }
        if a.link {
            v["buttons"] = json!([{"label": BUTTON, "url": crate::update::PAGE}]);
        }
        v
    });
    send(io, FRAME, &json!({"cmd": "SET_ACTIVITY", "args": {"pid": std::process::id(), "activity": activity}, "nonce": n.to_string()}))?;
    let v = answer(io)?;
    if v["evt"] == "ERROR" {
        bail!("{}: {}", v["data"]["code"], v["data"]["message"].as_str().unwrap_or(""));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Odpowiedzi do odczytania i wszystko, co zostało wysłane.
    struct Pipe(Cursor<Vec<u8>>, Vec<u8>);
    impl Read for Pipe {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(b)
        }
    }
    impl Write for Pipe {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.1.write(b)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    fn pipe(answers: &[(u32, Value)]) -> Pipe {
        let mut b = vec![];
        answers.iter().for_each(|(op, v)| send(&mut b, *op, v).unwrap());
        Pipe(Cursor::new(b), vec![])
    }

    #[test]
    fn talks_to_discord() {
        let mut p = pipe(&[(PING, json!(7)), (FRAME, json!({"evt": "READY"}))]);
        assert!(hello(&mut p, "123").unwrap());
        assert_eq!(p.1[..4], [0; 4]);
        assert_eq!(p.1[p.1.len() - 9..], [4, 0, 0, 0, 1, 0, 0, 0, b'7'], "odpowiedź na PING");
        assert!(!hello(&mut pipe(&[(CLOSE, json!({"code": 4000, "message": "Invalid Client ID"}))]), "1").unwrap());

        let mut p = pipe(&[(FRAME, json!({"evt": null}))]);
        let a = Activity { details: "Ż\"".repeat(100), state: "x".into(), start: 5, link: true };
        show(&mut p, Some(&a), 1).unwrap();
        assert_eq!(u32::from_le_bytes(p.1[4..8].try_into().unwrap()) as usize, p.1.len() - 8, "długość w bajtach");
        let v: Value = serde_json::from_slice(&p.1[8..]).unwrap();
        let a = &v["args"]["activity"];
        assert_eq!(a["details"].as_str().unwrap().chars().count(), 128);
        assert!(a["state"].is_null(), "jeden znak Discord by odrzucił");
        assert_eq!(a["timestamps"]["start"], 5000);
        assert!(BUTTON.len() <= 31 && a["buttons"][0]["label"] == BUTTON && a["buttons"][0]["url"].as_str().unwrap().starts_with("https://github.com/"));
        assert!(show(&mut pipe(&[(FRAME, json!({"evt": "ERROR", "data": {"code": 4002}}))]), None, 2).is_err());
        assert!(APP_ID.is_empty() || valid_id(APP_ID));
        assert!(valid_id("1234567890123456789") && !valid_id("abc") && !valid_id(""));
    }
}
