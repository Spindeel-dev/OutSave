//! Aktualizacje: co jest najnowszym wydaniem na GitHubie i czy pobrany plik jest właściwy.
//! Samo pobieranie i instalacja są w `win::update`.
use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Adresy można podmienić tylko przy kompilacji, do testów.
/// Repozytorium nazywało się ReClip. Zanim i po tym, jak zmieni nazwę, działa jeden z tych adresów.
pub const FEED: &str = match option_env!("OUTSAVE_FEED") {
    Some(s) => s,
    None => "https://api.github.com/repos/Spindeel-dev/OutSave/releases/latest",
};
pub const OLD_FEED: &str = "https://api.github.com/repos/Spindeel-dev/ReClip/releases/latest";
/// Skąd wolno pobrać instalator, oprócz `OLD_DOWNLOADS`.
pub const DOWNLOADS: &str = match option_env!("OUTSAVE_DOWNLOADS") {
    Some(s) => s,
    None => "https://github.com/Spindeel-dev/OutSave/releases/download/",
};
const OLD_DOWNLOADS: &str = "https://github.com/Spindeel-dev/ReClip/releases/download/";
/// Stary adres działa przed zmianą nazwy repozytorium i po niej, bo GitHub przekierowuje.
pub const PAGE: &str = "https://github.com/Spindeel-dev/ReClip/releases/latest";
const FILE: &str = "OutSave-Setup.exe";
pub const MAX_SIZE: u64 = 200 << 20;

/// Stan dla okna ustawień.
pub const IDLE: u32 = 0;
pub const CHECKING: u32 = 1;
pub const DOWNLOADING: u32 = 2;
/// Pobrana i sprawdzona, czeka na instalację.
pub const READY: u32 = 3;
/// Jest nowa, ale tej kopii (bez instalatora) nie umiemy podmienić.
pub const AVAILABLE: u32 = 4;
pub const NEWEST: u32 = 5;
pub const FAILED: u32 = 6;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Version(pub u8, pub u8, pub u16);
impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        let mut p = s.trim().trim_start_matches('v').split('.');
        let v = Version(p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?);
        p.next().is_none().then_some(v)
    }
    pub fn current() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).unwrap()
    }
    pub fn pack(self) -> u32 {
        (self.0 as u32) << 24 | (self.1 as u32) << 16 | self.2 as u32
    }
    pub fn unpack(v: u32) -> Version {
        Version((v >> 24) as u8, (v >> 16) as u8, v as u16)
    }
}
impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Release {
    pub version: Version,
    pub url: String,
    pub sha256: String,
}

pub fn parse(json: &[u8]) -> Result<Release> {
    let v: Value = serde_json::from_slice(json)?;
    ensure!(v["draft"] != true && v["prerelease"] != true, "not a finished release");
    let version = v["tag_name"].as_str().and_then(Version::parse).context("no version")?;
    let a = v["assets"].as_array().into_iter().flatten().find(|a| a["name"] == FILE).context("no installer")?;
    let url = a["browser_download_url"].as_str().unwrap_or("").to_string();
    ensure!(url.starts_with(DOWNLOADS) || url.starts_with(OLD_DOWNLOADS), "unexpected address {url}");
    let sha256 = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or("").to_lowercase();
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("no checksum");
    }
    Ok(Release { version, url, sha256 })
}

/// Czy to dokładnie plik z wydania.
pub fn genuine(data: &[u8], r: &Release) -> bool {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect::<String>() == r.sha256
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(tag: &str, url: &str, digest: &str) -> Vec<u8> {
        serde_json::json!({"tag_name": tag, "draft": false, "prerelease": false, "assets": [
            {"name": "OutSave-portable.zip", "browser_download_url": "x", "digest": "sha256:0"},
            {"name": FILE, "browser_download_url": url, "digest": digest}]}).to_string().into_bytes()
    }

    #[test]
    fn versions() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("v0.7.10") > v("0.7.9") && v("1.0.0") > v("0.99.99"));
        assert_eq!(Version::unpack(v("1.2.345").pack()).to_string(), "1.2.345");
        assert!(Version::parse("v1.2").is_none() && Version::parse("1.2.3-beta").is_none() && Version::parse("1.2.3.4").is_none());
    }

    #[test]
    fn release() {
        // SHA-256 tekstu "abc".
        let sum = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let good = format!("{DOWNLOADS}v9.0.0/OutSave-Setup.exe");
        let r = parse(&json("v9.0.0", &good, sum)).unwrap();
        assert!(r.version > Version::current() && genuine(b"abc", &r) && !genuine(b"abd", &r));
        assert!(parse(&json("v9.0.0", &format!("{OLD_DOWNLOADS}v9.0.0/{FILE}"), sum)).is_ok(), "repozytorium przed zmianą nazwy");
        assert!(parse(&json("v9.0.0", "https://github.com/inny/OutSave/releases/download/v9.0.0/OutSave-Setup.exe", sum)).is_err());
        assert!(parse(&json("v9.0.0", &good, "")).is_err(), "bez sumy kontrolnej nie instalujemy");
        assert!(parse(&json("nightly", &good, sum)).is_err() && parse(b"{}").is_err());
    }
}
