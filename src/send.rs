//! Wysyłanie klipu na kanał Discorda przez webhook: adresy, treść i odpowiedzi.
//! Samo połączenie jest w `win::http`.
use crate::i18n::{t, tf};
use serde_json::{json, Value};

/// Adres można podmienić tylko przy kompilacji, do testów.
pub const API: &str = match option_env!("OUTSAVE_DISCORD") {
    Some(s) => s,
    None => "https://discord.com/api/v10/webhooks/",
};
/// Limity plików w MB; zależą od serwera Discorda. Pierwszy przechodzi wszędzie.
pub const LIMITS: [u32; 4] = [10, 20, 50, 100];
/// Discord przyjmuje najwyżej 2000 znaków wiadomości i 100 znaków nazwy pliku.
pub const TEXT: usize = 2000;
const NAME: usize = 90;

/// "numer/klucz" z wklejonego adresu webhooka albo z tego, co już tak wygląda.
pub fn parse(s: &str) -> Option<String> {
    let s = s.trim();
    let s = match s.split_once("://") {
        Some((_, rest)) => {
            let (host, path) = rest.split_once('/')?;
            if !["discord.com", "discordapp.com", "ptb.discord.com", "canary.discord.com"].contains(&host.to_ascii_lowercase().as_str()) {
                return None;
            }
            let p = path.strip_prefix("api/")?;
            let p = p.strip_prefix('v').and_then(|v| v.split_once('/')).filter(|v| v.0.bytes().all(|b| b.is_ascii_digit())).map_or(p, |v| v.1);
            p.strip_prefix("webhooks/")?
        }
        None => s,
    };
    let (id, key) = s.split(['?', '#']).next()?.trim_end_matches('/').split_once('/')?;
    let ok = crate::discord::valid_id(id) && !key.is_empty() && key.len() <= 200 && key.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
    ok.then(|| format!("{id}/{key}"))
}

fn short(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Początek i koniec wysyłki; między nimi idzie plik.
pub fn form(boundary: &str, file: &str, text: &str) -> (Vec<u8>, Vec<u8>) {
    let file = format!("{}.mp4", short(&crate::config::safe_name(file), NAME));
    // Bez wzmianek: "@everyone" w opisie nie może nikogo powiadomić.
    let v = json!({"content": short(text.trim(), TEXT), "allowed_mentions": {"parse": []}, "attachments": [{"id": 0, "filename": file}]});
    let head = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n{v}\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"files[0]\"; filename=\"{file}\"\r\nContent-Type: video/mp4\r\n\r\n"
    );
    (head.into_bytes(), format!("\r\n--{boundary}--\r\n").into_bytes())
}

/// Kanał z odpowiedzi na GET: (nazwa webhooka, numer serwera).
pub fn about(body: &[u8]) -> Option<(String, String)> {
    let v: Value = serde_json::from_slice(body).ok()?;
    v["id"].as_str()?;
    Some((v["name"].as_str().unwrap_or("").into(), v["guild_id"].as_str().unwrap_or("").into()))
}

/// Link do wysłanej wiadomości.
pub fn link(guild: &str, body: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let id = |s: &str| crate::discord::valid_id(s).then(|| s.to_string());
    Some(format!("https://discord.com/channels/{}/{}/{}", id(guild)?, id(v["channel_id"].as_str()?)?, id(v["id"].as_str()?)?))
}

pub fn problem(status: u32) -> String {
    match status {
        401 | 403 | 404 => t("This webhook no longer exists. Add the channel again in settings.").into(),
        413 => t("This Discord server doesn't accept files this big. Choose a smaller size.").into(),
        429 => t("Discord asks to slow down. Try again in a minute.").into(),
        500.. => t("Discord has problems right now. Try again later.").into(),
        _ => tf("Discord refused the clip ({0}).", &[status.to_string()]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "123456789012345678";

    #[test]
    fn addresses() {
        let want = Some(format!("{ID}/aB-_9"));
        for s in ["https://discord.com/api/webhooks/{}/aB-_9", " https://ptb.discord.com/api/v10/webhooks/{}/aB-_9/ ", "https://discordapp.com/api/webhooks/{}/aB-_9?wait=true", "{}/aB-_9"] {
            assert_eq!(parse(&s.replace("{}", ID)), want, "{s}");
        }
        for s in ["https://discord.com.evil.pl/api/webhooks/{}/a", "https://evil.pl/discord.com/api/webhooks/{}/a", "https://discord.com/channels/{}/1", "https://discord.com/api/webhooks/{}", "https://discord.com/api/webhooks/{}/a/../b", "https://discord.com@evil.pl/api/webhooks/{}/a", ""] {
            assert_eq!(parse(&s.replace("{}", ID)), None, "{s}");
        }
    }

    #[test]
    fn message() {
        let (h, e) = form("XX", "FiveM 12:30 \"napad\"\r\n", " hej @everyone ");
        let h = String::from_utf8(h).unwrap();
        assert!(h.contains(r#""content":"hej @everyone""#) && h.contains(r#""parse":[]"#), "{h}");
        assert!(h.contains("filename=\"FiveM 12_30 _napad___.mp4\"") && h.ends_with("\r\n\r\n"), "{h}");
        assert_eq!(e, b"\r\n--XX--\r\n");
        let body = format!(r#"{{"id":"{ID}","channel_id":"{ID}"}}"#);
        assert_eq!(link(ID, body.as_bytes()).unwrap(), format!("https://discord.com/channels/{ID}/{ID}/{ID}"));
        assert!(link("", body.as_bytes()).is_none() && link(ID, b"x").is_none());
        assert_eq!(about(format!(r#"{{"id":"{ID}","name":"Klipy","guild_id":"1"}}"#).as_bytes()), Some(("Klipy".into(), "1".into())));
        assert!(about(br#"{"message":"Unknown Webhook"}"#).is_none());
    }
}
