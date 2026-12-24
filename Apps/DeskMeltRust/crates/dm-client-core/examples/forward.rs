//! A TCP forwarder for testing reconnection: `forward <listen port> <target host:port> <flag file>`.
//!
//! It copies bytes both ways between each client and the target. While the flag file exists, every connection is cut and
//! new ones are closed at once, as if the server had gone away; delete the file and connections work again.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

fn copy(mut from: TcpStream, mut to: TcpStream) {
    let mut buffer = vec![0u8; 64 * 1024];
    while let Ok(count) = from.read(&mut buffer) {
        if count == 0 || to.write_all(&buffer[..count]).is_err() {
            break;
        }
    }
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.len() != 4 {
        eprintln!("usage: forward <listen port> <target host:port> <flag file>");
        std::process::exit(2);
    }
    let listener = TcpListener::bind(("127.0.0.1", arguments[1].parse().expect("port"))).expect("bind");
    let target = arguments[2].clone();
    let flag = PathBuf::from(&arguments[3]);
    let open: Arc<Mutex<Vec<TcpStream>>> = Arc::default();
    {
        let (open, flag) = (open.clone(), flag.clone());
        thread::spawn(move || {
            loop {
                if flag.exists() {
                    for stream in open.lock().unwrap().drain(..) {
                        let _ = stream.shutdown(Shutdown::Both);
                    }
                }
                thread::sleep(Duration::from_millis(100));
            }
        });
    }
    for incoming in listener.incoming().flatten() {
        if flag.exists() {
            let _ = incoming.shutdown(Shutdown::Both);
            continue;
        }
        let Ok(outgoing) = TcpStream::connect(&target) else {
            let _ = incoming.shutdown(Shutdown::Both);
            continue;
        };
        let _ = incoming.set_nodelay(true);
        let _ = outgoing.set_nodelay(true);
        let mut tracked = open.lock().unwrap();
        tracked.push(incoming.try_clone().expect("clone"));
        tracked.push(outgoing.try_clone().expect("clone"));
        drop(tracked);
        let (a, b) = (incoming.try_clone().expect("clone"), outgoing.try_clone().expect("clone"));
        thread::spawn(move || copy(a, b));
        thread::spawn(move || copy(outgoing, incoming));
    }
}
