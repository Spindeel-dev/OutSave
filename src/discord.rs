//! Status na profilu Discorda: treść i ramki protokołu. Rozmowa idzie tylko z programem
//! Discord na tym samym komputerze (`win::discord`); dalej wysyła ją już sam Discord.
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::io::{Read, Write};

/// Numer aplikacji OutSave z discord.com/developers. Nie jest tajny. Pusty = użytkownik wpisuje własny w ustawieniach.
pub const APP_ID: &str = "1587952968509038705";

/// Najwyżej 31 bajtów. Po angielsku, bo czytają go inni.
const BUTTON: &str = "Download OutSave";

/// Nazwa idzie w statusie, bo Discord długo pamięta starą nazwę aplikacji.
const NAME: &str = "OutSave";
/// Obrazek z repozytorium, więc w panelu Discorda nie trzeba nic wgrywać.
const LOGO: &str = "https://raw.githubusercontent.com/Spindeel-dev/OutSave/main/assets/discord-logo.png";

/// Ikona gry, którą sam Discord pokazuje przy jej nazwie. `None` = gry nie ma na liście.
pub fn game_icon(id: &str) -> Option<String> {
    let (app, icon) = match id {
        "fivem" => ("382624125287399424", "ee9ccf992e703bef1b57463b70618148"),
        "gta5" => ("1402418714716143646", "b77111108195cd5e4dd2011dd39bf67d"),
        "cs2" => ("1158877933042143272", "558f5a26ecb3b17c3dea3d15c1df537a"),
        "minecraft" => ("1402418491272986635", "166fbad351ecdd02d11a3b464748f66b"),
        "roblox" => ("363445589247131668", "f2b60e350a2097289b3b0b877495e55f"),
        "theforest" => ("363409179668512788", "d757f03369c68943d76d6252f47a4813"),
        "sonsoftheforest" => ("1080279445153263686", "48269894766fd44d9a144f8f7541cce0"),
        "valorant" => ("700136079562375258", "e55fc8259df1548328f977d302779ab7"),
        "fortnite" => ("1402418703554842694", "c1864b38910c209afd5bf6423b672022"),
        "lol" => ("1402418696126992445", "bbf8d5494cfb622e452facb7941b2ead"),
        "rust" => ("1402418594532298837", "9ab7e18473429b016307b867e6c924a4"),
        _ => return None,
    };
    Some(format!("https://cdn.discordapp.com/app-icons/{app}/{icon}.png?size=512"))
}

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
    /// Adres ikony gry. Pusty = duże logo OutSave.
    pub icon: Option<String>,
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
        let assets = match &a.icon {
            Some(i) => json!({"large_image": i, "large_text": line(&a.details).unwrap_or(NAME.into()), "small_image": LOGO, "small_text": NAME}),
            None => json!({"large_image": LOGO, "large_text": NAME}),
        };
        let mut v = json!({
            "name": NAME,
            "timestamps": {"start": a.start * 1000},
            // Discord pokazuje jeden status "w grze". Przy kilku wygrywa ten z nowszą datą, a brak daty liczy się jako najstarszy.
            "created_at": a.start * 1000,
            "assets": assets,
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
        let a = Activity { details: "Ż\"".repeat(100), state: "x".into(), icon: game_icon("fivem"), start: 5, link: true };
        show(&mut p, Some(&a), 1).unwrap();
        assert_eq!(u32::from_le_bytes(p.1[4..8].try_into().unwrap()) as usize, p.1.len() - 8, "długość w bajtach");
        let v: Value = serde_json::from_slice(&p.1[8..]).unwrap();
        let a = &v["args"]["activity"];
        assert_eq!(a["details"].as_str().unwrap().chars().count(), 128);
        assert!(a["state"].is_null(), "jeden znak Discord by odrzucił");
        assert_eq!((&a["timestamps"]["start"], &a["created_at"], &a["name"]), (&json!(5000), &json!(5000), &json!("OutSave")));
        assert!(a["assets"]["large_image"].as_str().unwrap().contains("382624125287399424") && a["assets"]["small_image"] == LOGO);
        assert!(crate::games::GAMES.iter().all(|g| game_icon(g.id).is_some()), "każda gra z listy ma ikonę");
        let mut p = pipe(&[(FRAME, json!({"evt": null}))]);
        show(&mut p, Some(&Activity { details: String::new(), state: "ok".into(), icon: None, start: 5, link: false }), 1).unwrap();
        let v: Value = serde_json::from_slice(&p.1[8..]).unwrap();
        let b = &v["args"]["activity"];
        assert!(b["assets"]["large_image"] == LOGO && b["assets"]["small_image"].is_null() && b["buttons"].is_null() && b["details"].is_null());
        assert!(BUTTON.len() <= 31 && a["buttons"][0]["label"] == BUTTON && a["buttons"][0]["url"].as_str().unwrap().starts_with("https://github.com/"));
        assert!(show(&mut pipe(&[(FRAME, json!({"evt": "ERROR", "data": {"code": 4002}}))]), None, 2).is_err());
        assert!(APP_ID.is_empty() || valid_id(APP_ID));
        assert!(valid_id("1234567890123456789") && !valid_id("abc") && !valid_id(""));
    }
}
