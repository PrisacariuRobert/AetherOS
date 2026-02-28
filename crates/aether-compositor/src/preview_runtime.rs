use std::sync::mpsc::{self, Receiver};
use std::thread;

use anyhow::{anyhow, Result};
use tokio::runtime::Builder;
use tokio::sync::mpsc as tokio_mpsc;
use tokio::time::{interval, Duration};
use tracing::{error, info, warn};

use crate::input_mapping::GestureMapper;
use crate::networking::ws_server::run_ws_listener;
use crate::wayland::runtime::run_wayland_runtime;
use crate::window_management::state::CompositorState;

#[derive(Debug, Clone)]
pub enum PreviewEvent {
    Snapshot(CompositorState),
    ServiceInfo(String),
}

#[derive(Debug, Clone)]
pub enum PreviewCommand {
    Shutdown,
}

pub struct AppRuntime {
    event_rx: Receiver<PreviewEvent>,
    cmd_tx: tokio_mpsc::UnboundedSender<PreviewCommand>,
    join: Option<thread::JoinHandle<()>>,
}

impl AppRuntime {
    pub fn start(ws_bind: &str) -> Result<Self> {
        let (event_tx, event_rx) = mpsc::channel::<PreviewEvent>();
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<PreviewCommand>();
        let ws_bind = ws_bind.to_string();

        let join = thread::Builder::new()
            .name("aether-preview-runtime".to_string())
            .spawn(move || {
                let rt = match Builder::new_multi_thread().enable_all().build() {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = event_tx.send(PreviewEvent::ServiceInfo(format!(
                            "tokio runtime init failed: {err}"
                        )));
                        return;
                    }
                };

                rt.block_on(async move {
                    let mapper = GestureMapper::default();
                    let mut state = CompositorState::new();

                    let (gesture_tx, mut gesture_rx) = tokio_mpsc::channel(128);
                    let (system_tx, mut system_rx) = tokio_mpsc::unbounded_channel();

                    let ws_bind_for_listener = ws_bind.clone();
                    tokio::spawn(async move {
                        if let Err(err) = run_ws_listener(&ws_bind_for_listener, gesture_tx).await {
                            error!("preview websocket listener error: {err}");
                        }
                    });

                    match run_wayland_runtime(system_tx) {
                        Ok(wayland) => {
                            std::env::set_var("WAYLAND_DISPLAY", wayland.socket_name());
                            let _ = event_tx.send(PreviewEvent::ServiceInfo(format!(
                                "wayland_display={} ws=ws://{}",
                                wayland.socket_name(), ws_bind
                            )));
                            info!(
                                wayland_display = %wayland.socket_name(),
                                ws = %format!("ws://{ws_bind}"),
                                "preview runtime started"
                            );
                        }
                        Err(err) => {
                            let _ = event_tx.send(PreviewEvent::ServiceInfo(format!(
                                "wayland runtime failed: {err}"
                            )));
                            warn!("wayland runtime failed: {err}");
                        }
                    }

                    let mut tick = interval(Duration::from_millis(16));

                    loop {
                        tokio::select! {
                            _ = tick.tick() => {
                                state.tick_animation(0.016);
                                if event_tx.send(PreviewEvent::Snapshot(state.clone())).is_err() {
                                    break;
                                }
                            }
                            maybe_event = gesture_rx.recv() => {
                                let Some(envelope) = maybe_event else { break; };
                                if let Some(action) = mapper.map_event(&envelope.event) {
                                    state.apply(action, envelope.timestamp);
                                }
                            }
                            maybe_action = system_rx.recv() => {
                                let Some(action) = maybe_action else { break; };
                                state.apply(action, now_secs());
                            }
                            maybe_cmd = cmd_rx.recv() => {
                                match maybe_cmd {
                                    Some(PreviewCommand::Shutdown) | None => break,
                                }
                            }
                        }
                    }
                });
            })
            .map_err(|err| anyhow!("failed to spawn preview runtime thread: {err}"))?;

        Ok(Self {
            event_rx,
            cmd_tx,
            join: Some(join),
        })
    }

    pub fn try_recv(&self) -> Option<PreviewEvent> {
        self.event_rx.try_recv().ok()
    }

    pub fn shutdown(&self) {
        let _ = self.cmd_tx.send(PreviewCommand::Shutdown);
    }
}

impl Drop for AppRuntime {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(PreviewCommand::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn now_secs() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after unix epoch")
        .as_secs_f64()
}
