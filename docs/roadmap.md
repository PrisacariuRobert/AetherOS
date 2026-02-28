# Roadmap

## Milestone 1: Minimal Compositor

- Boot Wayland compositor
- Support xdg-shell client mapping
- Emit surface lifecycle logs

Definition of Done:
- Launch terminal window inside compositor

Current implementation state:
- Real Wayland server runtime active (`wl_compositor`, `wl_shm`, `wl_output`, `wl_seat`, `xdg_wm_base`)
- `xdg_surface`/`xdg_toplevel` lifecycle translated into internal `ShellAction::Wayland*`
- Surface attach/commit/unmap events are emitted into compositor state
- Remaining: full visible composition of client buffers

## Milestone 2: Event Receiver

- Embedded WebSocket server
- Parse v1 gesture protocol
- Publish internal typed events

Definition of Done:
- Cursor debug indicator responds to streamed events

Current implementation state:
- Complete (WebSocket ingest + protocol validation + state updates)

## Milestone 3: Spatial Rendering

- Render surface textures on quads
- Perspective camera + depth layering
- 250ms max easing animations

Definition of Done:
- Windows appear floating and draggable

Current implementation state:
- Spatial state + animation + snap logic implemented
- Buffer payload pipeline implemented from Wayland to state
- GPU textured quad rendering backend implemented (`wgpu`)
- Native swapchain/display presentation implemented via `winit` preview window

## Milestone 4: Gesture Mapping

- Pinch drag
- Two-hand scale
- Hover highlight
- Input smoothing with <20ms added lag

Definition of Done:
- Practical hand-driven window movement

Current implementation state:
- Cursor, pinch down/up, scale, and home action mapping implemented
- Hover highlight and filter tuning pending

## Milestone 5: Shell UI

- Launcher grid
- Dock
- Focus and snap zones

Definition of Done:
- Shell feels cohesive and consistent

Current implementation state:
- Snap zone model implemented in state layer
- Launcher/dock UI still pending
