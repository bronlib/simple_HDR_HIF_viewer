use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use eframe::{egui, egui_wgpu, epaint::PaintCallbackInfo, wgpu};
use egui_wgpu::{Callback, CallbackResources, CallbackTrait, RenderState, ScreenDescriptor};
use wgpu::util::DeviceExt;

use crate::image_transforms::decode_hif::RgbImageNits;

struct GpuImage {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    params: wgpu::Buffer,
    _texture: wgpu::Texture,
    rotation: Arc<AtomicBool>,
}

/// GPU resources for drawing the decoded BT.2020 image into an eframe WGPU surface.
pub struct HdrImageRenderer {
    gpu: Arc<GpuImage>,
    pub width: u32,
    pub height: u32,
}

impl HdrImageRenderer {
    pub fn new(
        state: &RenderState,
        image: &RgbImageNits,
        rotation: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let device = &state.device;
        let queue = &state.queue;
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
        let view = texture.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("HDR image sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));

        // The eframe surface selector requests linear scRGB when supported.
        // That keeps egui controls and image output in a compatible linear space.
        let mode =
            u32::from(state.target_color_space == wgpu::SurfaceColorSpace::ExtendedSrgbLinear);
        let params_data: [u32; 8] = [
            mode,
            u32::from(mode == 0 && !state.target_format.is_srgb()),
            (image.width as f32 / image.height as f32).to_bits(),
            (image.width as f32 / image.height as f32).to_bits(),
            image.source_peak_nits.to_bits(),
            0,
            0,
            0,
        ];
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("HDR image uniforms"),
            contents: params_data.map(u32::to_ne_bytes).as_flattened(),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("HDR image bindings"),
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
            label: Some("HDR image bind group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("HDR image pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("HDR image pipeline"),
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
                targets: &[Some(state.target_format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        Ok(Self {
            gpu: Arc::new(GpuImage {
                pipeline,
                bind_group,
                params,
                _texture: texture,
                rotation,
            }),
            width: image.width,
            height: image.height,
        })
    }

    pub fn paint_shape(&self, rect: egui::Rect) -> egui::Shape {
        egui::Shape::Callback(Callback::new_paint_callback(
            rect,
            HdrPaintCallback {
                gpu: Arc::clone(&self.gpu),
            },
        ))
    }

    pub fn set_rotated(&self, rotated: bool) {
        self.gpu.rotation.store(rotated, Ordering::Relaxed);
    }

    pub fn set_surface_aspect(&self, queue: &wgpu::Queue, aspect: f32) {
        queue.write_buffer(&self.gpu.params, 12, &aspect.to_ne_bytes());
    }
}

struct HdrPaintCallback {
    gpu: Arc<GpuImage>,
}

impl CallbackTrait for HdrPaintCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        _resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        queue.write_buffer(
            &self.gpu.params,
            20,
            &u32::from(self.gpu.rotation.load(Ordering::Relaxed)).to_ne_bytes(),
        );
        Vec::new()
    }

    fn paint(
        &self,
        _info: PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _resources: &CallbackResources,
    ) {
        pass.set_pipeline(&self.gpu.pipeline);
        pass.set_bind_group(0, &self.gpu.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}
