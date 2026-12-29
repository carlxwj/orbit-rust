//! Scanline renderer for software adapters. Reuse the same draw list and
//! glyph atlas, then upload one finished frame instead of running DX12 shaders.
use crate::{
    context::Context,
    paint::{Cmd, MaskInst, ShapeInst},
    text::SPRITE_ATLAS_SIZE,
};
use std::collections::HashMap;

#[derive(Default)]
struct Texture {
    w: usize,
    h: usize,
    data: Vec<u8>,
}
#[derive(Default)]
pub(crate) struct Raster {
    glyph: Texture,
    sprite: Texture,
    /// Every image with its smaller versions, largest first.
    images: HashMap<u32, Vec<Texture>>,
    size: (usize, usize),
    /// The last frame: its shapes with their image, its masks and its pixels.
    shapes: Vec<(ShapeInst, u32)>,
    masks: Vec<MaskInst>,
    clear: [u8; 4],
    frame: Vec<u8>,
    /// Pixels of the first `kept` shapes, for as long as those do not change.
    base: Vec<u8>,
    kept: usize,
    /// The same for the background: the first `still` shapes, that no frame changed.
    floor: Vec<u8>,
    still: usize,
    /// First shape that changed in the last frame, and in any since the size changed.
    first_change: usize,
    lowest: usize,
    full: bool,
}
/// Pixels to draw: left, top, right, bottom.
type Area = [usize; 4];
fn union(a: Area, b: Area) -> Area {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}
/// Adds an area, joined with those it touches so that no pixel is drawn twice.
fn add(areas: &mut Vec<Area>, mut a: Area) {
    while let Some(i) = areas.iter().position(|b| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]) {
        a = union(a, areas.swap_remove(i));
    }
    areas.push(a);
}
/// The pixels a shape can touch inside `area`.
fn reach(s: &ShapeInst, area: Area) -> Option<Area> {
    let [l, t, r, b] = s.rect;
    let pad = 1. + 2.5 * s.soft + if s.kind == 5 { s.stroke } else { 0. };
    let a = [
        ((l.min(r) - pad).max(s.clip[0]).floor() as usize).max(area[0]),
        ((t.min(b) - pad).max(s.clip[1]).floor() as usize).max(area[1]),
        ((l.max(r) + pad).min(s.clip[2]).ceil() as usize).min(area[2]),
        ((t.max(b) + pad).min(s.clip[3]).ceil() as usize).min(area[3]),
    ];
    (a[0] < a[2] && a[1] < a[3]).then_some(a)
}
impl Raster {
    pub fn upload(&mut self, ctx: &mut Context) {
        for u in ctx.uploads.drain(..) {
            self.images.insert(u.id.0, vec![Texture { w: u.w as usize, h: u.h as usize, data: u.rgba }]);
        }
        for id in ctx.removed_images.drain(..) {
            self.images.remove(&id.0);
        }
        let text = &mut ctx.text;
        self.full |= std::mem::take(&mut text.atlas_reset);
        for u in text.uploads.drain(..) {
            let (t, n, b) = if u.color {
                (&mut self.sprite, SPRITE_ATLAS_SIZE as usize, 4)
            } else {
                (&mut self.glyph, text.atlas_size as usize, 1)
            };
            if t.w != n {
                let mut data = vec![0; n * n * b];
                for y in 0..t.h.min(n) {
                    let len = t.w.min(n) * b;
                    data[y * n * b..y * n * b + len]
                        .copy_from_slice(&t.data[y * t.w * b..y * t.w * b + len]);
                }
                *t = Texture { w: n, h: n, data };
            }
            for (row, src) in u.data.chunks_exact(u.w as usize * b).enumerate() {
                let at = ((u.y as usize + row) * n + u.x as usize) * b;
                t.data[at..at + src.len()].copy_from_slice(src);
            }
        }
    }
    /// The next frame is drawn in full.
    pub fn forget(&mut self) {
        self.full = true;
    }

    /// Draws the frame, but only where it differs from the one before.
    pub fn draw(&mut self, ctx: &Context, w: usize, h: usize) -> &[u8] {
        let d = &ctx.paint.data;
        let shapes: Vec<(ShapeInst, u32)> = d
            .cmds
            .iter()
            .filter_map(|c| match *c {
                Cmd::Shapes { start, end, image } => Some((start, end, image.0)),
                Cmd::Glass { .. } => None,
            })
            .flat_map(|(a, b, image)| d.shapes[a as usize..b as usize].iter().map(move |s| (*s, if s.kind == 3 { image } else { 0 })))
            .collect();
        // Smaller versions, only for images that are drawn small.
        for (s, image) in shapes.iter().filter(|(s, _)| s.kind == 3) {
            let Some(levels) = self.images.get_mut(image) else { continue };
            while let Some(t) = levels.last().filter(|t| t.w.min(t.h) > 1 && half_is_enough(s, t)) {
                let (w, h, data) = crate::gpu::halve(&t.data, t.w as u32, t.h as u32);
                levels.push(Texture { w: w as usize, h: h as usize, data });
            }
        }
        let all = [0, 0, w, h];
        let clear = bgra(d.clear);
        let same = |a: &(ShapeInst, u32), b: &(ShapeInst, u32)| a.1 == b.1 && bytemuck::bytes_of(&a.0) == bytemuck::bytes_of(&b.0);
        let old = std::mem::take(&mut self.shapes);
        let first = old.iter().zip(&shapes).position(|(a, b)| !same(a, b)).unwrap_or(old.len().min(shapes.len()));
        let mut areas = Vec::new();
        self.lowest = self.lowest.min(first);
        if self.still > self.lowest {
            self.still = 0;
        }
        if std::mem::take(&mut self.full) || self.size != (w, h) || self.clear != clear {
            self.size = (w, h);
            self.clear = clear;
            self.masks.clone_from(&d.masks);
            self.frame.resize(w * h * 4, 0);
            (self.kept, self.still) = (0, 0);
            (self.first_change, self.lowest) = (usize::MAX, usize::MAX);
            areas.push(all);
        } else if bytemuck::cast_slice::<_, u8>(&self.masks) != bytemuck::cast_slice::<_, u8>(&d.masks) {
            // The background has no mask and stays.
            self.masks.clone_from(&d.masks);
            (self.kept, self.first_change) = (0, usize::MAX);
            areas.push(all);
        } else {
            // Skip the common end when shapes came or went.
            let tail = if old.len() == shapes.len() {
                0
            } else {
                old[first..].iter().rev().zip(shapes[first..].iter().rev()).take_while(|(a, b)| same(a, b)).count()
            };
            let pairs = old.len() == shapes.len();
            for (list, other) in [(&old, &shapes), (&shapes, &old)] {
                (first..list.len() - tail)
                    .filter(|&i| !pairs || !same(&list[i], &other[i]))
                    .filter_map(|i| reach(&list[i].0, all))
                    .for_each(|a| add(&mut areas, a));
            }
            if first < self.kept {
                self.kept = 0;
            }
        }
        self.shapes = shapes;
        if areas.is_empty() {
            return &self.frame;
        }
        let plain = self.shapes.iter().take(self.lowest).take_while(|(s, _)| s.mask == 0).count();
        if self.still == 0 && self.lowest < self.shapes.len() && plain > 0 {
            let mut floor = std::mem::take(&mut self.floor);
            floor.resize(w * h * 4, 0);
            self.paint(&mut floor, all, 0, plain);
            (self.floor, self.still) = (floor, plain);
        }
        // The same shape changes again and again, like a playing preview: keep        // what lies below it.
        if first > self.kept && first == self.first_change {
            let mut base = std::mem::take(&mut self.base);
            base.resize(w * h * 4, 0);
            let from = if self.still > 0 && self.still <= first { self.still } else { 0 };
            if from > 0 {
                base.copy_from_slice(&self.floor);
            }
            self.paint(&mut base, all, from, first);
            (self.base, self.kept) = (base, first);
        }
        self.first_change = first;
        let mut frame = std::mem::take(&mut self.frame);
        let (below, from) = if self.kept > 0 { (&self.base, self.kept) } else { (&self.floor, self.still) };
        for area in areas {
            if from > 0 {
                for y in area[1]..area[3] {
                    let row = (y * w + area[0]) * 4..(y * w + area[2]) * 4;
                    frame[row.clone()].copy_from_slice(&below[row]);
                }
            }
            self.paint(&mut frame, area, from, self.shapes.len());
        }
        self.frame = frame;
        &self.frame
    }

    fn paint(&self, dst: &mut [u8], area: Area, from: usize, to: usize) {
        let w = self.size.0;
        let rows = area[3] - area[1];
        let dst = &mut dst[area[1] * w * 4..area[3] * w * 4];
        // Large areas are shared between threads, so that a dialog opens smoothly.
        let threads = if rows * (area[2] - area[0]) > 200_000 { 4 } else { 1 };
        if threads == 1 {
            return self.band(dst, area, from, to);
        }
        let each = rows.div_ceil(threads);
        std::thread::scope(|scope| {
            for (i, part) in dst.chunks_mut(each * w * 4).enumerate() {
                let top = area[1] + i * each;
                let area = [area[0], top, area[2], (top + each).min(area[3])];
                scope.spawn(move || self.band(part, area, from, to));
            }
        });
    }

    /// Draws the rows of `area`; `dst` starts at the first one.
    fn band(&self, dst: &mut [u8], area: Area, from: usize, to: usize) {
        let w = self.size.0;        if from == 0 {
            for y in 0..area[3] - area[1] {
                for p in dst[(y * w + area[0]) * 4..(y * w + area[2]) * 4].as_chunks_mut::<4>().0 {
                    *p = self.clear;
                }
            }
        }
        for (s, image) in &self.shapes[from..to] {
            let texture = match s.kind {
                1 => Some(&self.glyph),
                2 => Some(&self.sprite),
                // The version closest to the size on screen.
                3 => self.images.get(image).map(|levels| {
                    levels.iter().find(|t| !half_is_enough(s, t)).unwrap_or(&levels[levels.len() - 1])
                }),
                _ => None,
            };
            paint(dst, w, area, s, &self.masks, texture);
        }
    }
}
/// Whether `t` at half its size still has a texel for every pixel of `s`.
fn half_is_enough(s: &ShapeInst, t: &Texture) -> bool {
    (t.w / 2) as f32 * (s.uv[2] - s.uv[0]).abs() >= (s.rect[2] - s.rect[0]).abs().max(1.)
}
/// Blend of the four texels around a point.
fn smooth(t: &Texture, u: f32, v: f32) -> [u8; 4] {
    let x = (u * t.w as f32 - 0.5).clamp(0., (t.w - 1) as f32);
    let y = (v * t.h as f32 - 0.5).clamp(0., (t.h - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (fx, fy) = (((x - x0 as f32) * 256.) as u32, ((y - y0 as f32) * 256.) as u32);
    let right = if x0 + 1 < t.w { 4 } else { 0 };
    let below = if y0 + 1 < t.h { t.w * 4 } else { 0 };
    let k = (y0 * t.w + x0) * 4;
    std::array::from_fn(|c| {
        let at = |o: usize| t.data[k + o + c] as u32;
        let top = at(0) * (256 - fx) + at(right) * fx;
        let low = at(below) * (256 - fx) + at(below + right) * fx;
        ((top * (256 - fy) + low * fy + (1 << 15)) >> 16) as u8
    })
}
fn bgra(c: [f32; 4]) -> [u8; 4] {
    [
        (255. * c[2]) as u8,
        (255. * c[1]) as u8,
        (255. * c[0]) as u8,
        255,
    ]
}
fn edge(d: f32) -> f32 {
    (0.5 - d).clamp(0., 1.)
}
fn distance(r: [f32; 4], radius: [f32; 2], x: f32, y: f32) -> f32 {
    let dx = (r[0] - x).max(x - r[2]);
    let dy = (r[1] - y).max(y - r[3]);
    let a = dx + radius[0];
    let b = dy + radius[1];
    if a <= 0. || b <= 0. || radius[0] * radius[1] == 0. {
        return dx.max(dy);
    }
    let rx = a / radius[0];
    let ry = b / radius[1];
    ((rx * rx + ry * ry).sqrt() - 1.) * radius[0].min(radius[1])
}
fn mask_alpha(mut id: u32, masks: &[MaskInst], x: f32, y: f32) -> f32 {
    let mut alpha = 1.;
    while id != 0 && alpha > 0. {
        let m = &masks[id as usize - 1];
        let a = edge(distance(m.rect, m.radius, x, y));
        alpha *= if m.invert > 0.5 { 1. - a } else { a };
        for (f, d) in
            m.feather
                .into_iter()
                .zip([x - m.rect[0], y - m.rect[1], m.rect[2] - x, m.rect[3] - y])
        {
            if f > 0. {
                let t = (d / f).clamp(0., 1.);
                alpha *= t * t * (3. - 2. * t);
            }
        }
        id = m.parent;
    }
    alpha
}
fn paint(
    dst: &mut [u8],
    w: usize,
    area: Area,
    s: &ShapeInst,
    masks: &[MaskInst],
    texture: Option<&Texture>,
) {
    let [l, t, r, b] = s.rect;
    let Some([x0, y0, x1, y1]) = reach(s, area) else { return };
    let dx = r - l;
    let dy = b - t;
    let iw = 1. / dx.max(0.001);
    let ih = 1. / dy.max(0.001);
    let base = bgra(s.color);
    // Far enough inside a plain shape every pixel gets the same color.
    let plain = matches!(s.kind, 0) && s.mask == 0 && s.color == s.color2;
    let edge_width = s.radius[0].max(s.radius[1]).max(s.stroke + 1.).max(s.soft * 3.).max(1.);
    let flat_alpha = if s.stroke > 0. { 0 } else { (s.color[3] * 256.) as u32 };
    let flat = [
        ((l + edge_width).ceil().max(0.) as usize).clamp(x0, x1) - x0,
        ((r - edge_width).floor().max(0.) as usize).clamp(x0, x1) - x0,
    ];
    for j in y0..y1 {        let y = j as f32 + 0.5;
        let v = (y - t) * ih;
        // Same smooth vertical front as shape.wgsl, constant across this row.
        let glyph_mix = if s.kind == 1 && s.radius[1] > 0. {
            let f = (0.5 + (s.radius[0] - y) / (2. * s.radius[1])).clamp(0., 1.);
            f * f * (3. - 2. * f)
        } else {
            0.
        };
        let line = (j - area[1]) * w;
        let row = &mut dst[(line + x0) * 4..(line + x1) * 4];
        let flat = if plain && flat[0] < flat[1] && y > t + edge_width && y < b - edge_width { flat } else { [0, 0] };
        if flat_alpha > 0 {
            for p in row[flat[0] * 4..flat[1] * 4].as_chunks_mut::<4>().0 {
                for k in 0..3 {
                    p[k] = ((p[k] as u32 * (256 - flat_alpha) + base[k] as u32 * flat_alpha + 128) >> 8) as u8;
                }
            }
        }        for (i, p) in row.chunks_exact_mut(4).enumerate() {
            if i >= flat[0] && i < flat[1] {
                continue;
            }
            let x = (x0 + i) as f32 + 0.5;
            let u = (x - l) * iw;
            let mut a = 1.0;
            let mut c = base;
            let mut mix = glyph_mix;
            match s.kind {
                1..=3 => {
                    let Some(tex) = texture else { continue };
                    if u < 0. || v < 0. || u >= 1. || v >= 1. || tex.w == 0 || tex.h == 0 {
                        continue;
                    }
                    if s.kind == 3 {
                        let src = smooth(tex, s.uv[0] + u * (s.uv[2] - s.uv[0]), s.uv[1] + v * (s.uv[3] - s.uv[1]));
                        // The tint of the image multiplies its color.
                        c = std::array::from_fn(|k| if k == 3 { 255 } else { (src[2 - k] as f32 * s.color[2 - k]) as u8 });
                        a *= src[3] as f32 / 255.;
                        if s.radius != [0.; 2] {
                            a *= edge(distance(s.rect, s.radius, x, y));
                        }
                    } else {
                    let tx = ((s.uv[0] + u * (s.uv[2] - s.uv[0])) * tex.w as f32) as usize;
                    let ty = ((s.uv[1] + v * (s.uv[3] - s.uv[1])) * tex.h as f32) as usize;
                    let k = ty.min(tex.h - 1) * tex.w + tx.min(tex.w - 1);
                    if s.kind == 1 {
                        a *= tex.data[k] as f32 / 255.;
                    } else {
                        let src = &tex.data[k * 4..k * 4 + 4];
                        c = [src[2], src[1], src[0], 255];
                        a *= src[3] as f32 / 255.;
                    }
                    }
                }
                4 => {
                    let q = x - l - dx * 0.5;
                    let z = y - t - dy * 0.5;
                    let rr = dx.min(dy) * 0.5 - s.stroke;
                    let angle = (z.atan2(q) - s.radius[0]).rem_euclid(std::f32::consts::TAU);
                    let end = s.radius[1];
                    let d = if angle <= end {
                        mix = angle / end.max(0.0001);
                        ((q * q + z * z).sqrt() - rr).abs()
                    } else {
                        mix = if angle - end < std::f32::consts::TAU - angle {
                            1.
                        } else {
                            0.
                        };
                        let (sin, cos) = (s.radius[0] + mix * end).sin_cos();
                        ((q - cos * rr).powi(2) + (z - sin * rr).powi(2)).sqrt()
                    };
                    a *= edge(d - s.stroke);
                }
                5 => {
                    let f = (((x - l) * dx + (y - t) * dy) / (dx * dx + dy * dy).max(0.0001))
                        .clamp(0., 1.);
                    a *= edge(
                        ((x - l - dx * f).powi(2) + (y - t - dy * f).powi(2)).sqrt() - s.stroke,
                    );
                }
                _ => {
                    let d = distance(s.rect, s.radius, x, y);
                    a *= if s.stroke > 0. {
                        edge((d + s.stroke * 0.5).abs() - s.stroke * 0.5)
                    } else if s.soft > 0. {
                        1. / (1. + (d / (s.soft * 0.42)).exp())
                    } else {
                        edge(d)
                    };
                    mix = (u * s.uv[0] + v * s.uv[1]).clamp(0., 1.);
                }
            }
            if a <= 0. {
                continue;
            }
            if mix > 0. && s.color != s.color2 {
                let m = std::array::from_fn(|k| s.color[k] + mix * (s.color2[k] - s.color[k]));
                c = bgra(m);
                a *= m[3];
            } else {
                a *= s.color[3];
            }
            if s.mask != 0 {
                a *= mask_alpha(s.mask, masks, x, y);
            }
            if a >= 0.999 {
                p.copy_from_slice(&c)
            } else {
                let alpha = (a * 256.) as u32;
                for k in 0..3 {
                    p[k] = ((p[k] as u32 * (256 - alpha) + c[k] as u32 * alpha + 128) >> 8) as u8;
                }
                p[3] = 255;
            }
        }
    }
}

#[cfg(windows)]
pub(crate) fn present(window: &winit::window::Window, pixels: &[u8], w: u32, h: u32) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDC(hwnd: isize) -> isize;
        fn ReleaseDC(hwnd: isize, dc: isize) -> i32;
    }
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn SetDIBitsToDevice(
            dc: isize,
            x: i32,
            y: i32,
            w: u32,
            h: u32,
            sx: i32,
            sy: i32,
            start: u32,
            lines: u32,
            bits: *const u8,
            info: *const u32,
            usage: u32,
        ) -> i32;
    }
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return;
    };
    let hwnd = win.hwnd.get();
    // BITMAPINFOHEADER: top-down BGRA, one plane, 32 bits per pixel, BI_RGB.
    let header = [40u32, w, h.wrapping_neg(), (32 << 16) | 1, 0, 0, 0, 0, 0, 0];
    assert_eq!(pixels.len(), w as usize * h as usize * 4);
    // SAFETY: the live window owns the handle. The 32-bit rows are DWORD-aligned
    // and both buffers remain alive until the synchronous transfer completes.
    unsafe {
        let dc = GetDC(hwnd);
        if dc != 0 {
            SetDIBitsToDevice(
                dc,
                0,
                0,
                w,
                h,
                0,
                0,
                0,
                h,
                pixels.as_ptr(),
                header.as_ptr(),
                0,
            );
            ReleaseDC(hwnd, dc);
        }
    }
}
