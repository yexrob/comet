//! Draws the screen: its picture where the page wants it, the pointer over
//! it, and its colors, blurred, around it. Of a window it only draws the
//! picture, and when another one shows it slides in while the last goes out.

use std::{f32::consts::TAU, time::Duration};

use comet_core::rfb::{Cursor, Rect, Screen};
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, wgpu};

use crate::{
    Glass, Place, Shown,
    film::{Film, Picture},
    plane::{self, Planes},
    room::Extent,
};

/// How many colors the blur behind the picture is made of.
const GLOW: (u32, u32) = (5, 8);
const RADIUS: f32 = 8.0;
/// How long one slides in for another, in seconds.
const SLIDE: f32 = 0.36;

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    size: [f32; 2],
    radius: f32,
    dark: f32,
    picture: [f32; 4],
    pointer: [f32; 4],
    film: f32,
    linear: f32,
    crop: [f32; 2],
}

pub struct Painter {
    glass: Glass,
    gpu: Option<Gpu>,
    /// Where the picture is, on its way to where it should be.
    at: Place,
    speed: Place,
    placed: bool,
    moving: bool,
    last: Duration,
    /// The how manieth thing it is that shows.
    turn: Option<u64>,
    slide: Option<Slide>,
}

/// One window makes way for another.
struct Slide {
    /// What goes, as it was drawn last.
    was: Option<(Uniforms, wgpu::Buffer, wgpu::BindGroup)>,
    /// Where the other comes from: the left with -1, the right with 1.
    side: f32,
    /// In seconds.
    since: f32,
}

impl Slide {
    /// How far the new one is still away, in widths of the view.
    fn left(&self) -> f32 {
        self.side * (1.0 - (self.since / SLIDE).min(1.0)).powi(3)
    }
}

impl Painter {
    pub fn new(glass: Glass) -> Self {
        Self {
            glass,
            gpu: None,
            at: Place::default(),
            speed: Place::default(),
            placed: false,
            moving: false,
            last: Duration::ZERO,
            turn: None,
            slide: None,
        }
    }

    /// A spring without overshoot, solved exactly, so that a late frame does
    /// no harm.
    fn step(&mut self, to: Place, now: bool, dt: f32) {
        if now || !self.placed {
            (self.at, self.speed, self.moving, self.placed) = (to, Place::default(), false, to.scale > 0.0);
            return;
        }
        let w = TAU / 0.4;
        let fall = (-w * dt).exp();
        let axis = |at: &mut f32, speed: &mut f32, to: f32| {
            let off = *at - to;
            let b = *speed + w * off;
            *at = to + (off + b * dt) * fall;
            *speed = (*speed - w * b * dt) * fall;
        };
        axis(&mut self.at.x, &mut self.speed.x, to.x);
        axis(&mut self.at.y, &mut self.speed.y, to.y);
        axis(&mut self.at.scale, &mut self.speed.scale, to.scale);
        let near = (self.at.x - to.x).abs() < 0.1
            && (self.at.y - to.y).abs() < 0.1
            && (self.at.scale / to.scale - 1.0).abs() < 0.0003;
        if near {
            self.at = to;
            self.speed = Place::default();
        }
        self.moving = !near;
    }
}

impl GpuRenderer for Painter {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        self.gpu = None;
        self.glass.0.lock().unwrap().waker = Some(cx.waker());
    }

    fn animating(&self) -> bool {
        self.moving || self.slide.is_some()
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let format = frame.format();
        if self.gpu.as_ref().is_none_or(|gpu| gpu.format != format) {
            self.gpu = Some(Gpu::new(frame.device(), frame.queue(), format));
        }
        let (screen, to, mut now, pointer) = {
            let mut state = self.glass.0.lock().unwrap();
            (state.screen.clone(), state.to, std::mem::take(&mut state.now), state.pointer)
        };
        let time = frame.time();
        let dt = time.saturating_sub(self.last).as_secs_f32().min(0.05);
        self.last = time;
        if let Some(slide) = &mut self.slide {
            slide.since += dt;
        }
        self.slide.take_if(|slide| slide.since >= SLIDE);

        let (scale, wide, high) = (frame.scale(), frame.width() as f32, frame.height() as f32);
        let (device, queue) = (frame.device().clone(), frame.queue().clone());
        let mut gpu = self.gpu.take().expect("made above");
        let mut uniforms =
            Uniforms { size: [wide, high], radius: RADIUS * scale, dark: 0.42, crop: [1.0; 2], ..Default::default() };
        let mut ready = false;
        // It fits the phone, and there is nothing around it.
        let mut alone = false;
        if let Some(screen) = screen {
            // Which part of it the picture is, and how many of its pixels a
            // point of the computer's takes.
            let (left, top, wide, high, point) = match screen {
                Shown::Pixels(screen) => {
                    let mut screen = screen.lock().unwrap();
                    ready = screen.updates > 0 && gpu.take(&device, &queue, &mut screen, time);
                    let (wide, high) = (screen.width.into(), screen.height.into());
                    self.step(to.place(Extent { wide, high, ..Extent::default() }), now, dt);
                    (0.0, 0.0, wide, high, 1.0)
                }
                Shown::Film(film) => {
                    let film = film.lock().unwrap();
                    if let was = self.turn.replace(film.turn)
                        && was != Some(film.turn)
                    {
                        now = true;
                        let gone = gpu.goes(&device);
                        // On a new page there is nothing to slide away.
                        self.slide = (film.side != 0 && was.is_some()).then(|| Slide { was: gone, side: film.side.into(), since: 0.0 });
                    }
                    ready = gpu.take_film(&device, &queue, &film, time);
                    self.step(to.place(film.shot.extent()), now, dt);
                    alone = !film.shot.is_desktop();
                    if matches!(film.shot.picture, Some(Picture::Film(_))) {
                        uniforms.film = 1.0;
                        uniforms.linear = f32::from(u8::from(format.is_srgb()));
                    }
                    let (wide, high) = (film.shot.width as f32, film.shot.height as f32);
                    match film.shot.part {
                        Some(part) => {
                            let (across, down) = (gpu.picture.width() as f32, gpu.picture.height() as f32);
                            uniforms.crop = [part.wide * part.dots / across, part.high * part.dots / down].map(|n| n.min(1.0));
                            (part.x, part.y, part.wide, part.high, 1.0)
                        }
                        None => (0.0, 0.0, wide, high, wide / film.shot.points.0.max(1.0) as f32),
                    }
                }
            };
            let k = self.at.scale * scale;
            let away = self.slide.as_ref().map_or(0.0, Slide::left) * uniforms.size[0];
            let (x, y) = (self.at.x * scale + away, self.at.y * scale);
            uniforms.picture = [x + left * k, y + top * k, wide * k, high * k];
            if alone {
                uniforms.radius = 0.0;
            }
            // The pointer keeps a size that can be seen.
            let (w, h, hot) = gpu.arrow;
            let size = if gpu.own_arrow { (k * point).clamp(0.55 * scale, 1.6 * scale) } else { scale };
            uniforms.pointer = [
                x + pointer.0 * k - hot.0 * size,
                y + pointer.1 * k - hot.1 * size,
                w * size,
                h * size,
            ];
        }
        queue.write_buffer(&gpu.uniforms, 0, bytemuck::bytes_of(&uniforms));
        gpu.drawn = ready.then_some(uniforms);
        // What goes leaves on the other side.
        let going = self.slide.as_ref().and_then(|slide| {
            let (mut last, buffer, bindings) = slide.was.clone()?;
            last.size = uniforms.size;
            last.picture[0] += (slide.left() - slide.side) * uniforms.size[0];
            queue.write_buffer(&buffer, 0, bytemuck::bytes_of(&last));
            Some(bindings)
        });
        let ground = if alone { wgpu::Color::BLACK } else { wgpu::Color { r: 0.035, g: 0.039, b: 0.051, a: 1.0 } };

        let target = frame.target().clone();
        let mut pass = frame.encoder().begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("screen"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(ground),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [back, desk, arrow] = &gpu.pipelines;
        if let Some(bindings) = &going {
            pass.set_bind_group(0, bindings, &[]);
            pass.set_pipeline(desk);
            pass.draw(0..4, 0..1);
        }
        if ready {
            pass.set_bind_group(0, &gpu.bindings, &[]);
            for (pipeline, only) in [(back, false), (desk, true), (arrow, false)] {
                if only || !alone {
                    pass.set_pipeline(pipeline);
                    pass.draw(0..4, 0..1);
                }
            }
        }
        drop(pass);
        self.gpu = Some(gpu);
    }
}

struct Gpu {
    format: wgpu::TextureFormat,
    pixels: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    /// Behind, the picture, the pointer.
    pipelines: [wgpu::RenderPipeline; 3],
    uniforms: wgpu::Buffer,
    sampler: wgpu::Sampler,
    picture: wgpu::Texture,
    /// The colors of a picture that has them apart.
    tint: wgpu::Texture,
    planes: Option<Planes>,
    pointer: wgpu::Texture,
    glow: wgpu::Texture,
    bindings: wgpu::BindGroup,
    generation: u64,
    looks: u64,
    cursor: Option<Cursor>,
    /// The pointer's size and the point in it that points.
    arrow: (f32, f32, (f32, f32)),
    /// The pointer is the computer's own, in its pixels.
    own_arrow: bool,
    glowed: Option<Duration>,
    /// What was drawn last.
    drawn: Option<Uniforms>,
}

fn texture(device: &wgpu::Device, format: wgpu::TextureFormat, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn upload(queue: &wgpu::Queue, to: &wgpu::Texture, pixels: &[u8], stride: u32, rect: Rect) {
    if rect.w == 0 || rect.h == 0 {
        return;
    }
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: to,
            mip_level: 0,
            origin: wgpu::Origin3d { x: rect.x.into(), y: rect.y.into(), z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: u64::from(rect.y) * u64::from(stride) * 4 + u64::from(rect.x) * 4,
            bytes_per_row: Some(stride * 4),
            rows_per_image: None,
        },
        wgpu::Extent3d { width: rect.w.into(), height: rect.h.into(), depth_or_array_layers: 1 },
    );
}

/// A black arrow with a white edge, for a server that sends no pointer.
fn arrow() -> (u32, u32, Vec<u8>) {
    const LOOK: [&str; 19] = [
        "o...........", "oo..........", "oxo.........", "oxxo........", "oxxxo.......", "oxxxxo......", "oxxxxxo.....",
        "oxxxxxxo....", "oxxxxxxxo...", "oxxxxxxxxo..", "oxxxxxxxxxo.", "oxxxxxxooooo", "oxxxoxxo....", "oxxo.oxxo...",
        "oxo..oxxo...", "oo....oxxo..", "......oxxo..", ".......oo...", "............",
    ];
    let pixels = LOOK
        .iter()
        .flat_map(|row| row.bytes())
        .flat_map(|c| match c {
            b'x' => [12, 12, 14, 255],
            b'o' => [255, 255, 255, 255],
            _ => [255, 255, 255, 0],
        })
        .collect();
    (12, 19, pixels)
}

impl Gpu {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        // The bytes go through as they are.
        let pixels = if format.is_srgb() { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm };
        let image = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                image(2),
                image(3),
                image(4),
                image(5),
            ],
        });
        let all = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipelines = [("back", "paint_back"), ("desk", "paint_desk"), ("arrow", "paint_arrow")].map(|(vertex, fragment)| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vertex),
                layout: Some(&all),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let uniforms = uniforms(device);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let picture = texture(device, pixels, 1, 1);
        let tint = texture(device, pixels, 1, 1);
        let (w, h, look) = arrow();
        let pointer = texture(device, pixels, w, h);
        upload(queue, &pointer, &look, w, Rect { x: 0, y: 0, w: w as u16, h: h as u16 });
        let glow = texture(device, pixels, GLOW.0, GLOW.1);
        let bindings = bind(device, &layout, &uniforms, &sampler, [&picture, &pointer, &glow, &tint]);
        Self {
            format,
            pixels,
            layout,
            pipelines,
            uniforms,
            sampler,
            picture,
            tint,
            planes: Planes::new(device),
            pointer,
            glow,
            bindings,
            generation: 0,
            looks: 0,
            cursor: None,
            arrow: (w as f32, h as f32, (0.0, 0.0)),
            own_arrow: false,
            glowed: None,
            drawn: None,
        }
    }

    /// Something else is to show. Gives what shows now, to be drawn as it
    /// goes.
    fn goes(&mut self, device: &wgpu::Device) -> Option<(Uniforms, wgpu::Buffer, wgpu::BindGroup)> {
        let last = self.drawn.take()?;
        let buffer = std::mem::replace(&mut self.uniforms, uniforms(device));
        let bindings = self.bound(device);
        Some((last, buffer, std::mem::replace(&mut self.bindings, bindings)))
    }

    fn bound(&self, device: &wgpu::Device) -> wgpu::BindGroup {
        bind(device, &self.layout, &self.uniforms, &self.sampler, [&self.picture, &self.pointer, &self.glow, &self.tint])
    }

    /// Takes over what changed. False for a screen the GPU cannot hold.
    fn take(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, screen: &mut Screen, time: Duration) -> bool {
        let (w, h) = (u32::from(screen.width), u32::from(screen.height));
        if w.max(h) > device.limits().max_texture_dimension_2d || w == 0 || h == 0 {
            return false;
        }
        let whole = Rect { x: 0, y: 0, w: screen.width, h: screen.height };
        let mut damage = std::mem::take(&mut screen.damage);
        let mut again = false;
        if self.generation != screen.generation || self.picture.width() != w {
            self.generation = screen.generation;
            self.picture = texture(device, self.pixels, w, h);
            damage = vec![whole];
            again = true;
        }
        for rect in &damage {
            upload(queue, &self.picture, &screen.pixels, w, *rect);
        }
        if screen.cursor.is_some() && screen.cursor != self.cursor {
            self.cursor.clone_from(&screen.cursor);
            let c = self.cursor.as_ref().expect("checked");
            // One of no size hides it.
            if c.width > 0 && c.height > 0 {
                let (cw, ch) = (u32::from(c.width), u32::from(c.height));
                self.pointer = texture(device, self.pixels, cw, ch);
                upload(queue, &self.pointer, &c.pixels, cw, Rect { x: 0, y: 0, w: c.width, h: c.height });
                self.arrow = (cw as f32, ch as f32, (f32::from(c.hot.0), f32::from(c.hot.1)));
                self.own_arrow = true;
                again = true;
            }
        }
        // The colors around it may lag: nobody sees that.
        let due = self.glowed.is_none_or(|at| time.saturating_sub(at) > Duration::from_millis(500));
        if again || (due && !damage.is_empty()) {
            self.glowed = Some(time);
            let colors = glow_of(screen);
            upload(queue, &self.glow, &colors, GLOW.0, Rect { x: 0, y: 0, w: GLOW.0 as u16, h: GLOW.1 as u16 });
        }
        if again {
            self.bindings = self.bound(device);
        }
        true
    }

    /// The picture stays where the chip decoded it.
    fn take_film(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, film: &Film, time: Duration) -> bool {
        let Some(shot) = &film.shot.picture else { return false };
        let mut again = false;
        if self.generation != film.count {
            again = true;
            match shot {
                Picture::Film(image) => {
                    let Some([light, tint]) = self.planes.as_ref().and_then(|p| p.of(device, image)) else { return false };
                    (self.picture, self.tint) = (light, tint);
                    // Behind a window there is nothing to see.
                    let due = self.glowed.is_none_or(|at| time.saturating_sub(at) > Duration::from_millis(500));
                    if due && film.shot.is_desktop() {
                        self.glowed = Some(time);
                        if let Some(colors) = plane::sample(image, glow) {
                            let whole = Rect { x: 0, y: 0, w: GLOW.0 as u16, h: GLOW.1 as u16 };
                            upload(queue, &self.glow, &colors, GLOW.0, whole);
                        }
                    }
                }
                Picture::Still(still) => {
                    self.picture = texture(device, self.pixels, still.width, still.height);
                    let whole = Rect { x: 0, y: 0, w: still.width as u16, h: still.height as u16 };
                    upload(queue, &self.picture, &still.pixels, still.width, whole);
                }
            }
            self.generation = film.count;
        }
        if let Some(look) = film.cursor.as_ref().filter(|_| self.looks != film.looks) {
            self.looks = film.looks;
            self.pointer = texture(device, self.pixels, look.width, look.height);
            let whole = Rect { x: 0, y: 0, w: look.width as u16, h: look.height as u16 };
            upload(queue, &self.pointer, &look.pixels, look.width, whole);
            (self.arrow, self.own_arrow, again) = ((look.size.0, look.size.1, look.hot), true, true);
        }
        if again {
            self.bindings = self.bound(device);
        }
        true
    }
}

fn uniforms(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size_of::<Uniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniforms: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    textures: [&wgpu::Texture; 4],
) -> wgpu::BindGroup {
    let views = textures.map(|t| t.create_view(&Default::default()));
    let mut entries = vec![
        wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
    ];
    entries.extend(
        views
            .iter()
            .zip(2..)
            .map(|(view, binding)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) }),
    );
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
}

fn glow_of(screen: &Screen) -> Vec<u8> {
    let (w, h) = (usize::from(screen.width), usize::from(screen.height));
    glow(&|x, y| {
        let (x, y) = (((x * w as f32) as usize).min(w - 1), ((y * h as f32) as usize).min(h - 1));
        let at = (y * w + x) * 4;
        [screen.pixels[at], screen.pixels[at + 1], screen.pixels[at + 2]]
    })
}

/// The mean colors of the screen's parts, from a few of their pixels.
fn glow(color: &dyn Fn(f32, f32) -> [u8; 3]) -> Vec<u8> {
    let (across, down) = (GLOW.0 as usize, GLOW.1 as usize);
    let mut out = Vec::with_capacity(across * down * 4);
    for gy in 0..down {
        for gx in 0..across {
            let mut sum = [0_usize; 3];
            for i in 0..64 {
                let part = |cell: usize, n: usize, of: usize| (cell as f32 + (n as f32 + 0.5) / 8.0) / of as f32;
                for (s, p) in sum.iter_mut().zip(color(part(gx, i % 8, across), part(gy, i / 8, down))) {
                    *s += usize::from(p);
                }
            }
            out.extend(sum.map(|s| (s / 64) as u8));
            out.push(255);
        }
    }
    // One dark window is not to show as a dark spot.
    (0..down)
        .flat_map(|y| (0..across).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let mut sum = [0_usize; 4];
            let mut n = 0;
            for ny in y.saturating_sub(1)..(y + 2).min(down) {
                for nx in x.saturating_sub(1)..(x + 2).min(across) {
                    for (s, p) in sum.iter_mut().zip(&out[(ny * across + nx) * 4..]) {
                        *s += usize::from(*p);
                    }
                    n += 1;
                }
            }
            sum.map(|s| (s / n) as u8)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::{drawn, film::Shot, still::Still};

    #[test]
    fn it_arrives_and_stops() {
        let mut painter = Painter::new(Glass::default());
        painter.step(Place { x: 0.0, y: 0.0, scale: 0.3 }, false, 0.016);
        assert_eq!(painter.at.scale, 0.3, "the first place needs no way there");
        let to = Place { x: -200.0, y: 90.0, scale: 0.8 };
        let mut frames = 0;
        let mut before = 0.0;
        loop {
            painter.step(to, false, 1.0 / 120.0);
            assert!(painter.at.x <= before && painter.at.x >= to.x, "no overshoot");
            before = painter.at.x;
            frames += 1;
            if !painter.moving {
                break;
            }
        }
        assert!((40..200).contains(&frames), "{frames} frames");
        assert_eq!(painter.at, to);
    }

    /// Without round corners all of it was once taken for an edge.
    #[test]
    fn a_window_is_as_bright_as_it_is() {
        let Some(gpu) = drawn::gpu() else { return };
        let picture = Still { width: 4, height: 4, pixels: [200, 120, 40, 255].repeat(16) };
        let picture = Some(Picture::Still(Arc::new(picture)));
        for own in [true, false] {
            let shot = Shot { width: 40, height: 80, points: (40.0, 80.0), own, picture: picture.clone(), ..Shot::default() };
            let glass = Glass::default();
            glass.show_film(Arc::new(Mutex::new(Film { shot, count: 1, ..Film::default() })));
            glass.aim(Place { x: 10.0, y: 10.0, scale: 1.0 }, true);
            let pixels = drawn::drawn(&gpu, &mut Painter::new(glass), (60, 100), 1.0, 0.0);
            let at = |x: usize, y: usize| pixels[(y * 60 + x) * 4..][..3].to_vec();
            assert_eq!(at(30, 50), [200, 120, 40], "in the middle, own: {own}");
            assert_eq!(at(11, 50), [200, 120, 40], "at its edge, own: {own}");
            if own {
                assert_eq!((at(10, 10), at(5, 50)), (vec![200, 120, 40], vec![0, 0, 0]), "in its corner, and beside it");
            }
        }
    }

    #[test]
    fn colors_around_it_are_its_own() {
        let (w, h) = (100_u16, 80_u16);
        let pixels = (0..80).flat_map(|y| (0..100).flat_map(move |_| if y < 40 { [200, 0, 0, 255] } else { [0, 0, 200, 255] })).collect();
        let colors = glow_of(&Screen { width: w, height: h, pixels, ..Default::default() });
        assert_eq!(colors[..4], [200, 0, 0, 255]);
        assert_eq!(colors[colors.len() - 4..], [0, 0, 200, 255]);
    }
}
