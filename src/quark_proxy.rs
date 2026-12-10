use rand::Rng;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::{lookup_host, UdpSocket};

const MASTER_HOST: &str = "ggpo.fightcade.com";
const MASTER_BIND_PORT: u16 = 6006;
const LOCAL_PROXY_FIRST_PORT: u16 = 7001;
const LOCAL_PROXY_PORT_ATTEMPTS: u16 = 9;
const PEER_WAIT: Duration = Duration::from_secs(8);
const PUNCH_ATTEMPTS: usize = 20;

pub struct DirectRoute {
    pub local_port: u16,
    pub peer: SocketAddr,
}

pub async fn discover_peer(
    quark_id: &str,
    player_id: u8,
    server_port: u16,
) -> Result<DirectRoute, String> {
    if quark_id.is_empty() || quark_id.contains(['/', ',', ' ']) || server_port == 0 {
        return Err("Dados de matchmaking inválidos.".to_owned());
    }

    let server = lookup_host((MASTER_HOST, server_port))
        .await
        .map_err(|error| format!("Falha ao localizar o servidor de netplay: {error}"))?
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| "O servidor de netplay não tem endereço IPv4.".to_owned())?;

    let master_socket = bind_master_socket().await?;
    let local_proxy_socket = bind_local_proxy_socket().await?;
    discover_peer_with_sockets(
        quark_id,
        player_id,
        server,
        master_socket,
        local_proxy_socket,
    )
    .await
}

async fn discover_peer_with_sockets(
    quark_id: &str,
    player_id: u8,
    server: SocketAddr,
    master_socket: UdpSocket,
    local_proxy_socket: UdpSocket,
) -> Result<DirectRoute, String> {
    let local_port = master_socket
        .local_addr()
        .map_err(|error| error.to_string())?
        .port();
    let quark = format!("{quark_id}.{player_id}");
    register(
        &master_socket,
        server,
        &quark,
        local_proxy_socket
            .local_addr()
            .map_err(|e| e.to_string())?
            .port(),
    )
    .await?;
    let mut peer = receive_peer_address(&master_socket, PEER_WAIT).await?;
    punch_peer(&master_socket, &mut peer).await?;

    drop(local_proxy_socket);
    drop(master_socket);
    Ok(DirectRoute { local_port, peer })
}

async fn bind_master_socket() -> Result<UdpSocket, String> {
    match UdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, MASTER_BIND_PORT))).await {
        Ok(socket) => Ok(socket),
        Err(_) => UdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
            .await
            .map_err(|error| format!("Não foi possível abrir a porta UDP local: {error}")),
    }
}

async fn bind_local_proxy_socket() -> Result<UdpSocket, String> {
    for port in LOCAL_PROXY_FIRST_PORT..LOCAL_PROXY_FIRST_PORT + LOCAL_PROXY_PORT_ATTEMPTS {
        if let Ok(socket) = UdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))).await {
            return Ok(socket);
        }
    }
    Err("Não foi possível reservar uma porta UDP local para o proxy.".to_owned())
}

async fn register(
    socket: &UdpSocket,
    server: SocketAddr,
    quark: &str,
    proxy_port: u16,
) -> Result<(), String> {
    let registration = format!("{quark}/{proxy_port}");
    let expected = format!("ok {quark}");
    let mut buffer = [0_u8; 2048];
    for _ in 0..2 {
        socket
            .send_to(registration.as_bytes(), server)
            .await
            .map_err(|error| error.to_string())?;
        let response = tokio::time::timeout(Duration::from_secs(3), socket.recv_from(&mut buffer))
            .await
            .map_err(|_| "O servidor de netplay não confirmou a conexão.".to_owned())?
            .map_err(|error| error.to_string())?;
        if &buffer[..response.0] == expected.as_bytes() {
            socket
                .send_to(b"ok", server)
                .await
                .map_err(|error| error.to_string())?;
            return Ok(());
        }
    }
    Err("O servidor de netplay recusou o registro do jogador.".to_owned())
}

async fn receive_peer_address(socket: &UdpSocket, timeout: Duration) -> Result<SocketAddr, String> {
    let mut buffer = [0_u8; 2048];
    tokio::time::timeout(timeout, async {
        loop {
            let (length, _) = socket
                .recv_from(&mut buffer)
                .await
                .map_err(|error| error.to_string())?;
            if let Some(peer) = parse_peer_address(&buffer[..length]) {
                return Ok(peer);
            }
        }
    })
    .await
    .map_err(|_| "O servidor de netplay não enviou o endereço do oponente.".to_owned())?
}

async fn punch_peer(socket: &UdpSocket, peer: &mut SocketAddr) -> Result<(), String> {
    let token = format!("0.{}", rand::rng().random::<u64>());
    let mut buffer = [0_u8; 2048];

    for _ in 0..PUNCH_ATTEMPTS {
        socket
            .send_to(format!("{token} _").as_bytes(), *peer)
            .await
            .map_err(|error| error.to_string())?;
        match tokio::time::timeout(Duration::from_millis(180), socket.recv_from(&mut buffer)).await
        {
            Ok(Ok((length, sender))) => {
                if sender.ip() != peer.ip() {
                    continue;
                }
                *peer = sender;
                if let Some(remote_token) = parse_punch_response(&buffer[..length], &token) {
                    let acknowledgement = format!("{token} {remote_token} ok");
                    socket
                        .send_to(acknowledgement.as_bytes(), *peer)
                        .await
                        .map_err(|error| error.to_string())?;
                    return Ok(());
                }
            }
            Ok(Err(error)) => return Err(error.to_string()),
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
    Err("Não foi possível estabelecer a conexão UDP com o oponente.".to_owned())
}

fn parse_peer_address(payload: &[u8]) -> Option<SocketAddr> {
    if payload.len() != 6 {
        return None;
    }
    let address = Ipv4Addr::new(payload[0], payload[1], payload[2], payload[3]);
    let port = u16::from_le_bytes([payload[4], payload[5]]);
    (port != 0).then(|| SocketAddr::new(IpAddr::V4(address), port))
}

fn parse_punch_response(payload: &[u8], local_token: &str) -> Option<String> {
    let mut parts = payload.split(|byte| *byte == b' ');
    let remote_token = parts.next()?;
    let acknowledged_token = parts.next()?;
    let suffix = parts.next()?;
    if parts.next().is_some()
        || !remote_token.starts_with(b"0.")
        || acknowledged_token != local_token.as_bytes()
        || suffix != b"ok"
    {
        return None;
    }
    String::from_utf8(remote_token.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_endpoint_uses_big_endian_ipv4_and_little_endian_port() {
        assert_eq!(
            parse_peer_address(&[203, 0, 113, 9, 0x34, 0x12]),
            Some("203.0.113.9:4660".parse().unwrap())
        );
        assert_eq!(parse_peer_address(&[1, 2, 3, 4, 0, 0]), None);
        assert_eq!(parse_peer_address(&[1, 2, 3]), None);
    }

    #[test]
    fn punch_ack_requires_the_local_token_and_protocol_suffix() {
        assert_eq!(
            parse_punch_response(b"0.remote 0.local ok", "0.local"),
            Some("0.remote".to_owned())
        );
        assert_eq!(parse_punch_response(b"0.remote _", "0.local"), None);
        assert_eq!(
            parse_punch_response(b"0.remote 0.other ok", "0.local"),
            None
        );
    }

    #[tokio::test]
    async fn rendezvous_registers_and_completes_the_peer_handshake() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let server_address = server.local_addr().unwrap();
        let peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let peer_address = peer.local_addr().unwrap();
        let peer_bytes = match peer_address {
            SocketAddr::V4(address) => {
                let port = address.port().to_le_bytes();
                [
                    address.ip().octets()[0],
                    address.ip().octets()[1],
                    address.ip().octets()[2],
                    address.ip().octets()[3],
                    port[0],
                    port[1],
                ]
            }
            SocketAddr::V6(_) => unreachable!(),
        };
        let master = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let expected_local_port = master.local_addr().unwrap().port();
        let local_proxy = UdpSocket::bind("127.0.0.1:0").await.unwrap();

        let server_task = tokio::spawn(async move {
            let mut buffer = [0_u8; 128];
            let (length, client) = server.recv_from(&mut buffer).await.unwrap();
            let registration = std::str::from_utf8(&buffer[..length]).unwrap();
            assert!(registration.starts_with("test-quark.1/"));
            server.send_to(b"ok test-quark.1", client).await.unwrap();

            let (length, _) = server.recv_from(&mut buffer).await.unwrap();
            assert_eq!(&buffer[..length], b"ok");
            server.send_to(&peer_bytes, client).await.unwrap();
        });
        let peer_task = tokio::spawn(async move {
            let mut buffer = [0_u8; 128];
            let (length, client) = peer.recv_from(&mut buffer).await.unwrap();
            let request = std::str::from_utf8(&buffer[..length]).unwrap();
            let local_token = request.strip_suffix(" _").unwrap();
            peer.send_to(format!("0.remote {local_token} ok").as_bytes(), client)
                .await
                .unwrap();
        });

        let route = tokio::time::timeout(
            Duration::from_secs(2),
            discover_peer_with_sockets("test-quark", 1, server_address, master, local_proxy),
        )
        .await
        .unwrap()
        .unwrap();
        server_task.await.unwrap();
        peer_task.await.unwrap();
        assert_eq!(route.local_port, expected_local_port);
        assert_eq!(route.peer, peer_address);
    }
}
