//! The nebula on the track one sets a level on: the higher the level, the
//! denser it is and the more stars go by; at the last one it drifts out of the
//! track. Drawn over a track and its fill, which are there without it, too.

use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, wgpu};
use serde_json::Value as JsonValue;

/// Points: how much further than the row the view goes on every side, the row
/// the knob is in, and in it the track.
pub const OUT: f32 = 18.0;
pub const ROW: f32 = 44.0;
pub const TRACK: f32 = 34.0;
/// The last step is a round of its own at the end, this far from the track.
pub const LAST: f32 = 38.0;
pub const GAP: f32 = 10.0;
/// From the end of the track to the middle of the knob at the first step.
pub const INSET: f32 = 26.0;

const STEPS: usize = 5;

#[derive(Default)]
pub struct Nebula {
    at: usize,
    still: bool,
    /// How dense, the middle of the knob, and how much it is the last step.
    now: Option<[f32; 3]>,
    speed: [f32; 3],
    moving: bool,
    /// The time of the last frame, and of the nebula: denser ones are faster.
    seen: f32,
    time: f32,
    gpu: Option<Gpu>,
}

struct Gpu {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bound: wgpu::BindGroup,
}

impl Nebula {
    fn goal(&self, wide: f32) -> [f32; 3] {
        let last = STEPS - 1;
        let edge = if self.at == last {
            wide - LAST / 2.0
        } else {
            let track = wide - LAST - GAP;
            INSET + (track - 2.0 * INSET) * self.at as f32 / (last - 1) as f32
        };
        [self.at as f32 / last as f32, edge, if self.at == last { 1.0 } else { 0.0 }]
    }

    fn step(&mut self, goal: [f32; 3], by: f32) {
        let Some(now) = &mut self.now else {
            self.now = Some(goal);
            return;
        };
        self.moving = false;
        // It catches slower than the knob goes.
        for ((now, speed), (goal, (pull, near))) in
            now.iter_mut().zip(&mut self.speed).zip(goal.into_iter().zip([(9.0_f32, 0.002), (24.0, 0.05), (10.0, 0.002)]))
        {
            // Critically damped, and exact for any length of a frame.
            let off = *now - goal;
            let rest = *speed + pull * off;
            let fade = (-pull * by).exp();
            *now = goal + (off + rest * by) * fade;
            *speed = (*speed - pull * rest * by) * fade;
            if (*now - goal).abs() < near && speed.abs() < near * 10.0 {
                (*now, *speed) = (goal, 0.0);
            } else {
                self.moving = true;
            }
        }
    }
}

impl GpuRenderer for Nebula {
    fn prepare(&mut self, _: &GpuContext<'_>) {
        self.gpu = None;
    }

    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>) {
        match name {
            "at" => self.at = value.and_then(JsonValue::as_u64).map_or(0, |v| v as usize).min(STEPS - 1),
            "still" => self.still = value.and_then(JsonValue::as_bool).unwrap_or(false),
            _ => {}
        }
    }

    fn animating(&self) -> bool {
        !self.still || self.moving
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let format = frame.format();
        if self.gpu.as_ref().is_none_or(|gpu| gpu.format != format) {
            self.gpu = Some(Gpu::new(frame.device(), format));
        }
        let scale = frame.scale().max(0.1);
        let wide = frame.width() as f32 / scale - 2.0 * OUT;
        let clock = frame.time().as_secs_f32();
        let by = (clock - self.seen).clamp(0.0, 0.05);
        self.seen = clock;
        let goal = self.goal(wide);
        if self.still {
            (self.now, self.moving, self.time) = (Some(goal), false, 7.0);
        } else {
            self.step(goal, by);
        }
        let [heat, edge, last] = self.now.unwrap_or(goal);
        if !self.still {
            // Far on, the noise would get coarse.
            self.time = (self.time + by * (0.75 + 0.55 * heat)) % 600.0;
        }
        let words: [f32; 8] = [scale, self.time, heat, edge, last, OUT, wide, 0.0];
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let gpu = self.gpu.as_ref().unwrap();
        frame.queue().write_buffer(&gpu.uniforms, 0, &bytes);
        let target = frame.target().clone();
        let mut pass = frame.encoder().begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("nebula"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&gpu.pipeline);
        pass.set_bind_group(0, &gpu.bound, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl Gpu {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nebula"),
            source: wgpu::ShaderSource::Wgsl(include_str!("nebula.wgsl").into()),
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nebula"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nebula"),
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("corner"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("drift"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let bound = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nebula"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
        });
        Self { format, pipeline, uniforms, bound }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use nsh_gpu::GpuFrameParts;

    use super::*;

    const WIDE: u32 = 333 + 2 * OUT as u32;
    const HIGH: u32 = (ROW + 2.0 * OUT) as u32;
    const SCALE: u32 = 3;

    fn drawn(device: &wgpu::Device, queue: &wgpu::Queue, nebula: &mut Nebula, time: f32) -> Vec<u8> {
        // A row of a copy is a multiple of 256 bytes.
        let (w, h) = (WIDE * SCALE, HIGH * SCALE);
        let row = (w * 4).next_multiple_of(256);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let view = target.create_view(&Default::default());
        let mut events = Vec::new();
        nebula.render(&mut GpuFrame::new(GpuFrameParts::new(
            device,
            queue,
            &view,
            format,
            (w, h),
            SCALE as f32,
            Duration::from_secs_f32(time),
            &mut encoder,
            &mut events,
        )));
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &out,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            size,
        );
        queue.submit([encoder.finish()]);
        out.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = out.slice(..).get_mapped_range().unwrap();
        bytes.chunks(row as usize).flat_map(|r| r[..(w * 4) as usize].to_vec()).collect()
    }

    /// `COMET_NEBULA=<folder>` keeps the pictures.
    #[test]
    fn it_leaves_the_track_at_the_last_step_only() {
        let instance = wgpu::Instance::default();
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else { return };
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let keep = std::env::var("COMET_NEBULA").ok();
        let mut stars = Vec::new();
        for at in 0..STEPS {
            let mut nebula = Nebula::default();
            nebula.set_prop("at", Some(&JsonValue::from(at)));
            let (mut out, mut bright) = (0, 0);
            for frame in 0..36 {
                let pixels = drawn(&device, &queue, &mut nebula, (frame + 1) as f32 / 30.0);
                let row = (WIDE * SCALE * 4) as usize;
                let top = ((OUT + (ROW - TRACK) / 2.0) as u32 * SCALE) as usize - 3;
                out += pixels[..top * row].iter().skip(3).step_by(4).filter(|a| **a > 128).count();
                bright += pixels.chunks(4).filter(|p| p[0] > 190 && p[1] > 190).count();
                if let Some(to) = &keep
                    && (frame % 12 == 11 || at == STEPS - 1)
                {
                    std::fs::write(format!("{to}/{at}-{frame:02}.rgba"), &pixels).unwrap();
                }
            }
            assert_eq!(out > 0, at == STEPS - 1, "step {at}: {out} outside");
            stars.push(bright);
        }
        assert!(stars.is_sorted(), "{stars:?}");
    }

    #[test]
    fn it_comes_to_the_knob() {
        let mut nebula = Nebula::default();
        nebula.step(nebula.goal(333.0), 0.016);
        nebula.at = 4;
        let goal = nebula.goal(333.0);
        let mut frames = 0;
        while nebula.now != Some(goal) {
            nebula.step(goal, 1.0 / 120.0);
            frames += 1;
            assert!(frames < 400);
        }
        assert_eq!(goal[1], 314.0);
        assert!(!nebula.moving);
    }
}
