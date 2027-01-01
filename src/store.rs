//! Pliki klipów: kosz, nagrania ekranu i pilnowanie miejsca na dysku.
use crate::{config::{Clean, Config}, edit::free_name};
use anyhow::{Context, Result};
use std::{collections::BTreeSet, path::{Path, PathBuf}, time::{Duration, SystemTime, UNIX_EPOCH}};

pub const TRASH: &str = ".trash";
/// Nazwa stała, żeby zmiana języka nie rozdzieliła nagrań na dwa foldery.
pub const SCREENS: &str = "Screen recordings";
/// Początek nazwy pliku nagrania ekranu.
pub const SCREEN_PREFIX: &str = "Recording";
pub const SHOTS: &str = "Screenshots";
pub const TRASH_DAYS: u64 = 30;
const DAY: u64 = 86_400;
/// Poniżej tylu bajtów wolnego miejsca ostrzegamy i (na życzenie) sprzątamy.
pub const LOW_DISK: u64 = 10_000_000_000;

pub struct Trashed {
    pub path: PathBuf,
    /// Podfolder, z którego pochodzi; pusty = klipy bez podziału na gry.
    pub game: String,
    pub stem: String,
    /// Sekundy od 1970.
    pub deleted: u64,
}

pub fn unix(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Klucz ulubionych: "gra/plik.mp4".
pub fn star_key(p: &Path) -> String {
    let parent = p.parent().and_then(|d| d.file_name()).unwrap_or_default().to_string_lossy();
    format!("{parent}/{}", p.file_name().unwrap_or_default().to_string_lossy())
}
pub fn load_stars(file: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(file).unwrap_or_default().lines().map(String::from).collect()
}

fn mp4s(dir: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4")))
}
fn dirs(dir: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir())
}
fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().to_string()
}

/// (podfolder, plik) wszystkich nagrań poza koszem. Podfolder pusty dla plików wprost w folderze.
pub fn clips(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<_> = mp4s(folder).map(|p| (String::new(), p)).collect();
    for d in dirs(folder).filter(|d| !name(d).starts_with('.')) {
        let g = name(&d);
        v.extend(mp4s(&d).map(|p| (g.clone(), p)));
    }
    v
}

/// Przenosi do kosza OutSave. Ten sam dysk, więc trwa chwilę nawet dla dużego pliku.
pub fn trash(folder: &Path, p: &Path) -> Result<()> {
    let rel = p.parent().filter(|d| *d != folder).map(name).unwrap_or_default();
    let dir = folder.join(TRASH).join(if rel.is_empty() { "~" } else { &rel });
    std::fs::create_dir_all(&dir)?;
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    std::fs::rename(p, free_name(&dir, &format!("{}~{stem}", unix(SystemTime::now()))))?;
    Ok(())
}

pub fn trashed(folder: &Path) -> Vec<Trashed> {
    let mut v = Vec::new();
    for d in dirs(&folder.join(TRASH)) {
        let game = if name(&d) == "~" { String::new() } else { name(&d) };
        for path in mp4s(&d) {
            let s = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let Some((at, stem)) = s.split_once('~').and_then(|(a, b)| Some((a.parse().ok()?, b.to_string()))) else { continue };
            v.push(Trashed { game: game.clone(), stem, deleted: at, path });
        }
    }
    v.sort_by_key(|t| std::cmp::Reverse(t.deleted));
    v
}

impl Trashed {
    /// Dni do trwałego usunięcia, zaokrąglone w górę.
    pub fn days_left(&self, now: u64) -> u64 {
        (self.deleted + TRASH_DAYS * DAY).saturating_sub(now).div_ceil(DAY)
    }
    pub fn restore(&self, folder: &Path) -> Result<PathBuf> {
        let dir = folder.join(&self.game);
        std::fs::create_dir_all(&dir)?;
        let to = free_name(&dir, &self.stem);
        std::fs::rename(&self.path, &to).context("restoring")?;
        Ok(to)
    }
}

/// Co sprzątanie ma usunąć na stałe. Kolejność: przeterminowany kosz, a gdy to za mało
/// i użytkownik włączył czyszczenie: reszta kosza, potem najstarsze klipy.
pub fn to_clean(cfg: &Config, folder: &Path, stars: &BTreeSet<String>, free: Option<u64>, now: SystemTime) -> Vec<PathBuf> {
    let secs = unix(now);
    let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
    let (mut out, mut rest) = (Vec::new(), Vec::new());
    for t in trashed(folder) {
        if t.deleted + TRASH_DAYS * DAY <= secs { out.push(t.path) } else { rest.push((0, t.deleted, t.path)) }
    }
    if !cfg.czyszczenie {
        return out;
    }
    let mut used: u64 = rest.iter().map(|r| size(&r.2)).sum();
    for (_, p) in clips(folder) {
        used += size(&p);
        let at = std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(now);
        // Świeżego klipu nie ruszamy, nawet gdy sam przekracza limit.
        let young = now.duration_since(at).map_or(true, |d| d < Duration::from_secs(600));
        if !young && !(cfg.chron_ulubione && stars.contains(&star_key(&p))) {
            rest.push((1, unix(at), p));
        }
    }
    rest.sort();
    let mut freed = out.iter().map(|p| size(p)).sum::<u64>();
    for (kind, at, p) in rest {
        let go = match cfg.kiedy_czyscic {
            Clean::Limit => used > cfg.limit_gb as u64 * 1_000_000_000,
            Clean::Dysk => free.is_some_and(|f| f + freed < LOW_DISK),
            Clean::Wiek => kind == 1 && at + TRASH_DAYS * DAY <= secs,
        };
        if go {
            let n = size(&p);
            used = used.saturating_sub(n);
            freed += n;
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trash_and_cleaning() {
        let dir = std::env::temp_dir().join(format!("outsave-store-{}", std::process::id()));
        let now = SystemTime::now();
        let mk = |rel: &str, days: u64, n: usize| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, vec![0; n]).unwrap();
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(now - Duration::from_secs(days * DAY + 3600)).unwrap();
            p
        };
        let (old, star, new, root) = (mk("CS/a.mp4", 90, 10), mk("CS/b.mp4", 80, 10), mk("Rust/c.mp4", 0, 10), mk("d.mp4", 40, 10));
        mk("CS/x.txt", 90, 10);
        assert_eq!(clips(&dir).len(), 4);
        trash(&dir, &new).unwrap();
        trash(&dir, &root).unwrap();
        assert!(!new.exists() && clips(&dir).len() == 2);
        let t = trashed(&dir);
        assert_eq!((t.len(), t[0].days_left(unix(now))), (2, 30));
        mk("Rust/c.mp4", 0, 10); // w międzyczasie powstał plik o tej samej nazwie
        let r = |g: &str| t.iter().find(|t| t.game == g).unwrap().restore(&dir).unwrap();
        assert_eq!(r("Rust"), dir.join("Rust/c (2).mp4"));
        assert_eq!(r(""), root);

        let stars: BTreeSet<_> = [star_key(&star)].into();
        let mut c = Config { kiedy_czyscic: Clean::Wiek, ..Default::default() };
        let list = |c: &Config, free| to_clean(c, &dir, &stars, free, now);
        assert!(list(&c, None).is_empty(), "wyłączone nie kasuje niczego");
        c.czyszczenie = true;
        assert_eq!(list(&c, None), [old.clone(), root.clone()]);
        c.kiedy_czyscic = Clean::Limit;
        assert!(list(&c, None).is_empty());
        c.kiedy_czyscic = Clean::Dysk;
        assert_eq!(list(&c, Some(LOW_DISK - 5)), [old.clone()]);
        c.chron_ulubione = false;
        assert_eq!(list(&c, Some(LOW_DISK - 15)), [old, star]);
        // Kosz starszy niż 30 dni znika także bez włączonego czyszczenia.
        std::fs::create_dir_all(dir.join(".trash/CS")).unwrap();
        let gone = dir.join(format!(".trash/CS/{}~z.mp4", unix(now) - 31 * DAY));
        std::fs::write(&gone, b"x").unwrap();
        assert_eq!(list(&Config::default(), None), [gone]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
