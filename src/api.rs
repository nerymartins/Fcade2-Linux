use reqwest::blocking::Client;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

const API_URL: &str = "https://web.fightcade.com/api/";
const USER_AGENT: &str = "Fightcade2-WIN32-v2.1.45";

pub fn recent_replays(limit: usize) -> Result<String, Box<dyn std::error::Error>> {
    let response: SearchResponse<Replay> = post(json!({
        "req": "searchquarks",
        "limit": limit,
        "offset": 0
    }))?;
    if response.results.results.is_empty() {
        return Ok("Nenhum replay público encontrado.".to_owned());
    }

    Ok(response
        .results
        .results
        .iter()
        .map(format_replay)
        .collect::<Vec<_>>()
        .join("\n"))
}

pub fn player_profile(username: &str) -> Result<String, Box<dyn std::error::Error>> {
    let response: UserResponse = post(json!({
        "req": "getuser",
        "username": username
    }))?;
    Ok(format_profile(&response.user))
}

fn format_profile(user: &User) -> String {
    let ranked = if user.ranked { "sim" } else { "não" };
    let mut result = format!("Jogador: {}\nRanked: {ranked}", user.name);

    if let Some(game_info) = &user.gameinfo {
        let mut games = game_info
            .iter()
            .map(|(game_id, info)| match info.num_matches {
                Some(count) => format!("{game_id}: {count} partidas ranked"),
                None => format!("{game_id}: partidas ranked indisponíveis"),
            })
            .collect::<Vec<_>>();
        games.sort();
        if !games.is_empty() {
            result.push_str("\n\nJogos:\n");
            result.push_str(&games.join("\n"));
        }
    }

    result
}

pub fn rankings(game_id: &str, limit: usize) -> Result<String, Box<dyn std::error::Error>> {
    let response: SearchResponse<RankingPlayer> = post(json!({
        "req": "searchrankings",
        "gameid": game_id,
        "limit": limit,
        "offset": 0
    }))?;
    if response.results.results.is_empty() {
        return Ok(format!("Nenhum resultado para {game_id}."));
    }

    Ok(response
        .results
        .results
        .iter()
        .enumerate()
        .map(|(index, player)| {
            let score = player
                .score
                .map(|score| score.to_string())
                .unwrap_or_else(|| "—".to_owned());
            format!("{}. {} — {score}", index + 1, player.name)
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

fn post<T: DeserializeOwned>(payload: Value) -> Result<T, Box<dyn std::error::Error>> {
    let response = Client::builder()
        .timeout(Duration::from_secs(12))
        .user_agent(USER_AGENT)
        .build()?
        .post(API_URL)
        .json(&payload)
        .send()?
        .error_for_status()?;
    let response: Value = response.json()?;

    if response.get("res").and_then(Value::as_str) != Some("OK") {
        let message = response
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("O serviço não aceitou a consulta.");
        return Err(message.into());
    }
    Ok(serde_json::from_value(response)?)
}

#[derive(Deserialize)]
struct SearchResponse<T> {
    results: Page<T>,
}

#[derive(Deserialize)]
struct Page<T> {
    results: Vec<T>,
}

#[derive(Deserialize)]
struct UserResponse {
    user: User,
}

#[derive(Deserialize)]
struct User {
    name: String,
    ranked: bool,
    #[serde(default)]
    gameinfo: Option<HashMap<String, GameInfo>>,
}

#[derive(Deserialize)]
struct GameInfo {
    num_matches: Option<u64>,
}

#[derive(Deserialize)]
struct Replay {
    quarkid: String,
    channelname: String,
    gameid: String,
    #[serde(default)]
    players: Vec<ReplayPlayer>,
}

#[derive(Deserialize)]
struct ReplayPlayer {
    name: String,
}

#[derive(Deserialize)]
struct RankingPlayer {
    name: String,
    score: Option<f64>,
}

fn format_replay(replay: &Replay) -> String {
    let players = if replay.players.is_empty() {
        "jogadores indisponíveis".to_owned()
    } else {
        replay
            .players
            .iter()
            .map(|player| player.name.as_str())
            .collect::<Vec<_>>()
            .join(" vs ")
    };
    format!(
        "{} ({})\n{players}\nID: {}\n",
        replay.channelname, replay.gameid, replay.quarkid
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_search_deserializes_and_formats_players() {
        let response: SearchResponse<Replay> = serde_json::from_value(json!({
            "res": "OK",
            "results": {
                "count": 1,
                "results": [{
                    "channelname": "Street Fighter III: 3rd Strike",
                    "gameid": "sfiii3n",
                    "quarkid": "123-456",
                    "players": [{"name": "alpha"}, {"name": "beta"}]
                }]
            }
        }))
        .unwrap();
        assert_eq!(
            format_replay(&response.results.results[0]),
            "Street Fighter III: 3rd Strike (sfiii3n)\nalpha vs beta\nID: 123-456\n"
        );
    }

    #[test]
    fn player_profile_formats_match_counts() {
        let response: UserResponse = serde_json::from_value(json!({
            "user": {
                "name": "player",
                "ranked": true,
                "gameinfo": {
                    "sfiii3n": {"num_matches": 42}
                }
            }
        }))
        .unwrap();
        assert_eq!(
            format_profile(&response.user),
            "Jogador: player\nRanked: sim\n\nJogos:\nsfiii3n: 42 partidas ranked"
        );
    }

    #[test]
    fn replay_without_player_data_has_a_clear_fallback() {
        let replay: Replay = serde_json::from_value(json!({
            "quarkid": "123-456",
            "channelname": "Game",
            "gameid": "game"
        }))
        .unwrap();
        assert!(format_replay(&replay).contains("jogadores indisponíveis"));
    }

    #[test]
    fn ranking_allows_missing_scores() {
        let player: RankingPlayer = serde_json::from_value(json!({"name": "player"})).unwrap();
        assert_eq!(player.score, None);
    }
}
