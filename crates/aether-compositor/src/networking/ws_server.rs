use anyhow::Result;
use futures_util::StreamExt;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::accept_async;
use tracing::{debug, warn};

use aether_protocol::{parse_event, GestureEnvelope};

pub async fn run_ws_listener(bind_addr: &str, tx: mpsc::Sender<GestureEnvelope>) -> Result<()> {
    let listener = TcpListener::bind(bind_addr).await?;

    loop {
        let (stream, addr) = listener.accept().await?;
        let tx_clone = tx.clone();

        tokio::spawn(async move {
            let ws_stream = match accept_async(stream).await {
                Ok(ws) => ws,
                Err(err) => {
                    warn!("websocket handshake failed from {addr}: {err}");
                    return;
                }
            };

            debug!("client connected: {addr}");
            let (_, mut read) = ws_stream.split();

            while let Some(frame) = read.next().await {
                let frame = match frame {
                    Ok(value) => value,
                    Err(err) => {
                        warn!("websocket read error from {addr}: {err}");
                        break;
                    }
                };

                if !frame.is_text() {
                    continue;
                }

                let text = match frame.to_text() {
                    Ok(v) => v,
                    Err(err) => {
                        warn!("invalid utf8 frame from {addr}: {err}");
                        continue;
                    }
                };

                match parse_event(text) {
                    Ok(event) => {
                        if tx_clone.send(event).await.is_err() {
                            warn!("gesture channel closed; dropping connection {addr}");
                            break;
                        }
                    }
                    Err(err) => {
                        warn!("protocol decode error from {addr}: {err}");
                    }
                }
            }

            debug!("client disconnected: {addr}");
        });
    }
}
