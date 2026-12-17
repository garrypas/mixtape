//! Draws the effects off screen with wgpu and reads each frame back.
//!
//! Each effect on show keeps two frames of its own, each drawn from the other, so trails work
//! and two effects being mixed don't smear into each other. A last pass mixes the two, lays the
//! caption over and applies the export fade.

use std::collections::HashMap;

use crate::effects::{EFFECTS, source};

/// How many samples of the sound wave the effects can see.
pub const WAVE_SAMPLES: usize = 256;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The effect shaders' inputs, in the order of their uniform block.
#[derive(Clone, Copy, Debug, Default)]
pub struct Inputs {
    pub phase: f32,
    pub kick: f32,
    pub swing: f32,
    pub ripple: f32,
    pub ripple_strength: f32,
    pub seconds: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub energy: f32,
    pub beat: f32,
    pub tint: f32,
    pub variant: f32,
    pub flip: f32,
    pub zoom: f32,
}

/// One effect on show: drawn for one song.
pub struct Draw {
    /// Which song (each keeps its own trails), and its effect.
    pub song: usize,
    pub effect: usize,
    pub inputs: Inputs,
}

struct Slot {
    song: usize,
    effect: usize,
    views: [wgpu::TextureView; 2],
    uniforms: wgpu::Buffer,
    /// `groups[i]` reads frame `i` (to draw into the other).
    groups: [wgpu::BindGroup; 2],
    /// The frame drawn last.
    current: usize,
}

const PRESENT: &str = r#"
struct Show { size: vec2<f32>, share: f32, caption: f32, fade: f32, pad0: f32, pad1: f32, pad2: f32 };
@group(0) @binding(0) var<uniform> show: Show;
@group(0) @binding(1) var first: texture_2d<f32>;
@group(0) @binding(2) var second: texture_2d<f32>;
@group(0) @binding(3) var words: texture_2d<f32>;

// One triangle that covers the whole picture.
@vertex fn corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
  let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
  let y = f32(i & 2u) * 2.0 - 1.0;
  return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment fn present(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
  let p = vec2<i32>(at.xy);
  var c = mix(textureLoad(first, p, 0).rgb, textureLoad(second, p, 0).rgb, show.share);
  let w = textureLoad(words, p, 0);
  c = c * (1.0 - w.a * show.caption) + w.rgb * show.caption;
  return vec4<f32>(c * show.fade, 1.0);
}
"#;

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    width: u32,
    height: u32,
    corner: wgpu::ShaderModule,
    effect_layout: wgpu::BindGroupLayout,
    effect_pipeline_layout: wgpu::PipelineLayout,
    pipelines: HashMap<usize, wgpu::RenderPipeline>,
    present_layout: wgpu::BindGroupLayout,
    present: wgpu::RenderPipeline,
    present_uniforms: wgpu::Buffer,
    sampler: wgpu::Sampler,
    wave: wgpu::Texture,
    wave_view: wgpu::TextureView,
    caption: wgpu::Texture,
    caption_view: wgpu::TextureView,
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
    readback: wgpu::Buffer,
    padded_row: u32,
    slots: Vec<Slot>,
}

impl Gpu {
    /// Fails if there's no graphics card wgpu can use.
    pub fn new(width: u32, height: u32) -> Result<Gpu, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| format!("No graphics card is available for the video ({e})."))?;
        let limits = adapter.limits();
        if width > limits.max_texture_dimension_2d || height > limits.max_texture_dimension_2d {
            return Err(format!(
                "The graphics card can't draw pictures {width}×{height} pixels big."
            ));
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("video"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(limits),
            ..Default::default()
        }))
        .map_err(|e| format!("Couldn't start the graphics card for the video ({e})."))?;

        let corner = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("present"),
            source: wgpu::ShaderSource::Wgsl(PRESENT.into()),
        });
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let uniform_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let effect_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effect"),
            entries: &[
                uniform_entry,
                texture_entry(1),
                texture_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let effect_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("effect"),
                bind_group_layouts: &[Some(&effect_layout)],
                immediate_size: 0,
            });
        let present_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("present"),
            entries: &[
                uniform_entry,
                texture_entry(1),
                texture_entry(2),
                texture_entry(3),
            ],
        });
        let present_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("present"),
                bind_group_layouts: &[Some(&present_layout)],
                immediate_size: 0,
            });
        let present = pipeline(
            &device,
            &present_pipeline_layout,
            &corner,
            &corner,
            "present",
        );
        let present_uniforms = uniform_buffer(&device, 32);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let texture = |w, h, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let sampled = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let wave = texture(
            WAVE_SAMPLES as u32,
            1,
            wgpu::TextureFormat::R8Unorm,
            sampled,
        );
        let caption = texture(width, height, FORMAT, sampled);
        let output = texture(
            width,
            height,
            FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let padded_row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: padded_row as u64 * height as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Gpu {
            wave_view: wave.create_view(&Default::default()),
            caption_view: caption.create_view(&Default::default()),
            output_view: output.create_view(&Default::default()),
            device,
            queue,
            width,
            height,
            corner,
            effect_layout,
            effect_pipeline_layout,
            pipelines: HashMap::new(),
            present_layout,
            present,
            present_uniforms,
            sampler,
            wave,
            caption,
            output,
            readback,
            padded_row,
            slots: vec![],
        })
    }

    /// Replaces the caption (a full frame, premultiplied RGBA, as `caption::draw` makes it).
    pub fn set_caption(&mut self, rgba: &[u8]) {
        self.queue.write_texture(
            self.caption.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.width * 4),
                rows_per_image: Some(self.height),
            },
            self.caption.size(),
        );
    }

    fn slot(&mut self, song: usize, effect: usize) -> usize {
        if let Some(i) = self
            .slots
            .iter()
            .position(|s| s.song == song && s.effect == effect)
        {
            return i;
        }
        let frames: [wgpu::TextureView; 2] = std::array::from_fn(|_| {
            self.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("frame"),
                    size: self.output.size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        });
        let uniforms = uniform_buffer(&self.device, 80);
        let groups = std::array::from_fn(|i| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("effect"),
                layout: &self.effect_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniforms.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&frames[i]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&self.wave_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        });
        self.slots.push(Slot {
            song,
            effect,
            views: frames,
            uniforms,
            groups,
            current: 0,
        });
        self.slots.len() - 1
    }

    fn pipeline(&mut self, effect: usize) -> &wgpu::RenderPipeline {
        if !self.pipelines.contains_key(&effect) {
            let module = self
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(EFFECTS[effect].id),
                    source: wgpu::ShaderSource::Glsl {
                        shader: source(&EFFECTS[effect]).into(),
                        stage: wgpu::naga::ShaderStage::Fragment,
                        defines: &[],
                    },
                });
            let p = pipeline(
                &self.device,
                &self.effect_pipeline_layout,
                &self.corner,
                &module,
                "main",
            );
            self.pipelines.insert(effect, p);
        }
        &self.pipelines[&effect]
    }

    /// Draws the next frame into `out` (RGBA, `width * height * 4` bytes, top row first): the
    /// first effect, with `share` (0-1) of the second over it, the caption over that at
    /// `caption` opacity, all faded by `fade` (0-1). `wave` holds [`WAVE_SAMPLES`] values, -1 to 1.
    pub fn draw(
        &mut self,
        first: &Draw,
        second: Option<(&Draw, f32)>,
        wave: &[f32],
        caption: f32,
        fade: f32,
        out: &mut Vec<u8>,
    ) -> Result<(), String> {
        // Forget effects no longer on show.
        let keep = |s: &Slot| {
            (s.song, s.effect) == (first.song, first.effect)
                || second.is_some_and(|(d, _)| (s.song, s.effect) == (d.song, d.effect))
        };
        self.slots.retain(keep);

        let bytes: Vec<u8> = wave
            .iter()
            .take(WAVE_SAMPLES)
            .map(|v| ((v + 1.0) * 127.5).round().clamp(0.0, 255.0) as u8)
            .collect();
        self.queue.write_texture(
            self.wave.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(WAVE_SAMPLES as u32),
                rows_per_image: Some(1),
            },
            self.wave.size(),
        );

        let mut encoder = self.device.create_command_encoder(&Default::default());
        let under = self.effect(&mut encoder, first);
        let (over, share) = match second {
            Some((d, share)) => (self.effect(&mut encoder, d), share),
            None => (under, 0.0),
        };

        let (w, h) = (self.width as f32, self.height as f32);
        let show = [w, h, share, caption, fade, 0.0, 0.0, 0.0];
        self.queue
            .write_buffer(&self.present_uniforms, 0, bytemuck::cast_slice(&show));
        let slot_view = |i: usize| {
            let s = &self.slots[i];
            &s.views[s.current]
        };
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("present"),
            layout: &self.present_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.present_uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(slot_view(under)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(slot_view(over)),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.caption_view),
                },
            ],
        });
        pass(&mut encoder, &self.output_view, &self.present, &group);
        encoder.copy_texture_to_buffer(
            self.output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: Some(self.height),
                },
            },
            self.output.size(),
        );
        self.queue.submit([encoder.finish()]);

        let slice = self.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("The graphics card stopped ({e})."))?;
        rx.recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("Couldn't read the picture back ({e})."))?;
        {
            let data = slice
                .get_mapped_range()
                .map_err(|e| format!("Couldn't read the picture back ({e})."))?;
            let row = self.width as usize * 4;
            out.clear();
            out.reserve(row * self.height as usize);
            for y in 0..self.height as usize {
                let start = y * self.padded_row as usize;
                out.extend_from_slice(&data[start..start + row]);
            }
        }
        self.readback.unmap();
        Ok(())
    }

    /// Records one effect's next frame; returns its slot.
    fn effect(&mut self, encoder: &mut wgpu::CommandEncoder, d: &Draw) -> usize {
        let i = self.slot(d.song, d.effect);
        self.pipeline(d.effect);
        let n = &d.inputs;
        let values: [f32; 20] = [
            self.width as f32,
            self.height as f32,
            n.phase,
            n.kick,
            n.swing,
            n.ripple,
            n.ripple_strength,
            n.seconds,
            n.bass,
            n.mid,
            n.treble,
            n.energy,
            n.beat,
            n.tint,
            n.variant,
            n.flip,
            n.zoom,
            0.0,
            0.0,
            0.0,
        ];
        let slot = &mut self.slots[i];
        self.queue
            .write_buffer(&slot.uniforms, 0, bytemuck::cast_slice(&values));
        let from = slot.current;
        let to = 1 - from;
        pass(
            encoder,
            &slot.views[to],
            &self.pipelines[&d.effect],
            &slot.groups[from],
        );
        slot.current = to;
        i
    }
}

fn uniform_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("inputs"),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    vertex: &wgpu::ShaderModule,
    fragment: &wgpu::ShaderModule,
    entry: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: vertex,
            entry_point: Some("corner"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: fragment,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(FORMAT.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn pass(
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    group: &wgpu::BindGroup,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..3, 0..1);
}
