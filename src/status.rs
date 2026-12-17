//! The line of text along the bottom of the window that lists the keys.
//!
//! It is drawn here instead of with egui so that it fades as one image with the
//! dial's opacity. Faded with egui, the white outline would show through the
//! black letters, which are drawn over it.

use resvg::tiny_skia::{self, FillRule, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};
use ttf_parser::{Face, FaceParsingError, GlyphId, OutlineBuilder};

/// Height of the strip of the window the text takes, in points.
pub const HEIGHT: f32 = 22.0;

const TEXT: &str = "S/click lock · Right-drag turn · N north · -/+ opacity · D titlebar · Q quit";
/// What goes between words: more than one space keeps the items apart.
const WORD_GAP: &str = "  ";

/// Font size in points. The text shrinks to fit narrow windows, down to the
/// smaller size, and is cut short after that.
const FONT_SIZE: f32 = 12.0;
const MIN_FONT_SIZE: f32 = 9.0;
/// Space kept clear at the left and right, in points.
const MARGIN: f32 = 6.0;
/// Width of the white edge around the letters, in points.
const OUTLINE: f32 = 1.0;

pub struct StatusLine {
    face: Face<'static>,
}

impl StatusLine {
    pub fn new(font: &'static [u8]) -> Result<Self, FaceParsingError> {
        Ok(Self {
            face: Face::parse(font, 0)?,
        })
    }

    fn glyph(&self, c: char) -> GlyphId {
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
    fn width(&self, text: &str, size: f32) -> f32 {
        text.chars().map(|c| self.advance(c)).sum::<f32>() * self.units(size)
    }

    /// Returns what to show in `room` pixels at the given display scale, and the
    /// font size in pixels.
    fn fit(&self, room: f32, scale: f32) -> (String, f32) {
        // The items between the dots, each with its words spaced out.
        let items: Vec<String> = TEXT
            .split(" · ")
            .map(|item| item.split(' ').collect::<Vec<_>>().join(WORD_GAP))
            .collect();
        let separator = format!("{WORD_GAP}·{WORD_GAP}");
        let full = items.join(&separator);
        let size = FONT_SIZE * scale;
        let width = self.width(&full, size);
        if width <= room {
            return (full, size);
        }
        let size = (size * room / width).max(MIN_FONT_SIZE * scale);
        if self.width(&full, size) <= room {
            return (full, size);
        }
        // Drop whole items from the end.
        let text = (0..items.len())
            .rev()
            .map(|n| {
                let shown = items[..n].iter().map(String::as_str).chain(["…"]);
                shown.collect::<Vec<_>>().join(&separator)
            })
            .find(|text| self.width(text, size) <= room)
            .unwrap_or_default();
        (text, size)
    }

    /// Draws the text centered in an image of the given size in pixels.
    pub fn render(&self, width: u32, height: u32, scale: f32) -> Pixmap {
        let mut pixmap = Pixmap::new(width.max(1), height.max(1)).expect("size is in range");
        let (text, size) = self.fit(width as f32 - 2.0 * MARGIN * scale, scale);
        let units = self.units(size);
        let cap_height = f32::from(self.face.capital_height().unwrap_or(0)) * units;

        // Starting on whole pixels keeps the letters as sharp as they can be.
        let mut outline = Outline {
            path: PathBuilder::new(),
            x: ((width as f32 - self.width(&text, size)) / 2.0).round(),
            baseline: ((height as f32 + cap_height) / 2.0).round(),
            units,
        };
        for c in text.chars() {
            self.face.outline_glyph(self.glyph(c), &mut outline);
            outline.x += self.advance(c) * units;
        }
        let Some(path) = outline.path.finish() else {
            return pixmap;
        };

        let mut paint = Paint::default();
        paint.set_color(tiny_skia::Color::WHITE);
        let stroke = Stroke {
            width: 2.0 * OUTLINE * scale, // half of it is outside the letters
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        paint.set_color(tiny_skia::Color::BLACK);
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap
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

#[cfg(test)]
mod tests {
    use super::*;

    fn status_line() -> StatusLine {
        StatusLine::new(crate::MEDIUM_FONT).unwrap()
    }

    #[test]
    fn font_has_every_character() {
        let status = status_line();
        for c in TEXT.chars().chain(['…']) {
            assert_ne!(status.glyph(c), GlyphId(0), "{c:?}");
        }
    }

    #[test]
    fn words_are_spaced_out() {
        let (text, _) = status_line().fit(10_000.0, 1.0);
        assert!(
            text.starts_with("S/click  lock  ·  Right-drag  turn  ·"),
            "{text}"
        );
    }

    #[test]
    fn text_shrinks_then_is_cut_short() {
        let status = status_line();
        for scale in [1.0, 1.15, 2.0] {
            let (full, _) = status.fit(10_000.0, scale);
            let width = status.width(&full, FONT_SIZE * scale);

            let (text, size) = status.fit(width * 0.9, scale);
            assert_eq!(text, full, "scale {scale}");
            assert!(size < FONT_SIZE * scale);

            let room = 188.0 * scale; // the narrowest window
            let (text, size) = status.fit(room, scale);
            assert_eq!(size, MIN_FONT_SIZE * scale);
            assert!(text.ends_with("turn  ·  …"), "scale {scale}: {text}");
            assert!(status.width(&text, size) <= room);
        }
    }

    /// Checks for black letters with a white edge on a clear background.
    #[test]
    fn renders_outlined_text() {
        let pixmap = status_line().render(800, 25, 1.15);
        let pixels = pixmap.pixels();
        let count = |f: &dyn Fn(&tiny_skia::PremultipliedColorU8) -> bool| {
            pixels.iter().filter(|p| f(p)).count()
        };
        let black = count(&|p| p.alpha() == 255 && p.red() < 60);
        let white = count(&|p| p.alpha() == 255 && p.red() > 200);
        let clear = count(&|p| p.alpha() == 0);
        assert!(
            black > 500 && white > 500,
            "{black} black, {white} white pixels"
        );
        assert!(clear > pixels.len() / 2, "{clear} clear pixels");
        let corners = [0, 799, 800 * 24, 800 * 25 - 1];
        assert!(corners.iter().all(|&i| pixels[i].alpha() == 0));
    }
}
