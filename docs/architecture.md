# AetherOS Architecture

## Components

1. Vision Input Service (macOS)
- Captures camera frames (planned backend) or emits simulated tracker samples
- Runs hand tracking + gesture detection (planned)
- Streams gesture events over WebSocket

2. Spatial Compositor (Linux)
- Owns Wayland compositor lifecycle runtime
- Maintains spatial window model
- Renders surfaces into spatial scene
- Applies gesture mapping to shell/window actions

3. Protocol Layer
- Typed JSON event contract
- Versioned and documented
- Timestamped events for smoothing and latency measurement

## Module Boundaries (Compositor)

- `networking`: WebSocket ingress and decoding boundary
- `input_mapping`: gesture-to-action translation
- `window_management`: window lifecycle, focus, snapping, transforms, buffer payload metadata
- `rendering`: scene graph + render loop integration + `wgpu` textured-quad pass + native swapchain presenter
- `wayland`: Wayland lifecycle ingress boundary

Rules:
- No gesture mapping in `networking`
- No business logic in render loop
- Rendering consumes state snapshots, does not mutate high-level policy

## Runtime Data Flow

1. WebSocket frame received (`networking`)
2. JSON parsed into `GestureEnvelope` (`aether-protocol`)
3. Envelope translated into `ShellAction` (`input_mapping`)
4. Action applied to compositor state (`window_management`)
5. Renderer draws latest state snapshot (`rendering`)

Wayland lifecycle flow:
1. Client binds globals (`wl_compositor`, `wl_shm`, `wl_output`, `wl_seat`, `xdg_wm_base`)
2. `xdg` role assignment and `wl_surface` requests are handled in `wayland`
3. `wl_shm_pool`/`wl_buffer` payload metadata is tracked
4. Commit events are translated into `ShellAction::Wayland*`
5. Window state is updated in `window_management`

## Spatial Window State Model

Each window tracks:
- Current transform (`x`, `y`, `z`, `scale`, `rotation`)
- Target transform
- Focus state
- Last snap target
- Latest attached client buffer payload + metadata (`width`, `height`, `stride`, `format`, pixel bytes)

Animation policy:
- Max transition duration target: 250ms
- Cubic-out easing
- Focused window boost: `1.03x`

Snap policy:
- Center
- Left third
- Right third
- Dock alignment
- Threshold configurable in compositor state

## Target Platform Strategy

- Dev: ARM64 Linux VM
- Future: native Linux hardware
- Future extension: OpenXR backend
