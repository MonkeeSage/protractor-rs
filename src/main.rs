//! Protractor is an on-screen protractor / compass for reading headings off
//! maps.

#![windows_subsystem = "windows"] // no console window

use std::sync::Arc;

use eframe::egui;
use egui::{Color32, Event, Key, Pos2, Rect, Stroke, Vec2, ViewportCommand, pos2, vec2};
use resvg::{tiny_skia, usvg};

mod status;

const DIAL_SVG: &str = include_str!("../dial.svg");
const BOLD_FONT: &[u8] = include_bytes!("../fonts/Go-Bold.ttf");
const MEDIUM_FONT: &[u8] = include_bytes!("../fonts/Go-Medium.ttf");

/// Size of the dial when the program starts, and the least it can be.
const INITIAL_SIZE: f32 = 650.0;
const MIN_SIZE: f32 = 200.0;

// Dial opacity, in percent.
const DEFAULT_OPACITY: u8 = 50;
const MIN_OPACITY: u8 = 10;
const MAX_OPACITY: u8 = 100;
const OPACITY_STEP: u8 = 10;

const POINTER_COLOR: Color32 = Color32::from_rgb(230, 41, 55);

fn load_dial() -> Result<usvg::Tree, usvg::Error> {
    usvg::Tree::from_str(
        DIAL_SVG,
        &usvg::Options::default(),
        &usvg::Resolvers::default(),
    )
}

/// Rasterizes the dial into a `size` x `size` image, turned clockwise by
/// `rotation` degrees.
fn render_dial(tree: &usvg::Tree, size: u32, rotation: f32) -> tiny_skia::Pixmap {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("dial size is in range");
    let view = tree.size().width();
    let scale = size as f32 / view;
    let transform = tiny_skia::Transform::from_rotate_at(rotation, view / 2.0, view / 2.0)
        .post_scale(scale, scale);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    pixmap
}

/// Returns the compass heading in degrees, in [0, 360), of an offset from the
/// dial's center, where y grows downward.
fn heading(offset: Vec2) -> f32 {
    let deg = offset.x.atan2(-offset.y).to_degrees();
    deg.rem_euclid(360.0)
}

/// Formats a heading to the nearest whole degree.
fn heading_label(deg: f32) -> String {
    format!("{}°", deg.round() as i32 % 360)
}

/// What the user controls, apart from the window itself.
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
    fn point_at(&mut self, pos: Pos2, center: Pos2) {
        if !self.frozen && self.grip.is_none() && pos != center {
            self.heading = heading(pos - center);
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
    fn turn(&mut self, pos: Pos2, center: Pos2) {
        if pos == center {
            return;
        }
        let angle = heading(pos - center);
        match self.grip {
            Some(grip) => self.rotation = (angle - grip).rem_euclid(360.0),
            None => self.grip = Some(angle - self.rotation),
        }
    }

    /// Updates the state for one input event. Returns what the window has to do
    /// in response, if anything.
    fn handle(&mut self, event: &Event, center: Pos2) -> Option<ViewportCommand> {
        match *event {
            Event::PointerMoved(pos) if self.grip.is_some() => self.turn(pos, center),
            Event::PointerMoved(pos) => self.point_at(pos, center),
            Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => self.frozen = !self.frozen,
            Event::PointerButton {
                button: egui::PointerButton::Secondary,
                pressed,
                pos,
                ..
            } => {
                if pressed {
                    self.turn(pos, center);
                } else {
                    self.grip = None;
                }
            }
            // The button may be let go elsewhere.
            Event::WindowFocused(false) => self.grip = None,
            Event::Key {
                key,
                pressed: true,
                repeat,
                ..
            } => match key {
                // These repeat while held down.
                Key::Minus => {
                    self.opacity = self.opacity.saturating_sub(OPACITY_STEP).max(MIN_OPACITY);
                }
                Key::Equals | Key::Plus => {
                    self.opacity = (self.opacity + OPACITY_STEP).min(MAX_OPACITY);
                }
                _ if repeat => {}
                Key::Num0 => self.opacity = DEFAULT_OPACITY,
                Key::N => {
                    self.rotation = 0.0;
                    self.grip = None;
                }
                Key::S => self.frozen = !self.frozen,
                Key::D => {
                    self.decorated = !self.decorated;
                    return Some(ViewportCommand::Decorations(self.decorated));
                }
                Key::Q | Key::Escape => return Some(ViewportCommand::Close),
                _ => {}
            },
            _ => {}
        }
        None
    }
}

struct App {
    state: State,
    dial: usvg::Tree,
    /// The dial at its current size and rotation.
    texture: Option<(egui::TextureHandle, f32)>,
    status: status::StatusLine,
    /// The status line at its current size, and the display scale it is for.
    status_texture: Option<(egui::TextureHandle, f32)>,
}

impl App {
    fn new(ctx: &egui::Context) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let mut fonts = egui::FontDefinitions::empty();
        let font = Arc::new(egui::FontData::from_static(BOLD_FONT));
        fonts.font_data.insert("Go Bold".to_owned(), font);
        for names in fonts.families.values_mut() {
            names.push("Go Bold".to_owned());
        }
        ctx.set_fonts(fonts);
        // Ctrl with plus, minus and zero would scale the readout.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);

        Ok(Self {
            state: State::default(),
            dial: load_dial()?,
            texture: None,
            status: status::StatusLine::new(MEDIUM_FONT)?,
            status_texture: None,
        })
    }

    /// Returns the dial as a texture of `size` x `size` physical pixels.
    ///
    /// Rotating the texture instead of drawing the dial anew would blur it.
    /// Drawing takes a few milliseconds, which is fast enough to do while the
    /// dial turns.
    fn dial_texture(&mut self, ctx: &egui::Context, size: u32) -> egui::TextureId {
        let side = size as usize;
        let rotation = self.state.rotation;
        if let Some((texture, _)) = self
            .texture
            .as_ref()
            .filter(|(t, r)| t.resolution() == [side, side] && *r == rotation)
        {
            return texture.id();
        }
        let pixmap = render_dial(&self.dial, size, rotation);
        let image = egui::ColorImage::from_rgba_premultiplied([side, side], pixmap.data());
        let texture = ctx.load_texture("dial", image, egui::TextureOptions::NEAREST);
        self.texture.insert((texture, rotation)).0.id()
    }

    /// Draws the dial as large as it fits in `area`, which starts at the
    /// window's top left corner.
    fn draw_dial(&mut self, painter: &egui::Painter, area: Rect) {
        // Whole physical pixels keep the dial sharp.
        let scale = painter.ctx().pixels_per_point();
        let pixels = (area.size() * scale).round();
        let side = pixels.min_elem().max(1.0);
        let corner = area.min + ((pixels - Vec2::splat(side)) / 2.0).floor() / scale;

        painter.image(
            self.dial_texture(painter.ctx(), side as u32),
            Rect::from_min_size(corner, Vec2::splat(side / scale)),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            self.fade(),
        );
    }

    /// Draws the heading line from the dial's center past the window's edge.
    fn draw_pointer(&self, painter: &egui::Painter, center: Pos2) {
        let (sin, cos) = self.state.heading.to_radians().sin_cos();
        let reach = painter.clip_rect().size().length();
        let end = center + reach * vec2(sin, -cos);
        painter.line_segment([center, end], Stroke::new(1.5, POINTER_COLOR));
    }

    /// Draws the heading next to the center, on a white box so that it stays
    /// readable over any map.
    fn draw_readout(&self, painter: &egui::Painter, area: Rect) {
        let dial_size = area.size().min_elem();
        let font = egui::FontId::proportional((dial_size / 24.0).max(12.0));
        let layout = |text| painter.layout_no_wrap(text, font.clone(), POINTER_COLOR);

        // Size the box for the widest label so it doesn't jitter as digits change.
        let size = layout("000°".to_owned()).size() + vec2(font.size * 0.5, 0.0);

        // Sit right of and above the center, or the opposite when the pointer is
        // in that quadrant.
        let gap = dial_size / 50.0;
        let mut offset = vec2(gap + size.x / 2.0, -gap - size.y / 2.0);
        if self.state.heading < 90.0 {
            offset = -offset;
        }

        let rect = Rect::from_center_size(area.center() + offset, size);
        let border = Stroke::new(1.0, Color32::BLACK);
        painter.rect(rect, 0.0, Color32::WHITE, border, egui::StrokeKind::Middle);
        let label = layout(heading_label(self.state.bearing()));
        let corner = rect.center() - label.size() / 2.0;
        painter.galley(corner, label, POINTER_COLOR);
    }

    /// Draws the list of keys along the bottom of the window, faded like the
    /// dial.
    fn draw_status_line(&mut self, painter: &egui::Painter, window: Rect) {
        // Fill the window's bottom rows of physical pixels.
        let scale = painter.ctx().pixels_per_point();
        let bottom_right = (window.size() * scale).round();
        let top = ((window.height() - status::HEIGHT) * scale).round();
        let size = [
            bottom_right.x as usize,
            (bottom_right.y - top).max(1.0) as usize,
        ];

        let id = match &self.status_texture {
            Some((texture, s)) if texture.resolution() == size && *s == scale => texture.id(),
            _ => {
                let pixmap = self.status.render(size[0] as u32, size[1] as u32, scale);
                let image = egui::ColorImage::from_rgba_premultiplied(size, pixmap.data());
                let options = egui::TextureOptions::NEAREST;
                let texture = painter.ctx().load_texture("status", image, options);
                self.status_texture.insert((texture, scale)).0.id()
            }
        };
        let corner = window.min + vec2(0.0, top / scale);
        painter.image(
            id,
            Rect::from_min_size(corner, vec2(size[0] as f32, size[1] as f32) / scale),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            self.fade(),
        );
    }

    /// Returns the color that fades an image to the opacity the user chose.
    fn fade(&self) -> Color32 {
        Color32::WHITE.gamma_multiply(f32::from(self.state.opacity) / 100.0)
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4] // transparent
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Stay above other windows. Asking for this when creating the window does
        // nothing on X11, because eframe keeps it hidden until the first frame is
        // done. Wayland has no such request, so there it never has an effect.
        match ui.ctx().cumulative_frame_nr() {
            0 => ui.ctx().request_repaint(),
            1 => ui
                .ctx()
                .send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop)),
            _ => {}
        }

        // The dial gets all of the window above the status line.
        let window = ui.max_rect();
        let area = window.with_max_y(window.bottom() - status::HEIGHT);
        let center = area.center();

        let (events, pointer) = ui.input(|i| (i.events.clone(), i.pointer.latest_pos()));
        for event in &events {
            if let Some(command) = self.state.handle(event, center) {
                ui.ctx().send_viewport_cmd(command);
            }
        }
        // Unfreezing and resizing change the heading without the pointer moving.
        if let Some(pos) = pointer {
            self.state.point_at(pos, center);
        }

        let painter = ui.painter();
        self.draw_dial(painter, area);
        if self.state.shows_heading() {
            self.draw_pointer(painter, center);
            self.draw_readout(painter, area);
        }
        self.draw_status_line(painter, window);
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Screen Protractor")
            .with_app_id("protractor")
            .with_icon(egui::IconData::default()) // instead of egui's logo
            .with_inner_size([INITIAL_SIZE, INITIAL_SIZE + status::HEIGHT])
            .with_min_inner_size([MIN_SIZE, MIN_SIZE + status::HEIGHT])
            .with_transparent(true),
        dithering: false,
        ..Default::default()
    };
    eframe::run_native(
        "protractor",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)?))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const CENTER: Pos2 = pos2(100.0, 100.0);

    fn key(key: Key, repeat: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn click(pos: Pos2) -> Event {
        Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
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
            let got = heading(vec2(x, y));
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
            state.handle(&key(Key::Minus, true), CENTER);
        }
        assert_eq!(state.opacity, MIN_OPACITY);
        for _ in 0..20 {
            state.handle(&key(Key::Equals, true), CENTER);
        }
        assert_eq!(state.opacity, MAX_OPACITY);
        state.handle(&key(Key::Num0, false), CENTER);
        assert_eq!(state.opacity, DEFAULT_OPACITY);
    }

    #[test]
    fn clicking_freezes_the_heading() {
        let mut state = State::default();
        let (east, south) = (pos2(150.0, 100.0), pos2(100.0, 150.0));
        // All in one frame: the line has to stop where the click was.
        for event in [
            Event::PointerMoved(east),
            click(east),
            Event::PointerMoved(south),
        ] {
            state.handle(&event, CENTER);
        }
        assert_eq!(state.heading, 90.0);
        state.handle(&click(south), CENTER);
        state.point_at(south, CENTER);
        assert_eq!(state.heading, 180.0);
    }

    fn right(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn right_drag_turns_the_dial() {
        let mut state = State::default();
        let (north, east, south) = (pos2(100.0, 50.0), pos2(150.0, 100.0), pos2(100.0, 150.0));
        state.handle(&Event::PointerMoved(east), CENTER);
        // Grab the dial anywhere and drag it a quarter turn clockwise, past north.
        let west = pos2(50.0, 100.0);
        state.handle(&right(west, true), CENTER);
        assert!(
            !state.shows_heading(),
            "the line hides while the dial turns"
        );
        state.handle(&Event::PointerMoved(north), CENTER);
        assert_eq!(state.rotation, 90.0);
        assert_eq!(
            state.heading, 90.0,
            "the hidden line doesn't follow the pointer"
        );
        state.handle(&right(north, false), CENTER);
        assert!(state.shows_heading());

        // The line follows the pointer again, and reads off the turned dial.
        state.point_at(south, CENTER);
        assert_eq!(state.bearing(), 90.0);

        // A frozen line stays put and shows while the dial turns under it.
        state.handle(&click(south), CENTER);
        state.handle(&right(east, true), CENTER);
        for (pos, bearing) in [(south, 0.0), (west, 270.0)] {
            state.handle(&Event::PointerMoved(pos), CENTER);
            assert!(state.shows_heading());
            assert_eq!(state.heading, 180.0);
            assert_eq!(state.bearing(), bearing);
        }
    }

    #[test]
    fn n_turns_north_back_up() {
        let mut state = State::default();
        state.handle(&right(pos2(150.0, 100.0), true), CENTER);
        state.handle(&Event::PointerMoved(pos2(100.0, 150.0)), CENTER);
        assert_eq!(state.rotation, 90.0);
        state.handle(&key(Key::N, false), CENTER);
        assert_eq!(state.rotation, 0.0);
        assert!(state.shows_heading(), "N also ends the drag");
    }

    #[test]
    fn losing_focus_ends_the_drag() {
        let mut state = State::default();
        state.handle(&right(pos2(150.0, 100.0), true), CENTER);
        state.handle(&Event::WindowFocused(false), CENTER);
        state.handle(&Event::PointerMoved(pos2(100.0, 150.0)), CENTER);
        assert_eq!(state.rotation, 0.0);
        assert_eq!(state.heading, 180.0);
    }

    #[test]
    fn toggles_ignore_key_repeat() {
        let mut state = State::default();
        for repeat in [false, true, true] {
            state.handle(&key(Key::S, repeat), CENTER);
            state.handle(&key(Key::D, repeat), CENTER);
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
        let alpha = |pixmap: &tiny_skia::Pixmap, x, y| pixmap.pixel(x, y).unwrap().alpha();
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
}
