//! Gendial writes the protractor dial as an SVG. Run it with
//! `cargo run --example gendial` after changing the design.
//!
//! The output is nothing but filled paths, with lines and numbers converted to
//! outlines, so that the app can render it without any fonts.

use std::fmt::Write;

use ttf_parser::{Face, OutlineBuilder};

// All lengths are in SVG user units; the dial is VIEW_SIZE units square.
const VIEW_SIZE: f64 = 1000.0;
const CENTER: f64 = VIEW_SIZE / 2.0;

const RING_OUTER: f64 = 496.0;
const RING_INNER: f64 = 396.0;
const RING_LINE: f64 = 3.0;

const TICK_OUTER: f64 = RING_OUTER - RING_LINE / 2.0;

const CROSSHAIR_END: f64 = 330.0; // stops short of the N, E, S and W letters
const CROSSHAIR_LINE: f64 = 3.0;
const CROSSHAIR_HALO: f64 = 8.0; // white edge that keeps the crosshair visible on dark maps

const NUMBER_RADIUS: f64 = 427.0;

const CARDINAL_SIZE: f64 = 44.0;
const CARDINAL_RADIUS: f64 = 366.0;
const CARDINAL_HALO: f64 = 4.0; // white edge, as for the crosshair

const BLACK: &str = "#000000";
const WHITE: &str = "#ffffff";

/// Returns the length and width of the tick at a heading.
fn tick(deg: u32) -> (f64, f64) {
    if deg.is_multiple_of(10) {
        (34.0, 3.0)
    } else if deg.is_multiple_of(5) {
        (26.0, 2.0)
    } else {
        (17.0, 1.4)
    }
}

/// Returns the point at radius `r` on the given heading, clockwise from up.
fn polar(deg: f64, r: f64) -> (f64, f64) {
    let (sin, cos) = deg.to_radians().sin_cos();
    (CENTER + r * sin, CENTER - r * cos)
}

/// Rounds to two decimals. Adding zero turns -0 into 0.
fn num(v: f64) -> f64 {
    (v * 100.0).round() / 100.0 + 0.0
}

/// Returns the outline of a straight line along the given heading, from radius
/// `r1` to radius `r2`.
fn line_path(deg: f64, r1: f64, r2: f64, width: f64) -> String {
    let (sin, cos) = deg.to_radians().sin_cos();
    let (ox, oy) = (cos * width / 2.0, sin * width / 2.0); // half the width, across the line
    let (x1, y1) = polar(deg, r1);
    let (x2, y2) = polar(deg, r2);
    format!(
        "M{} {}L{} {}L{} {}L{} {}Z",
        num(x1 - ox),
        num(y1 - oy),
        num(x2 - ox),
        num(y2 - oy),
        num(x2 + ox),
        num(y2 + oy),
        num(x1 + ox),
        num(y1 + oy),
    )
}

/// Returns the outline of the band between two radii. The inner circle runs the
/// other way around, which makes it a hole.
fn ring_path(inner: f64, outer: f64) -> String {
    let circle = |r: f64, sweep: u8| {
        let (left, right) = (num(CENTER - r), num(CENTER + r));
        format!(
            "M{left} {CENTER}A{r} {r} 0 0 {sweep} {right} {CENTER}\
             A{r} {r} 0 0 {sweep} {left} {CENTER}Z"
        )
    };
    circle(outer, 1) + &circle(inner, 0)
}

/// Writes glyph outlines as SVG path data.
struct GlyphWriter<F> {
    path: String,
    pen: f64,   // x position of the current glyph, in font units
    to_dial: F, // maps font units, with y growing upward, to the dial
}

impl<F: Fn(f64, f64) -> (f64, f64)> GlyphWriter<F> {
    fn command(&mut self, name: char, points: &[(f32, f32)]) {
        self.path.push(name);
        for (i, &(x, y)) in points.iter().enumerate() {
            let (x, y) = (self.to_dial)(self.pen + f64::from(x), f64::from(y));
            let space = if i > 0 { " " } else { "" };
            write!(self.path, "{space}{} {}", num(x), num(y)).unwrap();
        }
    }
}

impl<F: Fn(f64, f64) -> (f64, f64)> OutlineBuilder for GlyphWriter<F> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.command('M', &[(x, y)]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.command('L', &[(x, y)]);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.command('Q', &[(x1, y1), (x, y)]);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.command('C', &[(x1, y1), (x2, y2), (x, y)]);
    }
    fn close(&mut self) {
        self.path.push('Z');
    }
}

/// Returns the outline of text centered on `(cx, cy)` and rotated clockwise by
/// `deg`.
fn text_path(face: &Face, text: &str, size: f64, (cx, cy): (f64, f64), deg: f64) -> String {
    let glyphs: Vec<_> = text
        .chars()
        .map(|c| face.glyph_index(c).expect("font has the glyph"))
        .collect();
    let advance = |glyph| f64::from(face.glyph_hor_advance(glyph).expect("glyph has a width"));

    let scale = size / f64::from(face.units_per_em());
    let mid_x = glyphs.iter().map(|&g| advance(g)).sum::<f64>() / 2.0;
    let mid_y = f64::from(face.capital_height().expect("font has a capital height")) / 2.0;
    let (sin, cos) = deg.to_radians().sin_cos();

    let mut writer = GlyphWriter {
        path: String::new(),
        pen: 0.0,
        to_dial: |x: f64, y: f64| {
            let (x, y) = ((x - mid_x) * scale, (mid_y - y) * scale);
            (cx + x * cos - y * sin, cy + x * sin + y * cos)
        },
    };
    for glyph in glyphs {
        face.outline_glyph(glyph, &mut writer);
        writer.pen += advance(glyph);
    }
    writer.path
}

fn generate() -> String {
    let face = |data| Face::parse(data, 0).expect("font is valid");
    let bold = face(include_bytes!("../fonts/Go-Bold.ttf"));
    let medium = face(include_bytes!("../fonts/Go-Medium.ttf"));

    let mut svg = format!(
        "<!-- Generated by examples/gendial.rs; do not edit. -->\n\
         <svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {VIEW_SIZE} {VIEW_SIZE}\">\n"
    );
    let mut fill = |path: String, color: &str| {
        writeln!(svg, r#"<path d="{path}" fill="{color}"/>"#).unwrap();
    };

    // Crosshair. The white edge also goes around the ends.
    let cross = |end: f64, width: f64| {
        line_path(0.0, -end, end, width) + &line_path(90.0, -end, end, width)
    };
    let halo_end = CROSSHAIR_END + (CROSSHAIR_HALO - CROSSHAIR_LINE) / 2.0;
    fill(cross(halo_end, CROSSHAIR_HALO), WHITE);
    fill(cross(CROSSHAIR_END, CROSSHAIR_LINE), BLACK);

    // N, E, S and W, in line with the crosshair, just inside the ring.
    for (letter, deg) in [("N", 0.0), ("E", 90.0), ("S", 180.0), ("W", 270.0)] {
        let (x, y) = polar(deg, CARDINAL_RADIUS);
        // The halo is the letter itself, repeated in a small circle.
        let halo = (0..360)
            .step_by(15)
            .map(|a| {
                let (dy, dx) = f64::from(a).to_radians().sin_cos();
                let at = (x + CARDINAL_HALO * dx, y + CARDINAL_HALO * dy);
                text_path(&bold, letter, CARDINAL_SIZE, at, 0.0)
            })
            .collect();
        fill(halo, WHITE);
        fill(text_path(&bold, letter, CARDINAL_SIZE, (x, y), 0.0), BLACK);
    }

    // Ring: a white band with a black line along each edge.
    fill(ring_path(RING_INNER, RING_OUTER), WHITE);
    for r in [RING_OUTER, RING_INNER] {
        fill(ring_path(r - RING_LINE / 2.0, r + RING_LINE / 2.0), BLACK);
    }

    for deg in 0..360 {
        let (length, width) = tick(deg);
        let path = line_path(f64::from(deg), TICK_OUTER - length, TICK_OUTER, width);
        fill(path, BLACK);
    }

    for deg in (0..360).step_by(10) {
        let (face, size) = if deg % 30 == 0 {
            (&bold, 34.0)
        } else {
            (&medium, 25.0)
        };
        let angle = f64::from(deg);
        let at = polar(angle, NUMBER_RADIUS);
        fill(text_path(face, &deg.to_string(), size, at, angle), BLACK);
    }

    svg + "</svg>\n"
}

fn main() -> std::io::Result<()> {
    std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/dial.svg"), generate())
}

#[test]
fn dial_is_up_to_date() {
    assert!(
        include_str!("../dial.svg") == generate(),
        "dial.svg is out of date; run cargo run --example gendial"
    );
}
