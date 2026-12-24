//! `ServerListener`: one dual-stack TCP socket on the port, accepting loopback and Tailscale addresses only.

use std::net::{Ipv6Addr, SocketAddr, TcpListener};
use std::sync::Arc;
use std::thread;

use socket2::{Domain, Protocol, Socket, Type};

use super::{Server, session};
use crate::log;

pub fn listen(server: Arc<Server>) -> std::io::Result<()> {
    let socket = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
    socket.set_only_v6(false)?;
    socket.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, server.port())).into())?;
    socket.listen(16)?;
    let listener: TcpListener = socket.into();
    log!("listening on port {}", server.port());
    thread::Builder::new().name("listener".into()).spawn(move || {
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(stream) => stream,
                Err(error) => {
                    log!("accept failed: {error}");
                    continue;
                }
            };
            let Ok(peer) = stream.peer_addr() else { continue };
            if !dm_core::address::is_allowed(peer.ip()) {
                log!("refused {peer}: not a loopback or Tailscale address");
                continue;
            }
            let server = server.clone();
            let _ = thread::Builder::new()
                .name(format!("session {peer}"))
                .spawn(move || session::run(server, stream, peer));
        }
    })?;
    Ok(())
}
