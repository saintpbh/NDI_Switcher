use std::sync::Arc;
use crate::core::gpu_context::GpuContext;
use crate::core::frame::{VideoFrame, PixelFormat};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LayerUniform {
    pub pos: [f32; 2],
    pub scale: [f32; 2],
    pub crop: [f32; 4], // Left, Top, Right, Bottom (0.0 to 1.0)
    pub zoom: f32,
    pub opacity: f32,
    pub _padding: [f32; 2],
}

impl Default for LayerUniform {
    fn default() -> Self {
        Self {
            pos: [0.0, 0.0], // Center
            scale: [2.0, 2.0], // Full screen NDC
            crop: [0.0; 4],
            zoom: 1.0,
            opacity: 1.0,
            _padding: [0.0; 2],
        }
    }
}

pub struct GpuLayer {
    pub frame: Arc<VideoFrame>,
    pub settings: LayerUniform,
}

pub struct GpuCompositor {
    ctx: Arc<GpuContext>,
    render_pipeline: wgpu::RenderPipeline,
    uyvy_pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    bind_group_layout: wgpu::BindGroupLayout,
    
    // Result textures and staging buffers for double-buffering
    output_texture: wgpu::Texture,
    output_view: wgpu::TextureView,
    staging_buffers: [wgpu::Buffer; 2],
    active_buffer_idx: std::cell::Cell<usize>,
    padded_width: u32,
    
    // Mapping state tracking for each staging buffer
    buffer_mapped_flags: [std::sync::Arc<std::sync::atomic::AtomicBool>; 2],
    
    // Cache for the last completed read to support 1-frame latency async readback
    last_read_data: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
}

impl GpuCompositor {
    pub fn new(ctx: Arc<GpuContext>, width: u32, height: u32) -> Self {
        let shader = ctx.device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));

        let bind_group_layout = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Compositor Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Compositor Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let render_pipeline = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Standard Render Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let uyvy_pipeline = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("UYVY Render Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_uyvy"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let output_texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Output Texture"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let output_view = output_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let bytes_per_pixel = 4;
        let padded_width = (width as f32 / 64.0).ceil() as u32 * 64;
        let buffer_size = (padded_width * height * bytes_per_pixel) as wgpu::BufferAddress;
        
        let staging_buffer_a = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Staging Buffer A"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let staging_buffer_b = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Staging Buffer B"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        Self {
            ctx,
            render_pipeline,
            uyvy_pipeline,
            sampler,
            bind_group_layout,
            output_texture,
            output_view,
            staging_buffers: [staging_buffer_a, staging_buffer_b],
            active_buffer_idx: std::cell::Cell::new(0),
            padded_width,
            buffer_mapped_flags: [
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            ],
            last_read_data: std::sync::Arc::new(std::sync::Mutex::new(vec![0; (width * height * 4) as usize])),
        }
    }

    pub fn compose(&self, layers: &[GpuLayer]) -> Vec<u8> {
        let mut encoder = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Compositor Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.output_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            for layer in layers {
                self.draw_layer(&mut render_pass, layer);
            }
        }

        // 1. Copy current render to the ACTIVE staging buffer
        let bytes_per_pixel = 4;
        let current_buf_idx = self.active_buffer_idx.get();
        let staging_buffer_ref = &self.staging_buffers[current_buf_idx];
        let mapped_flag = &self.buffer_mapped_flags[current_buf_idx];
        
        // Safety unmap ONLY IF the flag is true. This prevents both "still mapped" and "not mapped" panics.
        if mapped_flag.load(std::sync::atomic::Ordering::SeqCst) {
            staging_buffer_ref.unmap();
            mapped_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.output_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: staging_buffer_ref,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_width * bytes_per_pixel),
                    rows_per_image: None,
                },
            },
            self.output_texture.size(),
        );

        self.ctx.queue.submit(Some(encoder.finish()));

        // 2. Start asynchronous mapping for the buffer we just copied to
        let target_buffer = self.staging_buffers[current_buf_idx].clone();
        let last_data_clone = self.last_read_data.clone();
        let padded_w = self.padded_width;
        let output_w = self.output_texture.width();
        let output_h = self.output_texture.height();
        let mapped_flag_clone = mapped_flag.clone();

        // Mark as mapped BEFORE starting the async call
        mapped_flag.store(true, std::sync::atomic::Ordering::SeqCst);

        let buffer_for_map = target_buffer.clone();
        buffer_for_map.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            if let Ok(()) = result {
                let data = target_buffer.slice(..).get_mapped_range();
                let mut p_result = Vec::with_capacity((output_w * output_h * bytes_per_pixel) as usize);
                
                if padded_w == output_w {
                    p_result.extend_from_slice(&data[..(output_w * output_h * bytes_per_pixel) as usize]);
                } else {
                    for row in data.chunks_exact((padded_w * bytes_per_pixel) as usize) {
                        p_result.extend_from_slice(&row[.. (output_w * bytes_per_pixel) as usize]);
                    }
                }
                
                let mut lock = last_data_clone.lock().unwrap();
                *lock = p_result;
                drop(data);
                target_buffer.unmap();
                mapped_flag_clone.store(false, std::sync::atomic::Ordering::SeqCst);
            } else {
                mapped_flag_clone.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        });

        // Toggle buffer for next time
        self.active_buffer_idx.set((current_buf_idx + 1) % 2);
        
        // We MUST poll the device to ensure the callbacks are eventually called.
        self.ctx.device.poll(wgpu::Maintain::Poll);

        // 3. Return the LATEST available data from previous frames
        let lock = self.last_read_data.lock().unwrap();
        lock.clone()
    }

    fn draw_layer<'a>(&'a self, render_pass: &mut wgpu::RenderPass<'a>, layer: &GpuLayer) {
        let frame = &layer.frame;
        let (format, width) = match frame.format {
            PixelFormat::Uyvy => (wgpu::TextureFormat::Rgba8Unorm, frame.width / 2),
            _ => (wgpu::TextureFormat::Rgba8Unorm, frame.width),
        };

        let texture = self.ctx.device.create_texture(
            &wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width, height: frame.height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
        );

        self.ctx.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &frame.data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d { width, height: frame.height, depth_or_array_layers: 1 },
        );

        let uniform_buffer = self.ctx.device.create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("Layer Uniform Buffer"),
                contents: bytemuck::cast_slice(&[layer.settings]),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            }
        );

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: uniform_buffer.as_entire_binding() },
            ],
            label: None,
        });

        let pipeline = if matches!(frame.format, PixelFormat::Uyvy) {
            &self.uyvy_pipeline
        } else {
            &self.render_pipeline
        };

        render_pass.set_pipeline(pipeline);
        render_pass.set_bind_group(0, &bind_group, &[]);
        render_pass.draw(0..4, 0..1);
    }
}
