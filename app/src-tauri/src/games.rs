//! Installed games, as the launchers that installed them record them, and which one is open.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use iterum_engine::WindowInfo;
use serde::Deserialize;
use windows_registry::CURRENT_USER;

struct Game {
    name: String,
    /// Install folder: lower case, backslashes, ending in one.
    dir: String,
}

/// A game that has a window open.
pub struct Running {
    pub name: String,
    /// Index of the monitor it's on.
    pub monitor: u32,
}

#[derive(Default)]
pub struct Library {
    games: Vec<Game>,
    /// Programs that had a window at the last scan. One that's new may be a game installed
    /// since, so it triggers another scan.
    seen: HashSet<PathBuf>,
}

impl Library {
    /// Reads the launchers' records again if a program has appeared that wasn't there before.
    pub fn refresh(&mut self, windows: &[WindowInfo]) {
        if windows.iter().all(|w| self.seen.contains(&w.path)) {
            return;
        }
        self.games = steam().into_iter().chain(epic()).chain(riot()).collect();
        self.seen = windows.iter().map(|w| w.path.clone()).collect();
    }

    /// Name of the game a program belongs to, going by the folder it runs from.
    pub fn game_of(&self, program: &Path) -> Option<&str> {
        let program = normalized(program);
        self.games
            .iter()
            .find(|game| program.starts_with(&game.dir))
            .map(|game| game.name.as_str())
    }

    /// The game that's open: the one in front if there is one, otherwise the biggest window.
    pub fn running(&self, windows: &[WindowInfo]) -> Option<Running> {
        windows
            .iter()
            .filter_map(|w| Some((w, self.game_of(&w.path)?)))
            .max_by_key(|(w, _)| (w.foreground, w.width as u64 * w.height as u64))
            .map(|(w, name)| Running {
                name: name.to_string(),
                monitor: w.monitor,
            })
    }
}

impl Game {
    fn new(name: &str, dir: &Path) -> Option<Self> {
        let name = folder_name(name);
        (!name.is_empty()).then(|| Self {
            name,
            dir: normalized(dir),
        })
    }
}

fn normalized(path: &Path) -> String {
    let path = path.to_string_lossy().to_lowercase().replace('/', "\\");
    format!("{}\\", path.trim_end_matches('\\'))
}

/// A game's name in a form that can be a folder: without the characters Windows doesn't allow
/// there, and without trademark signs.
fn folder_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| !c.is_control() && !r#"<>:"/\|?*®™©"#.contains(*c))
        .collect();
    let words: Vec<&str> = kept.split_whitespace().collect();
    words.join(" ").trim_end_matches('.').to_string()
}

fn files(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

/// Every Steam library lists its games as `steamapps/appmanifest_<id>.acf`.
fn steam() -> Vec<Game> {
    let Ok(root) = CURRENT_USER
        .open(r"Software\Valve\Steam")
        .and_then(|key| key.get_string("SteamPath"))
    else {
        return Vec::new();
    };
    let libraries = Path::new(&root)
        .join("steamapps")
        .join("libraryfolders.vdf");
    let Ok(libraries) = fs::read_to_string(libraries) else {
        return Vec::new();
    };
    vdf_values(&libraries, "path")
        .flat_map(|library| {
            let apps = Path::new(&library).join("steamapps");
            files(&apps)
                .filter(|path| path.extension().is_some_and(|ext| ext == "acf"))
                .filter_map(move |path| {
                    let manifest = fs::read_to_string(path).ok()?;
                    let name = vdf_values(&manifest, "name").next()?;
                    let dir = vdf_values(&manifest, "installdir").next()?;
                    Game::new(&name, &apps.join("common").join(dir))
                })
        })
        .collect()
}

/// Values of every `"key"  "value"` line in Valve's text format.
fn vdf_values<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = String> + 'a {
    text.lines().filter_map(move |line| {
        let rest = line.trim().strip_prefix('"')?.strip_prefix(key)?;
        let value = rest.strip_prefix('"')?.trim();
        let value = value.strip_prefix('"')?.strip_suffix('"')?;

        let mut unescaped = String::with_capacity(value.len());
        let mut chars = value.chars();
        while let Some(c) = chars.next() {
            unescaped.push(match c {
                '\\' => chars.next()?,
                c => c,
            });
        }
        Some(unescaped)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicManifest {
    display_name: String,
    install_location: PathBuf,
    #[serde(default)]
    app_categories: Vec<String>,
}

/// The Epic Games Launcher keeps one JSON manifest per installed item.
fn epic() -> Vec<Game> {
    let Some(data) = std::env::var_os("ProgramData") else {
        return Vec::new();
    };
    files(&Path::new(&data).join(r"Epic\EpicGamesLauncher\Data\Manifests"))
        .filter(|path| path.extension().is_some_and(|ext| ext == "item"))
        .filter_map(|path| {
            let manifest: EpicManifest =
                serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
            if !manifest.app_categories.iter().any(|c| c == "games") {
                return None;
            }
            Game::new(&manifest.display_name, &manifest.install_location)
        })
        .collect()
}

/// Riot registers each game as an installed program named `Riot Game <product>`.
fn riot() -> Vec<Game> {
    let Ok(programs) = CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Uninstall")
    else {
        return Vec::new();
    };
    let Ok(names) = programs.keys() else {
        return Vec::new();
    };
    names
        .filter(|key| key.starts_with("Riot Game ") && !key.contains("Riot_Client"))
        .filter_map(|key| {
            let program = programs.open(key).ok()?;
            let name = program.get_string("DisplayName").ok()?;
            let dir = program.get_string("InstallLocation").ok()?;
            Game::new(&name, Path::new(&dir))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(games: &[(&str, &str)]) -> Library {
        Library {
            games: games
                .iter()
                .filter_map(|(name, dir)| Game::new(name, Path::new(dir)))
                .collect(),
            seen: HashSet::new(),
        }
    }

    #[test]
    fn reads_vdf_values() {
        let text = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t\t\"label\"\t\t\"\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Games\"\n\t}\n}\n";
        let paths: Vec<String> = vdf_values(text, "path").collect();
        assert_eq!(paths, [r"C:\Program Files (x86)\Steam", r"D:\Games"]);
        assert_eq!(vdf_values(text, "label").next().as_deref(), Some(""));

        let quoted = "\t\"name\"\t\t\"The \\\"Best\\\" Game\"";
        assert_eq!(
            vdf_values(quoted, "name").next().as_deref(),
            Some("The \"Best\" Game")
        );
        // A key that merely starts the same isn't a match.
        assert_eq!(vdf_values("\"names\"\t\"x\"", "name").count(), 0);
    }

    #[test]
    fn names_become_folder_names() {
        assert_eq!(folder_name("Rocket League®"), "Rocket League");
        assert_eq!(
            folder_name("Clair Obscur: Expedition 33"),
            "Clair Obscur Expedition 33"
        );
        assert_eq!(folder_name("R.E.P.O."), "R.E.P.O");
        assert_eq!(folder_name("  A  <B>  "), "A B");
    }

    #[test]
    fn matches_programs_by_install_folder() {
        let library = library(&[
            ("VALORANT", "C:/Riot Games/VALORANT/live"),
            (
                "Counter-Strike 2",
                r"C:\SteamLibrary\steamapps\common\Counter-Strike Global Offensive\",
            ),
        ]);
        let game = |path: &str| library.game_of(Path::new(path));
        assert_eq!(
            game(
                r"C:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe"
            ),
            Some("VALORANT")
        );
        assert_eq!(
            game(
                r"c:\steamlibrary\steamapps\common\counter-strike global offensive\game\bin\win64\cs2.exe"
            ),
            Some("Counter-Strike 2")
        );
        assert_eq!(game(r"C:\Riot Games\VALORANT\live2\x.exe"), None);
        assert_eq!(
            game(r"C:\Riot Games\Riot Client\RiotClientServices.exe"),
            None
        );
    }

    #[test]
    fn prefers_the_game_in_front() {
        let library = library(&[("A", r"C:\A"), ("B", r"C:\B")]);
        let window = |path: &str, foreground, width, monitor| WindowInfo {
            hwnd: 0,
            pid: 0,
            title: String::new(),
            exe: String::new(),
            path: path.into(),
            monitor,
            foreground,
            width,
            height: 100,
        };
        let windows = [
            window(r"C:\A\a.exe", false, 2000, 0),
            window(r"C:\B\b.exe", true, 500, 1),
            window(r"C:\Other\c.exe", false, 4000, 0),
        ];
        let running = library.running(&windows).unwrap();
        assert_eq!((running.name.as_str(), running.monitor), ("B", 1));

        // With none in front, the biggest game window.
        let running = library
            .running(&[windows[0].clone(), windows[2].clone()])
            .unwrap();
        assert_eq!(running.name, "A");
        assert!(library.running(&windows[2..]).is_none());
    }
}
