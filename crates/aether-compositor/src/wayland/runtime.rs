use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use memmap2::{Mmap, MmapOptions};
use tokio::sync::mpsc::UnboundedSender;
use tracing::{debug, info, warn};
use wayland_protocols::xdg::shell::server::{
    xdg_surface, xdg_surface::XdgSurface, xdg_toplevel, xdg_toplevel::XdgToplevel, xdg_wm_base,
    xdg_wm_base::XdgWmBase,
};
use wayland_server::backend::{ClientData, ClientId, DisconnectReason, ObjectId};
use wayland_server::protocol::{
    wl_buffer, wl_buffer::WlBuffer, wl_callback, wl_callback::WlCallback, wl_compositor,
    wl_compositor::WlCompositor, wl_keyboard, wl_keyboard::WlKeyboard, wl_output,
    wl_output::WlOutput, wl_pointer, wl_pointer::WlPointer, wl_region, wl_region::WlRegion,
    wl_seat, wl_seat::WlSeat, wl_shm, wl_shm::WlShm, wl_shm_pool, wl_shm_pool::WlShmPool,
    wl_surface, wl_surface::WlSurface, wl_touch, wl_touch::WlTouch,
};
use wayland_server::WEnum;
use wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, ListeningSocket, New,
    Resource,
};

use crate::window_management::actions::ShellAction;

#[derive(Debug)]
pub struct WaylandRuntimeHandle {
    join: thread::JoinHandle<()>,
    socket_name: String,
}

impl WaylandRuntimeHandle {
    pub fn socket_name(&self) -> &str {
        &self.socket_name
    }

    #[allow(dead_code)]
    pub fn join(self) -> thread::Result<()> {
        self.join.join()
    }
}

#[derive(Debug)]
struct RuntimeState {
    tx: UnboundedSender<ShellAction>,
    next_spatial_id: u64,
    serial: u32,
    wl_surface_to_spatial_id: HashMap<ObjectId, u64>,
    xdg_surface_to_wl_surface: HashMap<ObjectId, ObjectId>,
    xdg_toplevel_to_wl_surface: HashMap<ObjectId, ObjectId>,
    toplevel_wl_surfaces: HashSet<ObjectId>,
    mapped_wl_surfaces: HashSet<ObjectId>,
    wl_surface_app_id: HashMap<ObjectId, String>,
    shm_pools: HashMap<ObjectId, ShmPoolState>,
    buffers: HashMap<ObjectId, BufferState>,
    pending_surface_buffer: HashMap<ObjectId, Option<ObjectId>>,
}

#[derive(Debug)]
struct ShmPoolState {
    map: Arc<Mmap>,
    size: usize,
}

#[derive(Debug, Clone)]
struct BufferState {
    pool_id: ObjectId,
    offset: i32,
    width: i32,
    height: i32,
    stride: i32,
    format: String,
}

impl RuntimeState {
    fn new(tx: UnboundedSender<ShellAction>) -> Self {
        Self {
            tx,
            next_spatial_id: 1000,
            serial: 1,
            wl_surface_to_spatial_id: HashMap::new(),
            xdg_surface_to_wl_surface: HashMap::new(),
            xdg_toplevel_to_wl_surface: HashMap::new(),
            toplevel_wl_surfaces: HashSet::new(),
            mapped_wl_surfaces: HashSet::new(),
            wl_surface_app_id: HashMap::new(),
            shm_pools: HashMap::new(),
            buffers: HashMap::new(),
            pending_surface_buffer: HashMap::new(),
        }
    }

    fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1).max(1);
        self.serial
    }

    fn ensure_spatial_id_for_surface(&mut self, wl_surface: &ObjectId) -> u64 {
        if let Some(v) = self.wl_surface_to_spatial_id.get(wl_surface) {
            *v
        } else {
            let id = self.next_spatial_id;
            self.next_spatial_id += 1;
            self.wl_surface_to_spatial_id.insert(wl_surface.clone(), id);
            id
        }
    }

    fn emit(&self, action: ShellAction) {
        if self.tx.send(action).is_err() {
            warn!("compositor action channel closed; dropping wayland action");
        }
    }

    fn emit_surface_buffer_if_available(&self, spatial_id: u64, buffer_id: &ObjectId) {
        let Some(buffer) = self.buffers.get(buffer_id) else {
            return;
        };

        let Some(pool) = self.shm_pools.get(&buffer.pool_id) else {
            return;
        };

        let width = buffer.width.max(0) as usize;
        let height = buffer.height.max(0) as usize;
        let stride = buffer.stride.max(0) as usize;
        let offset = buffer.offset.max(0) as usize;
        let needed = stride.saturating_mul(height);

        let Some(src) = pool.map.get(offset..offset.saturating_add(needed)) else {
            warn!(
                surface_id = spatial_id,
                offset,
                needed,
                pool_size = pool.size,
                "buffer bounds overflow; dropping frame"
            );
            return;
        };

        let pixels = std::sync::Arc::new(src.to_vec());
        self.emit(ShellAction::WaylandWindowBuffer {
            surface_id: spatial_id,
            width: width as i32,
            height: height as i32,
            stride: stride as i32,
            format: buffer.format.clone(),
            pixels,
        });

        let preview = &src[..src.len().min(4)];
        debug!(
            surface_id = spatial_id,
            buffer_w = width as i32,
            buffer_h = height as i32,
            stride = stride as i32,
            format = %buffer.format,
            first_bytes = ?preview,
            "buffer commit frame"
        );
    }
}

#[derive(Debug)]
struct MinimalClientData;

impl ClientData for MinimalClientData {
    fn initialized(&self, _client_id: ClientId) {}

    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}

pub fn run_wayland_runtime(tx: UnboundedSender<ShellAction>) -> Result<WaylandRuntimeHandle> {
    let mut display: Display<RuntimeState> = Display::new().context("create wayland display")?;
    let dh = display.handle();

    dh.create_global::<RuntimeState, WlCompositor, _>(6, ());
    dh.create_global::<RuntimeState, WlShm, _>(1, ());
    dh.create_global::<RuntimeState, WlOutput, _>(4, ());
    dh.create_global::<RuntimeState, WlSeat, _>(9, ());
    dh.create_global::<RuntimeState, XdgWmBase, _>(6, ());

    let socket = ListeningSocket::bind_auto("aether", 1..32).context("bind wayland socket")?;
    let socket_name =
        socket_name_to_string(socket.socket_name()).unwrap_or_else(|| "aether-0".to_string());

    let mut state = RuntimeState::new(tx);
    info!(wayland_display = %socket_name, "wayland runtime started");

    let join = thread::Builder::new()
        .name(format!("aether-wayland-{}", socket_name))
        .spawn(move || run_loop(&mut display, socket, &mut state))
        .context("spawn wayland runtime thread")?;

    Ok(WaylandRuntimeHandle { join, socket_name })
}

fn run_loop(
    display: &mut Display<RuntimeState>,
    socket: ListeningSocket,
    state: &mut RuntimeState,
) {
    loop {
        if let Ok(Some(stream)) = socket.accept() {
            if let Err(err) = display
                .handle()
                .insert_client(stream, Arc::new(MinimalClientData))
            {
                warn!("failed to insert wayland client: {err}");
            }
        }

        if let Err(err) = display.dispatch_clients(state) {
            warn!("wayland dispatch error: {err}");
        }

        if let Err(err) = display.flush_clients() {
            warn!("wayland flush error: {err}");
        }

        thread::sleep(Duration::from_millis(4));
    }
}

fn socket_name_to_string(name: Option<&OsStr>) -> Option<String> {
    Some(name?.to_string_lossy().into_owned())
}

impl GlobalDispatch<WlCompositor, ()> for RuntimeState {
    fn bind(
        _state: &mut Self,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<WlCompositor>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<WlCompositor, ()> for RuntimeState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlCompositor,
        request: wl_compositor::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_compositor::Request::CreateSurface { id } => {
                data_init.init(id, ());
            }
            wl_compositor::Request::CreateRegion { id } => {
                // Region is currently ignored; initialize inertly using unit userdata.
                data_init.init(id, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSurface, ()> for RuntimeState {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &WlSurface,
        request: wl_surface::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_surface::Request::Attach { buffer, x: _, y: _ } => {
                state
                    .pending_surface_buffer
                    .insert(resource.id(), buffer.map(|b| b.id()));
            }
            wl_surface::Request::Damage { .. } | wl_surface::Request::DamageBuffer { .. } => {}
            wl_surface::Request::Frame { callback } => {
                let cb = data_init.init(callback, ());
                cb.done(0);
            }
            wl_surface::Request::Commit => {
                let wl_surface_id = resource.id();
                if state.toplevel_wl_surfaces.contains(&wl_surface_id) {
                    let spatial_id = state.ensure_spatial_id_for_surface(&wl_surface_id);
                    state.emit(ShellAction::WaylandWindowCommit {
                        surface_id: spatial_id,
                    });

                    if !state.mapped_wl_surfaces.contains(&wl_surface_id) {
                        let app_id = state.wl_surface_app_id.get(&wl_surface_id).cloned();
                        state.mapped_wl_surfaces.insert(wl_surface_id.clone());
                        state.emit(ShellAction::WaylandWindowMapped {
                            surface_id: spatial_id,
                            app_id,
                        });
                    }

                    if let Some(Some(buffer_id)) = state.pending_surface_buffer.get(&wl_surface_id)
                    {
                        state.emit_surface_buffer_if_available(spatial_id, buffer_id);
                    }
                }
            }
            wl_surface::Request::Destroy => {
                let wl_surface_id = resource.id();
                if let Some(spatial_id) = state.wl_surface_to_spatial_id.remove(&wl_surface_id) {
                    state.toplevel_wl_surfaces.remove(&wl_surface_id);
                    state.mapped_wl_surfaces.remove(&wl_surface_id);
                    state.wl_surface_app_id.remove(&wl_surface_id);
                    state.pending_surface_buffer.remove(&wl_surface_id);

                    state.emit(ShellAction::WaylandWindowUnmapped {
                        surface_id: spatial_id,
                    });
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, ()> for RuntimeState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlCallback,
        _request: wl_callback::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

impl GlobalDispatch<WlShm, ()> for RuntimeState {
    fn bind(
        _state: &mut Self,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<WlShm>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let shm = data_init.init(resource, ());
        shm.format(wl_shm::Format::Argb8888);
        shm.format(wl_shm::Format::Xrgb8888);
    }
}

impl Dispatch<WlShm, ()> for RuntimeState {
    fn request(
        state: &mut Self,
        _client: &Client,
        _resource: &WlShm,
        request: wl_shm::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wl_shm::Request::CreatePool { id, fd, size } = request {
            let pool = data_init.init(id, ());
            let map = unsafe { MmapOptions::new().len(size as usize).map(fd.as_raw_fd()) };
            match map {
                Ok(map) => {
                    state.shm_pools.insert(
                        pool.id(),
                        ShmPoolState {
                            map: Arc::new(map),
                            size: size as usize,
                        },
                    );
                }
                Err(err) => {
                    warn!("failed to mmap wl_shm pool: {err}");
                }
            }
        }
    }
}

impl Dispatch<WlShmPool, ()> for RuntimeState {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &WlShmPool,
        request: wl_shm_pool::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_shm_pool::Request::CreateBuffer {
                id,
                offset,
                width,
                height,
                stride,
                format,
            } => {
                let buffer = data_init.init(id, ());
                let fmt = match format {
                    WEnum::Value(v) => format!("{v:?}"),
                    WEnum::Unknown(raw) => format!("Unknown({raw})"),
                };
                state.buffers.insert(
                    buffer.id(),
                    BufferState {
                        pool_id: resource.id(),
                        offset,
                        width,
                        height,
                        stride,
                        format: fmt,
                    },
                );
            }
            wl_shm_pool::Request::Resize { size } => {
                if let Some(pool) = state.shm_pools.get_mut(&resource.id()) {
                    pool.size = size.max(0) as usize;
                }
            }
            wl_shm_pool::Request::Destroy => {
                state.shm_pools.remove(&resource.id());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlBuffer, ()> for RuntimeState {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &WlBuffer,
        request: wl_buffer::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        if matches!(request, wl_buffer::Request::Destroy) {
            state.buffers.remove(&resource.id());
        }
    }
}

impl GlobalDispatch<WlOutput, ()> for RuntimeState {
    fn bind(
        _state: &mut Self,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<WlOutput>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let output = data_init.init(resource, ());
        output.geometry(
            0,
            0,
            530,
            300,
            wl_output::Subpixel::Unknown,
            "Aether".to_string(),
            "Virtual-1".to_string(),
            wl_output::Transform::Normal,
        );
        output.mode(wl_output::Mode::Current, 1920, 1080, 60000);
        output.scale(1);
        output.done();
    }
}

impl Dispatch<WlOutput, ()> for RuntimeState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlOutput,
        _request: wl_output::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

impl GlobalDispatch<WlSeat, ()> for RuntimeState {
    fn bind(
        _state: &mut Self,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<WlSeat>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let seat = data_init.init(resource, ());
        seat.capabilities(wl_seat::Capability::Pointer);
        seat.name("aether-seat".to_string());
    }
}

impl Dispatch<WlSeat, ()> for RuntimeState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlSeat,
        request: wl_seat::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_seat::Request::GetPointer { id } => {
                data_init.init(id, ());
            }
            wl_seat::Request::GetKeyboard { id } => {
                data_init.init(id, ());
            }
            wl_seat::Request::GetTouch { id } => {
                data_init.init(id, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for RuntimeState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlPointer,
        _request: wl_pointer::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<WlKeyboard, ()> for RuntimeState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlKeyboard,
        _request: wl_keyboard::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<WlTouch, ()> for RuntimeState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlTouch,
        _request: wl_touch::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

impl GlobalDispatch<XdgWmBase, ()> for RuntimeState {
    fn bind(
        _state: &mut Self,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<XdgWmBase>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<XdgWmBase, ()> for RuntimeState {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &XdgWmBase,
        request: xdg_wm_base::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            xdg_wm_base::Request::GetXdgSurface { id, surface } => {
                let xdg_surface = data_init.init(id, ());
                state
                    .xdg_surface_to_wl_surface
                    .insert(xdg_surface.id(), surface.id());
            }
            xdg_wm_base::Request::Pong { serial } => {
                debug!(serial, "xdg_wm_base pong");
            }
            _ => {
                resource.ping(state.next_serial());
            }
        }
    }
}

impl Dispatch<XdgSurface, ()> for RuntimeState {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &XdgSurface,
        request: xdg_surface::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            xdg_surface::Request::GetToplevel { id } => {
                let toplevel = data_init.init(id, ());
                if let Some(wl_surface_id) = state.xdg_surface_to_wl_surface.get(&resource.id()) {
                    state.toplevel_wl_surfaces.insert(wl_surface_id.clone());
                    state
                        .xdg_toplevel_to_wl_surface
                        .insert(toplevel.id(), wl_surface_id.clone());
                    debug!(
                        wl_surface = wl_surface_id.protocol_id(),
                        xdg_toplevel = toplevel.id().protocol_id(),
                        "xdg toplevel created"
                    );
                }

                resource.configure(state.next_serial());
            }
            xdg_surface::Request::AckConfigure { serial } => {
                debug!(serial, "xdg_surface ack configure");
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgToplevel, ()> for RuntimeState {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &XdgToplevel,
        request: xdg_toplevel::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            xdg_toplevel::Request::SetAppId { app_id } => {
                if let Some(wl_surface_id) = state.xdg_toplevel_to_wl_surface.get(&resource.id()) {
                    state
                        .wl_surface_app_id
                        .insert(wl_surface_id.clone(), app_id.clone());
                }
                debug!(%app_id, "xdg_toplevel set_app_id");
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegion, ()> for RuntimeState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WlRegion,
        _request: wl_region::Request,
        _data: &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}
