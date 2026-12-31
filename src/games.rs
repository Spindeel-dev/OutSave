//! Lista znanych gier i rozpoznawanie ich po procesie i oknie.
pub struct Game {
    pub id: &'static str,
    pub name: &'static str,
    /// Początki nazw plików .exe, małymi literami.
    exe: &'static [&'static str],
}

pub const GAMES: &[Game] = &[
    Game { id: "fivem", name: "FiveM", exe: &["fivem"] },
    Game { id: "gta5", name: "GTA V", exe: &["gta5"] },
    Game { id: "cs2", name: "Counter-Strike 2", exe: &["cs2.exe", "csgo.exe"] },
    Game { id: "minecraft", name: "Minecraft", exe: &["minecraft.windows"] },
    Game { id: "roblox", name: "Roblox", exe: &["robloxplayer"] },
    Game { id: "theforest", name: "The Forest", exe: &["theforest"] },
    Game { id: "sonsoftheforest", name: "Sons of the Forest", exe: &["sonsoftheforest"] },
    Game { id: "valorant", name: "Valorant", exe: &["valorant"] },
    Game { id: "fortnite", name: "Fortnite", exe: &["fortniteclient"] },
    Game { id: "lol", name: "League of Legends", exe: &["league of legends.exe"] },
    Game { id: "rust", name: "Rust", exe: &["rustclient"] },
];

/// Minecraft Java to zwykły `javaw.exe`, więc poznajemy go po oknie gry, a nie po samej nazwie.
fn is_java_minecraft(exe: &str, class: &str, title: &str) -> bool {
    matches!(exe, "javaw.exe" | "java.exe")
        && (class.starts_with("GLFW") || class == "LWJGL" || title.starts_with("Minecraft"))
}

pub fn identify(exe: &str, class: &str, title: &str) -> Option<&'static Game> {
    let exe = exe.to_lowercase();
    GAMES.iter().find(|g| {
        g.exe.iter().any(|p| exe.starts_with(p)) || g.id == "minecraft" && is_java_minecraft(&exe, class, title)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises() {
        let id = |e, c, t| identify(e, c, t).map(|g| g.id);
        assert_eq!(id("FiveM_b3258_GTAProcess.exe", "", ""), Some("fivem"));
        assert_eq!(id("cs2.exe", "SDL_app", "Counter-Strike 2"), Some("cs2"));
        assert_eq!(id("RobloxPlayerBeta.exe", "", ""), Some("roblox"));
        assert_eq!(id("TheForest.exe", "", ""), Some("theforest"));
        assert_eq!(id("SonsOfTheForest.exe", "", ""), Some("sonsoftheforest"));
        assert_eq!(id("javaw.exe", "GLFW30", "Lunar Client"), Some("minecraft"));
        assert_eq!(id("javaw.exe", "SunAwtFrame", "Kalkulator"), None);
        assert_eq!(id("chrome.exe", "", "Minecraft"), None);
    }
}
