// SPDX-License-Identifier: GPL-3.0-or-later

//! Software rasterizer. Qt owns the premultiplied ARGB backing store.
use std::rc::Rc;
use walkit::draw::{DrawCmd, Gamma, Rect, Region, TextCmd};
use walkit::truetype::{em, Style};

use crate::host::Assets;

/// Translucent window corners retain alpha.
const OPAQUE_CANVAS: bool = false;

pub struct Canvas<'a> {
    pub w: i32,
    pub h: i32,
    pub pixels: &'a mut [u32],
}

#[derive(Default)]
pub struct Retained {
    size: (i32, i32),
    commands: Option<Rc<Vec<DrawCmd>>>,
    mask: Option<(Region, Rc<Mask>)>,
    patches: std::collections::VecDeque<(Rect, Vec<DrawCmd>, Vec<u32>)>,
}

// A change to a clip, shape or command order can affect later layers.
// In ambiguous cases redraw the entire window. For simple edits cover
// both old and new destinations so that moving objects leave no trail.
fn bounds(c: &DrawCmd) -> Option<Rect> {
    match c {
        DrawCmd::Image { dst, .. } => Some(*dst),
        DrawCmd::Fill { rect, .. } | DrawCmd::Pixels { rect, .. } => Some(*rect),
        DrawCmd::Text(t) => Some(t.rect),
        _ => None,
    }
}
fn damage(old: &[DrawCmd], new: &[DrawCmd], full: Rect) -> Rect {
    if old.len() != new.len() {
        return full;
    }
    let mut area = Rect::EMPTY;
    for (a, b) in old.iter().zip(new) {
        if a.draws_same_as(b) {
            continue;
        }
        for c in [a, b] {
            let Some(r) = bounds(c) else { return full };
            let r = r.cut_to(&full);
            if r.width <= 0 || r.height <= 0 {
                continue;
            }
            if area.width == 0 {
                area = r;
                continue;
            }
            let x = area.left.min(r.left);
            let y = area.top.min(r.top);
            area = Rect::new(
                x,
                y,
                area.right().max(r.right()) - x,
                area.bottom().max(r.bottom()) - y,
            );
        }
    }
    area
}
impl Retained {
    pub fn update(
        &mut self,
        canvas: &mut Canvas,
        assets: &mut Assets,
        cmds: Rc<Vec<DrawCmd>>,
        verify: bool,
    ) -> Rect {
        let full = Rect::new(0, 0, canvas.w, canvas.h);
        let dirty = if self.size != (canvas.w, canvas.h) {
            self.patches.clear();
            self.mask = None;
            self.size = (canvas.w, canvas.h);
            full
        } else if let Some(old) = &self.commands {
            if Rc::ptr_eq(old, &cmds) {
                Rect::EMPTY
            } else {
                damage(old, &cmds, full)
            }
        } else {
            full
        };
        if dirty.width > 0 && dirty.height > 0 {
            // Repeated sprite frames can reuse the final composite. Include every
            // overlapping layer and all clip/shape operations in the comparison.
            let mut layers = Vec::new();
            if dirty.width * dirty.height <= 12288 && dirty != full {
                for cmd in cmds
                    .iter()
                    .filter(|c| bounds(c).is_none_or(|r| r.overlaps(&dirty)))
                {
                    if layers.len() >= 96 || matches!(cmd, DrawCmd::Pixels { .. }) {
                        layers.clear();
                        break;
                    }
                    layers.push(cmd);
                }
            }
            let hit = !layers.is_empty()
                && self.patches.iter().rev().any(|(area, key, pixels)| {
                    if *area != dirty
                        || key.len() != layers.len()
                        || !key.iter().zip(&layers).all(|(a, b)| a.draws_same_as(b))
                    {
                        return false;
                    }
                    for (y, row) in pixels.chunks_exact(dirty.width as usize).enumerate() {
                        let start =
                            (dirty.top as usize + y) * canvas.w as usize + dirty.left as usize;
                        canvas.pixels[start..start + row.len()].copy_from_slice(row);
                    }
                    true
                });
            if !hit {
                for row in canvas
                    .pixels
                    .chunks_exact_mut(canvas.w as usize)
                    .skip(dirty.top as usize)
                    .take(dirty.height as usize)
                {
                    row[dirty.left as usize..dirty.right() as usize].fill(0);
                }
                let mut pen = Pen {
                    origin: (0, 0),
                    scale: 1,
                    clips: vec![dirty],
                    mask: None,
                };
                for cmd in cmds.iter() {
                    if let DrawCmd::WindowStart(region) = cmd {
                        if self.mask.as_ref().is_none_or(|(r, _)| r != region) {
                            self.mask = Some((
                                region.clone(),
                                Rc::new(rasterize(region, full, assets, &pen)),
                            ));
                        }
                        pen.mask = self.mask.as_ref().map(|(_, m)| m.clone());
                    } else if bounds(cmd).is_none_or(|r| r.overlaps(&pen.clip())) {
                        draw_command(canvas, assets, &mut pen, cmd, true);
                    }
                }
                if !layers.is_empty() {
                    let mut pixels = Vec::with_capacity((dirty.width * dirty.height) as usize);
                    for y in dirty.top..dirty.bottom() {
                        let start = (y * canvas.w + dirty.left) as usize;
                        pixels
                            .extend_from_slice(&canvas.pixels[start..start + dirty.width as usize]);
                    }
                    if self.patches.len() >= 32 {
                        self.patches.pop_front();
                    }
                    self.patches
                        .push_back((dirty, layers.into_iter().cloned().collect(), pixels));
                }
            }
        }
        if verify {
            let mut buf = vec![0; canvas.pixels.len()];
            let mut reference = Canvas {
                w: canvas.w,
                h: canvas.h,
                pixels: &mut buf,
            };
            draw(&mut reference, assets, &[(full, (*cmds).clone())], 1);
            if canvas.pixels != buf.as_slice() {
                panic!("incremental frame differs from full frame")
            }
            eprintln!(
                "WAL verified frame {}x{} dirty {}x{}",
                canvas.w, canvas.h, dirty.width, dirty.height
            );
        }
        self.commands = Some(cmds);
        dirty
    }
}

/// Which device pixels of a shaped window show: one flag per pixel of its box.
struct Mask {
    area: Rect,
    bits: Vec<bool>,
}

impl Mask {
    fn empty(area: Rect) -> Self {
        Mask {
            area,
            bits: vec![false; (area.width.max(0) * area.height.max(0)) as usize],
        }
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        self.area
            .contains(x, y)
            .then(|| ((y - self.area.top) * self.area.width + (x - self.area.left)) as usize)
    }

    fn get(&self, x: i32, y: i32) -> bool {
        self.index(x, y).is_some_and(|i| self.bits[i])
    }

    fn set(&mut self, x: i32, y: i32) {
        if let Some(i) = self.index(x, y) {
            self.bits[i] = true;
        }
    }

    /// Combines `other` into this mask, pixel by pixel.
    fn merge(&mut self, other: &Mask, op: impl Fn(bool, bool) -> bool) {
        for (a, b) in self.bits.iter_mut().zip(&other.bits) {
            *a = op(*a, *b);
        }
    }
}

/// Where the commands of one window land: its corner in layout pixels, the scale, the clip
/// stack in device pixels and the shape while one is open.
struct Pen {
    origin: (i32, i32),
    scale: i32,
    clips: Vec<Rect>,
    mask: Option<Rc<Mask>>,
}

impl Pen {
    /// A rectangle of the window in device pixels.
    fn device(&self, r: Rect) -> Rect {
        let s = self.scale;
        Rect::new(
            (self.origin.0 + r.left) * s,
            (self.origin.1 + r.top) * s,
            r.width * s,
            r.height * s,
        )
    }

    fn clip(&self) -> Rect {
        *self.clips.last().expect("the window's own clip")
    }

    /// Blends `argb` over the canvas at `x`, `y` with `alpha` 0..255 on top of its own alpha,
    /// when the pixel lies in the clip and in the window's shape.
    fn blend(&self, canvas: &mut Canvas, x: i32, y: i32, argb: u32, alpha: i32) {
        if !self.clip().contains(x, y) || self.mask.as_ref().is_some_and(|m| !m.get(x, y)) {
            return;
        }
        self.blend_visible(canvas, x, y, argb, alpha);
    }
    #[inline(always)]
    fn blend_visible(&self, canvas: &mut Canvas, x: i32, y: i32, argb: u32, alpha: i32) {
        if alpha == 255 && argb >> 24 == 255 {
            canvas.pixels[(y * canvas.w + x) as usize] = argb;
            return;
        }
        let a = ((argb >> 24) as i32 * alpha / 255).clamp(0, 255) as u32;
        if a == 0 {
            return;
        }
        let i = (y * canvas.w + x) as usize;
        let under = canvas.pixels[i];
        let mix = |shift: u32| {
            let s = (argb >> shift) & 0xff;
            let d = (under >> shift) & 0xff;
            ((s * a + d * (255 - a)) / 255) << shift
        };
        canvas.pixels[i] =
            ((a + (under >> 24) * (255 - a) / 255) << 24) | mix(16) | mix(8) | mix(0);
    }
}

impl Pen {
    /// Lays a pixel of a letter in `color` over the canvas where the letter covers `cover` of
    /// it, at the text's `alpha`, blended with the letter's `gamma` where the pixel under it is
    /// opaque.
    #[allow(clippy::too_many_arguments)]
    fn blend_letter(
        &self,
        canvas: &mut Canvas,
        x: i32,
        y: i32,
        color: u32,
        cover: u8,
        gamma: f32,
        alpha: i32,
    ) {
        let i = (y * canvas.w + x) as usize;
        let opaque = canvas
            .pixels
            .get(i)
            .is_some_and(|p| (p >> 24) == 0xff || OPAQUE_CANVAS);
        if gamma == 1.0 || !opaque {
            let argb = (u32::from(cover) << 24) | (color & 0x00ff_ffff);
            self.blend(canvas, x, y, argb, alpha);
            return;
        }
        if !self.clip().contains(x, y) || self.mask.as_ref().is_some_and(|m| !m.get(x, y)) {
            return;
        }
        let a = (u32::from(cover) * alpha.clamp(0, 255) as u32 / 255) as u8;
        let under = canvas.pixels[i];
        let mixed = walkit::truetype::blend(color & 0x00ff_ffff, under & 0x00ff_ffff, a, gamma);
        canvas.pixels[i] = (under & 0xff00_0000) | mixed;
    }
}

/// Draws every window of a frame, bottom to top, each at its place in the stack.
pub fn draw(
    canvas: &mut Canvas,
    assets: &mut Assets,
    windows: &[(Rect, Vec<DrawCmd>)],
    scale: i32,
) {
    let screen = Rect::new(0, 0, canvas.w, canvas.h);
    for (rect, commands) in windows {
        let mut pen = Pen {
            origin: (rect.left, rect.top),
            scale,
            clips: Vec::new(),
            mask: None,
        };
        // the commands are in the window's own pixels: nothing draws outside its box
        let own = pen.device(Rect::new(0, 0, rect.width, rect.height));
        pen.clips.push(own.cut_to(&screen));
        for command in commands {
            draw_command(canvas, assets, &mut pen, command, false);
        }
    }
}

fn draw_command(
    canvas: &mut Canvas,
    assets: &mut Assets,
    pen: &mut Pen,
    command: &DrawCmd,
    fast: bool,
) {
    match command {
        DrawCmd::Image {
            bitmap,
            dst,
            alpha,
            gamma,
            smooth,
        } => {
            let pic_2x = if pen.scale > 1 {
                bitmap.file_2x.as_deref().and_then(|f| assets.picture(f))
            } else {
                None
            };
            let (pic, mult) = match pic_2x {
                Some(p) => (p, 2),
                None => match assets.picture(&bitmap.file) {
                    Some(p) => (p, 1),
                    None => return,
                },
            };
            // the part of the picture, or the rest of it from its corner
            let src = Rect::new(
                bitmap.x * mult,
                bitmap.y * mult,
                bitmap.w.map_or(pic.w - bitmap.x * mult, |w| w * mult),
                bitmap.h.map_or(pic.h - bitmap.y * mult, |h| h * mult),
            );
            let tint = gamma.filter(|g| !g.is_identity());
            if fast
                && mult == 1
                && !*smooth
                && pen.scale == 1
                && dst.width == src.width
                && dst.height == src.height
                && src.left >= 0
                && src.top >= 0
                && src.right() <= pic.w
                && src.bottom() <= pic.h
            {
                let d = pen.device(*dst);
                let r = d.cut_to(&pen.clip());
                if r.width <= 0 || r.height <= 0 {
                    return;
                }
                let cached = tint.and_then(|g| assets.tint(&pic, g));
                let tint = if cached.is_some() { None } else { tint };
                let image = cached.as_ref().unwrap_or(&pic);
                for y in r.top..r.bottom() {
                    let base =
                        ((src.top + (y - d.top)) * image.w + src.left + (r.left - d.left)) as usize;
                    let row = &image.argb[base..base + r.width as usize];
                    for (offset, &pixel) in row.iter().enumerate() {
                        let x = r.left + offset as i32;
                        if pixel >> 24 == 0 {
                            continue;
                        }
                        if let Some(m) = &pen.mask {
                            if m.area == Rect::new(0, 0, canvas.w, canvas.h) {
                                if !m.bits[(y * canvas.w + x) as usize] {
                                    continue;
                                }
                            } else if !m.get(x, y) {
                                continue;
                            }
                        }
                        pen.blend_visible(canvas, x, y, tinted(pixel, tint), *alpha);
                    }
                }
            } else if mult == 2 || *smooth {
                stretch_smooth(canvas, pen, *dst, src, *alpha, |x, y| {
                    pic.at(x, y).map(|p| tinted(p, tint))
                });
            } else {
                stretch(canvas, pen, *dst, src, *alpha, |x, y| {
                    pic.at(x, y).map(|p| tinted(p, tint))
                });
            }
        }
        DrawCmd::Fill { rect, color, alpha } => {
            let d = pen.device(*rect).cut_to(&pen.clip());
            for y in d.top..d.bottom() {
                for x in d.left..d.right() {
                    pen.blend(canvas, x, y, 0xff00_0000 | color.0, *alpha);
                }
            }
        }
        DrawCmd::Pixels {
            rect,
            w,
            h,
            argb,
            alpha,
            ..
        } => {
            let src = Rect::new(0, 0, *w, *h);
            stretch(canvas, pen, *rect, src, *alpha, |x, y| {
                argb.get((y * w + x) as usize).copied()
            });
        }
        DrawCmd::Text(text) => draw_text(canvas, assets, pen, text),
        DrawCmd::Clip(rect) => {
            let inner = pen.device(*rect).cut_to(&pen.clip());
            pen.clips.push(inner);
        }
        DrawCmd::Unclip => {
            // the window's own clip stays
            if pen.clips.len() > 1 {
                pen.clips.pop();
            }
        }
        DrawCmd::WindowStart(region) => {
            let area = pen.clips[0];
            pen.mask = Some(Rc::new(rasterize(region, area, assets, pen)));
        }
        DrawCmd::WindowEnd => pen.mask = None,
        // the engine spells bitmap text out as clips and images before the host sees it
        DrawCmd::BitmapText(_) => {}
    }
}

/// `argb` in the color theme's tint, if any.
fn tinted(argb: u32, gamma: Option<Gamma>) -> u32 {
    gamma.map_or(argb, |g| g.apply(argb))
}

/// Draws the `src` part of a picture over `dst` (layout pixels) with nearest pixels; `sample`
/// reads one pixel of the picture.
fn stretch(
    canvas: &mut Canvas,
    pen: &Pen,
    dst: Rect,
    src: Rect,
    alpha: i32,
    sample: impl Fn(i32, i32) -> Option<u32>,
) {
    let d = pen.device(dst);
    if d.width <= 0 || d.height <= 0 || src.width <= 0 || src.height <= 0 {
        return;
    }
    let visible = d.cut_to(&pen.clip());
    for y in visible.top..visible.bottom() {
        let sy = src.top + (y - d.top) * src.height / d.height;
        for x in visible.left..visible.right() {
            let sx = src.left + (x - d.left) * src.width / d.width;
            if let Some(p) = sample(sx, sy) {
                pen.blend(canvas, x, y, p, alpha);
            }
        }
    }
}

/// Bilinearly interpolates four ARGB pixels.
fn bilerp_argb(p00: u32, p10: u32, p01: u32, p11: u32, wx: f32, wy: f32) -> u32 {
    let w00 = (1.0 - wx) * (1.0 - wy);
    let w10 = wx * (1.0 - wy);
    let w01 = (1.0 - wx) * wy;
    let w11 = wx * wy;
    let ch = |shift: u32| -> u32 {
        let v = ((p00 >> shift) & 0xff) as f32 * w00
            + ((p10 >> shift) & 0xff) as f32 * w10
            + ((p01 >> shift) & 0xff) as f32 * w01
            + ((p11 >> shift) & 0xff) as f32 * w11;
        (v.round().clamp(0.0, 255.0) as u32) << shift
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// Draws the `src` part of a picture over `dst` (layout pixels) with bilinear smoothing.
fn stretch_smooth(
    canvas: &mut Canvas,
    pen: &Pen,
    dst: Rect,
    src: Rect,
    alpha: i32,
    sample: impl Fn(i32, i32) -> Option<u32>,
) {
    let d = pen.device(dst);
    if d.width <= 0 || d.height <= 0 || src.width <= 0 || src.height <= 0 {
        return;
    }
    if d.width == src.width && d.height == src.height {
        return stretch(canvas, pen, dst, src, alpha, sample);
    }
    let visible = d.cut_to(&pen.clip());
    let max_x = src.right() - 1;
    let max_y = src.bottom() - 1;
    for y in visible.top..visible.bottom() {
        let fy = ((y - d.top) as f32 + 0.5) * src.height as f32 / d.height as f32 - 0.5;
        let y0 = (fy.floor() as i32).clamp(src.top, max_y);
        let y1 = (y0 + 1).min(max_y);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);
        for x in visible.left..visible.right() {
            let fx = ((x - d.left) as f32 + 0.5) * src.width as f32 / d.width as f32 - 0.5;
            let x0 = (fx.floor() as i32).clamp(src.left, max_x);
            let x1 = (x0 + 1).min(max_x);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);
            let p00 = sample(x0, y0).unwrap_or(0);
            let p10 = sample(x1, y0).unwrap_or(p00);
            let p01 = sample(x0, y1).unwrap_or(p00);
            let p11 = sample(x1, y1).unwrap_or(p00);
            pen.blend(canvas, x, y, bilerp_argb(p00, p10, p01, p11, wx, wy), alpha);
        }
    }
}

/// Draws a run of text where the engine placed it: from `x` along the `baseline`, clipped to
/// its box. The shadow goes first, under the letters.
fn draw_text(canvas: &mut Canvas, assets: &mut Assets, pen: &mut Pen, text: &TextCmd) {
    // smoothed text as Winamp draws a modern skin's, the rest as Windows draws it
    let style = if text.smooth {
        Style::Modern
    } else {
        Style::Classic
    };
    let Some(face) = assets.face(text.font.as_ref(), text.bold, style) else {
        return;
    };
    let s = pen.scale;
    let px = em(style, text.size) * s as f32;
    // Windows places text on whole pixels
    let left = ((pen.origin.0 as f32 + text.x) * s as f32).round() as i32;
    let baseline = ((pen.origin.1 as f32 + text.baseline) * s as f32).round() as i32;
    pen.clips.push(pen.device(text.rect).cut_to(&pen.clip()));
    let mut runs = Vec::new();
    if let Some(shadow) = text.shadow {
        runs.push((
            left + text.shadow_dx * s,
            baseline + text.shadow_dy * s,
            shadow.0,
        ));
    }
    runs.push((left, baseline, text.color.0));
    // a font without a bold cut is drawn twice, a pixel apart
    let strokes: &[i32] = if face.fake_bold { &[0, s] } else { &[0] };
    let letters = face
        .font
        .run(&text.text, style, px, if face.fake_bold { s } else { 0 });
    for (x0, y0, color) in runs {
        for &dx in strokes {
            for (at, glyph) in &letters {
                let (gx, gy) = (x0 + dx + at + glyph.left, y0 - glyph.top);
                for row in 0..glyph.h {
                    for col in 0..glyph.w {
                        let cover = glyph.coverage[row * glyph.w + col];
                        if cover > 0 {
                            let (x, y) = (gx + col as i32, gy + row as i32);
                            pen.blend_letter(canvas, x, y, color, cover, glyph.gamma, text.alpha);
                        }
                    }
                }
            }
        }
    }
    pen.clips.pop();
}

/// The window's shape as a mask over `area` (device pixels): a picture's opaque pixels, a
/// box, or a base kept to some regions, with others added and others cut away.
fn rasterize(region: &Region, area: Rect, assets: &mut Assets, pen: &Pen) -> Mask {
    let mut mask = Mask::empty(area);
    match region {
        Region::Box(r) => {
            let d = pen.device(*r).cut_to(&area);
            for y in d.top..d.bottom() {
                for x in d.left..d.right() {
                    mask.set(x, y);
                }
            }
        }
        Region::Pic(img) => {
            let b = &img.bitmap;
            let pic_2x = if pen.scale > 1 {
                b.file_2x.as_deref().and_then(|f| assets.picture(f))
            } else {
                None
            };
            let (pic, mult) = match pic_2x {
                Some(p) => (p, 2),
                None => match assets.picture(&b.file) {
                    Some(p) => (p, 1),
                    None => return mask,
                },
            };
            let src = Rect::new(
                b.x * mult,
                b.y * mult,
                b.w.map_or(pic.w - b.x * mult, |w| w * mult),
                b.h.map_or(pic.h - b.y * mult, |h| h * mult),
            );
            let d = pen.device(img.dst);
            if d.width <= 0 || d.height <= 0 || src.width <= 0 || src.height <= 0 {
                return mask;
            }
            let visible = d.cut_to(&area);
            for y in visible.top..visible.bottom() {
                let sy = src.top + (y - d.top) * src.height / d.height;
                for x in visible.left..visible.right() {
                    let sx = src.left + (x - d.left) * src.width / d.width;
                    if pic.at(sx, sy).is_some_and(DrawCmd::is_cut_pixel) {
                        mask.set(x, y);
                    }
                }
            }
        }
        Region::Op {
            base,
            add,
            keep,
            cut,
        } => {
            if let Some(base) = base {
                mask = rasterize(base, area, assets, pen);
            }
            if !keep.is_empty() {
                let mut kept = Mask::empty(area);
                for k in keep {
                    kept.merge(&rasterize(k, area, assets, pen), |a, b| a || b);
                }
                mask.merge(&kept, |a, b| a && b);
            }
            for a in add {
                mask.merge(&rasterize(a, area, assets, pen), |a, b| a || b);
            }
            for c in cut {
                mask.merge(&rasterize(c, area, assets, pen), |a, b| a && !b);
            }
        }
    }
    mask
}
