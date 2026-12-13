// SPDX-License-Identifier: MIT-0

use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket as StdUdpSocket};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use tokio::time::MissedTickBehavior;

use crate::util::server_string;
use crate::Config;

const MCAST_ADDR: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const SSDP_PORT: u16 = 1900;
const MAX_AGE: u32 = 1800;

fn targets(cfg: &Config) -> Vec<(String, String)> {
    let uuid = format!("uuid:{}", cfg.uuid);
    vec![
        (
            "upnp:rootdevice".to_string(),
            format!("{uuid}::upnp:rootdevice"),
        ),
        (uuid.clone(), uuid.clone()),
        (
            "urn:schemas-upnp-org:device:MediaServer:1".to_string(),
            format!("{uuid}::urn:schemas-upnp-org:device:MediaServer:1"),
        ),
        (
            "urn:schemas-upnp-org:service:ContentDirectory:1".to_string(),
            format!("{uuid}::urn:schemas-upnp-org:service:ContentDirectory:1"),
        ),
        (
            "urn:schemas-upnp-org:service:ConnectionManager:1".to_string(),
            format!("{uuid}::urn:schemas-upnp-org:service:ConnectionManager:1"),
        ),
    ]
}

fn make_socket(cfg: &Config) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(unix)]
    socket.set_reuse_port(true)?;
    socket.bind(&SocketAddr::from(([0, 0, 0, 0], SSDP_PORT)).into())?;
    socket.set_multicast_loop_v4(true)?;
    socket.set_multicast_ttl_v4(2)?;

    // Prefer the interface used by the default route. On multi-homed machines
    // (VPNs, virtual adapters) letting the OS pick can send multicasts out of
    // the wrong interface.
    let interface = cfg.iface.unwrap_or(Ipv4Addr::UNSPECIFIED);
    if let Some(iface) = cfg.iface {
        if let Err(err) = socket.set_multicast_if_v4(&iface) {
            eprintln!("ssdp: warning: could not select interface {iface}: {err}");
        }
    }
    if let Err(err) = socket.join_multicast_v4(&MCAST_ADDR, &interface) {
        if interface == Ipv4Addr::UNSPECIFIED {
            eprintln!("ssdp: warning: could not join multicast group: {err}");
        } else if let Err(fallback_err) =
            socket.join_multicast_v4(&MCAST_ADDR, &Ipv4Addr::UNSPECIFIED)
        {
            eprintln!(
                "ssdp: warning: could not join multicast group on {interface} ({err}) \
                 or the default interface ({fallback_err})"
            );
        }
    }

    socket.set_nonblocking(true)?;
    let std_socket: StdUdpSocket = socket.into();
    UdpSocket::from_std(std_socket)
}

fn header_value(message: &str, name: &str) -> Option<String> {
    message.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.trim().eq_ignore_ascii_case(name) {
            Some(value.trim().to_string())
        } else {
            None
        }
    })
}

fn notify_message(cfg: &Config, nt: &str, usn: &str, nts: &str) -> String {
    format!(
        "NOTIFY * HTTP/1.1\r\n\
         HOST: {MCAST_ADDR}:{SSDP_PORT}\r\n\
         CACHE-CONTROL: max-age={MAX_AGE}\r\n\
         LOCATION: {}\r\n\
         NT: {nt}\r\n\
         NTS: {nts}\r\n\
         SERVER: {}\r\n\
         USN: {usn}\r\n\
         BOOTID.UPNP.ORG: 1\r\n\
         CONFIGID.UPNP.ORG: 1\r\n\
         \r\n",
        cfg.location(),
        server_string()
    )
}

async fn send_notifies(socket: &UdpSocket, cfg: &Config, nts: &str) {
    let destination = SocketAddr::from((MCAST_ADDR, SSDP_PORT));
    for (nt, usn) in targets(cfg) {
        let message = notify_message(cfg, &nt, &usn, nts);
        let _ = socket.send_to(message.as_bytes(), destination).await;
    }
}

fn search_response(cfg: &Config, st: &str, usn: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\n\
         CACHE-CONTROL: max-age={MAX_AGE}\r\n\
         DATE: {}\r\n\
         EXT:\r\n\
         LOCATION: {}\r\n\
         SERVER: {}\r\n\
         ST: {st}\r\n\
         USN: {usn}\r\n\
         BOOTID.UPNP.ORG: 1\r\n\
         CONFIGID.UPNP.ORG: 1\r\n\
         \r\n",
        httpdate::fmt_http_date(SystemTime::now()),
        cfg.location(),
        server_string()
    )
}

async fn handle_search(socket: &UdpSocket, cfg: &Config, message: &str, source: SocketAddr) {
    let st = header_value(message, "st").unwrap_or_else(|| "*".to_string());
    let all = st.eq_ignore_ascii_case("ssdp:all");
    for (nt, usn) in targets(cfg) {
        if all || nt.eq_ignore_ascii_case(&st) {
            let response = search_response(cfg, &nt, &usn);
            let _ = socket.send_to(response.as_bytes(), source).await;
        }
    }
}

pub async fn run(cfg: Arc<Config>) {
    if let Err(err) = run_inner(cfg).await {
        eprintln!("ssdp: disabled: {err}");
    }
}

async fn run_inner(cfg: Arc<Config>) -> io::Result<()> {
    let socket = make_socket(&cfg)?;

    // A couple of unsolicited announcements make the server appear quickly.
    for _ in 0..2 {
        send_notifies(&socket, &cfg, "ssdp:alive").await;
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    let mut interval = tokio::time::interval(Duration::from_secs((MAX_AGE / 2) as u64));
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    interval.tick().await; // consume the immediate first tick

    let mut buf = vec![0u8; 4096];
    loop {
        tokio::select! {
            received = socket.recv_from(&mut buf) => {
                let Ok((len, source)) = received else { continue };
                let message = String::from_utf8_lossy(&buf[..len]);
                if message.to_ascii_uppercase().starts_with("M-SEARCH") {
                    handle_search(&socket, &cfg, &message, source).await;
                }
            }
            _ = interval.tick() => {
                send_notifies(&socket, &cfg, "ssdp:alive").await;
            }
        }
    }
}

/// Best-effort ssdp:byebye so clients drop us promptly on Ctrl+C.
pub fn send_byebye(cfg: &Config) {
    let Ok(socket) = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)) else {
        return;
    };
    if socket
        .bind(&SocketAddr::from(([0, 0, 0, 0], 0)).into())
        .is_err()
    {
        return;
    }
    let _ = socket.set_multicast_ttl_v4(2);
    if let Some(iface) = cfg.iface {
        let _ = socket.set_multicast_if_v4(&iface);
    }
    let socket: StdUdpSocket = socket.into();
    let destination = SocketAddr::from((MCAST_ADDR, SSDP_PORT));
    for (nt, usn) in targets(cfg) {
        let message = format!(
            "NOTIFY * HTTP/1.1\r\n\
             HOST: {MCAST_ADDR}:{SSDP_PORT}\r\n\
             NT: {nt}\r\n\
             NTS: ssdp:byebye\r\n\
             USN: {usn}\r\n\
             BOOTID.UPNP.ORG: 1\r\n\
             CONFIGID.UPNP.ORG: 1\r\n\
             \r\n"
        );
        let _ = socket.send_to(message.as_bytes(), destination);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headers_case_insensitively() {
        let message = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nST: ssdp:all\r\nMAN: \"ssdp:discover\"\r\n\r\n";
        assert_eq!(header_value(message, "st").as_deref(), Some("ssdp:all"));
        assert_eq!(
            header_value(message, "host").as_deref(),
            Some("239.255.255.250:1900")
        );
        assert_eq!(header_value(message, "missing"), None);
    }
}
