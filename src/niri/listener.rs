use niri_ipc::{socket::Socket, Request, Response};
use std::sync::mpsc::Sender;
use tracing::{error, info, warn};

use crate::AnyEvent;

pub(crate) fn start_listener(tx: Sender<AnyEvent>) {
    std::thread::spawn(move || {
        let mut delay = std::time::Duration::from_millis(500);
        loop {
            let stream = (|| -> Result<_, String> {
                let mut socket =
                    Socket::connect().map_err(|e| format!("failed to connect: {e}"))?;
                let reply = socket
                    .send(Request::EventStream)
                    .map_err(|e| format!("failed to request EventStream: {e}"))?;
                match reply {
                    Ok(Response::Handled) => Ok(socket),
                    Ok(other) => Err(format!("unexpected reply: {other:?}")),
                    Err(e) => Err(format!("niri error: {e}")),
                }
            })();

            let event_socket = match stream {
                Ok(s) => {
                    info!("niri event stream started");
                    delay = std::time::Duration::from_millis(500);
                    s
                }
                Err(e) => {
                    warn!(
                        "niri event stream connect failed ({e}), retrying in {}ms",
                        delay.as_millis()
                    );
                    std::thread::sleep(delay);
                    delay = (delay * 2).min(std::time::Duration::from_secs(30));
                    continue;
                }
            };

            let mut read_event = event_socket.read_events();
            loop {
                match read_event() {
                    Ok(event) => {
                        if let Err(e) = tx.send(AnyEvent::Niri(event)) {
                            error!("failed to send niri event, wont handle: {e:?}");
                        }
                    }
                    Err(e) => {
                        warn!("niri event stream lost ({e}), reconnecting");
                        break;
                    }
                }
            }
        }
    });
}
