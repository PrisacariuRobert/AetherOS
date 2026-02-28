use std::sync::Arc;
use std::sync::Mutex as StdMutex;

use tokio::sync::Mutex;
use tokio::time::{interval, Duration};
use tracing::{debug, warn};

use crate::rendering::swapchain_presenter::spawn_window_presenter;
use crate::rendering::texture_cache::TextureCache;
use crate::window_management::state::CompositorState;

pub async fn run_render_loop(state: Arc<Mutex<CompositorState>>) {
    let mut ticker = interval(Duration::from_millis(16));
    let mut textures = TextureCache::default();
    let preview_state = Arc::new(StdMutex::new(None));
    spawn_window_presenter(Arc::clone(&preview_state));

    loop {
        ticker.tick().await;

        let snapshot = {
            let mut locked = state.lock().await;
            locked.tick_animation(0.016);
            locked.clone()
        };

        let uploaded_this_tick = textures.sync_from_state(&snapshot);
        if let Ok(mut guard) = preview_state.lock() {
            *guard = Some(snapshot.clone());
        } else {
            warn!("preview state lock poisoned");
        }

        let focused = snapshot.focused_surface_id;
        let focused_window = focused.and_then(|id| snapshot.windows.get(&id));
        let focused_transform = focused_window.map(|w| w.transform);
        let focused_buffer = focused_window.and_then(|w| w.latest_buffer.as_ref());
        let focused_texture = focused.and_then(|id| textures.entry(id));

        debug!(
            x = snapshot.cursor.x,
            y = snapshot.cursor.y,
            z = snapshot.cursor.z,
            confidence = snapshot.cursor.confidence,
            focused = ?focused,
            focused_x = focused_transform.map(|t| t.x),
            focused_y = focused_transform.map(|t| t.y),
            focused_scale = focused_transform.map(|t| t.scale),
            focused_buf_w = focused_buffer.map(|b| b.width),
            focused_buf_h = focused_buffer.map(|b| b.height),
            focused_buf_stride = focused_buffer.map(|b| b.stride),
            focused_buf_format = focused_buffer.map(|b| b.format.as_str()),
            focused_tex_rev = focused_texture.map(|t| t.revision),
            focused_tex_bytes = focused_texture.map(|t| t.pixels.len()),
            focused_tex_w = focused_texture.map(|t| t.width),
            focused_tex_h = focused_texture.map(|t| t.height),
            focused_tex_stride = focused_texture.map(|t| t.stride),
            focused_tex_format = focused_texture.map(|t| t.format.as_str()),
            uploaded_this_tick,
            total_uploads = textures.total_uploads(),
            windows = snapshot.windows.len(),
            focused_surface_id = focused_window.map(|w| w.surface_id),
            focused_app_id = focused_window.and_then(|w| w.app_id.as_deref()),
            "render tick"
        );
    }
}
