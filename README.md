# AetherOS

Open-source spatial Linux shell: a Wayland compositor that renders traditional windows as floating 3D panels with gesture-driven interaction.

## Scope

AetherOS is **not** a Linux distribution. It is:

- Wayland compositor + spatial shell
- Gesture input integration over WebSocket
- Modular architecture for future OpenXR support

## Repository Layout

- `docs/architecture.md`: system architecture and module boundaries
- `docs/protocol-v1.md`: stable gesture protocol specification
- `docs/roadmap.md`: milestone execution plan and definitions of done
- `protocol/gesture-event-v1.schema.json`: JSON schema for protocol validation
- `crates/aether-protocol`: typed protocol definitions and parsing helpers
- `crates/aether-compositor`: spatial compositor service (wayland runtime + networking + mapping + state + render loop)
- `crates/aether-macos-vision`: macOS-side gesture stream service (simulated/camera tracker abstraction)

## Quick Start

### 1) Build

```bash
cargo build
```

### 2) Run compositor service

```bash
cargo run -p aether-compositor
```

This starts:

- WebSocket listener on `127.0.0.1:9001`
- Real Wayland server runtime with globals:
  - `wl_compositor`
  - `wl_shm`
  - `wl_output`
  - `wl_seat`
  - `xdg_wm_base`
- Internal action pipeline (`networking -> input_mapping -> window_management -> rendering`)
- Spatial window model with easing and snap logic

On startup, logs include the generated `WAYLAND_DISPLAY` name (for example `aether-0`).

### 3) Run a gesture stream source

```bash
# default simulated tracker
cargo run -p aether-macos-vision -- --tracker=simulated --mode=headless

# debug overlay output
cargo run -p aether-macos-vision -- --tracker=simulated --mode=overlay --fps=30

# macOS-only camera hook mode (backend placeholder)
cargo run -p aether-macos-vision -- --tracker=camera --mode=overlay
```

## Current Status

- Protocol v1 typed and validated (`aether-protocol`)
- Gesture ingress + typed event mapping complete
- Spatial window state with focused-scale boost, drag, snap targets, and cubic-out animation complete
- Real Wayland lifecycle ingress implemented for `xdg-shell`
- `wl_shm` pool/buffer flow wired:
  - `wl_shm_pool.create_buffer`
  - `wl_surface.attach`
  - `wl_surface.commit`
  - buffer bytes and metadata propagated into spatial window state, with revision-tracked texture-cache sync in rendering

Rendering status:
- GPU textured-quad composition is implemented with `wgpu`.
- Native on-screen presentation is implemented through a `winit` window + `wgpu` swapchain in the preview binary.
- macOS note: `winit` requires the EventLoop on the main thread; `aether-preview` runs the window loop on main thread and background services on Tokio threads.

Runtime note:
- Wayland runtime requires a valid `XDG_RUNTIME_DIR`.

## Preview Binary (Main-Thread macOS Path)

```bash
cargo run -p aether-compositor --features preview-window --bin aether-preview
```

This path keeps compositor core services platform-neutral while enabling macOS-compatible on-screen preview.

```mermaid
flowchart LR
    A["Main Thread (winit EventLoop)"] --> B["PreviewApp"]
    B --> C["SwapchainRenderer (wgpu Surface)"]
    D["Background Runtime (Tokio thread)"] --> E["WS Listener + Wayland Runtime + Mapping"]
    E --> F["CompositorState snapshots"]
    F -->|bg -> main mpsc| B
    B -->|main -> bg command channel| D
```
