//! Whether a match is being played right now, for the games that can be asked.
//!
//! League of Legends answers through its client's own local interface, the one its lockfile
//! points to. Nothing is read from a game's memory.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use ureq::Agent;
use ureq::tls::{Certificate, RootCerts, TlsConfig};

use crate::games;
use crate::settings::{MatchRule, Settings};

const LEAGUE: &str = "League of Legends";

/// The games that can say when a match is on, by the name their launcher gives them.
pub const SUPPORTED: [&str; 1] = [LEAGUE];

/// A match in progress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub game: &'static str,
    /// File name of the program the match itself runs in.
    pub program: &'static str,
    pub kind: MatchKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchKind {
    Ranked,
    Normal,
    Aram,
    /// Rotating and special modes, custom games, practice.
    Other,
}

pub struct Matches {
    league: League,
}

impl Matches {
    pub fn new() -> Self {
        Self {
            league: League::new(),
        }
    }

    /// The match being played, among the games set to have their matches recorded.
    pub fn playing(&mut self, settings: &Settings) -> Option<Match> {
        if settings.rule(Some(LEAGUE)).matches == MatchRule::Off {
            return None;
        }
        self.league.playing()
    }
}

struct League {
    agent: Agent,
    /// Where the game is installed, and when that was last looked up.
    dir: Option<PathBuf>,
    looked: Option<Instant>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    game_data: GameData,
}

#[derive(Deserialize)]
struct GameData {
    queue: Queue,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Queue {
    #[serde(default)]
    is_ranked: bool,
    #[serde(default)]
    game_mode: String,
    /// 0 for custom and practice games, which aren't played from a queue.
    #[serde(default)]
    id: u32,
}

impl Queue {
    fn kind(&self) -> MatchKind {
        match self.game_mode.as_str() {
            _ if self.is_ranked => MatchKind::Ranked,
            "ARAM" => MatchKind::Aram,
            "CLASSIC" if self.id != 0 => MatchKind::Normal,
            _ => MatchKind::Other,
        }
    }
}

impl League {
    fn new() -> Self {
        // The client's certificate is signed by Riot's own authority, not a public one.
        let riot = Certificate::from_pem(include_bytes!("riotgames.pem"))
            .expect("the bundled certificate is valid");
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::Specific(Arc::new(vec![riot])))
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            // It's on this computer: slow means it isn't answering.
            .timeout_global(Some(Duration::from_millis(400)))
            .build();
        Self {
            agent: config.into(),
            dir: None,
            looked: None,
        }
    }

    fn playing(&mut self) -> Option<Match> {
        const LOOK_AGAIN: Duration = Duration::from_secs(60);
        if self.dir.is_none() && self.looked.is_none_or(|at| at.elapsed() > LOOK_AGAIN) {
            self.looked = Some(Instant::now());
            self.dir = games::install_dir(LEAGUE);
        }
        // The client writes this file while it runs and removes it when it closes.
        let lockfile = std::fs::read_to_string(self.dir.as_ref()?.join("lockfile")).ok()?;
        let (port, password) = parse_lockfile(&lockfile)?;
        let phase: String = self.get(port, password, "/lol-gameflow/v1/gameflow-phase")?;
        if phase != "InProgress" {
            return None;
        }
        let session: Session = self.get(port, password, "/lol-gameflow/v1/session")?;
        Some(Match {
            game: LEAGUE,
            program: "League of Legends.exe",
            kind: session.game_data.queue.kind(),
        })
    }

    fn get<T: DeserializeOwned>(&self, port: u16, password: &str, path: &str) -> Option<T> {
        let url = format!("https://riot:{password}@127.0.0.1:{port}{path}");
        self.agent
            .get(&url)
            .call()
            .ok()?
            .body_mut()
            .read_json()
            .ok()
    }
}

/// The lockfile reads `name:process id:port:password:protocol`.
fn parse_lockfile(lockfile: &str) -> Option<(u16, &str)> {
    let mut fields = lockfile.trim().split(':').skip(2);
    let port = fields.next()?.parse().ok()?;
    Some((port, fields.next()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lockfile_gives_port_and_password() {
        assert_eq!(
            parse_lockfile("LeagueClient:1234:54321:s3cret-_x:https\n"),
            Some((54321, "s3cret-_x"))
        );
        assert_eq!(parse_lockfile("LeagueClient:1234"), None);
        assert_eq!(parse_lockfile(""), None);
    }

    /// Needs the League client running: `cargo test -p crystoleum -- --ignored client_answers`.
    #[test]
    #[ignore]
    fn client_answers() {
        let mut league = League::new();
        league.dir = games::install_dir(LEAGUE);
        let lockfile =
            std::fs::read_to_string(league.dir.as_ref().unwrap().join("lockfile")).unwrap();
        let (port, password) = parse_lockfile(&lockfile).unwrap();
        let phase: Option<String> = league.get(port, password, "/lol-gameflow/v1/gameflow-phase");
        println!("phase {phase:?}, playing {:?}", league.playing());
        assert!(phase.is_some());
    }

    #[test]
    fn session_tells_the_kinds_of_match_apart() {
        let kind = |queue: &str| {
            let session: Session =
                serde_json::from_str(&format!(r#"{{"gameData":{{"queue":{queue}}}}}"#)).unwrap();
            session.game_data.queue.kind()
        };
        assert_eq!(
            kind(r#"{"id":420,"isRanked":true,"gameMode":"CLASSIC"}"#),
            MatchKind::Ranked
        );
        assert_eq!(
            kind(r#"{"id":400,"gameMode":"CLASSIC"}"#),
            MatchKind::Normal
        );
        assert_eq!(kind(r#"{"id":450,"gameMode":"ARAM"}"#), MatchKind::Aram);
        assert_eq!(kind(r#"{"id":0,"gameMode":"CLASSIC"}"#), MatchKind::Other);
        assert_eq!(kind(r#"{"id":1700,"gameMode":"CHERRY"}"#), MatchKind::Other);
    }
}
