//! Draws a [`Term`] in a GPU view.

use std::{collections::HashMap, time::Duration};

use ghostty_vt::{
    render::{CellIterator, CellIteration, CursorVisualStyle, ImageIterator, ImageLayer, Overscan, RenderState, RowId, RowIterator},
    screen::CellWide,
    style::{RgbColor, StyleColor, Underline},
};
use nsh_core::JsonValue;
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, wgpu};

use crate::{
    font::{Cell, Fonts},
    picture,
    term::{Shape, Grid, Out, Term},
    theme::{Rgb, Theme},
};

const ATLAS: u32 = 2048;
/// Room at the sides of the grid, in points.
const SIDE: f32 = 8.0;
/// How long the cursor takes to nearly arrive.
const GLIDE: f64 = 0.055;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Quad {
    rect: [f32; 4],
    uv: [u16; 4],
    color: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    size: [f32; 2],
    atlas: [f32; 2],
    fade: [f32; 4],
    trail_color: [f32; 4],
    trail: [[f32; 2]; 4],
}

/// A row, drawn as if it were at the top left.
#[derive(Default)]
struct Row {
    backs: Vec<Quad>,
    /// With the column of each.
    fronts: Vec<(u16, Quad)>,
    /// The frame that last showed it.
    seen: u64,
}

#[derive(Clone, Copy)]
struct Slot {
    uv: [u16; 4],
    x: i32,
    y: i32,
    colored: bool,
}

#[derive(PartialEq, Eq, Hash)]
struct Glyph {
    text: String,
    bold: bool,
    italic: bool,
    cells: u8,
}

/// The pictures of glyphs, all in one texture. Its first texel is white, for
/// plain rectangles.
struct Atlas {
    texture: wgpu::Texture,
    slots: HashMap<Glyph, Option<Slot>>,
    /// ASCII in four styles, without a lookup.
    ascii: Vec<Option<Option<Slot>>>,
    x: u32,
    y: u32,
    tall: u32,
    full: bool,
}

impl Atlas {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyphs"),
            size: wgpu::Extent3d {
                width: ATLAS,
                height: ATLAS,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let atlas = Self {
            texture,
            slots: HashMap::new(),
            ascii: vec![None; 4 * 128],
            x: 4,
            y: 0,
            tall: 4,
            full: false,
        };
        atlas.put(queue, 0, 0, 3, 3, &[255; 36]);
        atlas
    }

    fn put(&self, queue: &wgpu::Queue, x: u32, y: u32, w: u32, h: u32, pixels: &[u8]) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    }

    fn clear(&mut self) {
        self.slots.clear();
        self.ascii.fill(None);
        (self.x, self.y, self.tall, self.full) = (4, 0, 4, false);
    }

    fn slot(&mut self, queue: &wgpu::Queue, fonts: &Fonts, glyph: Glyph) -> Option<Slot> {
        let quick = match glyph.text.as_bytes() {
            [byte @ 0..128] => Some(
                usize::from(*byte)
                    + 128 * (usize::from(glyph.bold) + 2 * usize::from(glyph.italic)),
            ),
            _ => None,
        };
        let known = match quick {
            Some(at) => self.ascii[at],
            None => self.slots.get(&glyph).copied(),
        };
        if let Some(slot) = known {
            return slot;
        }
        let slot = fonts
            .picture(&glyph.text, glyph.bold, glyph.italic, glyph.cells.into())
            .and_then(|picture| {
                let (w, h) = (picture.w, picture.h);
                if self.x + w + 1 > ATLAS {
                    (self.x, self.y, self.tall) = (0, self.y + self.tall + 1, 0);
                }
                if self.y + h + 1 > ATLAS {
                    self.full = true;
                    return None;
                }
                self.put(queue, self.x, self.y, w, h, &picture.pixels);
                let slot = Slot {
                    uv: [self.x as u16, self.y as u16, w as u16, h as u16],
                    x: picture.x,
                    y: picture.y,
                    colored: picture.colored,
                };
                self.x += w + 1;
                self.tall = self.tall.max(h);
                Some(slot)
            });
        if !self.full {
            match quick {
                Some(at) => self.ascii[at] = Some(slot),
                None => drop(self.slots.insert(glyph, slot)),
            }
        }
        slot
    }
}

/// A picture on the GPU.
struct Shown {
    generation: u64,
    /// How many times smaller than it is.
    by: u32,
    bindings: wgpu::BindGroup,
    /// The frame that last showed it.
    seen: u64,
}

/// A picture in its place.
struct Placed {
    layer: ImageLayer,
    z: i32,
    image: u32,
    /// Its place in the picture is in 65535ths.
    quad: Quad,
}

struct Gpu {
    device: wgpu::Device,
    quads: wgpu::RenderPipeline,
    pictures: wgpu::RenderPipeline,
    picture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    shown: HashMap<u32, Shown>,
    trail: wgpu::RenderPipeline,
    format: wgpu::TextureFormat,
    uniforms: wgpu::Buffer,
    instances: wgpu::Buffer,
    room: u64,
    bindings: wgpu::BindGroup,
    atlas: Atlas,
}

/// The renderer of one [`Term`].
pub struct Painter {
    term: Term,
    gpu: Option<Gpu>,
    fonts: Option<Fonts>,
    size: f32,
    /// The font and the line height it has glyphs of.
    made: (bool, f32),
    state: RenderState,
    rows: RowIterator,
    cells: CellIterator,
    images: ImageIterator,
    placed: Vec<Placed>,
    cache: HashMap<RowId, Row>,
    epoch: u64,
    frame: u64,
    quads: Vec<Quad>,
    /// Quads before the glyphs begin, where the trail goes.
    backs: u32,
    /// Quads before those of the pictures.
    text: u32,
    uniforms: Uniforms,
    grid: Grid,
    last: Duration,
    /// The corners of the cursor, on their way to where it is.
    corners: Option<[[f32; 2]; 4]>,
    background: Rgb,
    moving: bool,
    held_since: Option<Duration>,
    /// Points the keyboard covers, moved by the system's own animation.
    keyboard: f32,
    size_changed: bool,
    /// The cursor glides, unless the person asked for less motion.
    glide: bool,
}

// SAFETY: as for `Core`: these belong to one renderer, which the runtime uses
// from one thread at a time, and the library keeps nothing per thread.
unsafe impl Send for Painter {}

impl Painter {
    pub fn new(term: Term) -> Self {
        Self {
            term,
            gpu: None,
            fonts: None,
            size: 0.0,
            made: (false, 0.0),
            state: RenderState::new().expect("memory for a render state"),
            rows: RowIterator::new().expect("memory for an iterator"),
            cells: CellIterator::new().expect("memory for an iterator"),
            images: ImageIterator::new().expect("memory for an iterator"),
            placed: Vec::new(),
            cache: HashMap::new(),
            epoch: u64::MAX,
            frame: 0,
            quads: Vec::new(),
            backs: 0,
            text: 0,
            uniforms: Uniforms::default(),
            grid: Grid::default(),
            last: Duration::ZERO,
            corners: None,
            background: Rgb(0, 0, 0),
            moving: false,
            held_since: None,
            keyboard: 0.0,
            size_changed: true,
            glide: true,
        }
    }

    /// Reads what changed in the terminal and makes the quads of a frame.
    fn build(&mut self, queue: &wgpu::Queue, width: f32, height: f32, scale: f32, now: Duration) {
        let term = self.term.clone();
        let mut core = term.lock();
        let core = &mut *core;
        let dt = now.saturating_sub(self.last).as_secs_f64().min(0.05);
        self.last = now;
        self.frame += 1;

        // The size of the text, and the grid that fits.
        let cols = core.terminal.cols().unwrap_or(80);
        let size = if core.fit {
            (width / f32::from(cols) / 0.6).max(3.0)
        } else {
            core.font_size * scale
        };
        let made = (core.style.menlo, core.style.spacing);
        if size != self.size || made != self.made {
            self.size = size;
            self.made = made;
            self.fonts = Some(Fonts::new(size, made.0, made.1));
            self.cache.clear();
            self.corners = None;
            if let Some(gpu) = &mut self.gpu {
                gpu.atlas.clear();
            }
        }
        let Some(fonts) = &self.fonts else { return };
        let Some(gpu) = &mut self.gpu else { return };
        let cell = fonts.cell;
        let (cw, ch) = (cell.w as f32, cell.h as f32);
        let side = if core.fit { 0.0 } else { SIDE * scale };
        let top = core.insets.0 * scale;
        let bottom = (core.insets.1 + self.keyboard) * scale;
        let room = (height - top - bottom).max(ch);
        let grid = Grid {
            cols: ((width - 2.0 * side) / cw).floor().clamp(2.0, 1000.0) as u16,
            rows: (room / ch).floor().clamp(2.0, 1000.0) as u16,
        };
        if !core.fit && grid != self.grid {
            self.grid = grid;
            self.size_changed = true;
        }
        core.view.width = width;
        core.view.height = height;
        core.view.scale = scale;
        core.view.cell = Some(cell);
        core.measure(cell);

        let rows_to_send = core.tick(dt);
        self.moving = core.scroll.velocity != 0.0;

        // A program that is in the middle of drawing: show the last frame,
        // but not for long, in case it never finishes.
        let held = core.holds() && {
            let since = *self.held_since.get_or_insert(now);
            now.saturating_sub(since) < Duration::from_millis(150)
        };
        if !core.holds() {
            self.held_since = None;
        }
        self.moving |= held;
        if held && self.epoch == core.epoch && !self.quads.is_empty() {
            return;
        }

        let above = core.place() as f32;
        let _ = self.state.set_overscan(Overscan {
            above: (top / ch).ceil() as u16 + 1,
            below: (bottom / ch).ceil() as u16 + 1,
        });
        let Ok(snapshot) = self.state.update(&core.terminal) else {
            return;
        };
        core.dirty = false;
        if self.epoch != core.epoch {
            self.epoch = core.epoch;
            self.cache.clear();
        }
        let everything = matches!(snapshot.dirty(), Ok(ghostty_vt::render::Dirty::Full));
        let theme = &core.theme;
        self.background = snapshot
            .colors()
            .map_or(theme.background, |c| c.background.into());
        let cursor = snapshot.cursor().ok();
        let rows = snapshot.rows().unwrap_or(1);

        // A grid taller than the room shows its end, or the cursor when that
        // is higher: while the keyboard comes up, before the grid follows.
        let spot = cursor.and_then(|c| c.viewport);
        let content = f32::from(rows) * ch;
        let needed = match (spot, core.fit) {
            (Some(at), false) => (f32::from(at.y) + 1.0) * ch,
            _ => content,
        };
        let raised = if core.scroll.follow { (needed - room).max(0.0) } else { 0.0 };
        let first = if core.fit && content < room {
            top
        } else {
            (top - raised - above).round()
        };
        core.view.top = first;
        core.view.left = side;

        self.quads.clear();
        let mut visible = Vec::with_capacity(usize::from(rows) + 8);
        let mut iteration = match self.rows.update(&snapshot) {
            Ok(iteration) => iteration,
            Err(_) => return,
        };
        while let Some(row) = iteration.next() {
            let (Ok(y), Ok(id)) = (row.viewport_y(), row.id()) else {
                continue;
            };
            let known = self.cache.get(&id).is_some();
            if everything || !known || row.dirty().unwrap_or(true) {
                let selection = row.selection().ok().flatten().map(|s| (s.start_x, s.end_x));
                let made = self.cache.entry(id).or_default();
                made.backs.clear();
                made.fronts.clear();
                if let Ok(cells) = self.cells.update(row) {
                    draw_row(cells, made, &mut gpu.atlas, queue, fonts, theme, self.background, selection, core.style.contrast);
                }
            }
            if let Some(made) = self.cache.get_mut(&id) {
                made.seen = self.frame;
            }
            visible.push((id, (first + y as f32 * ch).round()));
        }
        drop(iteration);
        self.placed.clear();
        if let (Ok(mut images), Ok(kept)) = (self.images.update(&snapshot), core.terminal.kitty_graphics()) {
            while let Some(image) = images.next() {
                let Ok(at) = image else { continue };
                let Some(from) = kept.image(at.image_id) else { continue };
                let (Ok(w), Ok(h)) = (from.width(), from.height()) else { continue };
                if at.pixel_width == 0 || at.pixel_height == 0 || w == 0 || h == 0 {
                    continue;
                }
                let drawn = u64::from(at.pixel_width) * u64::from(w) / u64::from(at.source_width.max(1));
                if !gpu.show(queue, &from, at.image_id, at.image_generation, picture::factor(w, drawn as u32), self.frame) {
                    continue;
                }
                let part = |v: u32, all: u32| (u64::from(v) * 65535 / u64::from(all)).min(65535) as u16;
                self.placed.push(Placed {
                    layer: at.layer,
                    z: at.z,
                    image: at.image_id,
                    quad: Quad {
                        rect: [
                            side + at.viewport_col as f32 * cw + at.cell_offset_x as f32,
                            (first + at.viewport_row as f32 * ch).round() + at.cell_offset_y as f32,
                            at.pixel_width as f32,
                            at.pixel_height as f32,
                        ],
                        uv: [part(at.source_x, w), part(at.source_y, h), part(at.source_width, w), part(at.source_height, h)],
                        color: [255; 4],
                    },
                });
            }
        }
        self.placed.sort_by_key(|p| (p.layer, p.z));
        let frame = self.frame;
        // One just out of sight is not made again at once.
        gpu.shown.retain(|_, shown| frame - shown.seen < 240);
        let _ = snapshot.clean();
        if gpu.atlas.full {
            // Start over with only what shows. The next frame draws it.
            gpu.atlas.clear();
            self.cache.clear();
            self.moving = true;
            return;
        }
        if self.cache.len() > 512 {
            let frame = self.frame;
            self.cache.retain(|_, row| row.seen == frame);
        }

        let moved = |quad: &Quad, y: f32| Quad {
            rect: [quad.rect[0] + side, quad.rect[1] + y, quad.rect[2], quad.rect[3]],
            ..*quad
        };
        for (id, y) in &visible {
            self.quads
                .extend(self.cache[id].backs.iter().map(|quad| moved(quad, *y)));
        }
        self.backs = self.quads.len() as u32;
        for (id, y) in &visible {
            self.quads
                .extend(self.cache[id].fronts.iter().map(|(_, quad)| moved(quad, *y)));
        }

        // What was typed and is on its way: as it will most likely look.
        let guesses = core.guesses.shown();
        if core.scroll.follow && !core.fit {
            for guess in guesses {
                let (x, y) = (side + f32::from(guess.x) * cw, (first + f32::from(guess.y) * ch).round());
                let span = 1 + u32::from(guess.wide);
                self.quads.push(solid([x, y, cw * span as f32, ch], self.background));
                let glyph = Glyph { text: guess.text.to_string(), bold: false, italic: false, cells: span as u8 };
                if let Some(slot) = gpu.atlas.slot(queue, fonts, glyph) {
                    let [_, _, w, h] = slot.uv.map(f32::from);
                    self.quads.push(Quad {
                        rect: [x + slot.x as f32, y + slot.y as f32, w, h],
                        uv: slot.uv,
                        color: if slot.colored { [255; 4] } else { theme.foreground.pack() },
                    });
                }
            }
        }
        let foreseen = guesses.back().filter(|_| core.scroll.follow).map(|g| (g.x + 1 + u16::from(g.wide), g.y));

        // The cursor, and the glyph under it in the background's color.
        self.uniforms.trail_color = [0.0; 4];
        if let (Some(cursor), Some(at)) = (cursor, spot)
            && cursor.visible
            && !core.blinked
            && !core.fit
        {
            let color = snapshot
                .cursor_color()
                .ok()
                .flatten()
                .map_or(theme.cursor, Rgb::from);
            let row = visible
                .iter()
                .zip(0..)
                .find(|((_, y), _)| (*y - (first + f32::from(at.y) * ch).round()).abs() < 0.5)
                .map(|((id, _), _)| *id);
            let column = if at.at_wide_tail { at.x.saturating_sub(1) } else { at.x };
            let (column, row, line_at) = match foreseen {
                Some((x, y)) => (x, None, y),
                None => (column, row, at.y),
            };
            let (x, y) = (side + f32::from(column) * cw, (first + f32::from(line_at) * ch).round());
            let line = cell.line as f32;
            let style = if core.focused {
                match core.style.cursor {
                    None => cursor.visual_style,
                    Some(Shape::Block) => CursorVisualStyle::Block,
                    Some(Shape::Bar) => CursorVisualStyle::Bar,
                    Some(Shape::Underline) => CursorVisualStyle::Underline,
                }
            } else {
                CursorVisualStyle::BlockHollow
            };
            let bar = (line * 1.5).round();
            let [bx, by, bw, bh] = match style {
                CursorVisualStyle::Bar => [x, y, bar, ch],
                CursorVisualStyle::Underline => [x, y + ch - bar, cw, bar],
                _ => [x, y, cw, ch],
            };
            if style == CursorVisualStyle::BlockHollow {
                for rect in [
                    [x, y, cw, line],
                    [x, y + ch - line, cw, line],
                    [x, y, line, ch],
                    [x + cw - line, y, line, ch],
                ] {
                    self.quads.push(solid(rect, color));
                }
                self.corners = None;
            } else {
                let target = [[bx, by], [bx + bw, by], [bx, by + bh], [bx + bw, by + bh]];
                let glided = self.glide
                    && glide(&mut self.corners, target, dt, cw * 2.0);
                if glided {
                    self.moving = true;
                    self.uniforms.trail = self.corners.unwrap_or(target);
                    let [r, g, b, _] = color.pack().map(|v| f32::from(v) / 255.0);
                    self.uniforms.trail_color = [r, g, b, 1.0];
                } else {
                    self.corners = Some(target);
                    self.quads.push(solid([bx, by, bw, bh], color));
                    if style == CursorVisualStyle::Block
                        && let Some(row) = row.and_then(|id| self.cache.get(&id))
                    {
                        let over = row.fronts.iter().filter(|(c, _)| *c == column);
                        let quads: Vec<Quad> = over
                            .map(|(_, quad)| Quad {
                                color: if quad.uv[2] <= 1 { quad.color } else { self.background.pack() },
                                ..moved(quad, y)
                            })
                            .collect();
                        self.quads.extend(quads);
                    }
                }
            }
        }

        // Rows show through under the floating controls, and fade.
        let fades = !core.fit && core.insets != (0.0, 0.0);
        self.uniforms.size = [width, height];
        self.uniforms.atlas = [ATLAS as f32; 2];
        self.uniforms.fade = if fades {
            [top * 0.45, top, height - bottom + ch * 0.5, height - bottom + ch * 2.0]
        } else {
            [-2.0, -1.0, height + 1.0, height + 2.0]
        };
        // After the others, in the order they are drawn.
        self.text = self.quads.len() as u32;
        self.quads.extend(self.placed.iter().map(|p| p.quad));

        let grid = std::mem::take(&mut self.size_changed).then_some(self.grid);
        // Nothing may be called back with the terminal locked.
        let _ = core;
        let term = self.term.clone();
        if rows_to_send != 0 || grid.is_some() {
            self.after(term, rows_to_send, grid);
        }
    }

    /// Sends what a frame found out, from outside the lock.
    fn after(&self, term: Term, rows: i32, grid: Option<Grid>) {
        // The caller still holds the terminal, so this runs on its own.
        std::thread::spawn(move || {
            if rows != 0 {
                term.fling_rows(rows);
            }
            if let Some(grid) = grid.filter(|g| g.cols > 0) {
                term.send(Out::Grid(grid));
            }
        });
    }
}

/// Moves the corners of the cursor toward where it is: those in front go
/// faster, which stretches it. Returns whether it is still on its way.
fn glide(corners: &mut Option<[[f32; 2]; 4]>, target: [[f32; 2]; 4], dt: f64, far: f32) -> bool {
    let Some(now) = corners else { return false };
    let middle = |c: &[[f32; 2]; 4]| [(c[0][0] + c[3][0]) / 2.0, (c[0][1] + c[3][1]) / 2.0];
    let (from, to) = (middle(now), middle(&target));
    let way = [to[0] - from[0], to[1] - from[1]];
    let distance = way[0].hypot(way[1]);
    let left = now
        .iter()
        .zip(&target)
        .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
        .fold(0.0, f32::max);
    // Typing moves it by a cell: that is no journey.
    let on_the_way = left > 0.5 && (left < distance * 3.0 + far);
    if !on_the_way || (distance <= far && left <= far) {
        return false;
    }
    for (at, end) in now.iter_mut().zip(&target) {
        let ahead = (end[0] - to[0]) * way[0] + (end[1] - to[1]) * way[1] > 0.0;
        let time = if ahead { GLIDE * 0.35 } else { GLIDE };
        let part = 1.0 - (-dt / time).exp() as f32;
        at[0] += (end[0] - at[0]) * part;
        at[1] += (end[1] - at[1]) * part;
    }
    true
}

fn solid(rect: [f32; 4], color: Rgb) -> Quad {
    Quad {
        rect,
        uv: [1, 1, 0, 0],
        color: color.pack(),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    mut cells: CellIteration<'_>,
    row: &mut Row,
    atlas: &mut Atlas,
    queue: &wgpu::Queue,
    fonts: &Fonts,
    theme: &Theme,
    background: Rgb,
    selection: Option<(u16, u16)>,
    contrast: bool,
) {
    let Cell { w, h, baseline, line } = fonts.cell;
    let (cw, ch, line) = (w as f32, h as f32, line as f32);
    let mut text = String::new();
    let mut column = 0_u16;
    while let Some(cell) = cells.next() {
        let at = column;
        column += 1;
        let Ok(raw) = cell.raw_cell() else { continue };
        let wide = raw.wide().unwrap_or(CellWide::Narrow);
        let span = if wide == CellWide::Wide { 2.0 } else { 1.0 };
        let x = f32::from(at) * cw;
        let selected = selection.is_some_and(|(from, to)| (from..=to).contains(&at));
        let style = if cell.has_styling().unwrap_or(false) {
            cell.style().ok()
        } else {
            None
        };
        let color = |c: ghostty_vt::error::Result<Option<RgbColor>>| c.ok().flatten().map(Rgb::from);
        let mut back = color(cell.bg_color());
        let mut front = color(cell.fg_color());
        if style.is_some_and(|s| s.inverse) {
            (front, back) = (Some(back.unwrap_or(background)), Some(front.unwrap_or(theme.foreground)));
        }
        if selected {
            back = Some(theme.selection);
        }
        if let Some(back) = back.filter(|b| *b != background) {
            let rect = [x, 0.0, cw, ch];
            // One long rectangle for a run of the same color.
            match row.backs.last_mut() {
                Some(last) if last.color == back.pack() && last.rect[0] + last.rect[2] == x => {
                    last.rect[2] += cw;
                }
                _ => row.backs.push(solid(rect, back)),
            }
        }
        if wide == CellWide::SpacerTail || style.is_some_and(|s| s.invisible) {
            continue;
        }
        let mut color = front.unwrap_or(theme.foreground);
        if style.is_some_and(|s| s.faint) {
            color = match front {
                None => theme.faint,
                Some(front) => front.mix(back.unwrap_or(background), 0.4),
            };
        }

        if let Some(style) = style {
            let fronts = &mut row.fronts;
            let mut mark = |rect: [f32; 4], color: Rgb| fronts.push((at, solid(rect, color)));
            let whole = |y: f32, tall: f32| [x, y, cw * span, tall];
            let under = (baseline as f32 + line * 1.5).min(ch - line);
            let ink = match style.underline_color {
                StyleColor::Rgb(c) => c.into(),
                StyleColor::Palette(i) if i.0 < 16 => theme.ansi[usize::from(i.0)],
                _ => color,
            };
            match style.underline {
                Underline::None => {}
                Underline::Double => {
                    mark(whole(under - line, line), ink);
                    mark(whole((under + line).min(ch - line), line), ink);
                }
                Underline::Curly | Underline::Dotted | Underline::Dashed => {
                    let count = if style.underline == Underline::Dashed { 2 } else { 4 };
                    let step = cw * span / (count as f32 * 2.0);
                    for i in 0..count {
                        let lift = if style.underline == Underline::Curly { line } else { 0.0 };
                        let rect = [x + step * 2.0 * i as f32, under, step, line];
                        mark(rect, ink);
                        if lift > 0.0 {
                            let rect = [rect[0] + step, under - lift, step, line];
                            mark(rect, ink);
                        }
                    }
                }
                Underline::Single => mark(whole(under, line), ink),
                // libghostty 以后新增的样式先画成单线
                _ => mark(whole(under, line), ink),
            }
            if style.strikethrough {
                mark(whole((ch * 0.52).round(), line), color);
            }
            if style.overline {
                mark(whole(0.0, line), color);
            }
        }

        if !raw.has_text().unwrap_or(false) {
            continue;
        }
        text.clear();
        if cell.graphemes_utf8(&mut text).is_err() || text.is_empty() || text == " " {
            continue;
        }
        // Boxes and blocks are drawn with, not read.
        let drawing = text.starts_with(|c| matches!(c, '\u{2500}'..='\u{259f}' | '\u{e0b0}'..='\u{e0d4}'));
        if contrast && !drawing {
            color = color.readable(back.unwrap_or(background));
        }
        let glyph = Glyph {
            text: text.clone(),
            bold: style.is_some_and(|s| s.bold),
            italic: style.is_some_and(|s| s.italic),
            cells: span as u8,
        };
        if let Some(slot) = atlas.slot(queue, fonts, glyph) {
            let [_, _, w, h] = slot.uv.map(f32::from);
            row.fronts.push((
                at,
                Quad {
                    rect: [x + slot.x as f32, slot.y as f32, w, h],
                    uv: slot.uv,
                    color: if slot.colored { [255; 4] } else { color.pack() },
                },
            ));
        }
    }
}

impl GpuRenderer for Painter {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        self.gpu = None;
        self.size = 0.0;
        self.size_changed = true;
        self.epoch = u64::MAX;
        self.term.set_waker(cx.waker());
    }

    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>) {
        let number = value.and_then(JsonValue::as_f64).unwrap_or(0.0) as f32;
        match name {
            "keyboard" => self.keyboard = number.max(0.0),
            "glide" => self.glide = number != 0.0,
            _ => {}
        }
    }

    fn set_animated_number(&mut self, name: &str, value: f64) {
        if name == "keyboard" {
            self.keyboard = value.max(0.0) as f32;
        }
    }

    fn animating(&self) -> bool {
        self.moving
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let format = frame.format();
        if self.gpu.as_ref().is_none_or(|gpu| gpu.format != format) {
            self.gpu = Some(Gpu::new(frame.device(), frame.queue(), format));
            self.cache.clear();
        }
        let queue = frame.queue().clone();
        self.build(
            &queue,
            frame.width() as f32,
            frame.height() as f32,
            frame.scale(),
            frame.time(),
        );
        let Some(gpu) = &mut self.gpu else { return };
        let bytes: &[u8] = bytemuck::cast_slice(&self.quads);
        if bytes.len() as u64 > gpu.room {
            gpu.room = (bytes.len() as u64).next_power_of_two();
            gpu.instances = instances(frame.device(), gpu.room);
        }
        if !bytes.is_empty() {
            queue.write_buffer(&gpu.instances, 0, bytes);
        }
        queue.write_buffer(&gpu.uniforms, 0, bytemuck::bytes_of(&self.uniforms));

        let target = frame.target().clone();
        let [r, g, b, _] = self.background.pack().map(|v| f64::from(v) / 255.0);
        let mut pass = frame.encoder().begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("terminal"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &gpu.bindings, &[]);
        let count = self.text;
        let pictures = |pass: &mut wgpu::RenderPass<'_>, layer: ImageLayer| {
            for (at, placed) in (count..).zip(&self.placed).filter(|(_, p)| p.layer == layer) {
                let Some(shown) = gpu.shown.get(&placed.image) else { continue };
                pass.set_pipeline(&gpu.pictures);
                pass.set_bind_group(1, &shown.bindings, &[]);
                pass.set_vertex_buffer(0, gpu.instances.slice(..));
                pass.draw(0..4, at..at + 1);
            }
        };
        pictures(&mut pass, ImageLayer::BelowBackground);
        if self.backs > 0 {
            pass.set_pipeline(&gpu.quads);
            pass.set_vertex_buffer(0, gpu.instances.slice(..));
            pass.draw(0..4, 0..self.backs);
        }
        pictures(&mut pass, ImageLayer::BelowText);
        if self.uniforms.trail_color[3] > 0.0 {
            pass.set_pipeline(&gpu.trail);
            pass.draw(0..4, 0..1);
        }
        if count > self.backs {
            pass.set_pipeline(&gpu.quads);
            pass.set_vertex_buffer(0, gpu.instances.slice(..));
            pass.draw(0..4, self.backs..count);
        }
        pictures(&mut pass, ImageLayer::AboveText);
        drop(pass);
        self.term.count_frame();
    }
}

fn instances(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("quads"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Gpu {
    /// Has a picture ready to draw. It is made again when it changed, or
    /// when it is drawn so much larger that more of it shows.
    fn show(
        &mut self,
        queue: &wgpu::Queue,
        image: &ghostty_vt::kitty::graphics::Image<'_>,
        id: u32,
        generation: u64,
        by: u32,
        frame: u64,
    ) -> bool {
        if let Some(shown) = self.shown.get_mut(&id)
            && shown.generation == generation
            && shown.by <= by
        {
            shown.seen = frame;
            return true;
        }
        let most = self.device.limits().max_texture_dimension_2d;
        let (Ok(w), Ok(h)) = (image.width(), image.height()) else { return false };
        let by = by.max(w.max(h).div_ceil(most));
        let Some((width, height, pixels)) = picture::pixels(image, by) else { return false };
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: None },
            size,
        );
        let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.picture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&texture.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        self.shown.insert(id, Shown { generation, by, bindings, seen: frame });
        true
    }

    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let visible = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: visible,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: visible,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pipelines = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let picture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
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
        let with_picture = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout), Some(&picture_layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pipeline = |vertex: &str, fragment: &str, pipelines: &wgpu::PipelineLayout, buffers: &[Option<wgpu::VertexBufferLayout<'_>>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vertex),
                layout: Some(pipelines),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers,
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
        };
        let each = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<Quad>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Uint16x4, 2 => Unorm8x4],
        })];
        let quads = pipeline("quad", "paint", &pipelines, &each);
        let pictures = pipeline("quad", "paint_picture", &with_picture, &each);
        let trail = pipeline("trail", "paint_trail", &pipelines, &[]);
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame"),
            size: size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let atlas = Atlas::new(device, queue);
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &atlas.texture.create_view(&Default::default()),
                    ),
                },
            ],
        });
        let room = 64 << 10;
        Self {
            device: device.clone(),
            quads,
            pictures,
            picture_layout,
            sampler,
            shown: HashMap::new(),
            trail,
            format,
            uniforms,
            instances: instances(device, room),
            room,
            bindings,
            atlas,
        }
    }
}
