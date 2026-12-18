//! Protractor is an on-screen protractor / compass for reading headings off
//! maps.
//!
//! The whole window is drawn here, on the CPU, into one image with an alpha
//! channel. How it gets onto the screen depends on the system: on Windows a
//! layered window (see `win.rs`), which every Windows composites the same way;
//! elsewhere eframe (see `gui.rs`), whose transparent windows work there.

#![windows_subsystem = "windows"] // no console window

use resvg::tiny_skia::{
    ColorU8, FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform,
};
use resvg::usvg;

#[cfg(not(windows))]
mod gui;
mod status;
mod text;
#[cfg(windows)]
mod win;

const DIAL_SVG: &str = include_str!("../dial.svg");
const BOLD_FONT: &[u8] = include_bytes!("../fonts/Go-Bold.ttf");
const MEDIUM_FONT: &[u8] = include_bytes!("../fonts/Go-Medium.ttf");

const TITLE: &str = "Screen Protractor";

/// Size of the dial when the program starts, and the least it can be, in
/// points.
const INITIAL_SIZE: f32 = 650.0;
const MIN_SIZE: f32 = 200.0;

// Dial opacity, in percent.
const DEFAULT_OPACITY: u8 = 50;
const MIN_OPACITY: u8 = 10;
const MAX_OPACITY: u8 = 100;
const OPACITY_STEP: u8 = 10;

const POINTER_COLOR: ColorU8 = rgb(230, 41, 55);
/// Width of the heading line, in points.
const POINTER_WIDTH: f32 = 1.5;

// The title bar drawn on systems that draw none for a transparent window. Sizes
// are in points.
const TITLE_HEIGHT: f32 = 30.0;
const TITLE_FONT_SIZE: f32 = 12.0;
const TITLE_MARGIN: f32 = 10.0;
const CLOSE_WIDTH: f32 = 46.0;
/// Size of the cross on the close button.
const CLOSE_CROSS: f32 = 10.0;
const TITLE_BACKGROUND: ColorU8 = rgb(243, 243, 243);
const TITLE_TEXT: ColorU8 = rgb(30, 30, 30);
const CLOSE_HOT: ColorU8 = rgb(196, 43, 28);
/// The border drawn with the title bar, on the other sides, so that the
/// window's edges can be found. Width in points.
const BORDER: f32 = 2.0;
const BORDER_COLOR: ColorU8 = WHITE;

const WHITE: ColorU8 = rgb(255, 255, 255);
const BLACK: ColorU8 = rgb(0, 0, 0);

const fn rgb(r: u8, g: u8, b: u8) -> ColorU8 {
    ColorU8::from_rgba(r, g, b, 255)
}

fn load_dial() -> Result<usvg::Tree, usvg::Error> {
    usvg::Tree::from_str(
        DIAL_SVG,
        &usvg::Options::default(),
        &usvg::Resolvers::default(),
    )
}

/// Rasterizes the dial into a `size` x `size` image, turned clockwise by
/// `rotation` degrees.
fn render_dial(tree: &usvg::Tree, size: u32, rotation: f32) -> Pixmap {
    let mut pixmap = Pixmap::new(size, size).expect("dial size is in range");
    let view = tree.size().width();
    let scale = size as f32 / view;
    let transform =
        Transform::from_rotate_at(rotation, view / 2.0, view / 2.0).post_scale(scale, scale);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    pixmap
}

/// A position in the window, in pixels from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

pub const fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// Returns the compass heading in degrees, in [0, 360), of `pos` as seen from
/// `center`, where y grows downward.
fn heading(pos: Point, center: Point) -> f32 {
    let deg = (pos.x - center.x).atan2(center.y - pos.y).to_degrees();
    deg.rem_euclid(360.0)
}

/// Formats a heading to the nearest whole degree.
fn heading_label(deg: f32) -> String {
    format!("{}°", deg.round() as i32 % 360)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Primary,
    Secondary,
}

/// The keys the program responds to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Minus,
    /// Also the key with = on it.
    Plus,
    Zero,
    N,
    S,
    D,
    Q,
    Escape,
}

/// Input from the user, in the form the window system shells hand it over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    PointerMoved(Point),
    Button {
        button: Button,
        pressed: bool,
        pos: Point,
    },
    /// The window stopped getting input, so a button may be let go elsewhere.
    FocusLost,
    /// A key went down. `repeat` is set when it went down by being held.
    Key {
        key: Key,
        repeat: bool,
    },
}

/// What the window has to do in response to input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// Show or hide the title bar and borders.
    Decorations(bool),
    Close,
}

/// What the user controls, apart from the window itself.
#[derive(Clone, Debug, PartialEq)]
struct State {
    opacity: u8,
    /// Direction of the heading line on the screen, clockwise from up.
    heading: f32,
    frozen: bool,
    /// How far the dial is turned clockwise, so that its north is this many
    /// degrees from up.
    rotation: f32,
    /// While the dial is being turned: the angle of the pointer on the dial when
    /// the drag started.
    grip: Option<f32>,
    decorated: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            opacity: DEFAULT_OPACITY,
            heading: 0.0,
            frozen: false,
            rotation: 0.0,
            grip: None,
            decorated: true,
        }
    }
}

impl State {
    /// Turns the heading line toward `pos`, unless it is frozen or the dial is
    /// being turned.
    fn point_at(&mut self, pos: Point, center: Point) {
        if !self.frozen && self.grip.is_none() && pos != center {
            self.heading = heading(pos, center);
        }
    }

    /// The heading line's direction on the dial, which is what the readout shows.
    fn bearing(&self) -> f32 {
        (self.heading - self.rotation).rem_euclid(360.0)
    }

    /// Whether the heading line and readout show. Unless the line is frozen, it
    /// would follow the pointer around while the dial turns, so it hides.
    fn shows_heading(&self) -> bool {
        self.frozen || self.grip.is_none()
    }

    /// Starts or continues turning the dial so that the point under the pointer
    /// stays there.
    fn turn(&mut self, pos: Point, center: Point) {
        if pos == center {
            return;
        }
        let angle = heading(pos, center);
        match self.grip {
            Some(grip) => self.rotation = (angle - grip).rem_euclid(360.0),
            None => self.grip = Some(angle - self.rotation),
        }
    }

    /// Updates the state for one input event. Returns what the window has to do
    /// in response, if anything.
    fn handle(&mut self, input: Input, center: Point) -> Option<Command> {
        match input {
            Input::PointerMoved(pos) if self.grip.is_some() => self.turn(pos, center),
            Input::PointerMoved(pos) => self.point_at(pos, center),
            Input::Button {
                button: Button::Primary,
                pressed: true,
                ..
            } => self.frozen = !self.frozen,
            Input::Button {
                button: Button::Secondary,
                pressed,
                pos,
            } => {
                if pressed {
                    self.turn(pos, center);
                } else {
                    self.grip = None;
                }
            }
            Input::FocusLost => self.grip = None,
            Input::Key { key, repeat } => match key {
                // These repeat while held down.
                Key::Minus => {
                    self.opacity = self.opacity.saturating_sub(OPACITY_STEP).max(MIN_OPACITY);
                }
                Key::Plus => {
                    self.opacity = (self.opacity + OPACITY_STEP).min(MAX_OPACITY);
                }
                _ if repeat => {}
                Key::Zero => self.opacity = DEFAULT_OPACITY,
                Key::N => {
                    self.rotation = 0.0;
                    self.grip = None;
                }
                Key::S => self.frozen = !self.frozen,
                Key::D => {
                    self.decorated = !self.decorated;
                    return Some(Command::Decorations(self.decorated));
                }
                Key::Q | Key::Escape => return Some(Command::Close),
            },
            Input::Button { .. } => {}
        }
        None
    }
}

/// A rectangle in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    fn width(&self) -> f32 {
        self.right - self.left
    }

    fn height(&self) -> f32 {
        self.bottom - self.top
    }

    fn center(&self) -> Point {
        point(
            (self.left + self.right) / 2.0,
            (self.top + self.bottom) / 2.0,
        )
    }

    pub fn contains(&self, pos: Point) -> bool {
        (self.left..self.right).contains(&pos.x) && (self.top..self.bottom).contains(&pos.y)
    }

    fn rect(&self) -> Option<Rect> {
        Rect::from_ltrb(self.left, self.top, self.right, self.bottom)
    }
}

/// Where things go in a window of a given size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The window's size in pixels.
    pub width: u32,
    pub height: u32,
    /// Pixels per point.
    pub scale: f32,
    /// Whether the window has the title bar drawn here.
    pub title_bar: bool,
}

impl Layout {
    /// Converts points to whole pixels.
    pub fn pixels(&self, points: f32) -> f32 {
        (points * self.scale).round()
    }

    pub fn title_bar_height(&self) -> f32 {
        if self.title_bar {
            self.pixels(TITLE_HEIGHT)
        } else {
            0.0
        }
    }

    /// Width of the border on the sides and bottom, if there is one.
    pub fn border(&self) -> f32 {
        if self.title_bar {
            self.pixels(BORDER)
        } else {
            0.0
        }
    }

    /// The title bar, if there is one.
    pub fn title_area(&self) -> Option<Area> {
        self.title_bar.then(|| Area {
            left: 0.0,
            top: 0.0,
            right: self.width as f32,
            bottom: self.title_bar_height(),
        })
    }

    /// The close button on the title bar, if there is one.
    pub fn close_button(&self) -> Option<Area> {
        self.title_area().map(|bar| Area {
            left: bar.right - self.pixels(CLOSE_WIDTH),
            ..bar
        })
    }

    /// The strip along the bottom with the list of keys.
    fn status_area(&self) -> Area {
        let border = self.border();
        let bottom = self.height as f32 - border;
        Area {
            left: border,
            top: (bottom - self.pixels(status::HEIGHT)).max(self.title_bar_height()),
            right: self.width as f32 - border,
            bottom,
        }
    }

    /// Everything between the title bar, border and status line, which the
    /// dial gets.
    fn dial_area(&self) -> Area {
        let status = self.status_area();
        Area {
            top: self.title_bar_height(),
            bottom: status.top,
            ..status
        }
    }

    /// The dial's center, which headings are measured from.
    pub fn center(&self) -> Point {
        self.dial_area().center()
    }
}

/// The program, apart from the window: what the user controls and drawing it.
pub struct App {
    state: State,
    dial: usvg::Tree,
    /// The dial at its current size and rotation.
    dial_image: Option<(u32, f32, Pixmap)>,
    status: status::StatusLine,
    /// The status line at its current size and display scale.
    status_image: Option<(u32, u32, f32, Pixmap)>,
    bold: text::Font,
    medium: text::Font,
    /// Whether the title bar is drawn here instead of by the system.
    draws_title_bar: bool,
    /// Whether the pointer is over the close button.
    pub close_hot: bool,
    /// What the last frame drawn showed.
    last_frame: Option<(Layout, State, bool)>,
    frame: Option<Pixmap>,
}

impl App {
    fn new(draws_title_bar: bool) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self {
            state: State::default(),
            dial: load_dial()?,
            dial_image: None,
            status: status::StatusLine::new(MEDIUM_FONT)?,
            status_image: None,
            bold: text::Font::new(BOLD_FONT)?,
            medium: text::Font::new(MEDIUM_FONT)?,
            draws_title_bar,
            close_hot: false,
            last_frame: None,
            frame: None,
        })
    }

    /// Returns where things go in a window of `width` x `height` pixels, at
    /// `scale` pixels per point.
    pub fn layout(&self, width: u32, height: u32, scale: f32) -> Layout {
        Layout {
            width,
            height,
            scale,
            title_bar: self.draws_title_bar && self.state.decorated,
        }
    }

    /// Makes the next `render` draw a frame even if nothing changed.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn forget_frame(&mut self) {
        self.last_frame = None;
    }

    /// Updates the state for one input event. Returns what the window has to do
    /// in response, if anything.
    pub fn handle(&mut self, input: Input, layout: Layout) -> Option<Command> {
        self.state.handle(input, layout.center())
    }

    /// Turns the heading line toward `pos`, which is where the pointer is.
    /// Unfreezing and resizing change the heading without the pointer moving.
    pub fn point_at(&mut self, pos: Point, layout: Layout) {
        self.state.point_at(pos, layout.center());
    }

    /// Draws the window, premultiplied RGBA. Returns `None` if it would look the
    /// same as when last drawn.
    pub fn render(&mut self, layout: Layout) -> Option<&Pixmap> {
        let key = (layout, self.state.clone(), self.close_hot);
        if self.last_frame.as_ref() == Some(&key) {
            return None;
        }
        self.last_frame = Some(key);

        let mut frame = Pixmap::new(layout.width.max(1), layout.height.max(1))
            .expect("window size is in range");
        self.draw_dial(&mut frame, layout);
        if self.state.shows_heading() {
            self.draw_pointer(&mut frame, layout);
            self.draw_readout(&mut frame, layout);
        }
        self.draw_status_line(&mut frame, layout);
        if layout.title_bar {
            self.draw_title_bar(&mut frame, layout);
        }
        Some(self.frame.insert(frame))
    }

    /// Returns how to draw an image faded to the opacity the user chose.
    fn fade(&self) -> PixmapPaint {
        PixmapPaint {
            opacity: f32::from(self.state.opacity) / 100.0,
            ..PixmapPaint::default() // nearest neighbor: images are drawn 1:1
        }
    }

    /// Draws the dial as large as it fits in its area, on whole pixels to keep
    /// it sharp.
    ///
    /// Rotating an image of the dial instead of drawing it anew would blur it.
    /// Drawing takes a few milliseconds, which is fast enough to do while the
    /// dial turns.
    fn draw_dial(&mut self, frame: &mut Pixmap, layout: Layout) {
        let area = layout.dial_area();
        let side = area.width().min(area.height()).floor();
        if side < 1.0 {
            return;
        }
        let side_px = side as u32;
        let rotation = self.state.rotation;
        let stale = !matches!(&self.dial_image, Some((s, r, _)) if *s == side_px && *r == rotation);
        if stale {
            let image = render_dial(&self.dial, side_px, rotation);
            self.dial_image = Some((side_px, rotation, image));
        }
        let (_, _, image) = self.dial_image.as_ref().expect("just drawn");
        let x = area.left + ((area.width() - side) / 2.0).floor();
        let y = area.top + ((area.height() - side) / 2.0).floor();
        frame.draw_pixmap(
            x as i32,
            y as i32,
            image.as_ref(),
            &self.fade(),
            Transform::identity(),
            None,
        );
    }

    /// Draws the heading line from the dial's center past the window's edge.
    fn draw_pointer(&self, frame: &mut Pixmap, layout: Layout) {
        let center = layout.center();
        let (sin, cos) = self.state.heading.to_radians().sin_cos();
        let reach = (layout.width as f32).hypot(layout.height as f32);
        let mut path = PathBuilder::new();
        path.move_to(center.x, center.y);
        path.line_to(center.x + reach * sin, center.y - reach * cos);
        let Some(path) = path.finish() else { return };
        let stroke = Stroke {
            width: POINTER_WIDTH * layout.scale,
            ..Stroke::default()
        };
        frame.stroke_path(
            &path,
            &paint(POINTER_COLOR),
            &stroke,
            Transform::identity(),
            None,
        );
    }

    /// Draws the heading next to the center, on a white box so that it stays
    /// readable over any map.
    fn draw_readout(&self, frame: &mut Pixmap, layout: Layout) {
        let area = layout.dial_area();
        let dial_size = area.width().min(area.height());
        let size = (dial_size / 24.0).max(12.0 * layout.scale);

        // Size the box for the widest label so it doesn't jitter as digits change.
        let width = self.bold.width("000°", size) + size * 0.5;
        let height = self.bold.line_height(size);

        // Sit right of and above the center, or the opposite when the pointer is
        // in that quadrant.
        let gap = dial_size / 50.0;
        let (mut dx, mut dy) = (gap + width / 2.0, -gap - height / 2.0);
        if self.state.heading < 90.0 {
            (dx, dy) = (-dx, -dy);
        }
        let center = area.center();
        let (cx, cy) = (center.x + dx, center.y + dy);
        let left = (cx - width / 2.0).round();
        let top = (cy - height / 2.0).round();
        let Some(rect) = Rect::from_xywh(left, top, width.round(), height.round()) else {
            return;
        };
        let identity = Transform::identity();
        frame.fill_rect(rect, &paint(WHITE), identity, None);
        let border = Stroke {
            width: layout.scale,
            ..Stroke::default()
        };
        let outline = PathBuilder::from_rect(rect);
        frame.stroke_path(&outline, &paint(BLACK), &border, identity, None);

        let label = heading_label(self.state.bearing());
        let x = (cx - self.bold.width(&label, size) / 2.0).round();
        let baseline = (cy + self.bold.cap_height(size) / 2.0).round();
        if let Some(path) = self.bold.path(&label, size, x, baseline) {
            frame.fill_path(
                &path,
                &paint(POINTER_COLOR),
                FillRule::Winding,
                identity,
                None,
            );
        }
    }

    /// Draws the list of keys along the bottom of the window, faded like the
    /// dial.
    fn draw_status_line(&mut self, frame: &mut Pixmap, layout: Layout) {
        let area = layout.status_area();
        let (width, height) = (area.width() as u32, area.height() as u32);
        if width == 0 || height == 0 {
            return;
        }
        let stale = !matches!(&self.status_image,
            Some((w, h, s, _)) if *w == width && *h == height && *s == layout.scale);
        if stale {
            let image = self.status.render(width, height, layout.scale);
            self.status_image = Some((width, height, layout.scale, image));
        }
        let (_, _, _, image) = self.status_image.as_ref().expect("just drawn");
        frame.draw_pixmap(
            area.left as i32,
            area.top as i32,
            image.as_ref(),
            &self.fade(),
            Transform::identity(),
            None,
        );
    }

    /// Draws the title bar, with the title and a close button at the right, and
    /// the border on the other sides.
    fn draw_title_bar(&self, frame: &mut Pixmap, layout: Layout) {
        let (Some(bar), Some(close)) = (layout.title_area(), layout.close_button()) else {
            return;
        };
        let identity = Transform::identity();
        let (width, height, border) = (layout.width as f32, layout.height as f32, layout.border());
        for (left, top, right, bottom) in [
            (0.0, bar.bottom, border, height),
            (width - border, bar.bottom, width, height),
            (0.0, height - border, width, height),
        ] {
            if let Some(rect) = Rect::from_ltrb(left, top, right, bottom) {
                frame.fill_rect(rect, &paint(BORDER_COLOR), identity, None);
            }
        }
        if let Some(rect) = bar.rect() {
            frame.fill_rect(rect, &paint(TITLE_BACKGROUND), identity, None);
        }

        let size = TITLE_FONT_SIZE * layout.scale;
        let x = layout.pixels(TITLE_MARGIN);
        let baseline = ((bar.height() + self.medium.cap_height(size)) / 2.0).round();
        if let Some(path) = self.medium.path(TITLE, size, x, baseline) {
            frame.fill_path(&path, &paint(TITLE_TEXT), FillRule::Winding, identity, None);
        }

        let cross_color = if self.close_hot {
            if let Some(rect) = close.rect() {
                frame.fill_rect(rect, &paint(CLOSE_HOT), identity, None);
            }
            WHITE
        } else {
            TITLE_TEXT
        };
        let center = close.center();
        let half = layout.pixels(CLOSE_CROSS) / 2.0;
        let mut cross = PathBuilder::new();
        cross.move_to(center.x - half, center.y - half);
        cross.line_to(center.x + half, center.y + half);
        cross.move_to(center.x + half, center.y - half);
        cross.line_to(center.x - half, center.y + half);
        if let Some(cross) = cross.finish() {
            let stroke = Stroke {
                width: layout.scale,
                ..Stroke::default()
            };
            frame.stroke_path(&cross, &paint(cross_color), &stroke, identity, None);
        }
    }
}

/// Returns an antialiased paint of one color.
fn paint(color: ColorU8) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.red(), color.green(), color.blue(), color.alpha());
    paint
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let app = App::new(cfg!(windows))?;
    #[cfg(windows)]
    win::run(app)?;
    #[cfg(not(windows))]
    gui::run(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CENTER: Point = point(100.0, 100.0);

    fn key(key: Key, repeat: bool) -> Input {
        Input::Key { key, repeat }
    }

    fn click(pos: Point) -> Input {
        Input::Button {
            button: Button::Primary,
            pressed: true,
            pos,
        }
    }

    fn right(pos: Point, pressed: bool) -> Input {
        Input::Button {
            button: Button::Secondary,
            pressed,
            pos,
        }
    }

    #[test]
    fn heading_is_clockwise_from_north() {
        let tests = [
            (0.0, -1.0, 0.0),
            (1.0, -1.0, 45.0),
            (1.0, 0.0, 90.0),
            (1.0, 1.0, 135.0),
            (0.0, 1.0, 180.0),
            (-1.0, 1.0, 225.0),
            (-1.0, 0.0, 270.0),
            (-1.0, -1.0, 315.0),
        ];
        for (x, y, want) in tests {
            let got = heading(point(x, y), point(0.0, 0.0));
            assert!((got - want).abs() < 1e-4, "({x}, {y}): {got}, want {want}");
        }
    }

    #[test]
    fn heading_label_rounds_and_wraps() {
        let tests = [
            (0.0, "0°"),
            (44.4, "44°"),
            (44.6, "45°"),
            (359.4, "359°"),
            (359.6, "0°"),
        ];
        for (deg, want) in tests {
            assert_eq!(heading_label(deg), want, "{deg}");
        }
    }

    #[test]
    fn opacity_stays_in_range_and_resets() {
        let mut state = State::default();
        for _ in 0..20 {
            state.handle(key(Key::Minus, true), CENTER);
        }
        assert_eq!(state.opacity, MIN_OPACITY);
        for _ in 0..20 {
            state.handle(key(Key::Plus, true), CENTER);
        }
        assert_eq!(state.opacity, MAX_OPACITY);
        state.handle(key(Key::Zero, false), CENTER);
        assert_eq!(state.opacity, DEFAULT_OPACITY);
    }

    #[test]
    fn clicking_freezes_the_heading() {
        let mut state = State::default();
        let (east, south) = (point(150.0, 100.0), point(100.0, 150.0));
        // All in one frame: the line has to stop where the click was.
        for input in [
            Input::PointerMoved(east),
            click(east),
            Input::PointerMoved(south),
        ] {
            state.handle(input, CENTER);
        }
        assert_eq!(state.heading, 90.0);
        state.handle(click(south), CENTER);
        state.point_at(south, CENTER);
        assert_eq!(state.heading, 180.0);
    }

    #[test]
    fn right_drag_turns_the_dial() {
        let mut state = State::default();
        let (north, east, south) = (point(100.0, 50.0), point(150.0, 100.0), point(100.0, 150.0));
        state.handle(Input::PointerMoved(east), CENTER);
        // Grab the dial anywhere and drag it a quarter turn clockwise, past north.
        let west = point(50.0, 100.0);
        state.handle(right(west, true), CENTER);
        assert!(
            !state.shows_heading(),
            "the line hides while the dial turns"
        );
        state.handle(Input::PointerMoved(north), CENTER);
        assert_eq!(state.rotation, 90.0);
        assert_eq!(
            state.heading, 90.0,
            "the hidden line doesn't follow the pointer"
        );
        state.handle(right(north, false), CENTER);
        assert!(state.shows_heading());

        // The line follows the pointer again, and reads off the turned dial.
        state.point_at(south, CENTER);
        assert_eq!(state.bearing(), 90.0);

        // A frozen line stays put and shows while the dial turns under it.
        state.handle(click(south), CENTER);
        state.handle(right(east, true), CENTER);
        for (pos, bearing) in [(south, 0.0), (west, 270.0)] {
            state.handle(Input::PointerMoved(pos), CENTER);
            assert!(state.shows_heading());
            assert_eq!(state.heading, 180.0);
            assert_eq!(state.bearing(), bearing);
        }
    }

    #[test]
    fn n_turns_north_back_up() {
        let mut state = State::default();
        state.handle(right(point(150.0, 100.0), true), CENTER);
        state.handle(Input::PointerMoved(point(100.0, 150.0)), CENTER);
        assert_eq!(state.rotation, 90.0);
        state.handle(key(Key::N, false), CENTER);
        assert_eq!(state.rotation, 0.0);
        assert!(state.shows_heading(), "N also ends the drag");
    }

    #[test]
    fn losing_focus_ends_the_drag() {
        let mut state = State::default();
        state.handle(right(point(150.0, 100.0), true), CENTER);
        state.handle(Input::FocusLost, CENTER);
        state.handle(Input::PointerMoved(point(100.0, 150.0)), CENTER);
        assert_eq!(state.rotation, 0.0);
        assert_eq!(state.heading, 180.0);
    }

    #[test]
    fn toggles_ignore_key_repeat() {
        let mut state = State::default();
        for repeat in [false, true, true] {
            state.handle(key(Key::S, repeat), CENTER);
            state.handle(key(Key::D, repeat), CENTER);
        }
        assert!(state.frozen);
        assert!(!state.decorated);
    }

    /// Checks that the ring and crosshair come out solid, and that the map shows
    /// through everywhere else.
    #[test]
    fn dial_is_solid_only_where_drawn() {
        let tree = load_dial().unwrap();
        for size in [400, 650, 1000, 1400] {
            let pixmap = render_dial(&tree, size, 0.0);
            // Coordinates are fractions of the dial's size.
            let alpha = |x: f32, y: f32| {
                let pixel = |v: f32| (v * size as f32) as u32;
                pixmap.pixel(pixel(x), pixel(y)).unwrap().alpha()
            };
            for (x, y) in [(0.5, 0.5), (0.5, 0.3), (0.5, 0.7), (0.3, 0.5), (0.7, 0.5)] {
                assert_eq!(alpha(x, y), 255, "size {size}: crosshair at ({x}, {y})");
            }
            for (x, y) in [
                (0.01, 0.01),
                (0.99, 0.01),
                (0.4, 0.4),
                (0.6, 0.4),
                (0.7, 0.7),
            ] {
                assert_eq!(alpha(x, y), 0, "size {size}: clear area at ({x}, {y})");
            }
            for deg in 0..360 {
                let (sin, cos) = (deg as f32).to_radians().sin_cos();
                for r in [0.41, 0.45, 0.48] {
                    let a = alpha(0.5 + r * sin, 0.5 - r * cos);
                    assert_eq!(a, 255, "size {size}: ring at {deg}°, radius {r}");
                }
            }
        }
    }

    /// Checks that a quarter turn moves what is at the top to the right, not
    /// the left. Only the lettering tells the two apart, and antialiasing makes
    /// edges differ slightly either way, so this counts pixels that differ a lot.
    #[test]
    fn dial_turns_clockwise() {
        let tree = load_dial().unwrap();
        let size = 500;
        let upright = render_dial(&tree, size, 0.0);
        let turned = render_dial(&tree, size, 90.0);
        let alpha = |pixmap: &Pixmap, x, y| pixmap.pixel(x, y).unwrap().alpha();
        // Counts the pixels of `turned` that differ a lot from `upright` rotated by
        // `f`.
        let differ = |f: &dyn Fn(u32, u32) -> (u32, u32)| {
            let pixels = (0..size).flat_map(|y| (0..size).map(move |x| (x, y)));
            pixels
                .filter(|&(x, y)| {
                    let (ux, uy) = f(x, y);
                    alpha(&turned, x, y).abs_diff(alpha(&upright, ux, uy)) > 128
                })
                .count()
        };
        let clockwise = differ(&|x, y| (y, size - 1 - x));
        let counterclockwise = differ(&|x, y| (size - 1 - y, x));
        assert!(
            clockwise * 20 < counterclockwise,
            "{clockwise} pixels differ from a clockwise turn, {counterclockwise} from counterclockwise"
        );
    }

    fn pixel(frame: &Pixmap, x: f32, y: f32) -> resvg::tiny_skia::PremultipliedColorU8 {
        frame.pixel(x as u32, y as u32).unwrap()
    }

    /// Checks the frame's parts: a faded dial, the line and readout at full
    /// strength, and the title bar only where asked for.
    #[test]
    fn frame_has_its_parts() {
        let mut app = App::new(true).unwrap();
        let layout = app.layout(700, 760, 1.0);
        assert!(layout.title_bar);
        let center = layout.center();
        // Point northeast, clear of the crosshair: the readout goes below the
        // center, to the left.
        app.point_at(point(center.x + 100.0, center.y - 100.0), layout);
        let frame = app.render(layout).unwrap().clone();

        // The crosshair is solid in the dial, faded to half.
        let alpha = pixel(&frame, center.x, center.y + 140.0).alpha();
        assert!((100..=135).contains(&alpha), "dial alpha {alpha}");
        // The heading line is red, at full strength apart from antialiasing.
        let line = pixel(&frame, center.x + 42.0, center.y - 42.0);
        assert!(
            line.alpha() > 100 && line.red() > 100 && line.green() < 60,
            "line {line:?}"
        );
        // The readout's box is solid.
        let readout = pixel(&frame, center.x - 30.0, center.y + 25.0);
        assert_eq!(readout.alpha(), 255);
        // The title bar is solid, and the corner below it clear.
        assert_eq!(pixel(&frame, 5.0, 5.0).alpha(), 255);
        // The border is solid, and the dial's corner next to it clear.
        assert_eq!(pixel(&frame, 1.0, 40.0).alpha(), 255);
        assert_eq!(pixel(&frame, 698.0, 400.0).alpha(), 255);
        assert_eq!(pixel(&frame, 350.0, 759.0).alpha(), 255);
        assert_eq!(pixel(&frame, 10.0, 40.0).alpha(), 0);
        assert!(app.render(layout).is_none(), "nothing changed");

        // Without decorations there is no title bar.
        app.handle(key(Key::D, false), layout);
        let layout = app.layout(700, 760, 1.0);
        assert!(!layout.title_bar);
        let frame = app.render(layout).unwrap();
        assert_eq!(pixel(frame, 5.0, 5.0).alpha(), 0);
        assert_eq!(pixel(frame, 1.0, 100.0).alpha(), 0, "no border either");
    }

    #[test]
    fn layout_splits_the_window() {
        let app = App::new(true).unwrap();
        let layout = app.layout(400, 452, 2.0);
        assert_eq!(layout.title_bar_height(), 60.0);
        assert_eq!(layout.border(), 4.0);
        let status = layout.status_area();
        assert_eq!(
            (status.left, status.top, status.right, status.bottom),
            (4.0, 452.0 - 4.0 - 44.0, 396.0, 448.0)
        );
        assert_eq!(layout.center(), point(200.0, (60.0 + 404.0) / 2.0));
        let close = layout.close_button().unwrap();
        assert_eq!(
            (close.left, close.right, close.bottom),
            (308.0, 400.0, 60.0)
        );
        assert!(close.contains(point(390.0, 10.0)));
        assert!(!close.contains(point(390.0, 70.0)));
    }
}
