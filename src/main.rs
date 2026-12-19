//! Displays an HIF image through an HDR-capable wgpu surface.
//!
//! The decoder supplies linear BT.2020 pixels. The fragment shader converts
//! them only when the selected surface mode uses other primaries, and applies
//! the matching output transfer function. Press **Ctrl+O** to choose another
//! image.
//!
//! Pass a mode as the first argument —
//! `hdr10|hlg|scrgb|extended-srgb|extended-display-p3|srgb` (e.g. `cargo run --
//! hdr10`; on the web: a `?mode=` query parameter) — to force a particular color
//! space instead of auto-picking.
//! Set `WGPU_BACKEND=vulkan` to force the backend.
use simple_HDR_HIF_viewer::image_transforms;


use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[cfg(not(target_arch = "wasm32"))]
use robius_file_picker::{FileDialog, LocalFile};

use image_transforms::decode_hif::{decode_heif2rgb_o_domain, create_decoded_hif, RgbImageNits};

use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::ModifiersState,
    window::{Window, WindowId},
};

#[cfg(not(target_arch = "wasm32"))]
use winit::{
    event::ElementState,
    keyboard::{KeyCode, PhysicalKey},
};

#[cfg(target_os = "macos")]
mod macos;

#[cfg(not(target_arch = "wasm32"))]
fn open_robius_dialog(proxy: EventLoopProxy<UserEvent>) {
    if let Err(err) = FileDialog::new()
        .add_filter("HIF pictures", &["HIF", "heif", "heic"])
        .pick_file(move |result| {
            match result {
                Ok(Some(file)) => match file.into_local_file() {
                    Ok(local_file) => {
                        let _ = proxy.send_event(UserEvent::FileSelected(local_file));
                    }
                    Err(err) => eprintln!("File access failed: {err}"),
                },
                Ok(None) => {}
                Err(err) => eprintln!("File picker failed: {err}"),
            }
        })
    {
        eprintln!("Could not open file picker: {err}");
    }
}
/// Print to stdout on native, the developer console on the web.
fn report(msg: impl std::fmt::Display) {
    #[cfg(not(target_arch = "wasm32"))]
    println!("{msg}");
    #[cfg(target_arch = "wasm32")]
    web_sys::console::log_1(&msg.to_string().into());
}

/// Report the display HDR info returned by
/// [`wgpu::Surface::display_hdr_info`], the read-only query of what the panel can
/// show right now, tagged with the `source` that triggered it (startup, a window
/// event, or the macOS notification). Every field is advisory and
/// platform-dependent (`None` == unknown here, **not** an SDR display). It's also
/// a live check: on macOS, dimming the display changes `headroom` between
/// re-queries.
fn report_display_hdr_info(source: &str, info: &wgpu::DisplayHdrInfo) {
    report(format_args!(
        "Display HDR info [{source}] (advisory; None = unknown on this platform):"
    ));
    report(format_args!("  luminance:      {:?}", info.luminance));
    report(format_args!("  headroom:       {:?}", info.headroom));
    report(format_args!("  chromaticity:   {:?}", info.chromaticity));
    report(format_args!("  coarse:         {:?}", info.coarse));
    report(format_args!("  bits_per_color: {:?}", info.bits_per_color));
    // The one number a tone-mapper needs: how far above SDR white highlights can
    // go this frame (1.0 == none). Whether to use HDR at all is a separate
    // question, answered by the surface's color spaces (see `pick_mode`), not by
    // this live value.
    report(format_args!(
        "  -> tone_map_headroom() = {:?}",
        info.tone_map_headroom()
    ));
}

fn upload_hif_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &RgbImageNits,
) -> wgpu::Texture {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("linear BT.2020 HIF image"),
        size: wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&image.rgba16),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(image.width * 8),
            rows_per_image: Some(image.height),
        },
        wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        },
    );
    texture
}

/// The forced mode, from the first positional CLI argument on native (e.g.
/// `cargo run -- hdr10`) or the `?mode=` query parameter on the web.
fn forced_mode() -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::args().nth(1)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let search = web_sys::window()?.location().search().ok()?;
        search
            .strip_prefix('?')?
            .split('&')
            .find_map(|pair| pair.strip_prefix("mode="))
            .map(str::to_owned)
    }
}

/// Run a future to completion concurrently: on a worker thread on native, or in
/// the browser's event loop on the web (where blocking is not allowed).
#[cfg(not(target_arch = "wasm32"))]
fn spawn(future: impl core::future::Future<Output = ()> + Send + 'static) {
    std::thread::spawn(move || pollster::block_on(future));
}

/// Run a future to completion concurrently: on a worker thread on native, or in
/// the browser's event loop on the web (where blocking is not allowed).
#[cfg(target_arch = "wasm32")]
fn spawn(future: impl core::future::Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(future);
}

struct ModeChoice {
    format: wgpu::TextureFormat,
    color_space: wgpu::SurfaceColorSpace,
    shader_mode: u32,
}

/// Pick the most capable (format, color space) combination the surface
/// supports, preferring HDR10, then extended linear scRGB, then encoded
/// extended-range sRGB, then sRGB.
fn pick_mode(caps: &wgpu::SurfaceCapabilities, forced: Option<&str>) -> ModeChoice {
    use wgpu::{SurfaceColorSpace as Cs, SurfaceColorSpaces as Csf};

    // (color space, flag, shader mode, preferred formats in order)
    const PREFERENCES: &[(Cs, Csf, u32, &[wgpu::TextureFormat])] = &[
        (
            Cs::Bt2100Pq,
            Csf::BT2100_PQ,
            2,
            &[
                wgpu::TextureFormat::Rgb10a2Unorm,
                wgpu::TextureFormat::Rgba16Float,
            ],
        ),
        (
            Cs::Bt2100Hlg,
            Csf::BT2100_HLG,
            3,
            &[
                wgpu::TextureFormat::Rgb10a2Unorm,
                wgpu::TextureFormat::Rgba16Float,
            ],
        ),
        (
            Cs::ExtendedSrgbLinear,
            Csf::EXTENDED_SRGB_LINEAR,
            1,
            &[wgpu::TextureFormat::Rgba16Float],
        ),
        (
            Cs::ExtendedSrgb,
            Csf::EXTENDED_SRGB,
            4,
            &[wgpu::TextureFormat::Rgba16Float],
        ),
        (
            Cs::ExtendedDisplayP3,
            Csf::EXTENDED_DISPLAY_P3,
            5,
            &[wgpu::TextureFormat::Rgba16Float],
        ),
    ];

    // `ExtendedDisplayP3` is reachable only via an explicit
    // `extended-display-p3` request; auto-pick keeps the standard HDR output
    // spaces (BT.2020 PQ / HLG, then extended sRGB).
    let allowed = |cs: Cs| match forced {
        None => cs == Cs::Bt2100Pq || cs == Cs::ExtendedSrgbLinear || cs == Cs::ExtendedSrgb,
        Some("hdr10") => cs == Cs::Bt2100Pq,
        Some("hlg") => cs == Cs::Bt2100Hlg,
        Some("scrgb") => cs == Cs::ExtendedSrgbLinear,
        Some("extended-srgb") => cs == Cs::ExtendedSrgb,
        Some("extended-display-p3") => cs == Cs::ExtendedDisplayP3,
        Some("srgb") => false,
        Some(other) => {
            panic!(
                "unknown mode {other:?} (use hdr10|hlg|scrgb|extended-srgb|extended-display-p3|srgb)"
            )
        }
    };

    for &(cs, flag, shader_mode, preferred_formats) in PREFERENCES {
        if !allowed(cs) {
            continue;
        }
        // Try the preferred formats first, then anything else that
        // supports this color space.
        let preferred = preferred_formats
            .iter()
            .copied()
            .filter(|&f| caps.color_spaces(f).contains(flag));
        let any = caps
            .format_capabilities
            .iter()
            .filter(|fc| fc.color_spaces.contains(flag))
            .map(|fc| fc.format);
        if let Some(format) = preferred.chain(any).next() {
            return ModeChoice {
                format,
                color_space: cs,
                shader_mode,
            };
        }
    }

    // SDR fallback.
    let format = caps.formats[0];
    ModeChoice {
        format,
        color_space: wgpu::SurfaceColorSpace::Auto,
        shader_mode: 0,
    }
}

struct State {
    window: Arc<Window>,
    /// Kept so the display info can be re-queried after startup;
    /// `display_hdr_info` takes the adapter, exactly like `get_capabilities`.
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    image_bind_group_layout: wgpu::BindGroupLayout,
    image_sampler: wgpu::Sampler,
    params_buffer: wgpu::Buffer,
    image_texture: wgpu::Texture,
    modifiers: ModifiersState,
    event_proxy: EventLoopProxy<UserEvent>,
    image_aspect: f32,
    zoom: f32,
    view_center: [f32; 2],
    #[cfg(not(target_arch = "wasm32"))]
    touches: std::collections::BTreeMap<u64, winit::dpi::PhysicalPosition<f64>>,
    #[cfg(not(target_arch = "wasm32"))]
    touch_start: Option<winit::dpi::PhysicalPosition<f64>>,
    #[cfg(not(target_arch = "wasm32"))]
    cursor_position: Option<winit::dpi::PhysicalPosition<f64>>,
    #[cfg(not(target_arch = "wasm32"))]
    mouse_panning: bool,
    #[cfg(not(target_arch = "wasm32"))]
    last_tap: Option<(std::time::Instant, winit::dpi::PhysicalPosition<f64>, bool)>,
    /// The most recent display info, so a re-query only logs on change.
    last_hdr_info: wgpu::DisplayHdrInfo,
}

impl State {
    async fn new(
        window: Arc<Window>,
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
        event_proxy: EventLoopProxy<UserEvent>,
    ) -> State {

        // GOOD Result:
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .unwrap();

        /* BAD result:
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            })
            .await
            .unwrap();
            */
        println!("Adapter: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                // Android GPUs may expose only the 16 KiB uniform binding minimum.
                #[cfg(target_os = "android")]
                required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();

        let info = adapter.get_info();
        report(format_args!("Adapter: {} ({:?})", info.name, info.backend));

        let caps = surface.get_capabilities(&adapter);
        report("Surface formats and color spaces:");
        for fc in &caps.format_capabilities {
            report(format_args!("  {:?}: {:?}", fc.format, fc.color_spaces));
        }

        // Spell out the HDR / wide-gamut spaces each format offers beyond the
        // universally-supported SDR `Srgb`/`DisplayP3`, i.e. exactly what an
        // app must see advertised here before it can request HDR output. On the
        // web this is the key signal: an fp16 (`Rgba16Float`) canvas
        // should advertise `ExtendedSrgb` / `ExtendedDisplayP3` whenever it is
        // configurable, regardless of whether the display is *currently* in HDR
        // mode (that state lives in the display info below, not here).
        let sdr = wgpu::SurfaceColorSpaces::SRGB | wgpu::SurfaceColorSpaces::DISPLAY_P3;
        report("HDR / wide-gamut color spaces (beyond SDR sRGB / Display-P3):");
        for fc in &caps.format_capabilities {
            let hdr = fc.color_spaces.difference(sdr);
            report(format_args!(
                "  {:?}: {}",
                fc.format,
                if hdr.is_empty() {
                    "none (SDR only)".to_owned()
                } else {
                    format!("{hdr:?}")
                }
            ));
        }

        let forced = forced_mode();
        if let Some(mode) = forced.as_deref() {
            report(format_args!(
                "Forced mode requested (CLI arg / ?mode=): {mode:?}"
            ));
        }
        let choice = pick_mode(&caps, forced.as_deref());
        // Make the SDR fallback explicit: landing on the `Auto` path after a
        // (non-`srgb`) mode was requested means the requested color space was
        // **not** advertised by `color_spaces()`, the situation this example
        // makes visible. On web + `Rgba16Float` the extended spaces should be
        // advertised regardless of display HDR state, so seeing this there
        // means the capability query is under-reporting.
        
        println!(
            "output selection: mode={}, format={:?}, color_space={:?}",
            choice.shader_mode,
            choice.format,
            choice.color_space, // adjust if the field has a different name
        );

        if matches!(choice.color_space, wgpu::SurfaceColorSpace::Auto)
            && forced.as_deref().is_some_and(|m| m != "srgb")
        {
            report(
                "  -> requested color space is NOT advertised by the surface; \
                 falling back to SDR (Auto).",
            );
        }
        // `pick_mode` already chose in one pass; `is_hdr()` on the result is the
        // whole capability branch — an HDR space is the one whose highlights you
        // scale by `tone_map_headroom()`.
        let dynamic_range = if choice.color_space.is_hdr() {
            "HDR"
        } else {
            "SDR"
        };
        println!("In reporting: dynamic range: {:?}", dynamic_range);

        report(format_args!(
            "Configuring surface with {:?} + {:?} ({dynamic_range})",
            choice.format, choice.color_space,
        ));
        window.set_title(&format!(
            "wgpu HDR HIF Viewer — {:?} + {:?}",
            choice.format, choice.color_space
        ));

        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: choice.format,
            color_space: choice.color_space,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
        };
        surface.configure(&device, &config);

        // Start with a black texture while the asynchronous picker is open.
        let decoded = RgbImageNits {
            width: 1,
            height: 1,
            rgba16: [0.0, 0.0, 0.0, 1.0].map(half::f16::from_f32).to_vec(),
            source_peak_nits: 0.0,
        };
        let image_width = decoded.width;
        let image_height = decoded.height;
        let source_peak_nits = decoded.source_peak_nits;
        let image_texture = upload_hif_texture(&device, &queue, &decoded);
        let image_view = image_texture.create_view(&Default::default());
        let image_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("image sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));

        // mode, encode_srgb, image aspect, surface aspect, source peak, padding
        let params: [u32; 8] = [
            choice.shader_mode,
            u32::from(choice.shader_mode == 0 && !choice.format.has_srgb_suffix()),
            (image_width as f32 / image_height as f32).to_bits(),
            (config.width as f32 / config.height as f32).to_bits(),
            source_peak_nits.to_bits(),
            1.0f32.to_bits(),
            0.5f32.to_bits(),
            0.5f32.to_bits(),
        ];
        let params_buffer = wgpu::util::DeviceExt::create_buffer_init(
            &device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("params"),
                contents: params.map(u32::to_ne_bytes).as_flattened(),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            },
        );

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&image_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&image_sampler),
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("HDR image"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(choice.format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        State {
            window,
            adapter,
            device,
            queue,
            surface,
            config,
            pipeline,
            bind_group,
            image_bind_group_layout: bind_group_layout,
            image_sampler,
            params_buffer,
            image_texture,
            modifiers: ModifiersState::empty(),
            event_proxy,
            image_aspect: image_width as f32 / image_height as f32,
            zoom: 1.0,
            view_center: [0.5, 0.5],
            #[cfg(not(target_arch = "wasm32"))]
            touches: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            touch_start: None,
            #[cfg(not(target_arch = "wasm32"))]
            cursor_position: None,
            #[cfg(not(target_arch = "wasm32"))]
            mouse_panning: false,
            #[cfg(not(target_arch = "wasm32"))]
            last_tap: None,
            // Seeded by the first main-thread query in `user_event`.
            last_hdr_info: wgpu::DisplayHdrInfo::default(),
        }
    }

    fn resize(&mut self, size: winit::dpi::PhysicalSize<u32>) {
        self.config.width = size.width.max(1);
        self.config.height = size.height.max(1);
        let aspect = self.config.width as f32 / self.config.height as f32;
        self.queue
            .write_buffer(&self.params_buffer, 12, &aspect.to_ne_bytes());
        self.surface.configure(&self.device, &self.config);
        self.update_view();
    }

    fn fit_scale(&self) -> [f32; 2] {
        let aspect = self.config.width as f32 / self.config.height as f32;
        if aspect > self.image_aspect {
            [aspect / self.image_aspect, 1.0]
        } else {
            [1.0, self.image_aspect / aspect]
        }
    }

    fn update_view(&mut self) {
        let fit = self.fit_scale();
        for (center, scale) in self.view_center.iter_mut().zip(fit) {
            let half = scale / (2.0 * self.zoom);
            *center = if half >= 0.5 { 0.5 } else { center.clamp(half, 1.0 - half) };
        }
        let values = [self.zoom, self.view_center[0], self.view_center[1]];
        self.queue.write_buffer(&self.params_buffer, 20, bytemuck::cast_slice(&values));
        self.window.request_redraw();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn move_view(&mut self, old: [f32; 2], new: [f32; 2], ratio: f32) {
        let fit = self.fit_scale();
        let zoom = (self.zoom * ratio).clamp(1.0, 16.0);
        for axis in 0..2 {
            let anchor = self.view_center[axis] + (old[axis] - 0.5) * fit[axis] / self.zoom;
            self.view_center[axis] = anchor - (new[axis] - 0.5) * fit[axis] / zoom;
        }
        self.zoom = zoom;
        self.update_view();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn screen_point(&self, p: winit::dpi::PhysicalPosition<f64>) -> [f32; 2] {
        [p.x as f32 / self.config.width.max(1) as f32,
         p.y as f32 / self.config.height.max(1) as f32]
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn pan_mouse(&mut self, from: winit::dpi::PhysicalPosition<f64>, to: winit::dpi::PhysicalPosition<f64>) {
        if self.zoom > 1.0 {
            self.move_view(self.screen_point(from), self.screen_point(to), 1.0);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn touch_geometry(&self) -> Option<([f32; 2], f32)> {
        let mut points = self.touches.values();
        let a = points.next()?;
        let b = points.next()?;
        Some(([
            ((a.x + b.x) * 0.5 / self.config.width as f64) as f32,
            ((a.y + b.y) * 0.5 / self.config.height as f64) as f32,
        ], (a.x - b.x).hypot(a.y - b.y) as f32))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn handle_touch(&mut self, touch: winit::event::Touch) {
        use winit::event::TouchPhase;
        match touch.phase {
            TouchPhase::Started => {
                self.touches.insert(touch.id, touch.location);
                self.touch_start = if self.touches.len() == 1 {
                    Some(touch.location)
                } else {
                    self.last_tap = None;
                    None
                };
            }
            TouchPhase::Moved => {
                let old_geometry = self.touch_geometry();
                let Some(previous) = self.touches.get(&touch.id).copied() else { return };
                if let Some(start) = self.touch_start {
                    if (touch.location.x - start.x).hypot(touch.location.y - start.y)
                        > 12.0 * self.window.scale_factor()
                    {
                        self.touch_start = None;
                        self.last_tap = None;
                    }
                }
                self.touches.insert(touch.id, touch.location);
                if let (Some((old, d0)), Some((new, d1))) = (old_geometry, self.touch_geometry()) {
                    if d0 > 1.0 && d1 > 1.0 { self.move_view(old, new, d1 / d0); }
                } else if self.touches.len() == 1 && self.zoom > 1.0 {
                    let normalize = |p: winit::dpi::PhysicalPosition<f64>| [
                        p.x as f32 / self.config.width as f32,
                        p.y as f32 / self.config.height as f32,
                    ];
                    self.move_view(normalize(previous), normalize(touch.location), 1.0);
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let is_tap = touch.phase == TouchPhase::Ended
                    && self.touches.len() == 1 && self.touch_start.is_some();
                self.touches.remove(&touch.id);
                self.touch_start = None;
                if is_tap && self.register_tap(touch.location, true) {
                    self.open_hif_dialog();
                }
            }
        }
    }

    fn load_hif(&mut self, path: &PathBuf) -> Result<(), String> {
        let decoded = create_decoded_hif(&path)?;
        let texture = upload_hif_texture(&self.device, &self.queue,&decoded);
        let view = texture.create_view(&Default::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("selected HIF image"),
            layout: &self.image_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.image_sampler),
                },
            ],
        });

        let image_aspect = decoded.width as f32 / decoded.height as f32;
        self.image_aspect = image_aspect;
        self.zoom = 1.0;
        self.view_center = [0.5, 0.5];
        self.update_view();
        self.queue
            .write_buffer(&self.params_buffer, 8, &image_aspect.to_ne_bytes());
        self.queue.write_buffer(
            &self.params_buffer,
            16,
            &decoded.source_peak_nits.to_ne_bytes(),
        );
        self.bind_group = bind_group;
        self.image_texture = texture;
        let title = path.file_name().map_or_else(
            || "HIF image".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        self.window
            .set_title(&format!("wgpu HDR HIF Viewer — {title} — double tap to select file"));
        self.window.request_redraw();
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn register_tap(&mut self, position: winit::dpi::PhysicalPosition<f64>, touch: bool) -> bool {
        let now = std::time::Instant::now();
        let scale = self.window.scale_factor();
        let is_double = self.last_tap.is_some_and(|(previous, p, was_touch)| {
            was_touch == touch
                && now.duration_since(previous) <= std::time::Duration::from_millis(350)
                && (position.x - p.x).hypot(position.y - p.y) <= 12.0 * scale
        });
        self.last_tap = if is_double { None } else { Some((now, position, touch)) };
        is_double
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open_hif_dialog(&mut self) {
        open_robius_dialog(self.event_proxy.clone());
    }
    /// Re-query the display HDR info and log it if it changed.
    ///
    /// `display_hdr_info` is a point-in-time read, so re-query when the display
    /// might have changed. winit reports window changes (`Resized` / `Moved`);
    /// this example also installs a macOS observer for the in-place changes winit
    /// has no event for (HDR toggled, or the brightness slider that moves EDR
    /// headroom). Other platforms' in-place triggers are left unwired.
    ///
    /// Call this on the main thread: on the Metal backend `display_hdr_info` reads
    /// main-thread-only `NSScreen`, and all triggers deliver here.
    ///
    /// macOS EDR headroom drifts and ramps over ~1-2 s, so apps that tone-map from
    /// it tend to re-read every frame; otherwise a query at startup is enough,
    /// since every value but that headroom is advisory.
    fn requery_display_hdr_info(&mut self, source: &str) {
        println!("Source: {:?}", source);
        let info = self.surface.display_hdr_info(&self.adapter);
        // Change-gated: a printed line means this `source` changed something.
        if info != self.last_hdr_info {
            report_display_hdr_info(source, &info);
            self.last_hdr_info = info;
        }
    }

    fn render(&mut self) {
        let surface_texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            _ => return,
        };
        let view = surface_texture.texture.create_view(&Default::default());

        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        self.queue.present(surface_texture);
    }
}

/// Events delivered to the winit loop from outside a `WindowEvent`.
enum UserEvent {
    /// The async setup finished; carries the initialized `State`. Boxed to keep
    /// the event small (`State` is large).
    Initialized(Box<State>),
    #[cfg(not(target_arch = "wasm32"))]
    FileSelected(LocalFile),
    /// macOS: the display configuration changed, so re-query the HDR info. See
    /// [`macos::observe_screen_parameter_changes`].
    #[cfg(target_os = "macos")]
    ScreenParametersChanged,

    
}



struct App {
    /// Taken on the first `resumed` call so initialization happens once.
    proxy: Option<EventLoopProxy<UserEvent>>,
    state: Option<State>,
    #[cfg(target_os = "android")]
    selected_file: Option<LocalFile>,
    #[cfg(target_os = "android")]
    picker_requested: bool,
    /// macOS: holds the screen-change observer so it stays registered for the
    /// app's lifetime (dropping it removes the observer).
    #[cfg(target_os = "macos")]
    screen_observer: Option<macos::ScreenObserver>,
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        let proxy = {
            if self.state.is_some() {
                return;
            }
            let Some(proxy) = self.proxy.as_ref().cloned() else { return };
            proxy
        };
        #[cfg(not(target_os = "android"))]
        let Some(proxy) = self.proxy.take() else {
            return;
        };

        // macOS: start observing screen-parameter changes so the display HDR
        // info is re-queried reactively. AppKit posts the notification when the
        // display configuration changes — including the SDR brightness slider,
        // which moves the EDR headroom — and winit doesn't surface it.
        #[cfg(target_os = "macos")]
        {
            self.screen_observer = Some(macos::observe_screen_parameter_changes(proxy.clone()));
        }

        #[cfg_attr(
            not(target_arch = "wasm32"),
            expect(unused_mut, reason = "wasm32 re-assigns to specify canvas")
        )]
        let mut attributes = Window::default_attributes().with_title("wgpu HDR HIF Viewer; double tap to select picture ");

        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::JsCast;
            use winit::platform::web::WindowAttributesExtWebSys;
            let canvas = web_sys::window()
                .unwrap()
                .document()
                .unwrap()
                .get_element_by_id("canvas")
                .expect("the page must have a <canvas id=\"canvas\">")
                .dyn_into::<web_sys::HtmlCanvasElement>()
                .unwrap();
            attributes = attributes.with_canvas(Some(canvas));
        }

        let window = Arc::new(event_loop.create_window(attributes).unwrap());

        // Create the surface here, on the main thread: winit only hands out the
        // raw window handle from the thread that owns the window (on Windows,
        // `window_handle()` errors with `Unavailable` anywhere else).
        //
        // `InstanceDescriptor::new_without_display_handle_from_env` honors
        // `WGPU_BACKEND` (e.g. `vulkan`, `dx12`) so each backend's color-space
        // path can be exercised separately.
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone()).unwrap();

        // The async tail (adapter, device, pipeline) runs off the main thread
        // (native) or in the browser event loop (web); the finished `State`
        // arrives back on the main thread via `user_event`.
        #[cfg(target_os = "android")]
        {
            // Complete initialization before returning to the Android lifecycle.
            // No worker may retain the native window surface after suspension.
            let state = pollster::block_on(State::new(window, instance, surface, proxy));
            self.user_event(event_loop, UserEvent::Initialized(Box::new(state)));
        }
        #[cfg(not(target_os = "android"))]
        spawn(async move {
            let state = State::new(window, instance, surface, proxy.clone()).await;
            let _ = proxy.send_event(UserEvent::Initialized(Box::new(state)));
        });
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        {
            // Dropping State releases the wgpu surface and its GPU resources.
            // The selected file stays alive for the next resume.
            self.state = None;
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Initialized(state) => {
                let mut state = *state;
                // The first display query runs here because it must be on the
                // main thread (see `requery_display_hdr_info`) and `State::new`
                // ran on a worker. It also seeds the baseline later re-queries
                // compare against.
                let info = state.surface.display_hdr_info(&state.adapter);
                report_display_hdr_info("initial query", &info);
                state.last_hdr_info = info;

                state.window.request_redraw();
                self.state = Some(state);
                #[cfg(target_os = "android")]
                if let Some(state) = self.state.as_mut() {
                    if let Some(file) = self.selected_file.as_ref() {
                        if let Err(err) = state.load_hif(&file.path().to_path_buf()) {
                            eprintln!("Could not restore image: {err}");
                        }
                    } else if !self.picker_requested {
                        self.picker_requested = true;
                        state.open_hif_dialog();
                    }
                }
                #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
                if let Some(state) = self.state.as_mut() {
                    state.open_hif_dialog();
                }
            }
            // macOS: the screen changed (HDR toggled, brightness moved, monitor
            // switched). Re-query — the headroom can change our tone-map target.
            #[cfg(target_os = "macos")]
            UserEvent::ScreenParametersChanged => {
                if let Some(state) = self.state.as_mut() {
                    state.requery_display_hdr_info("macOS screen-parameters notification");
                    state.window.request_redraw();
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            UserEvent::FileSelected(file) => {
                let path = file.path().to_path_buf();
                let mut loaded = false;
                if let Some(state) = self.state.as_mut() {
                    match state.load_hif(&path) {
                        Ok(()) => {
                            loaded = true;
                            state.window.request_redraw();
                        }
                        Err(err) => eprintln!("Image loading failed: {err}"),
                    }
                }
                #[cfg(target_os = "android")]
                if loaded || self.state.is_none() {
                    self.selected_file = Some(file);
                }
                #[cfg(not(target_os = "android"))]
                let _ = loaded;
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                state.resize(size);
                // A resize can also land the window on another monitor, so
                // re-query here too.
                state.requery_display_hdr_info("window resized");
                state.window.request_redraw();
            }
            // The main signal for a monitor change. winit doesn't deliver it on
            // Wayland or web, so they won't react (see `requery_display_hdr_info`).
            WindowEvent::Moved(_) => state.requery_display_hdr_info("window moved"),
            #[cfg(not(target_arch = "wasm32"))]
            WindowEvent::CursorMoved { position, .. } => {
                if state.mouse_panning {
                    if let Some(previous) = state.cursor_position {
                        state.pan_mouse(previous, position);
                    }
                }
                state.cursor_position = Some(position);
            }
            #[cfg(not(target_arch = "wasm32"))]
            WindowEvent::CursorLeft { .. } => {
                state.cursor_position = None;
                state.mouse_panning = false;
                state.last_tap = None;
            }
            #[cfg(not(target_arch = "wasm32"))]
            WindowEvent::MouseInput { state: button_state, button: winit::event::MouseButton::Right, .. } => {
                state.mouse_panning = button_state == ElementState::Pressed;
                state.last_tap = None;
            }
            #[cfg(not(target_arch = "wasm32"))]
            WindowEvent::MouseWheel { delta, .. } => {
                use winit::event::MouseScrollDelta;
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 100.0) as f32,
                };
                if steps.is_finite() {
                    let point = state.cursor_position.map(|p| state.screen_point(p)).unwrap_or([0.5, 0.5]);
                    let ratio = (steps.clamp(-10.0, 10.0) * 1.15_f32.ln()).exp();
                    state.move_view(point, point, ratio);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            WindowEvent::MouseInput { state: ElementState::Released, button: winit::event::MouseButton::Left, .. } => {
                if let Some(position) = state.cursor_position {
                    if state.register_tap(position, false) {
                        state.open_hif_dialog();
                    }
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            WindowEvent::Touch(touch) => state.handle_touch(touch),
            WindowEvent::ModifiersChanged(modifiers) => {
                state.modifiers = modifiers.state();
            }
            #[cfg(not(target_arch = "wasm32"))]
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && event.physical_key == PhysicalKey::Code(KeyCode::KeyO)
                    && state.modifiers.control_key() =>
            {
                state.open_hif_dialog()
            }

            
            // Render on demand rather than spinning a continuous redraw loop.
            WindowEvent::RedrawRequested => state.render(),
            _ => {}
        }
    }
}

#[cfg(not(target_os = "android"))]
fn main() {
    #[cfg(not(target_arch = "wasm32"))]
    env_logger::init();
    #[cfg(target_arch = "wasm32")]
    std::panic::set_hook(Box::new(console_error_panic_hook::hook));

    let event_loop = EventLoop::<UserEvent>::with_user_event().build().unwrap();
    run(event_loop);
}

fn run(event_loop: EventLoop<UserEvent>) {
    event_loop.set_control_flow(ControlFlow::Wait);
    let app = App {
        proxy: Some(event_loop.create_proxy()),
        state: None,
        #[cfg(target_os = "android")]
        selected_file: None,
        #[cfg(target_os = "android")]
        picker_requested: false,
        #[cfg(target_os = "macos")]
        screen_observer: None,
    };

    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut app = app;
        event_loop.run_app(&mut app).unwrap();
    }
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        event_loop.spawn_app(app);
    }
}

#[cfg(target_os = "android")]
fn main() {}

#[cfg(target_os = "android")]
pub fn run_android(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .with_android_app(app)
        .build()
        .expect("failed to create Android event loop");
    run(event_loop);
}
