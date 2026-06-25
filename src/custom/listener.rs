use std::{
    io::{BufRead, BufReader},
    os::unix::net::{UnixListener, UnixStream},
    sync::mpsc::Sender,
};

use tracing::{error, info, warn};

use crate::{
    custom::{get_socket_path, CustomEvent},
    AnyEvent,
};

pub(crate) fn start_listener(tx: Sender<AnyEvent>) {
    let path = get_socket_path();

    let _ = std::fs::remove_file(&path);

    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            error!("failed to bind custom IPC socket at {path:?}: {e}");
            return;
        }
    };

    info!("custom IPC socket listening at {path:?}");

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(stream) => handle_connection(stream, &tx),
                Err(e) => {
                    error!("accept error on custom socket: {e}");
                    break;
                }
            }
        }
    });
}

fn handle_connection(stream: UnixStream, tx: &Sender<AnyEvent>) {
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        match line {
            Ok(l) => {
                let l = l.trim().to_string();
                if l.is_empty() {
                    continue;
                }
                match serde_json::from_str::<CustomEvent>(&l) {
                    Ok(ev) => {
                        if tx.send(AnyEvent::Custom(ev)).is_err() {
                            warn!("event channel closed, dropping custom event");
                        }
                    }
                    Err(e) => warn!("received unknown custom event: {e}"),
                }
            }
            Err(e) => {
                error!("read error on custom socket connection: {e}");
                break;
            }
        }
    }
}
