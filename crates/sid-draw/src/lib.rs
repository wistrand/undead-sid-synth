//! Pixel drawing into a caller-owned buffer.
//!
//! Everything is drawn in logical pixels: the units of the pixel-art design. A [Scale]
//! maps them to device pixels, and every primitive is built from whole logical pixels, so
//! edges stay crisp and stepped at any scale. At a fractional scale such as 150% logical
//! pixels alternate between one and two device pixels wide; they never blur.
//!
//! Hit testing must use the same mapping as painting: convert a pointer position with
//! [Scale::logical] and compare in logical pixels. Never scale a hit box separately.
//!
//! Pixels are `0x00RRGGBB`, one `u32` each, rows top to bottom. No allocation, no
//! dependencies, no floating point outside [Canvas::arc] and [Scale::from_factor].

pub mod font;

pub use font::{ADVANCE, GLYPH_HEIGHT, GLYPH_WIDTH};

/// `0x00RRGGBB`.
pub type Color = u32;

/// Logical-to-device scale, in 1/256 steps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Scale(u32);

impl Scale {
    pub const ONE: Scale = Scale(256);

    /// 100 is one device pixel per logical pixel. Clamped to 50..=800.
    pub fn from_percent(percent: u32) -> Scale {
        Scale((percent.clamp(50, 800) * 256 + 50) / 100)
    }

    /// From a host scale factor such as 1.5.
    pub fn from_factor(factor: f64) -> Scale {
        let factor = if factor.is_finite() { factor.clamp(0.5, 8.0) } else { 1.0 };
        Scale((factor * 256.0 + 0.5) as u32)
    }

    /// The device coordinate of the left or top edge of logical pixel `logical`.
    pub fn device(self, logical: i32) -> i32 {
        (logical as i64 * self.0 as i64).div_euclid(256) as i32
    }

    /// The logical pixel that covers device coordinate `device`. The inverse of
    /// [Self::device]: `device(l) <= device < device(l + 1)`. Below 100% several logical
    /// pixels can share a device pixel; the last of them is returned.
    pub fn logical(self, device: i32) -> i32 {
        let mut logical = (device as i64 * 256).div_euclid(self.0 as i64) as i32;
        while self.device(logical + 1) <= device {
            logical += 1;
        }
        while self.device(logical) > device {
            logical -= 1;
        }
        logical
    }
}

/// A one-bit image: `rows[y]` holds `width` bits, the leftmost in the highest of them.
pub struct Bitmap<'b> {
    pub width: u32,
    pub rows: &'b [u32],
}

pub struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: i32,
    height: i32,
    scale: Scale,
    /// Device rectangle drawing is limited to: x0, y0, x1, y1, the last two exclusive.
    clip: [i32; 4],
}

impl<'a> Canvas<'a> {
    /// `pixels` holds rows of `width` device pixels. Rows beyond `height`, or that do not
    /// fit in the slice, are not drawn to.
    pub fn new(pixels: &'a mut [u32], width: usize, height: usize, scale: Scale) -> Canvas<'a> {
        let width = width.min(i32::MAX as usize);
        let height = if width == 0 { 0 } else { height.min(pixels.len() / width).min(i32::MAX as usize) };
        Canvas { pixels, width: width as i32, height: height as i32, scale, clip: [0, 0, width as i32, height as i32] }
    }

    pub fn scale(&self) -> Scale {
        self.scale
    }

    /// Limits drawing to a logical rectangle (and the buffer).
    pub fn set_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.clip = [
            self.scale.device(x).clamp(0, self.width),
            self.scale.device(y).clamp(0, self.height),
            self.scale.device(x.saturating_add(w.max(0))).clamp(0, self.width),
            self.scale.device(y.saturating_add(h.max(0))).clamp(0, self.height),
        ];
    }

    pub fn reset_clip(&mut self) {
        self.clip = [0, 0, self.width, self.height];
    }

    /// Fills the whole buffer, ignoring the clip.
    pub fn clear(&mut self, color: Color) {
        let len = (self.width * self.height) as usize;
        self.pixels[..len].fill(color);
    }

    fn fill_device(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: Color) {
        let (x0, y0) = (x0.max(self.clip[0]), y0.max(self.clip[1]));
        let (x1, y1) = (x1.min(self.clip[2]), y1.min(self.clip[3]));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for y in y0..y1 {
            let row = (y * self.width) as usize;
            self.pixels[row + x0 as usize..row + x1 as usize].fill(color);
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        let s = self.scale;
        self.fill_device(s.device(x), s.device(y), s.device(x.saturating_add(w)), s.device(y.saturating_add(h)), color);
    }

    pub fn pixel(&mut self, x: i32, y: i32, color: Color) {
        self.fill_rect(x, y, 1, 1, color);
    }

    pub fn hline(&mut self, x: i32, y: i32, len: i32, color: Color) {
        self.fill_rect(x, y, len, 1, color);
    }

    pub fn vline(&mut self, x: i32, y: i32, len: i32, color: Color) {
        self.fill_rect(x, y, 1, len, color);
    }

    /// A one-pixel outline just inside the rectangle.
    pub fn frame_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.hline(x, y, w, color);
        self.hline(x, y + h - 1, w, color);
        self.vline(x, y, h, color);
        self.vline(x + w - 1, y, h, color);
    }

    /// A stepped line including both end points.
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: Color) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let (mut x, mut y, mut error) = (x0, y0, dx + dy);
        loop {
            self.pixel(x, y, color);
            if x == x1 && y == y1 {
                break;
            }
            let doubled = 2 * error;
            if doubled >= dy {
                error += dy;
                x += sx;
            }
            if doubled <= dx {
                error += dx;
                y += sy;
            }
        }
    }

    /// Calls `plot` with every offset on a circle outline of radius `r`. Some repeat.
    fn outline(r: i32, mut plot: impl FnMut(i32, i32)) {
        let (mut x, mut y, mut decision) = (r, 0, 1 - r);
        while x >= y {
            for (dx, dy) in [(x, y), (y, x), (-x, y), (-y, x), (x, -y), (y, -x), (-x, -y), (-y, -x)] {
                plot(dx, dy);
            }
            y += 1;
            if decision < 0 {
                decision += 2 * y + 1;
            } else {
                x -= 1;
                decision += 2 * (y - x) + 1;
            }
        }
    }

    pub fn circle(&mut self, cx: i32, cy: i32, r: i32, color: Color) {
        if r < 0 {
            return;
        }
        Self::outline(r, |dx, dy| self.pixel(cx + dx, cy + dy, color));
    }

    pub fn fill_circle(&mut self, cx: i32, cy: i32, r: i32, color: Color) {
        if r < 0 {
            return;
        }
        // The same outline as [Self::circle], filled row by row.
        Self::outline(r, |dx, dy| {
            if dx >= 0 {
                self.hline(cx - dx, cy + dy, 2 * dx + 1, color);
            }
        });
    }

    /// The part of a circle outline from `from` to `to` degrees, clockwise, with 0 at
    /// twelve o'clock: the sweep of a knob. `to` may exceed 360 or be less than `from`.
    pub fn arc(&mut self, cx: i32, cy: i32, r: i32, from: f32, to: f32, color: Color) {
        if r < 0 || !from.is_finite() || !to.is_finite() {
            return;
        }
        let sweep = if to - from >= 360.0 { 360.0 } else { (to - from).rem_euclid(360.0) };
        let start = from.rem_euclid(360.0);
        Self::outline(r, |dx, dy| {
            let angle = (dx as f32).atan2(-dy as f32).to_degrees().rem_euclid(360.0);
            if (angle - start).rem_euclid(360.0) <= sweep {
                self.pixel(cx + dx, cy + dy, color);
            }
        });
    }

    /// Draws a one-bit image with its set bits in `color`. Clear bits are left alone.
    pub fn bitmap(&mut self, x: i32, y: i32, bitmap: &Bitmap, color: Color) {
        self.bitmap_scaled(x, y, bitmap, color, 1);
    }

    /// [Self::bitmap] with every bit drawn as a square of `size` logical pixels.
    pub fn bitmap_scaled(&mut self, x: i32, y: i32, bitmap: &Bitmap, color: Color, size: i32) {
        if size <= 0 {
            return;
        }
        let width = bitmap.width.min(32);
        for (row, bits) in bitmap.rows.iter().enumerate() {
            // Runs of set bits become one fill each.
            let mut column = 0;
            while column < width {
                if bits >> (width - 1 - column) & 1 == 0 {
                    column += 1;
                    continue;
                }
                let start = column;
                while column < width && bits >> (width - 1 - column) & 1 == 1 {
                    column += 1;
                }
                self.fill_rect(x + start as i32 * size, y + row as i32 * size, (column - start) as i32 * size, size, color);
            }
        }
    }

    /// Draws one line of text with its top left at `(x, y)`. Returns the x after it.
    pub fn text(&mut self, x: i32, y: i32, text: &str, color: Color) -> i32 {
        self.text_scaled(x, y, text, color, 1)
    }

    /// [Self::text] with every font pixel drawn as a square of `size` logical pixels.
    pub fn text_scaled(&mut self, x: i32, y: i32, text: &str, color: Color, size: i32) -> i32 {
        let mut pen = x;
        for c in text.chars() {
            let rows = font::glyph(c).map(u32::from);
            self.bitmap_scaled(pen, y, &Bitmap { width: GLYPH_WIDTH as u32, rows: &rows }, color, size);
            pen += ADVANCE * size;
        }
        pen
    }
}

/// The width of a line of text in logical pixels, without the gap after the last character.
pub fn text_width(text: &str) -> i32 {
    let count = text.chars().count() as i32;
    (count * ADVANCE - 1).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Renders with `draw` and returns the buffer as rows of '#' and '.'.
    fn render(width: usize, height: usize, percent: u32, draw: impl FnOnce(&mut Canvas)) -> Vec<String> {
        let mut pixels = vec![0u32; width * height];
        let mut canvas = Canvas::new(&mut pixels, width, height, Scale::from_percent(percent));
        draw(&mut canvas);
        pixels.chunks(width).map(|row| row.iter().map(|p| if *p != 0 { '#' } else { '.' }).collect()).collect()
    }

    #[test]
    fn every_device_pixel_belongs_to_one_logical_pixel() {
        for percent in [100, 125, 150, 175, 200, 300] {
            let scale = Scale::from_percent(percent);
            for device in -50..500 {
                let logical = scale.logical(device);
                assert!(scale.device(logical) <= device && device < scale.device(logical + 1), "{percent}% {device}");
            }
            for logical in -50..300 {
                assert_eq!(scale.logical(scale.device(logical)), logical, "{percent}% {logical}");
            }
        }
    }

    #[test]
    fn adjacent_rectangles_tile_without_gaps_or_overlap_at_any_scale() {
        for percent in [100, 150, 200, 250] {
            let mut pixels = vec![0u32; 64 * 8];
            let mut canvas = Canvas::new(&mut pixels, 64, 8, Scale::from_percent(percent));
            // Additive colors: an overlap or a gap would show as a wrong value.
            for x in 0..20 {
                canvas.fill_rect(x, 0, 1, 4, 1 + x as u32);
            }
            let edge = canvas.scale().device(20).min(64);
            for (i, pixel) in pixels[..64].iter().enumerate() {
                let expected = if (i as i32) < edge { 1 + canvas_logical(percent, i as i32) as u32 } else { 0 };
                assert_eq!(*pixel, expected, "{percent}% device x {i}");
            }
        }
    }

    fn canvas_logical(percent: u32, device: i32) -> i32 {
        Scale::from_percent(percent).logical(device)
    }

    #[test]
    fn reference_rectangle_at_three_scales() {
        let draw = |c: &mut Canvas| c.frame_rect(1, 1, 3, 3, 1);
        assert_eq!(render(6, 5, 100, draw), ["......", ".###..", ".#.#..", ".###..", "......"]);
        assert_eq!(
            render(12, 10, 200, draw),
            ["............", "............", "..######....", "..######....", "..##..##....", "..##..##....", "..######....", "..######....", "............", "............"]
        );
        // 150%: logical pixels are 1, 2, 1, 2 device pixels wide.
        assert_eq!(
            render(9, 8, 150, draw),
            [".........", ".#####...", ".#####...", ".##.##...", ".#####...", ".#####...", ".........", "........."]
        );
    }

    #[test]
    fn reference_text() {
        let rows = render(12, 7, 100, |c| {
            let end = c.text(0, 0, "a1", 1);
            assert_eq!(end, 12);
        });
        assert_eq!(rows, [".###....#...", "#...#..##...", "#...#...#...", "#####...#...", "#...#...#...", "#...#...#...", "#...#..###.."]);
        assert_eq!(text_width("a1"), 11);
        assert_eq!(text_width(""), 0);
    }

    #[test]
    fn reference_circle_and_line() {
        assert_eq!(render(5, 5, 100, |c| c.circle(2, 2, 2, 1)), [".###.", "#...#", "#...#", "#...#", ".###."]);
        assert_eq!(render(5, 5, 100, |c| c.fill_circle(2, 2, 2, 1)), [".###.", "#####", "#####", "#####", ".###."]);
        // Bresenham steps down on the first pixel when the error ties, so the line is not
        // symmetric about its middle. (The expectation first written here was, and was
        // wrong: the test had never been run.)
        assert_eq!(render(5, 3, 100, |c| c.line(0, 0, 4, 2, 1)), ["#....", ".##..", "...##"]);
        // Steep, backwards and single-pixel lines end where they are told to.
        assert_eq!(render(3, 5, 100, |c| c.line(2, 4, 0, 0, 1)), ["#..", "#..", ".#.", ".#.", "..#"]);
        assert_eq!(render(2, 2, 100, |c| c.line(1, 1, 1, 1, 1)), ["..", ".#"]);
    }

    #[test]
    fn arc_draws_only_its_sweep() {
        // The right half of a circle: from twelve o'clock clockwise to six.
        let rows = render(7, 7, 100, |c| c.arc(3, 3, 3, 0.0, 180.0, 1));
        for row in &rows {
            assert!(!row[..3].contains('#'), "{rows:?}");
        }
        assert!(rows.iter().any(|row| row.ends_with('#')));
        // A full sweep equals the circle.
        assert_eq!(render(7, 7, 100, |c| c.arc(3, 3, 3, 0.0, 360.0, 1)), render(7, 7, 100, |c| c.circle(3, 3, 3, 1)));
    }

    #[test]
    fn clip_limits_drawing_and_nothing_writes_outside_the_buffer() {
        let rows = render(6, 4, 100, |c| {
            c.set_clip(1, 1, 2, 2);
            c.fill_rect(-10, -10, 100, 100, 1);
            c.reset_clip();
            c.line(-5, 3, 50, 3, 1);
            c.circle(0, 0, 40, 1);
        });
        assert_eq!(rows[..3], ["......", ".##...", ".##..."]);
        assert_eq!(rows[3], "######");
    }
}
