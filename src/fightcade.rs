use futures_util::{SinkExt, StreamExt};
use reqwest::Client;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::mpsc::Sender;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

const API_URL: &str = "https://web.fightcade.com/api/";
const WEBSOCKET_URL: &str = "wss://ggs.fightcade.com/ws/";
const FIGHTCADE_USER_AGENT: &str = "Fightcade2-WIN32-v2.1.45";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

type FightcadeSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    pub name: String,
    pub title: String,
    pub emulator: Option<String>,
    pub game_id: Option<String>,
    pub players: Option<u64>,
}

pub enum LobbyCommand {
    Join {
        channel: String,
        away: bool,
    },
    Leave {
        channel: String,
    },
    Chat {
        channel: String,
        text: String,
    },
    SetAway {
        channel: String,
        away: bool,
    },
    Challenge {
        channel: String,
        opponent: String,
        ranked: bool,
    },
    Accept {
        channel: String,
        opponent: String,
        challenge_id: Value,
        ranked: bool,
    },
    Disconnect,
}

pub enum LobbyEvent {
    Connected {
        username: String,
        channels: Vec<Channel>,
    },
    Notice(String),
    ChannelJoined {
        channel: String,
        users: Vec<String>,
    },
    ChannelLeft(String),
    UserJoined {
        channel: String,
        username: String,
    },
    UserLeft {
        channel: String,
        username: String,
    },
    ChatMessage {
        channel: String,
        username: String,
        text: String,
    },
    IncomingChallenge(IncomingChallenge),
    MatchStarted(MatchStart),
    PeerReady(String),
    PeerError(String),
    Disconnected,
    Error(String),
}

#[derive(Clone)]
pub struct IncomingChallenge {
    pub channel: String,
    pub opponent: String,
    pub challenge_id: Value,
    pub ranked: bool,
}

pub struct MatchStart {
    pub channel: String,
    pub game_id: String,
    pub quark_id: String,
    pub player_id: u8,
    pub port: Option<u16>,
    pub delay: Option<u64>,
    pub ranked: bool,
    token: Option<String>,
}

impl MatchStart {
    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    pub fn quark_direct_command(
        &self,
        local_port: u16,
        peer: SocketAddr,
    ) -> Result<String, String> {
        if self.game_id.is_empty()
            || self.game_id.contains(',')
            || self.player_id > 1
            || self.delay.is_some_and(|delay| delay > i32::MAX as u64)
            || local_port == 0
            || peer.port() == 0
        {
            return Err("Dados de partida inválidos para o emulador.".to_owned());
        }
        let delay = self
            .delay
            .ok_or_else(|| "O servidor não informou o delay de entrada.".to_owned())?;
        Ok(format!(
            "quark:direct,{},{},{},{},{},{},{}",
            self.game_id,
            local_port,
            peer.ip(),
            peer.port(),
            self.player_id,
            delay,
            u8::from(self.ranked)
        ))
    }
}

pub async fn run_lobby(
    username: &str,
    password: &str,
    mut commands: UnboundedReceiver<LobbyCommand>,
    events: Sender<LobbyEvent>,
) -> Result<(), String> {
    let location = request_location().await?;
    let mut auth_socket = connect_socket().await?;
    let credentials = json!({
        "req": "login",
        "username": username,
        "userpass": password,
        "location": location,
        "requestIdx": -1
    });
    send_json(&mut auth_socket, &credentials).await?;
    let auth = receive_login(&mut auth_socket).await?;
    drop(auth_socket);

    let location = request_location().await?;
    let mut lobby_socket = connect_socket().await?;
    send_json(
        &mut lobby_socket,
        &json!({
            "req": "autologin",
            "cookie": auth.cookie,
            "location": location,
            "requestIdx": -1
        }),
    )
    .await?;
    receive_autologin(&mut lobby_socket).await?;

    let _welcome = send_request(&mut lobby_socket, json!({"req": "welcome"}), 0).await?;
    let channel_response = send_request(
        &mut lobby_socket,
        json!({"req": "channels", "all": true}),
        1,
    )
    .await?;
    let channels = parse_channels(&channel_response);
    let _ = events.send(LobbyEvent::Connected {
        username: if auth.display_name == auth.username {
            auth.username
        } else {
            format!("{} ({})", auth.display_name, auth.username)
        },
        channels,
    });

    let mut request_index = 2;
    let mut keepalive = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(30),
        Duration::from_secs(30),
    );
    loop {
        tokio::select! {
            command = commands.recv() => {
                match command {
                    Some(LobbyCommand::Join { channel, away }) => {
                        send_json(&mut lobby_socket, &json!({
                            "req": "join",
                            "channelname": channel,
                            "status": "available",
                            "away": away,
                            "idx": -1,
                            "requestIdx": request_index
                        })).await?;
                        request_index += 1;
                        let _ = events.send(LobbyEvent::Notice(format!("Entrando na sala {channel}…")));
                    }
                    Some(LobbyCommand::Leave { channel }) => {
                        send_json(&mut lobby_socket, &json!({
                            "req": "leave",
                            "channelname": channel
                        })).await?;
                    }
                    Some(LobbyCommand::Chat { channel, text }) => {
                        send_json(&mut lobby_socket, &json!({
                            "req": "chat",
                            "channelname": channel,
                            "chat": text
                        })).await?;
                    }
                    Some(LobbyCommand::SetAway { channel, away }) => {
                        send_json(&mut lobby_socket, &json!({
                            "req": if away { "chaway" } else { "chnoaway" },
                            "channelname": channel
                        })).await?;
                    }
                    Some(LobbyCommand::Challenge { channel, opponent, ranked }) => {
                        send_json(&mut lobby_socket, &json!({
                            "req": "challenge",
                            "username": opponent,
                            "channelname": channel,
                            "ranked": ranked
                        })).await?;
                        let _ = events.send(LobbyEvent::Notice(format!("Desafio enviado para {opponent}.")));
                    }
                    Some(LobbyCommand::Accept { channel, opponent, challenge_id, ranked }) => {
                        send_json(&mut lobby_socket, &json!({
                            "req": "accept",
                            "username": opponent,
                            "channelname": channel,
                            "challengeid": challenge_id,
                            "ranked": ranked
                        })).await?;
                        let _ = events.send(LobbyEvent::Notice(format!("Desafio de {opponent} aceito.")));
                    }
                    Some(LobbyCommand::Disconnect) | None => {
                        let _ = lobby_socket.close(None).await;
                        let _ = events.send(LobbyEvent::Disconnected);
                        return Ok(());
                    }
                }
            }
            incoming = lobby_socket.next() => {
                let message = incoming
                    .ok_or_else(|| "O serviço Fightcade encerrou a conexão.".to_owned())?
                    .map_err(|error| error.to_string())?;
                match message {
                    Message::Text(text) => {
                        let payload: Value = serde_json::from_str(text.as_ref())
                            .map_err(|error| format!("Resposta JSON inválida: {error}"))?;
                        if let Some(event) = parse_lobby_event(&payload) {
                            let _ = events.send(event);
                        }
                    }
                    Message::Binary(bytes) => {
                        let payload: Value = serde_json::from_slice(&bytes)
                            .map_err(|error| format!("Resposta JSON inválida: {error}"))?;
                        if let Some(event) = parse_lobby_event(&payload) {
                            let _ = events.send(event);
                        }
                    }
                    Message::Close(_) => {
                        let _ = events.send(LobbyEvent::Disconnected);
                        return Ok(());
                    }
                    Message::Ping(payload) => {
                        lobby_socket.send(Message::Pong(payload)).await
                            .map_err(|error| error.to_string())?;
                    }
                    Message::Pong(_) | Message::Frame(_) => {}
                }
            }
            _ = keepalive.tick() => {
                lobby_socket.send(Message::Ping(Vec::new().into())).await
                    .map_err(|error| error.to_string())?;
            }
        }
    }
}

async fn request_location() -> Result<String, String> {
    let response: Value = Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(FIGHTCADE_USER_AGENT)
        .build()
        .map_err(|error| error.to_string())?
        .post(API_URL)
        .json(&json!({"req": "location"}))
        .send()
        .await
        .map_err(|error| error.to_string())?
        .error_for_status()
        .map_err(|error| error.to_string())?
        .json()
        .await
        .map_err(|error| error.to_string())?;

    if response.get("res").and_then(Value::as_str) != Some("OK") {
        return Err(service_error(
            &response,
            "Não foi possível iniciar o login.",
        ));
    }
    response
        .get("location")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "O serviço não retornou o identificador de login.".to_owned())
}

async fn connect_socket() -> Result<FightcadeSocket, String> {
    let mut request = WEBSOCKET_URL
        .into_client_request()
        .map_err(|error| error.to_string())?;
    request.headers_mut().insert(
        tokio_tungstenite::tungstenite::http::header::USER_AGENT,
        HeaderValue::from_static(FIGHTCADE_USER_AGENT),
    );
    let (socket, _) = connect_async(request)
        .await
        .map_err(|error| error.to_string())?;
    Ok(socket)
}

async fn receive_login(socket: &mut FightcadeSocket) -> Result<AuthResult, String> {
    for _ in 0..16 {
        let payload = receive_json(socket).await?;
        if let Some(error) = payload_error(&payload) {
            return Err(error);
        }
        if let Some(auth) = auth_result(&payload) {
            return Ok(auth);
        }
    }
    Err("O serviço não confirmou o login.".to_owned())
}

async fn receive_autologin(socket: &mut FightcadeSocket) -> Result<(), String> {
    for _ in 0..32 {
        let payload = receive_json(socket).await?;
        if is_autologin_response(&payload) {
            if let Some(error) = payload_error(&payload) {
                return Err(error);
            }
            if payload.get("user").and_then(Value::as_object).is_some() {
                return Ok(());
            }
        }
    }
    Err("A sessão expirou ou o serviço não confirmou a autenticação.".to_owned())
}

async fn send_request(
    socket: &mut FightcadeSocket,
    mut payload: Value,
    request_index: u64,
) -> Result<Value, String> {
    payload
        .as_object_mut()
        .ok_or_else(|| "Solicitação interna inválida.".to_owned())?
        .insert("requestIdx".to_owned(), json!(request_index));
    send_json(socket, &payload).await?;

    for _ in 0..64 {
        let response = receive_json(socket).await?;
        if response.get("requestIdx").and_then(Value::as_u64) == Some(request_index) {
            if let Some(error) = payload_error(&response) {
                return Err(error);
            }
            return Ok(response);
        }
    }
    Err("Tempo esgotado aguardando resposta do lobby.".to_owned())
}

async fn send_json(socket: &mut FightcadeSocket, payload: &Value) -> Result<(), String> {
    socket
        .send(Message::Text(payload.to_string().into()))
        .await
        .map_err(|error| error.to_string())
}

async fn receive_json(socket: &mut FightcadeSocket) -> Result<Value, String> {
    loop {
        let message = tokio::time::timeout(REQUEST_TIMEOUT, socket.next())
            .await
            .map_err(|_| "Tempo esgotado aguardando o serviço Fightcade.".to_owned())?
            .ok_or_else(|| "O serviço Fightcade encerrou a conexão.".to_owned())?
            .map_err(|error| error.to_string())?;

        match message {
            Message::Text(text) => {
                return serde_json::from_str(text.as_ref())
                    .map_err(|error| format!("Resposta JSON inválida: {error}"));
            }
            Message::Binary(bytes) => {
                return serde_json::from_slice(&bytes)
                    .map_err(|error| format!("Resposta JSON inválida: {error}"));
            }
            Message::Close(_) => return Err("O serviço Fightcade encerrou a conexão.".to_owned()),
            Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => continue,
        }
    }
}

fn auth_result(payload: &Value) -> Option<AuthResult> {
    let user = payload.get("user")?;
    let username = first_string(user, &["name", "username"])
        .or_else(|| first_string(payload, &["username", "name"]))?;
    let cookie = first_string(payload, &["cookie", "fcic"])
        .or_else(|| first_string(user, &["cookie", "fcic"]))?;
    let display_name = first_string(user, &["displayName", "display_name", "nick", "name"])
        .unwrap_or_else(|| username.clone());
    Some(AuthResult {
        username,
        display_name,
        cookie,
    })
}

fn first_string(value: &Value, keys: &[&str]) -> Option<String> {
    let object = value.as_object()?;
    keys.iter()
        .find_map(|key| object.get(*key).and_then(Value::as_str))
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn payload_error(payload: &Value) -> Option<String> {
    let status = payload
        .get("res")
        .and_then(Value::as_str)
        .or_else(|| payload.get("status").and_then(Value::as_str));
    let failed = status.is_some_and(|status| {
        ["KO", "ERROR", "FAIL", "FAILED"]
            .iter()
            .any(|failed| status.eq_ignore_ascii_case(failed))
    });
    failed.then(|| service_error(payload, "O serviço recusou a solicitação."))
}

fn service_error(payload: &Value, fallback: &str) -> String {
    first_string(payload, &["error", "err", "msg", "message"])
        .unwrap_or_else(|| fallback.to_owned())
}

fn is_autologin_response(payload: &Value) -> bool {
    payload
        .get("req")
        .and_then(Value::as_str)
        .is_some_and(|request| request.eq_ignore_ascii_case("autologin"))
        || (payload.get("requestIdx").and_then(Value::as_i64) == Some(-1)
            && payload.get("user").and_then(Value::as_object).is_some())
}

fn parse_lobby_event(payload: &Value) -> Option<LobbyEvent> {
    let request = payload.get("req").and_then(Value::as_str)?;
    match request.to_ascii_lowercase().as_str() {
        "challenge" => Some(LobbyEvent::IncomingChallenge(IncomingChallenge {
            channel: first_string(payload, &["channelname", "channel"])?,
            opponent: first_string(payload, &["username", "name", "player"])?,
            challenge_id: payload.get("challengeid")?.clone(),
            ranked: payload
                .get("ranked")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })),
        "start" => {
            let channel = first_string(payload, &["channelname", "channel"])?;
            Some(LobbyEvent::MatchStarted(MatchStart {
                game_id: first_string(payload, &["gameid"]).unwrap_or_else(|| channel.clone()),
                channel,
                quark_id: first_string(payload, &["quarkid"])?,
                player_id: value_u64(payload.get("playerid")?)
                    .and_then(|player| u8::try_from(player).ok())?,
                port: payload
                    .get("port")
                    .and_then(value_u64)
                    .and_then(|port| u16::try_from(port).ok()),
                delay: payload.get("delay").and_then(value_u64),
                ranked: payload
                    .get("ranked")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                token: first_string(payload, &["token"]),
            }))
        }
        "error" | "fail" => Some(LobbyEvent::Error(service_error(
            payload,
            "O lobby recusou a solicitação.",
        ))),
        "chat" => Some(LobbyEvent::ChatMessage {
            channel: first_string(payload, &["channelname", "channel"])?,
            username: first_string(payload, &["username", "name"]).or_else(|| {
                payload
                    .get("user")
                    .and_then(|user| first_string(user, &["name"]))
            })?,
            text: first_string(payload, &["chat", "text", "message"])?,
        }),
        "join" => {
            let channel = first_string(payload, &["channelname", "channel"])?;
            if let Some(users) = payload.get("users").and_then(Value::as_array) {
                let mut users = users
                    .iter()
                    .filter_map(|user| first_string(user, &["name", "username"]))
                    .collect::<Vec<_>>();
                users.sort_by_key(|name| name.to_lowercase());
                users.dedup_by(|left, right| left.eq_ignore_ascii_case(right));
                Some(LobbyEvent::ChannelJoined { channel, users })
            } else {
                Some(LobbyEvent::UserJoined {
                    channel,
                    username: payload
                        .get("user")
                        .and_then(|user| first_string(user, &["name"]))?,
                })
            }
        }
        "leave" => {
            let channel = first_string(payload, &["channelname", "channel"])?;
            if let Some(user) = payload
                .get("user")
                .and_then(|user| first_string(user, &["name"]))
            {
                Some(LobbyEvent::UserLeft {
                    channel,
                    username: user,
                })
            } else {
                Some(LobbyEvent::ChannelLeft(channel))
            }
        }
        "message" | "msg" => {
            first_string(payload, &["text", "message", "msg"]).map(LobbyEvent::Notice)
        }
        _ => None,
    }
}

fn value_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|number| number.parse().ok()))
}

fn parse_channels(payload: &Value) -> Vec<Channel> {
    let mut found = Vec::new();
    collect_channels(payload.get("channels"), &mut found);
    collect_channels(payload.get("results"), &mut found);

    let mut seen = HashSet::new();
    found.retain(|channel| seen.insert(channel.name.clone()));
    found.sort_by(|left, right| {
        right
            .players
            .unwrap_or_default()
            .cmp(&left.players.unwrap_or_default())
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    found
}

fn collect_channels(value: Option<&Value>, channels: &mut Vec<Channel>) {
    match value {
        Some(Value::Array(values)) => {
            for value in values {
                collect_channels(Some(value), channels);
            }
        }
        Some(Value::Object(object)) => {
            if looks_like_channel(object) {
                if let Some(channel) = parse_channel(object) {
                    channels.push(channel);
                }
            }
            collect_channels(object.get("channels"), channels);
            collect_channels(object.get("results"), channels);
        }
        _ => {}
    }
}

fn looks_like_channel(object: &Map<String, Value>) -> bool {
    [
        "channelname",
        "gameid",
        "emulator",
        "system",
        "available_for",
    ]
    .iter()
    .any(|key| object.contains_key(*key))
}

fn parse_channel(object: &Map<String, Value>) -> Option<Channel> {
    let name = first_string(
        &Value::Object(object.clone()),
        &["channelname", "name", "id", "gameid"],
    )?;
    let title = first_string(
        &Value::Object(object.clone()),
        &[
            "title",
            "gamename",
            "description",
            "longname",
            "name",
            "channelname",
        ],
    )
    .unwrap_or_else(|| name.clone());
    Some(Channel {
        name,
        title,
        emulator: first_string(&Value::Object(object.clone()), &["emulator", "emu"]),
        game_id: first_string(&Value::Object(object.clone()), &["gameid"]),
        players: ["clients", "users", "players", "online", "player_count"]
            .iter()
            .find_map(|key| object.get(*key).and_then(value_u64)),
    })
}

struct AuthResult {
    username: String,
    display_name: String,
    cookie: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_channel_results_are_parsed_and_sorted_by_players() {
        let payload = json!({
            "results": {
                "count": 2,
                "results": [
                    {"channelname": "alpha", "gameid": "sfiii3n", "clients": 5},
                    {"channelname": "beta", "gameid": "garou", "clients": 8}
                ]
            }
        });
        let channels = parse_channels(&payload);
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].name, "beta");
        assert_eq!(channels[1].game_id.as_deref(), Some("sfiii3n"));
    }

    #[test]
    fn duplicate_channel_entries_are_removed() {
        let payload = json!({
            "channels": [
                {"channelname": "garou", "emulator": "fbneo"},
                {"channelname": "garou", "emulator": "fbneo"}
            ]
        });
        assert_eq!(parse_channels(&payload).len(), 1);
    }

    #[test]
    fn auth_response_requires_user_and_session_cookie() {
        assert!(auth_result(&json!({"user": {"name": "player"}})).is_none());
        let auth = auth_result(&json!({
            "user": {"name": "player"},
            "cookie": "session-cookie"
        }))
        .unwrap();
        assert_eq!(auth.username, "player");
        assert_eq!(auth.display_name, "player");
    }

    #[test]
    fn service_errors_are_reported_without_hiding_the_server_message() {
        let error = payload_error(&json!({"res": "ERROR", "msg": "bad credentials"}));
        assert_eq!(error.as_deref(), Some("bad credentials"));
    }

    #[test]
    fn incoming_challenge_preserves_server_challenge_id() {
        let Some(LobbyEvent::IncomingChallenge(challenge)) = parse_lobby_event(&json!({
            "req": "challenge",
            "username": "rival",
            "channelname": "sfiii3n",
            "challengeid": 123,
            "ranked": true
        })) else {
            panic!("expected incoming challenge");
        };
        assert_eq!(challenge.opponent, "rival");
        assert_eq!(challenge.challenge_id, json!(123));
        assert!(challenge.ranked);
    }

    #[test]
    fn chat_and_channel_presence_events_match_the_web_client_protocol() {
        let Some(LobbyEvent::ChatMessage {
            channel,
            username,
            text,
        }) = parse_lobby_event(&json!({
            "req": "chat",
            "channelname": "sfiii3n",
            "username": "rival",
            "chat": "gg"
        }))
        else {
            panic!("expected chat event");
        };
        assert_eq!(channel, "sfiii3n");
        assert_eq!(username, "rival");
        assert_eq!(text, "gg");

        let Some(LobbyEvent::ChannelJoined { channel, users }) = parse_lobby_event(&json!({
            "req": "join",
            "channelname": "sfiii3n",
            "users": [{"name": "Rival"}, {"name": "player"}]
        })) else {
            panic!("expected channel join response");
        };
        assert_eq!(channel, "sfiii3n");
        assert_eq!(users, ["player", "Rival"]);

        let Some(LobbyEvent::UserLeft { channel, username }) = parse_lobby_event(&json!({
            "req": "leave",
            "channelname": "sfiii3n",
            "user": {"name": "rival"}
        })) else {
            panic!("expected user leave event");
        };
        assert_eq!(channel, "sfiii3n");
        assert_eq!(username, "rival");
    }

    #[test]
    fn match_start_parsing_does_not_expose_launch_token_in_ui_fields() {
        let Some(LobbyEvent::MatchStarted(start)) = parse_lobby_event(&json!({
            "req": "start",
            "channelname": "sfiii3n",
            "quarkid": "abc-123",
            "playerid": 1,
            "port": "7000",
            "delay": 2,
            "ranked": false,
            "token": "private-token"
        })) else {
            panic!("expected start event");
        };
        assert_eq!(start.game_id, "sfiii3n");
        assert_eq!(start.port, Some(7000));
        assert_eq!(start.delay, Some(2));
        assert_eq!(start.token.as_deref(), Some("private-token"));
        assert_eq!(
            start
                .quark_direct_command(6006, "203.0.113.8:7000".parse().unwrap())
                .as_deref(),
            Ok("quark:direct,sfiii3n,6006,203.0.113.8,7000,1,2,0")
        );
    }
}
