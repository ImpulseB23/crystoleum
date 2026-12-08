//! Installed games, as the launchers that installed them record them, and which one is open.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crystoleum_engine::WindowInfo;
use serde::Deserialize;
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

/// Where a game's icon comes from.
#[derive(Clone, Debug)]
pub enum Icon {
    /// The game's own program, seen running.
    Program(PathBuf),
    /// A program or icon file its launcher registered: the icon Windows shows for it.
    File(PathBuf),
    /// A picture that is the icon.
    Picture(PathBuf),
}

/// The icon Windows shows for `path`, if the file is there.
fn file_icon(path: impl AsRef<Path>) -> Option<Icon> {
    // Launchers write these paths with either kind of slash; the shell only reads one.
    let path = PathBuf::from(path.as_ref().to_string_lossy().replace('/', "\\"));
    path.is_file().then_some(Icon::File(path))
}

struct Game {
    name: String,
    /// Install folder: lower case, backslashes, ending in one. Empty for a game added by hand.
    dir: String,
    /// File name of the program, for a game added by hand.
    exe: Option<String>,
    /// Where the game's icon comes from, where its launcher has one.
    icon: Option<Icon>,
}

/// A game that has a window open.
pub struct Running {
    pub name: String,
    pub hwnd: isize,
    /// File name of its program.
    pub program: String,
    /// Index of the monitor it's on.
    pub monitor: u32,
    /// Size of the window's picture, or zeros while it's minimized.
    pub size: (u32, u32),
    pub fullscreen: bool,
}

#[derive(Default)]
pub struct Library {
    games: Vec<Game>,
    /// Games the user added by hand, as (name, program file name).
    added: Vec<(String, String)>,
    /// Which game each program with a window belongs to, by process id. Worked out when a
    /// program first shows a window.
    owners: HashMap<u32, Option<usize>>,
    /// The program each game has been seen running as, by game name.
    programs: HashMap<String, PathBuf>,
}

impl Library {
    /// Reads the launchers' records again and works out which windows are games, if a program
    /// has shown a window that wasn't there before.
    pub fn refresh(&mut self, windows: &[WindowInfo]) {
        if windows.iter().all(|w| self.owners.contains_key(&w.pid)) {
            return;
        }
        self.games = scan();
        self.games.extend(self.added.iter().map(|(name, exe)| Game {
            name: name.clone(),
            dir: String::new(),
            exe: Some(exe.clone()),
            icon: None,
        }));
        let running: Vec<String> = crystoleum_engine::programs()
            .iter()
            .map(|path| normalized(path))
            .collect();
        self.owners = windows
            .iter()
            .map(|w| (w.pid, owner(&self.games, w, &running)))
            .collect();
        for window in windows {
            if let Some(Some(game)) = self.owners.get(&window.pid) {
                self.programs
                    .insert(self.games[*game].name.clone(), window.path.clone());
            }
        }
    }

    /// Sets the games added by hand. A change makes every window get looked at again.
    pub fn set_added(&mut self, added: &[(String, String)]) {
        if self.added != added {
            self.added = added.to_vec();
            self.owners.clear();
        }
    }

    /// Where a game's icon comes from: its own program once the game has been seen running,
    /// until then whatever its launcher has for it.
    pub fn icon_source(&self, name: &str) -> Option<Icon> {
        if let Some(program) = self.programs.get(name) {
            return Some(Icon::Program(program.clone()));
        }
        self.games
            .iter()
            .find(|game| game.name == name)?
            .icon
            .clone()
    }

    /// Name of the game the program with this process id belongs to.
    pub fn game_of(&self, pid: u32) -> Option<&str> {
        let game = (*self.owners.get(&pid)?)?;
        Some(self.games[game].name.as_str())
    }

    /// The game whose window is in front right now, if it is a game's.
    pub fn in_front(&self, windows: &[WindowInfo]) -> Option<&str> {
        windows
            .iter()
            .find(|w| w.foreground)
            .and_then(|w| self.game_of(w.pid))
    }

    /// The game that's open: the one in front if there is one, otherwise the `current` one
    /// (so capture doesn't jump between two open games), otherwise the biggest window.
    pub fn running(&self, windows: &[WindowInfo], current: Option<isize>) -> Option<Running> {
        windows
            .iter()
            .filter_map(|w| Some((w, self.game_of(w.pid)?)))
            .max_by_key(|(w, _)| {
                let area = w.width as u64 * w.height as u64;
                (w.foreground, Some(w.hwnd) == current, area)
            })
            .map(|(w, name)| Running {
                name: name.to_string(),
                hwnd: w.hwnd,
                program: w.exe.clone(),
                monitor: w.monitor,
                size: (w.width, w.height),
                fullscreen: w.fullscreen,
            })
    }
}

/// Programs that live in a game's folder without being the game: its client or launcher. One
/// of these being open doesn't mean the game is being played.
const CLIENTS: [&str; 3] = [
    "LeagueClient.exe",
    "LeagueClientUx.exe",
    "LeagueClientUxRender.exe",
];

/// The game a window belongs to: the one whose folder its program runs from. Some games run a
/// copy of their program from elsewhere while a helper keeps running from the install folder;
/// those are recognised by the program's file name being in that folder too.
fn owner(games: &[Game], window: &WindowInfo, running: &[String]) -> Option<usize> {
    if CLIENTS
        .iter()
        .any(|client| client.eq_ignore_ascii_case(&window.exe))
    {
        return None;
    }
    let path = normalized(&window.path);
    let by_hand = |game: &Game| {
        game.exe
            .as_deref()
            .is_some_and(|exe| exe.eq_ignore_ascii_case(&window.exe))
    };
    let installed = |game: &Game| !game.dir.is_empty() && path.starts_with(&game.dir);
    games
        .iter()
        .position(|game| by_hand(game) || installed(game))
        .or_else(|| {
            games.iter().position(|game| {
                !game.dir.is_empty()
                    && running.iter().any(|program| program.starts_with(&game.dir))
                    && Path::new(&game.dir).join(&window.exe).is_file()
            })
        })
}

fn scan() -> Vec<Game> {
    steam().into_iter().chain(epic()).chain(riot()).collect()
}

/// Where the game with this name is installed, if a launcher has it.
pub fn install_dir(name: &str) -> Option<PathBuf> {
    scan()
        .into_iter()
        .find(|game| game.name == name && !game.dir.is_empty())
        .map(|game| PathBuf::from(game.dir))
}

/// Names of the installed games, A to Z.
pub fn installed() -> Vec<String> {
    let mut names: Vec<String> = scan().into_iter().map(|game| game.name).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names
}

impl Game {
    fn new(name: &str, dir: &Path) -> Option<Self> {
        let name = folder_name(name);
        (!name.is_empty()).then(|| Self {
            name,
            dir: normalized(dir),
            exe: None,
            icon: None,
        })
    }

    fn with_icon(mut self, icon: Option<Icon>) -> Self {
        self.icon = icon;
        self
    }
}

fn normalized(path: &Path) -> String {
    let path = path.to_string_lossy().to_lowercase().replace('/', "\\");
    format!("{}\\", path.trim_end_matches('\\'))
}

/// A game's name in a form that can be a folder: without the characters Windows doesn't allow
/// there, and without trademark signs.
pub fn folder_name(name: &str) -> String {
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
    let root = &PathBuf::from(root);
    let libraries = root.join("steamapps").join("libraryfolders.vdf");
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
                    // Steam lists its shared runtime installers like a game.
                    if name == "Steamworks Common Redistributables" {
                        return None;
                    }
                    let dir = vdf_values(&manifest, "installdir").next()?;
                    let icon = vdf_values(&manifest, "appid")
                        .next()
                        .and_then(|id| steam_icon(root, &id));
                    Some(Game::new(&name, &apps.join("common").join(dir))?.with_icon(icon))
                })
        })
        .collect()
}

/// Steam registers a full-size icon for the games it adds to Windows' list of installed
/// programs, which isn't all of them. For the rest there is the small one its own library
/// shows, kept in its cache under the app's id and named by the picture's SHA-1.
fn steam_icon(root: &Path, id: &str) -> Option<Icon> {
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App {id}");
    let registered = LOCAL_MACHINE
        .open(key)
        .and_then(|key| key.get_string("DisplayIcon"))
        .ok()
        .and_then(file_icon);
    registered.or_else(|| {
        files(&root.join("appcache").join("librarycache").join(id))
            .find(|path| {
                let stem = path.file_stem().and_then(|stem| stem.to_str());
                path.extension().is_some_and(|ext| ext == "jpg")
                    && stem.is_some_and(|stem| {
                        stem.len() == 40 && stem.bytes().all(|b| b.is_ascii_hexdigit())
                    })
            })
            .map(Icon::Picture)
    })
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
    launch_executable: String,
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
            let program = manifest.install_location.join(&manifest.launch_executable);
            Some(
                Game::new(&manifest.display_name, &manifest.install_location)?
                    .with_icon(file_icon(program)),
            )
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
            let icon = program.get_string("DisplayIcon").ok().and_then(file_icon);
            Some(Game::new(&name, Path::new(&dir))?.with_icon(icon))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn games(list: &[(&str, &str)]) -> Vec<Game> {
        list.iter()
            .filter_map(|(name, dir)| Game::new(name, Path::new(dir)))
            .collect()
    }

    fn window(pid: u32, path: &str) -> WindowInfo {
        let path = PathBuf::from(path);
        WindowInfo {
            hwnd: pid as isize,
            pid,
            title: String::new(),
            exe: path.file_name().unwrap().to_string_lossy().into_owned(),
            path,
            monitor: 0,
            foreground: false,
            fullscreen: false,
            width: 100,
            height: 100,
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
    fn a_games_client_is_not_the_game() {
        let games = games(&[("League of Legends", "C:/Riot Games/League of Legends")]);
        let game =
            |path: &str| owner(&games, &window(1, path), &[]).map(|i| games[i].name.as_str());
        assert_eq!(
            game("C:/Riot Games/League of Legends/LeagueClientUx.exe"),
            None
        );
        assert_eq!(
            game("C:/Riot Games/League of Legends/Game/League of Legends.exe"),
            Some("League of Legends")
        );
    }

    #[test]
    fn matches_programs_by_install_folder() {
        let games = games(&[
            ("VALORANT", "C:/Riot Games/VALORANT/live"),
            (
                "Counter-Strike 2",
                r"C:\SteamLibrary\steamapps\common\Counter-Strike Global Offensive\",
            ),
        ]);
        let game =
            |path: &str| owner(&games, &window(1, path), &[]).map(|i| games[i].name.as_str());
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
    fn matches_a_copy_run_from_elsewhere_while_a_helper_runs_from_the_folder() {
        let dir = std::env::temp_dir().join("crystoleum-games-test");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Game.exe"), []).unwrap();
        let games = games(&[("Siege", dir.to_str().unwrap())]);
        let copy = window(1, r"C:\Users\someone\AppData\Local\vendor\copy\Game.exe");
        let helper = [normalized(&dir.join("Helper.exe"))];

        assert_eq!(owner(&games, &copy, &helper), Some(0));
        // Not without the helper, and not for a program the folder doesn't have.
        assert_eq!(owner(&games, &copy, &[]), None);
        let other = window(2, r"C:\Elsewhere\Other.exe");
        assert_eq!(owner(&games, &other, &helper), None);
    }

    #[test]
    fn matches_a_game_added_by_hand_by_its_program() {
        let mut games = games(&[("VALORANT", "C:/Riot Games/VALORANT/live")]);
        games.push(Game {
            name: "Minecraft".into(),
            dir: String::new(),
            exe: Some("javaw.exe".into()),
            icon: None,
        });
        let game =
            |path: &str| owner(&games, &window(1, path), &[]).map(|i| games[i].name.as_str());
        assert_eq!(
            game("C:/Program Files/Java/bin/JAVAW.EXE"),
            Some("Minecraft")
        );
        assert_eq!(game("C:/Windows/notepad.exe"), None);
    }

    #[test]
    fn prefers_the_game_in_front() {
        let library = Library {
            games: games(&[("A", r"C:\A"), ("B", r"C:\B")]),
            owners: HashMap::from([(1, Some(0)), (2, Some(1)), (3, None)]),
            programs: HashMap::new(),
            added: Vec::new(),
        };
        let mut windows = [
            window(1, r"C:\A\a.exe"),
            window(2, r"C:\B\b.exe"),
            window(3, r"C:\Other\c.exe"),
        ];
        windows[0].width = 2000;
        windows[1].foreground = true;
        windows[1].monitor = 1;
        windows[2].width = 4000;
        let running = library.running(&windows, None).unwrap();
        assert_eq!((running.name.as_str(), running.monitor), ("B", 1));

        // With none in front, the one already being captured, then the biggest game window.
        windows[1].foreground = false;
        assert_eq!(library.running(&windows, Some(2)).unwrap().name, "B");
        assert_eq!(library.running(&windows, None).unwrap().name, "A");
        assert!(library.running(&windows[2..], None).is_none());
    }
}
