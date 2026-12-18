//! Turns a line of text into a path, so that it can be drawn with tiny-skia.

use resvg::tiny_skia::{Path, PathBuilder};
use ttf_parser::{Face, FaceParsingError, GlyphId, OutlineBuilder};

pub struct Font {
    face: Face<'static>,
}

impl Font {
    pub fn new(data: &'static [u8]) -> Result<Self, FaceParsingError> {
        Ok(Self {
            face: Face::parse(data, 0)?,
        })
    }

    pub fn glyph(&self, c: char) -> GlyphId {
        self.face.glyph_index(c).unwrap_or(GlyphId(0)) // the font's "missing" glyph
    }

    /// Returns the factor from font units to pixels for a font size in pixels.
    fn units(&self, size: f32) -> f32 {
        size / f32::from(self.face.units_per_em())
    }

    fn advance(&self, c: char) -> f32 {
        f32::from(self.face.glyph_hor_advance(self.glyph(c)).unwrap_or(0))
    }

    /// Returns the width of `text` in pixels at a font size in pixels.
    pub fn width(&self, text: &str, size: f32) -> f32 {
        text.chars().map(|c| self.advance(c)).sum::<f32>() * self.units(size)
    }

    /// Returns the height of capital letters in pixels at a font size in pixels.
    pub fn cap_height(&self, size: f32) -> f32 {
        f32::from(self.face.capital_height().unwrap_or(0)) * self.units(size)
    }

    /// Returns the height of a line of text in pixels at a font size in pixels.
    pub fn line_height(&self, size: f32) -> f32 {
        let face = &self.face;
        let units = face.ascender() - face.descender() + face.line_gap();
        f32::from(units) * self.units(size)
    }

    /// Returns the outline of `text` at a font size in pixels, starting at `x`
    /// on the baseline `baseline`. Returns `None` if nothing would show.
    pub fn path(&self, text: &str, size: f32, x: f32, baseline: f32) -> Option<Path> {
        let units = self.units(size);
        let mut outline = Outline {
            path: PathBuilder::new(),
            x,
            baseline,
            units,
        };
        for c in text.chars() {
            self.face.outline_glyph(self.glyph(c), &mut outline);
            outline.x += self.advance(c) * units;
        }
        outline.path.finish()
    }
}

/// Collects glyph outlines into a path, placing each glyph at `x` on the
/// baseline.
struct Outline {
    path: PathBuilder,
    x: f32,
    baseline: f32,
    units: f32, // pixels per font unit
}

impl Outline {
    /// Converts a point in font units, with y growing upward, to pixels.
    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.units, self.baseline - y * self.units)
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        self.path.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        self.path.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x1, y1), (x, y)) = (self.point(x1, y1), self.point(x, y));
        self.path.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x1, y1) = self.point(x1, y1);
        let ((x2, y2), (x, y)) = (self.point(x2, y2), self.point(x, y));
        self.path.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.path.close();
    }
}
