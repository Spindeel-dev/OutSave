//! Łącze dla serwerów FiveM: zasób na serwerze prosi o zapis klipu. Słucha tylko na tym komputerze (127.0.0.1)
//! i tylko próśb ze stron zasobów FiveM, więc zwykła strona internetowa nic tu nie zdziała.
//! Tym samym łączem dane o rundzie wysyła CS2 (`cs2`).
use crate::config::safe_name;
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc},
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Ten sam numer jest w `packaging/fivem/outsave/html/index.html`.
pub const PORT: u16 = 47650;

/// Stan dla okna ustawień.
pub const OFF: u32 = 0;
pub const READY: u32 = 1;
pub const BUSY: u32 = 2;
/// Serwer już się odezwał.
pub const HEARD: u32 = 3;

/// Najmniejszy odstęp między klipami i najwięcej klipów na godzinę, żeby serwer nie zapchał dysku.
pub const GAP: i64 = 15;
pub const PER_HOUR: usize = 40;

#[derive(Clone, PartialEq, Debug)]
pub enum Ask {
    /// Czy OutSave działa i nagrywa.
    Ping,
    Clip { reason: String, delay: u32 },
    /// Stan gry prosto z CS2.
    Cs2(Vec<u8>),
}

/// `Err` to krótki powód odmowy dla autora serwera.
pub type Answer = Result<(), &'static str>;

/// Nazwa bez kropki: "https://cfx-nui-x.example.com" mogłaby być zwykłą stroną.
fn resource(origin: &str) -> bool {
    origin.strip_prefix("https://cfx-nui-").is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)))
}

fn clip(body: &[u8]) -> Option<Ask> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let r: String = v["reason"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
    let reason = if r.is_empty() { r } else { safe_name(&r) };
    Some(Ask::Clip { reason, delay: v["delay"].as_f64().unwrap_or(0.0).clamp(0.0, 15.0) as u32 })
}

struct Call {
    method: String,
    path: String,
    origin: String,
    body: Vec<u8>,
}

fn read(s: &mut TcpStream) -> Result<Call> {
    let end = Instant::now() + Duration::from_secs(2);
    let mut b = Vec::new();
    let mut more = |b: &mut Vec<u8>| -> Result<()> {
        let left = end.checked_duration_since(Instant::now()).context("too slow")?;
        s.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        let mut part = [0; 2048];
        let n = s.read(&mut part)?;
        ensure!(n > 0, "closed");
        b.extend_from_slice(&part[..n]);
        ensure!(b.len() <= 72 << 10, "too long");
        Ok(())
    };
    let head = loop {
        if let Some(i) = b.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        more(&mut b)?;
    };
    let text = std::str::from_utf8(&b[..head])?.to_string();
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
    let (mut origin, mut host, mut len) = (String::new(), String::new(), 0usize);
    for (k, v) in lines.filter_map(|l| l.split_once(':')) {
        match k.to_ascii_lowercase().as_str() {
            "origin" => origin = v.trim().into(),
            "host" => host = v.trim().into(),
            "content-length" => len = v.trim().parse()?,
            _ => {}
        }
    }
    // Cudza domena skierowana na 127.0.0.1 przychodzi ze swoją nazwą.
    let name = host.rsplit_once(':').map_or(host.as_str(), |h| h.0);
    if name != "127.0.0.1" && name != "localhost" {
        bail!("wrong host");
    }
    ensure!(len <= 64 << 10, "too long");
    while b.len() < head + 4 + len {
        more(&mut b)?;
    }
    Ok(Call { method, path, origin, body: b[head + 4..][..len].to_vec() })
}

fn serve(mut s: TcpStream, f: &dyn Fn(Ask) -> Answer) -> Result<()> {
    let c = read(&mut s)?;
    let (status, body) = if c.path == "/cs2" && c.method == "POST" && c.origin.is_empty() {
        // Gra nie podaje pochodzenia, a przeglądarka zawsze. Resztę sprawdza hasło w treści.
        (if f(Ask::Cs2(c.body)).is_ok() { "200 OK" } else { "403 Forbidden" }, String::new())
    } else if !resource(&c.origin) {
        ("403 Forbidden", String::new())
    } else if c.method == "OPTIONS" {
        ("204 No Content", String::new())
    } else {
        let ask = match (c.method.as_str(), c.path.as_str()) {
            ("GET", "/ping") => Some(Ask::Ping),
            ("POST", "/clip") => clip(&c.body),
            _ => None,
        };
        match ask.map(f) {
            Some(r) => ("200 OK", json!({"ok": r.is_ok(), "why": r.err(), "version": env!("CARGO_PKG_VERSION")}).to_string()),
            None => ("400 Bad Request", String::new()),
        }
    };
    let allow = if status.starts_with("403") { String::new() } else {
        format!("Access-Control-Allow-Origin: {}\r\nAccess-Control-Allow-Headers: content-type\r\nAccess-Control-Allow-Private-Network: true\r\nVary: Origin\r\n", c.origin)
    };
    s.set_write_timeout(Some(Duration::from_secs(2)))?;
    s.write_all(format!("HTTP/1.1 {status}\r\n{allow}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())?;
    Ok(())
}

pub struct Server {
    stop: Arc<AtomicBool>,
    port: u16,
    thread: Option<JoinHandle<()>>,
}
impl Server {
    pub fn start(port: u16, f: impl Fn(Ask) -> Answer + Send + 'static) -> Result<Server> {
        let l = TcpListener::bind(("127.0.0.1", port))?;
        let port = l.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::Builder::new().name("fivem".into()).spawn(move || {
            for c in l.incoming() {
                if s.load(Relaxed) {
                    return;
                }
                match c {
                    Ok(c) => drop(serve(c, &f)),
                    Err(_) => std::thread::sleep(Duration::from_millis(200)),
                }
            }
        })?;
        Ok(Server { stop, port, thread: Some(thread) })
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        // Wątek czeka na połączenie, więc budzimy go własnym.
        if TcpStream::connect(("127.0.0.1", self.port)).is_ok() {
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

/// Zbiera prośby: kilka zdarzeń pod rząd daje jeden klip, a zbyt częste czekają na odstęp.
#[derive(Default)]
pub struct Queue {
    next: Option<Wait>,
    /// Czasy zapisanych klipów z ostatniej godziny, w sekundach.
    done: Vec<i64>,
}
struct Wait {
    at: i64,
    last: i64,
    reason: String,
}
impl Queue {
    pub fn add(&mut self, now: i64, reason: String, delay: u32) -> Answer {
        let at = now + delay as i64;
        if let Some(w) = &mut self.next {
            w.at = w.at.max(at).min(w.last);
            if !reason.is_empty() {
                w.reason = reason;
            }
            return Ok(());
        }
        self.done.retain(|t| now - t < 3600);
        if self.done.len() >= PER_HOUR {
            return Err("too many clips this hour");
        }
        let at = at.max(self.done.last().map_or(at, |t| t + GAP));
        self.next = Some(Wait { at, last: at + GAP, reason });
        Ok(())
    }
    pub fn waiting(&self) -> bool {
        self.next.is_some()
    }
    /// Powód klipu, który trzeba teraz zapisać.
    pub fn due(&mut self, now: i64) -> Option<String> {
        let w = self.next.take_if(|w| now >= w.at)?;
        self.done.push(now);
        Some(w.reason)
    }
    pub fn clear(&mut self) {
        self.next = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn talk(port: u16, text: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(text.as_bytes()).unwrap();
        let mut o = String::new();
        let _ = s.read_to_string(&mut o);
        o
    }

    #[test]
    fn requests() {
        let got: Arc<Mutex<Vec<Ask>>> = Default::default();
        let g = got.clone();
        let s = Server::start(0, move |a| {
            g.lock().unwrap().push(a.clone());
            if a == Ask::Ping { Err("not recording") } else { Ok(()) }
        })
        .unwrap();
        let p = s.port;
        let post = |origin: &str, host: &str, body: &str| {
            talk(p, &format!("POST /clip HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
        };
        let (own, here) = ("https://cfx-nui-outsave", "127.0.0.1:47650");
        let r = post(own, here, r#"{"reason":"  Napad:\n na bank ","delay":4.7}"#);
        assert!(r.starts_with("HTTP/1.1 200") && r.contains(r#""ok":true"#) && r.contains("Access-Control-Allow-Origin: https://cfx-nui-outsave\r\n"), "{r}");
        assert_eq!(got.lock().unwrap().pop(), Some(Ask::Clip { reason: "Napad_ na bank".into(), delay: 4 }));
        for (o, h) in [("https://evil.com", here), ("", here), ("null", here), ("https://cfx-nui-a.evil.com", here), (own, "evil.com:47650"), (own, "")] {
            assert!(!post(o, h, "{}").contains("200 OK"), "{o} {h}");
        }
        let game = |origin: &str| talk(p, &format!("POST /cs2 HTTP/1.1\r\nHost: {here}\r\n{origin}Content-Length: 2\r\n\r\n{{}}"));
        assert!(game("").starts_with("HTTP/1.1 200") && got.lock().unwrap().pop() == Some(Ask::Cs2(b"{}".to_vec())));
        assert!(!game("Origin: https://evil.com\r\n").contains("200 OK") && !game("Origin: null\r\n").contains("200 OK"));
        assert!(post(own, here, "nie json").starts_with("HTTP/1.1 400"));
        assert!(post(own, here, &"x".repeat(70_000)).is_empty());
        assert!(got.lock().unwrap().is_empty());
        let r = talk(p, &format!("GET /ping HTTP/1.1\r\nHost: {here}\r\nOrigin: {own}\r\n\r\n"));
        assert!(r.contains(r#""ok":false"#) && r.contains("not recording"), "{r}");
        assert!(talk(p, &format!("OPTIONS /clip HTTP/1.1\r\nHost: {here}\r\nOrigin: {own}\r\n\r\n")).starts_with("HTTP/1.1 204"));
        drop(s);
        assert!(TcpStream::connect(("127.0.0.1", p)).is_err(), "po wyłączeniu nic nie słucha");
    }

    #[test]
    fn joins_and_limits() {
        let mut q = Queue::default();
        q.add(100, "Kill".into(), 4).unwrap();
        q.add(103, "Double kill".into(), 4).unwrap();
        assert_eq!((q.due(106), q.due(107)), (None, Some("Double kill".into())));
        // Za wcześnie na następny: poczeka do odstępu, ale nie przepadnie.
        q.add(110, "Death".into(), 0).unwrap();
        assert_eq!((q.due(121), q.due(122)), (None, Some("Death".into())));
        // Ciągłe prośby nie odkładają zapisu bez końca.
        for t in 200..260 {
            q.add(t, String::new(), 10).unwrap();
            if let Some(r) = q.due(t) {
                assert_eq!((t, r.as_str()), (225, ""));
                break;
            }
            assert!(t < 226);
        }
        let mut q = Queue::default();
        let n = (0..200).filter(|i| q.add(i * 16, "a".into(), 0).is_ok() && q.due(i * 16).is_some()).count();
        assert_eq!(n, PER_HOUR);
        assert!(q.add(5000, "a".into(), 0).is_ok());
    }

    /// Strona zasobu i program muszą używać tego samego portu.
    #[test]
    fn same_port() {
        assert!(std::fs::read_to_string("packaging/fivem/outsave/html/index.html").unwrap().contains(&format!("127.0.0.1:{PORT}/")));
    }
}
