mod input_mapping;
mod networking;
mod rendering;
mod wayland;
mod window_management;

use std::sync::Arc;

use anyhow::Result;
use tokio::sync::{mpsc, Mutex};
use tracing::info;

use crate::input_mapping::GestureMapper;
use crate::networking::ws_server::run_ws_listener;
use crate::rendering::engine::run_render_loop;
use crate::wayland::runtime::run_wayland_runtime;
use crate::window_management::actions::ShellAction;
use crate::window_management::state::CompositorState;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("aether_compositor=debug,info")
        .init();

    let state = Arc::new(Mutex::new(CompositorState::new()));
    let mapper = GestureMapper::default();

    let (gesture_tx, mut gesture_rx) = mpsc::channel(128);
    let (system_tx, mut system_rx) = mpsc::unbounded_channel::<ShellAction>();

    let ws_state = Arc::clone(&state);
    let system_state = Arc::clone(&state);
    let render_state = Arc::clone(&state);

    tokio::spawn(async move {
        if let Err(err) = run_ws_listener("127.0.0.1:9001", gesture_tx).await {
            tracing::error!("websocket listener error: {err}");
        }
    });

    let wayland = run_wayland_runtime(system_tx)?;
    std::env::set_var("WAYLAND_DISPLAY", wayland.socket_name());

    tokio::spawn(async move {
        run_render_loop(render_state).await;
    });

    info!(
        ws = "ws://127.0.0.1:9001",
        wayland_display = %wayland.socket_name(),
        "Aether compositor service started"
    );

    loop {
        tokio::select! {
            maybe_event = gesture_rx.recv() => {
                let Some(envelope) = maybe_event else { break; };
                if let Some(action) = mapper.map_event(&envelope.event) {
                    let mut locked = ws_state.lock().await;
                    locked.apply(action, envelope.timestamp);
                }
            }
            maybe_action = system_rx.recv() => {
                let Some(action) = maybe_action else { break; };
                let mut locked = system_state.lock().await;
                locked.apply(action, now_secs());
            }
        }
    }

    Ok(())
}

fn now_secs() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after unix epoch")
        .as_secs_f64()
}
