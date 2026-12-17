//! The caption shown as each song comes in, like the lower-left titles in an old music video:
//! the artwork (if the file has any), then the artist, "Title" and album, in white with a
//! shadow, over a soft darkening of the bottom of the picture. Drawn once per song on the CPU,
//! then laid over the effects (and faded) on the GPU.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};

/// What a song's caption says and shows. Read from the file's tags by the caller.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SongInfo {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub artwork: Option<Artwork>,
}

/// A picture, RGBA, 8 bits a channel, not premultiplied.
#[derive(Clone, Debug, PartialEq)]
pub struct Artwork {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A full frame, RGBA premultiplied by alpha, transparent where there's no caption.
pub fn draw(info: &SongInfo, width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let s = height as f32 / 1080.0;
    let mut canvas = Canvas {
        w,
        top: (h as f32 * 0.55) as usize,
        px: vec![[0.0; 4]; w * (h - (h as f32 * 0.55) as usize)],
    };

    // Darken the bottom of the picture a little, so the words read over any effect.
    for y in canvas.top..h {
        let x = (y - canvas.top) as f32 / (h - canvas.top) as f32;
        let a = 0.6 * x * x;
        for p in canvas.row(y) {
            *p = [0.0, 0.0, 0.0, a];
        }
    }

    let font = FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).expect("font");
    let margin = 90.0 * s;
    let bottom = h as f32 - 95.0 * s;
    let art = 180.0 * s;
    let text_x = margin
        + if info.artwork.is_some() {
            art + 32.0 * s
        } else {
            0.0
        };
    let max_w = w as f32 - text_x - margin;

    // Lines from the bottom up: (text, size, opacity, bold).
    let mut lines: Vec<(String, f32, f32, bool)> = vec![];
    if let Some(album) = info.album.as_deref().filter(|a| !a.trim().is_empty()) {
        lines.push((album.trim().to_string(), 30.0 * s, 0.8, false));
    }
    lines.push((
        format!("\u{201C}{}\u{201D}", info.title.trim()),
        44.0 * s,
        1.0,
        false,
    ));
    if let Some(artist) = info.artist.as_deref().filter(|a| !a.trim().is_empty()) {
        lines.push((artist.trim().to_string(), 50.0 * s, 1.0, true));
    }

    let mut mask = Mask::new(&canvas);
    let mut y = bottom;
    let mut block_top = bottom;
    for (i, (text, size, alpha, bold)) in lines.iter().enumerate() {
        let scale = PxScale::from(*size);
        let sf = font.as_scaled(scale);
        if i > 0 {
            y -= sf.descent().abs() + 10.0 * s;
        }
        let text = fit(&font, scale, text, max_w);
        let baseline = y;
        mask.text(
            &font,
            scale,
            &text,
            text_x,
            baseline,
            *alpha,
            if *bold { 1.4 * s } else { 0.0 },
        );
        y = baseline - sf.ascent();
        block_top = y;
    }

    let art_rect = info.artwork.as_ref().map(|a| {
        // Square, its bottom level with the text's, at least as tall as the text.
        let size = art.max(bottom - block_top);
        let (x0, y0) = (margin, bottom - size + 6.0 * s);
        (a, x0, y0, size)
    });

    // Shadow: the words (and the artwork's square) shifted and blurred, in black.
    let mut shadow = mask.coverage.clone();
    if let Some((_, x0, y0, size)) = art_rect {
        mask.rect(&mut shadow, x0, y0, size, size, 1.0);
    }
    let shadow = mask.shifted_blur(&shadow, (4.0 * s) as isize, (3.0 * s).max(1.0) as usize);
    canvas.over_mask(&shadow, [0.0, 0.0, 0.0], 0.75);

    if let Some((a, x0, y0, size)) = art_rect {
        canvas.picture(a, x0, y0, size, (3.0 * s).max(1.0));
    }
    canvas.over_mask(&mask.coverage, [1.0, 1.0, 1.0], 1.0);

    let mut out = vec![0u8; w * h * 4];
    let to8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    for y in canvas.top..h {
        for (x, p) in canvas.row(y).iter().enumerate() {
            let i = (y * w + x) * 4;
            out[i..i + 4].copy_from_slice(&[to8(p[0]), to8(p[1]), to8(p[2]), to8(p[3])]);
        }
    }
    out
}

/// `text`, cut short with an ellipsis if it's wider than `max_w`.
fn fit(font: &FontRef, scale: PxScale, text: &str, max_w: f32) -> String {
    let width = |t: &str| {
        let sf = font.as_scaled(scale);
        let mut x = 0.0;
        let mut prev = None;
        for c in t.chars() {
            let id = sf.glyph_id(c);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            x += sf.h_advance(id);
            prev = Some(id);
        }
        x
    };
    if width(text) <= max_w {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let t: String = chars.iter().collect::<String>().trim_end().to_string() + "\u{2026}";
        if width(&t) <= max_w {
            return t;
        }
    }
    String::new()
}

/// The bottom band of the frame, premultiplied RGBA in floats.
struct Canvas {
    w: usize,
    top: usize,
    px: Vec<[f32; 4]>,
}

impl Canvas {
    fn row(&mut self, y: usize) -> &mut [[f32; 4]] {
        let start = (y - self.top) * self.w;
        &mut self.px[start..start + self.w]
    }

    fn over(p: &mut [f32; 4], rgb: [f32; 3], a: f32) {
        let keep = 1.0 - a;
        for c in 0..3 {
            p[c] = rgb[c] * a + p[c] * keep;
        }
        p[3] = a + p[3] * keep;
    }

    fn over_mask(&mut self, mask: &[f32], rgb: [f32; 3], alpha: f32) {
        for (p, &m) in self.px.iter_mut().zip(mask) {
            if m > 0.0 {
                Self::over(p, rgb, (m * alpha).min(1.0));
            }
        }
    }

    /// The artwork, scaled (bilinear) to a `size` square at (`x0`, `y0`), with a pale border.
    fn picture(&mut self, art: &Artwork, x0: f32, y0: f32, size: f32, border: f32) {
        if art.width == 0
            || art.height == 0
            || art.rgba.len() < (art.width * art.height * 4) as usize
        {
            return;
        }
        let rows = self.px.len() / self.w;
        let (aw, ah) = (art.width as usize, art.height as usize);
        // Fill the square, cropping the longer side.
        let side = aw.min(ah) as f32;
        let (ox, oy) = ((aw as f32 - side) / 2.0, (ah as f32 - side) / 2.0);
        let x_from = (x0 - border).floor().max(0.0) as usize;
        let x_to = ((x0 + size + border).ceil() as usize).min(self.w);
        let y_from = (y0 - border).floor().max(self.top as f32) as usize;
        let y_to = ((y0 + size + border).ceil() as usize).min(self.top + rows);
        let texel = |x: usize, y: usize| {
            let i = (y.min(ah - 1) * aw + x.min(aw - 1)) * 4;
            let p = &art.rgba[i..i + 4];
            [p[0], p[1], p[2], p[3]].map(|v| v as f32 / 255.0)
        };
        for y in y_from..y_to {
            for x in x_from..x_to {
                let (fx, fy) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                let p = &mut self.px[(y - self.top) * self.w + x];
                if fx < 0.0 || fy < 0.0 || fx >= size || fy >= size {
                    Self::over(p, [0.92, 0.92, 0.9], 0.85);
                    continue;
                }
                let sx = (ox + fx / size * side - 0.5).max(0.0);
                let sy = (oy + fy / size * side - 0.5).max(0.0);
                let (ix, iy) = (sx as usize, sy as usize);
                let (tx, ty) = (sx - ix as f32, sy - iy as f32);
                let mix = |a: [f32; 4], b: [f32; 4], t: f32| {
                    [0, 1, 2, 3].map(|c| a[c] + (b[c] - a[c]) * t)
                };
                let top = mix(texel(ix, iy), texel(ix + 1, iy), tx);
                let bot = mix(texel(ix, iy + 1), texel(ix + 1, iy + 1), tx);
                let c = mix(top, bot, ty);
                Self::over(p, [c[0], c[1], c[2]], c[3]);
            }
        }
    }
}

/// Coverage (0-1) over the canvas's band.
struct Mask {
    w: usize,
    top: usize,
    coverage: Vec<f32>,
}

impl Mask {
    fn new(c: &Canvas) -> Self {
        Mask {
            w: c.w,
            top: c.top,
            coverage: vec![0.0; c.px.len()],
        }
    }

    fn rows(&self) -> usize {
        self.coverage.len() / self.w
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        font: &FontRef,
        scale: PxScale,
        text: &str,
        x: f32,
        baseline: f32,
        alpha: f32,
        bold: f32,
    ) {
        let sf = font.as_scaled(scale);
        let mut caret = x;
        let mut prev = None;
        for ch in text.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                caret += sf.kern(p, id);
            }
            // Bold: the same glyph drawn a little to the right too.
            let passes: &[f32] = if bold > 0.0 { &[0.0, 0.5, 1.0] } else { &[0.0] };
            for &shift in passes {
                let glyph =
                    id.with_scale_and_position(scale, point(caret + shift * bold, baseline));
                if let Some(outline) = font.outline_glyph(glyph) {
                    let b = outline.px_bounds();
                    let rows = self.rows();
                    outline.draw(|gx, gy, v| {
                        let px = b.min.x as isize + gx as isize;
                        let py = b.min.y as isize + gy as isize - self.top as isize;
                        if px >= 0 && py >= 0 && (px as usize) < self.w && (py as usize) < rows {
                            let c = &mut self.coverage[py as usize * self.w + px as usize];
                            *c = c.max(v * alpha);
                        }
                    });
                }
            }
            caret += sf.h_advance(id);
            prev = Some(id);
        }
    }

    fn rect(&self, into: &mut [f32], x0: f32, y0: f32, w: f32, h: f32, v: f32) {
        let rows = self.rows();
        let ys = (y0.max(self.top as f32) as usize - self.top).min(rows);
        let ye = (((y0 + h).max(0.0) as usize).saturating_sub(self.top)).min(rows);
        let xs = (x0.max(0.0) as usize).min(self.w);
        let xe = ((x0 + w).max(0.0) as usize).min(self.w);
        for y in ys..ye {
            for c in &mut into[y * self.w + xs..y * self.w + xe] {
                *c = c.max(v);
            }
        }
    }

    /// `m` moved down and right by `shift`, then blurred (two box passes of `radius`).
    fn shifted_blur(&self, m: &[f32], shift: isize, radius: usize) -> Vec<f32> {
        let (w, rows) = (self.w, self.rows());
        let mut a = vec![0.0; m.len()];
        for y in 0..rows {
            for x in 0..w {
                let (sx, sy) = (x as isize - shift, y as isize - shift);
                if sx >= 0 && sy >= 0 {
                    a[y * w + x] = m[sy as usize * w + sx as usize];
                }
            }
        }
        let r = radius as isize;
        let norm = 1.0 / (2 * r + 1) as f32;
        let mut b = vec![0.0; m.len()];
        for _ in 0..2 {
            for y in 0..rows {
                for x in 0..w {
                    let mut sum = 0.0;
                    for k in -r..=r {
                        let xx = (x as isize + k).clamp(0, w as isize - 1) as usize;
                        sum += a[y * w + xx];
                    }
                    b[y * w + x] = sum * norm;
                }
            }
            for y in 0..rows {
                for x in 0..w {
                    let mut sum = 0.0;
                    for k in -r..=r {
                        let yy = (y as isize + k).clamp(0, rows as isize - 1) as usize;
                        sum += b[yy * w + x];
                    }
                    a[y * w + x] = sum * norm;
                }
            }
        }
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caption_is_drawn_low_down_and_long_names_fit() {
        let info = SongInfo {
            title: "A very long song title that goes on and on and on, far past the edge of the picture".into(),
            artist: Some("Artist".into()),
            album: Some("Album".into()),
            artwork: Some(Artwork {
                width: 2,
                height: 2,
                rgba: vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255],
            }),
        };
        let (w, h) = (640, 360);
        let px = draw(&info, w, h);
        assert_eq!(px.len(), (w * h * 4) as usize);
        // Nothing in the top half; white text and the artwork in the lower left.
        assert!(px[..(w * h * 2) as usize].iter().all(|&v| v == 0));
        let bright = |x0: u32, x1: u32| {
            (h / 2..h).any(|y| (x0..x1).any(|x| px[((y * w + x) * 4) as usize] > 200))
        };
        assert!(bright(0, w / 4));
        // The long title is cut short, so it stays off the right-hand margin.
        assert!(!bright(w - 20, w));
    }
}
