use std::collections::HashMap;
use std::sync::Arc;

use tracing::debug;

use crate::window_management::actions::ShellAction;

#[derive(Debug, Clone)]
pub struct CursorState {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub confidence: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Transform3D {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub scale: f32,
    pub rotation: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapTarget {
    None,
    Center,
    LeftThird,
    RightThird,
    Dock,
}

#[derive(Debug, Clone)]
pub struct BufferInfo {
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub format: String,
    pub pixels: Arc<Vec<u8>>,
    pub revision: u64,
}

#[derive(Debug, Clone)]
pub struct SpatialWindow {
    pub surface_id: u64,
    pub app_id: Option<String>,
    pub transform: Transform3D,
    pub target: Transform3D,
    pub focused: bool,
    pub last_snap: SnapTarget,
    pub latest_buffer: Option<BufferInfo>,
}

#[derive(Debug, Clone)]
pub struct SnapConfig {
    pub threshold: f32,
    pub dock_y: f32,
}

#[derive(Debug, Clone)]
pub struct CompositorState {
    pub cursor: CursorState,
    pub windows: HashMap<u64, SpatialWindow>,
    pub focused_surface_id: Option<u64>,
    pub dragging: bool,
    pub on_home: bool,
    pub last_input_ts: f64,
    pub snap: SnapConfig,
}

impl CompositorState {
    pub fn new() -> Self {
        let mut windows = HashMap::new();
        windows.insert(
            1,
            SpatialWindow {
                surface_id: 1,
                app_id: Some("demo.terminal".to_string()),
                transform: Transform3D {
                    x: 0.5,
                    y: 0.5,
                    z: 1.0,
                    scale: 1.0,
                    rotation: 0.0,
                },
                target: Transform3D {
                    x: 0.5,
                    y: 0.5,
                    z: 1.0,
                    scale: 1.0,
                    rotation: 0.0,
                },
                focused: true,
                last_snap: SnapTarget::Center,
                latest_buffer: None,
            },
        );

        Self {
            cursor: CursorState {
                x: 0.5,
                y: 0.5,
                z: 1.0,
                confidence: 0.0,
            },
            windows,
            focused_surface_id: Some(1),
            dragging: false,
            on_home: false,
            last_input_ts: 0.0,
            snap: SnapConfig {
                threshold: 0.08,
                dock_y: 0.88,
            },
        }
    }

    pub fn apply(&mut self, action: ShellAction, timestamp: f64) {
        self.last_input_ts = timestamp;

        match action {
            ShellAction::UpdateCursor {
                x,
                y,
                z,
                confidence,
            } => {
                self.cursor = CursorState {
                    x,
                    y,
                    z,
                    confidence,
                };

                if self.dragging {
                    if let Some(window) = self.focused_window_mut() {
                        window.target.x = x;
                        window.target.y = y;
                        window.target.z = z.max(0.4);
                    }
                }
            }
            ShellAction::MouseDown { hand } => {
                debug!(?hand, "mouse down mapped from pinch");
                self.dragging = true;
                self.on_home = false;
                self.focus_nearest_window();
            }
            ShellAction::MouseUp { hand } => {
                debug!(?hand, "mouse up mapped from pinch release");
                self.dragging = false;
                self.snap_focused_window();
            }
            ShellAction::ScaleFocusedWindow { delta } => {
                if let Some(window) = self.focused_window_mut() {
                    let scaled = window.target.scale * delta;
                    window.target.scale = scaled.clamp(0.7, 1.8);
                }
            }
            ShellAction::GoHome => {
                self.on_home = true;
            }
            ShellAction::WaylandWindowMapped { surface_id, app_id } => {
                let base_x = 0.35 + (self.windows.len() as f32 * 0.12).fract();
                self.windows.insert(
                    surface_id,
                    SpatialWindow {
                        surface_id,
                        app_id,
                        transform: Transform3D {
                            x: base_x,
                            y: 0.45,
                            z: 1.0,
                            scale: 1.0,
                            rotation: 0.0,
                        },
                        target: Transform3D {
                            x: base_x,
                            y: 0.45,
                            z: 1.0,
                            scale: 1.0,
                            rotation: 0.0,
                        },
                        focused: false,
                        last_snap: SnapTarget::None,
                        latest_buffer: None,
                    },
                );
                self.focused_surface_id = Some(surface_id);
                self.update_focus_flags();
            }
            ShellAction::WaylandWindowUnmapped { surface_id } => {
                self.windows.remove(&surface_id);
                if self.focused_surface_id == Some(surface_id) {
                    self.focused_surface_id = self.windows.keys().next().copied();
                }
                self.update_focus_flags();
            }
            ShellAction::WaylandWindowCommit { surface_id } => {
                debug!(surface_id, "wayland commit observed");
            }
            ShellAction::WaylandWindowBuffer {
                surface_id,
                width,
                height,
                stride,
                format,
                pixels,
            } => {
                if let Some(window) = self.windows.get_mut(&surface_id) {
                    let next_revision = window
                        .latest_buffer
                        .as_ref()
                        .map(|b| b.revision + 1)
                        .unwrap_or(1);
                    window.latest_buffer = Some(BufferInfo {
                        width,
                        height,
                        stride,
                        format,
                        pixels,
                        revision: next_revision,
                    });
                }
            }
        }
    }

    pub fn tick_animation(&mut self, dt_secs: f32) {
        let stiffness = (dt_secs / 0.25).clamp(0.0, 1.0);
        let alpha = cubic_out(stiffness);

        for window in self.windows.values_mut() {
            window.transform.x = lerp(window.transform.x, window.target.x, alpha);
            window.transform.y = lerp(window.transform.y, window.target.y, alpha);
            window.transform.z = lerp(window.transform.z, window.target.z, alpha);
            window.transform.scale = lerp(window.transform.scale, window.target.scale, alpha);
            window.transform.rotation =
                lerp(window.transform.rotation, window.target.rotation, alpha);

            let focus_boost = if window.focused { 1.03 } else { 1.0 };
            window.transform.scale = lerp(
                window.transform.scale,
                window.target.scale * focus_boost,
                alpha,
            );
        }
    }

    fn focused_window_mut(&mut self) -> Option<&mut SpatialWindow> {
        let id = self.focused_surface_id?;
        self.windows.get_mut(&id)
    }

    fn focus_nearest_window(&mut self) {
        let mut best: Option<(u64, f32)> = None;
        for (id, window) in &self.windows {
            let dx = window.transform.x - self.cursor.x;
            let dy = window.transform.y - self.cursor.y;
            let dist2 = dx * dx + dy * dy;
            match best {
                Some((_, best_dist2)) if dist2 >= best_dist2 => {}
                _ => best = Some((*id, dist2)),
            }
        }

        if let Some((id, _)) = best {
            self.focused_surface_id = Some(id);
            self.update_focus_flags();
        }
    }

    fn update_focus_flags(&mut self) {
        for (id, window) in &mut self.windows {
            window.focused = Some(*id) == self.focused_surface_id;
        }
    }

    fn snap_focused_window(&mut self) {
        let threshold = self.snap.threshold;
        let dock_y = self.snap.dock_y;

        if let Some(window) = self.focused_window_mut() {
            if (window.target.x - 0.5).abs() < threshold {
                window.target.x = 0.5;
                window.target.y = 0.5;
                window.last_snap = SnapTarget::Center;
                return;
            }

            if window.target.x < 0.33 + threshold {
                window.target.x = 1.0 / 6.0;
                window.last_snap = SnapTarget::LeftThird;
                return;
            }

            if window.target.x > 0.66 - threshold {
                window.target.x = 5.0 / 6.0;
                window.last_snap = SnapTarget::RightThird;
                return;
            }

            if window.target.y > dock_y {
                window.target.y = dock_y;
                window.last_snap = SnapTarget::Dock;
                return;
            }

            window.last_snap = SnapTarget::None;
        }
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn cubic_out(t: f32) -> f32 {
    let inv = 1.0 - t;
    1.0 - inv * inv * inv
}
