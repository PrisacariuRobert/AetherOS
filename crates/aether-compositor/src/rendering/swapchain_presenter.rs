use std::sync::{Arc, Mutex as StdMutex};

use tracing::warn;

use crate::window_management::state::CompositorState;

pub fn spawn_window_presenter(preview: Arc<StdMutex<Option<CompositorState>>>) {
    #[cfg(target_os = "macos")]
    {
        let _ = preview;
        warn!(
            "swapchain presenter is disabled on macOS in this build path: winit EventLoop must run on the main thread"
        );
        return;
    }

    #[cfg(not(target_os = "macos"))]
    imp::spawn(preview);
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex as StdMutex};
    use std::thread;

    use anyhow::{anyhow, Result};
    use bytemuck::{Pod, Zeroable};
    use tracing::{debug, warn};
    use winit::dpi::PhysicalSize;
    use winit::event::{Event, WindowEvent};
    use winit::event_loop::{ControlFlow, EventLoop};
    use winit::window::{Window, WindowBuilder};

    use crate::window_management::state::{CompositorState, SpatialWindow};

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Pod, Zeroable)]
    struct Vertex {
        pos: [f32; 3],
        uv: [f32; 2],
    }

    impl Vertex {
        fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        offset: 0,
                        shader_location: 0,
                        format: wgpu::VertexFormat::Float32x3,
                    },
                    wgpu::VertexAttribute {
                        offset: std::mem::size_of::<[f32; 3]>() as wgpu::BufferAddress,
                        shader_location: 1,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                ],
            }
        }
    }

    #[derive(Debug)]
    struct SurfaceTexture {
        _texture: wgpu::Texture,
        _view: wgpu::TextureView,
        bind_group: wgpu::BindGroup,
        revision: u64,
        width: u32,
        height: u32,
    }

    pub fn spawn(preview: Arc<StdMutex<Option<CompositorState>>>) {
        thread::Builder::new()
            .name("aether-swapchain-presenter".to_string())
            .spawn(move || {
                if let Err(err) = run_window_presenter(preview) {
                    warn!("swapchain presenter stopped: {err}");
                }
            })
            .expect("failed to spawn swapchain presenter thread");
    }

    fn run_window_presenter(preview: Arc<StdMutex<Option<CompositorState>>>) -> Result<()> {
        let event_loop = EventLoop::new()?;
        let window = Arc::new(
            WindowBuilder::new()
                .with_title("AetherOS Spatial Preview")
                .with_inner_size(PhysicalSize::new(1280, 720))
                .build(&event_loop)?,
        );

        let mut renderer = pollster::block_on(SwapchainRenderer::new(Arc::clone(&window)))?;
        let mut latest = CompositorState::new();

        event_loop.run(move |event, elwt| {
            elwt.set_control_flow(ControlFlow::Poll);

            match event {
                Event::AboutToWait => {
                    if let Ok(guard) = preview.lock() {
                        if let Some(snapshot) = guard.as_ref() {
                            latest = snapshot.clone();
                        }
                    }
                    window.request_redraw();
                }
                Event::WindowEvent {
                    event: WindowEvent::Resized(size),
                    ..
                } => {
                    renderer.resize(size);
                }
                Event::WindowEvent {
                    event: WindowEvent::CloseRequested,
                    ..
                } => {
                    elwt.exit();
                }
                Event::WindowEvent {
                    event: WindowEvent::RedrawRequested,
                    ..
                } => {
                    if let Err(err) = renderer.render(&latest) {
                        warn!("swapchain render error: {err}");
                    }
                }
                _ => {}
            }
        })?;

        Ok(())
    }

    struct SwapchainRenderer {
        _window: Arc<Window>,
        surface: wgpu::Surface<'static>,
        device: wgpu::Device,
        queue: wgpu::Queue,
        config: wgpu::SurfaceConfiguration,
        sampler: wgpu::Sampler,
        pipeline: wgpu::RenderPipeline,
        texture_layout: wgpu::BindGroupLayout,
        depth_texture: wgpu::Texture,
        depth_view: wgpu::TextureView,
        vertex_buffer: wgpu::Buffer,
        max_vertices: usize,
        textures: HashMap<u64, SurfaceTexture>,
    }

    impl SwapchainRenderer {
        async fn new(window: Arc<Window>) -> Result<Self> {
            let size = window.inner_size();

            let instance = wgpu::Instance::default();
            let surface = instance.create_surface(Arc::clone(&window))?;

            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: false,
                })
                .await
                .ok_or_else(|| anyhow!("no suitable GPU adapter for surface"))?;

            let (device, queue) = adapter
                .request_device(
                    &wgpu::DeviceDescriptor {
                        label: Some("aether-swapchain-device"),
                        required_features: wgpu::Features::empty(),
                        required_limits: wgpu::Limits::default(),
                    },
                    None,
                )
                .await?;

            let caps = surface.get_capabilities(&adapter);
            let format = caps
                .formats
                .iter()
                .copied()
                .find(|f| f.is_srgb())
                .unwrap_or(caps.formats[0]);

            let config = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                width: size.width.max(1),
                height: size.height.max(1),
                present_mode: wgpu::PresentMode::Fifo,
                alpha_mode: caps.alpha_modes[0],
                view_formats: vec![],
                desired_maximum_frame_latency: 2,
            };
            surface.configure(&device, &config);

            let texture_layout =
                device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("aether-surface-texture-layout"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                    ],
                });

            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("aether-surface-pipeline-layout"),
                bind_group_layouts: &[&texture_layout],
                push_constant_ranges: &[],
            });

            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("aether-surface-shader"),
                source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
            });

            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("aether-swapchain-pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: "vs_main",
                    buffers: &[Vertex::layout()],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: "fs_main",
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
            });

            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("aether-surface-sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::FilterMode::Nearest,
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                ..Default::default()
            });

            let (depth_texture, depth_view) = create_depth(&device, config.width, config.height);

            let max_vertices = 4096usize;
            let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-surface-vertex-buffer"),
                size: (max_vertices * std::mem::size_of::<Vertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });

            Ok(Self {
                _window: window,
                surface,
                device,
                queue,
                config,
                sampler,
                pipeline,
                texture_layout,
                depth_texture,
                depth_view,
                vertex_buffer,
                max_vertices,
                textures: HashMap::new(),
            })
        }

        fn resize(&mut self, size: PhysicalSize<u32>) {
            if size.width == 0 || size.height == 0 {
                return;
            }
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.device, &self.config);
            let (depth_texture, depth_view) =
                create_depth(&self.device, self.config.width, self.config.height);
            self.depth_texture = depth_texture;
            self.depth_view = depth_view;
        }

        fn render(&mut self, snapshot: &CompositorState) -> Result<()> {
            self.upload_changed(snapshot);

            let frame = match self.surface.get_current_texture() {
                Ok(frame) => frame,
                Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                    self.surface.configure(&self.device, &self.config);
                    return Ok(());
                }
                Err(wgpu::SurfaceError::OutOfMemory) => {
                    return Err(anyhow!("swapchain out of memory"));
                }
                Err(wgpu::SurfaceError::Timeout) => {
                    return Ok(());
                }
            };

            let frame_view = frame
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());

            let mut sorted: Vec<&SpatialWindow> = snapshot.windows.values().collect();
            sorted.sort_by(|a, b| {
                a.transform
                    .z
                    .partial_cmp(&b.transform.z)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            let mut vertices: Vec<Vertex> = Vec::new();
            let mut draws: Vec<(u64, u32, u32)> = Vec::new();

            for window in sorted {
                let Some(tex) = self.textures.get(&window.surface_id) else {
                    continue;
                };
                let start = vertices.len() as u32;
                let quad = build_window_quad(
                    window.transform.x,
                    window.transform.y,
                    window.transform.z,
                    window.transform.scale,
                    tex.width,
                    tex.height,
                );
                vertices.extend_from_slice(&quad);
                draws.push((window.surface_id, start, 6));
            }

            if vertices.len() > self.max_vertices {
                vertices.truncate(self.max_vertices);
            }
            if !vertices.is_empty() {
                self.queue
                    .write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&vertices));
            }

            let mut encoder =
                self.device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("aether-swapchain-encoder"),
                    });

            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-swapchain-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &frame_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.04,
                                g: 0.05,
                                b: 0.07,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });

                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));

                for (surface_id, start, count) in draws {
                    let Some(tex) = self.textures.get(&surface_id) else {
                        continue;
                    };
                    pass.set_bind_group(0, &tex.bind_group, &[]);
                    pass.draw(start..(start + count), 0..1);
                }
            }

            self.queue.submit(std::iter::once(encoder.finish()));
            frame.present();
            debug!("swapchain frame presented");

            Ok(())
        }

        fn upload_changed(&mut self, snapshot: &CompositorState) {
            for (surface_id, window) in &snapshot.windows {
                let Some(buffer) = &window.latest_buffer else {
                    continue;
                };

                let needs_upload = match self.textures.get(surface_id) {
                    Some(existing) => existing.revision != buffer.revision,
                    None => true,
                };
                if !needs_upload {
                    continue;
                }

                let width = buffer.width.max(1) as u32;
                let height = buffer.height.max(1) as u32;
                let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("aether-window-surface-texture"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Bgra8UnormSrgb,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });

                self.queue.write_texture(
                    wgpu::ImageCopyTexture {
                        texture: &texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &buffer.pixels,
                    wgpu::ImageDataLayout {
                        offset: 0,
                        bytes_per_row: Some(buffer.stride.max(0) as u32),
                        rows_per_image: Some(height),
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );

                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("aether-window-surface-bind-group"),
                    layout: &self.texture_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });

                self.textures.insert(
                    *surface_id,
                    SurfaceTexture {
                        _texture: texture,
                        _view: view,
                        bind_group,
                        revision: buffer.revision,
                        width,
                        height,
                    },
                );
            }
        }
    }

    fn create_depth(
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-swapchain-depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());
        (depth_texture, depth_view)
    }

    fn build_window_quad(
        x: f32,
        y: f32,
        z: f32,
        scale: f32,
        tex_w: u32,
        tex_h: u32,
    ) -> [Vertex; 6] {
        let safe_z = z.max(0.35);
        let perspective = 1.0 / safe_z;
        let cx = (x - 0.5) * 2.0;
        let cy = (0.5 - y) * 2.0;

        let aspect = if tex_h == 0 {
            1.0
        } else {
            tex_w as f32 / tex_h as f32
        };

        let half_h = 0.25 * scale * perspective;
        let half_w = half_h * aspect;
        let depth = ((safe_z - 0.3) / 3.0).clamp(0.0, 1.0);

        let left = cx - half_w;
        let right = cx + half_w;
        let top = cy + half_h;
        let bottom = cy - half_h;

        [
            Vertex {
                pos: [left, top, depth],
                uv: [0.0, 0.0],
            },
            Vertex {
                pos: [right, top, depth],
                uv: [1.0, 0.0],
            },
            Vertex {
                pos: [right, bottom, depth],
                uv: [1.0, 1.0],
            },
            Vertex {
                pos: [left, top, depth],
                uv: [0.0, 0.0],
            },
            Vertex {
                pos: [right, bottom, depth],
                uv: [1.0, 1.0],
            },
            Vertex {
                pos: [left, bottom, depth],
                uv: [0.0, 1.0],
            },
        ]
    }

    const SHADER: &str = r#"
struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_pos = vec4<f32>(in.pos, 1.0);
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, in.uv);
}
"#;
}
