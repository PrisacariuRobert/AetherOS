use std::sync::Arc;

use aether_protocol::Hand;

#[derive(Debug, Clone)]
pub enum ShellAction {
    UpdateCursor {
        x: f32,
        y: f32,
        z: f32,
        confidence: f32,
    },
    MouseDown {
        hand: Hand,
    },
    MouseUp {
        hand: Hand,
    },
    ScaleFocusedWindow {
        delta: f32,
    },
    GoHome,
    WaylandWindowMapped {
        surface_id: u64,
        app_id: Option<String>,
    },
    WaylandWindowUnmapped {
        surface_id: u64,
    },
    WaylandWindowCommit {
        surface_id: u64,
    },
    WaylandWindowBuffer {
        surface_id: u64,
        width: i32,
        height: i32,
        stride: i32,
        format: String,
        pixels: Arc<Vec<u8>>,
    },
}
