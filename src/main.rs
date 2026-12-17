//! Protractor is an on-screen protractor / compass for reading headings off
//! north-up maps.

#![windows_subsystem = "windows"] // no console window

use std::sync::Arc;

use eframe::egui;
use egui::{Color32, Event, Key, Pos2, Rect, Stroke, Vec2, ViewportCommand, pos2, vec2};
use resvg::{tiny_skia, usvg};

const DIAL_SVG: &str = include_str!("../dial.svg");
const FONT: &[u8] = include_bytes!("../fonts/Go-Bold.ttf");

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

/// Rasterizes the dial into a `size` x `size` image.
fn render_dial(tree: &usvg::Tree, size: u32) -> tiny_skia::Pixmap {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("dial size is in range");
    let scale = size as f32 / tree.size().width();
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    pixmap
}

/// Returns the compass heading in degrees, in [0, 360), of an offset from the
/// dial's center, where y grows downward.
fn heading(offset: Vec2) -> f32 {
    let deg = offset.x.atan2(-offset.y).to_degrees();
    if deg < 0.0 { deg + 360.0 } else { deg }
}

/// Formats a heading to the nearest whole degree.
fn heading_label(deg: f32) -> String {
    format!("{}°", deg.round() as i32 % 360)
}

/// What the user controls, apart from the window itself.
struct State {
    opacity: u8,
    heading: f32,
    frozen: bool,
    decorated: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            opacity: DEFAULT_OPACITY,
            heading: 0.0,
            frozen: false,
            decorated: true,
        }
    }
}

impl State {
    /// Turns the heading line toward `pos`, unless it is frozen.
    fn point_at(&mut self, pos: Pos2, center: Pos2) {
        if !self.frozen && pos != center {
            self.heading = heading(pos - center);
        }
    }

    /// Updates the state for one input event. Returns what the window has to do
    /// in response, if anything.
    fn handle(&mut self, event: &Event, center: Pos2) -> Option<ViewportCommand> {
        match *event {
            Event::PointerMoved(pos) => self.point_at(pos, center),
            Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => self.frozen = !self.frozen,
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
    texture: Option<egui::TextureHandle>, // the dial at its current size
}

impl App {
    fn new(ctx: &egui::Context) -> Result<Self, usvg::Error> {
        let mut fonts = egui::FontDefinitions::empty();
        fonts.font_data.insert(
            "Go Bold".to_owned(),
            Arc::new(egui::FontData::from_static(FONT)),
        );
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
        })
    }

    /// Returns the dial as a texture of `size` x `size` physical pixels.
    fn dial_texture(&mut self, ctx: &egui::Context, size: u32) -> egui::TextureId {
        let side = size as usize;
        if let Some(texture) = self
            .texture
            .as_ref()
            .filter(|t| t.resolution() == [side, side])
        {
            return texture.id();
        }
        let pixmap = render_dial(&self.dial, size);
        let image = egui::ColorImage::from_rgba_premultiplied([side, side], pixmap.data());
        let texture = ctx.load_texture("dial", image, egui::TextureOptions::NEAREST);
        self.texture.insert(texture).id()
    }

    fn draw_dial(&mut self, painter: &egui::Painter, window: Rect) {
        // Whole physical pixels keep the dial sharp.
        let scale = painter.ctx().pixels_per_point();
        let pixels = (window.size() * scale).round();
        let side = pixels.min_elem().max(1.0);
        let corner = window.min + ((pixels - Vec2::splat(side)) / 2.0).floor() / scale;

        painter.image(
            self.dial_texture(painter.ctx(), side as u32),
            Rect::from_min_size(corner, Vec2::splat(side / scale)),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE.gamma_multiply(f32::from(self.state.opacity) / 100.0),
        );
    }

    /// Draws the heading line from the center past the window's edge.
    fn draw_pointer(&self, painter: &egui::Painter, window: Rect) {
        let (sin, cos) = self.state.heading.to_radians().sin_cos();
        let reach = window.size().length() / 2.0;
        let end = window.center() + reach * vec2(sin, -cos);
        painter.line_segment([window.center(), end], Stroke::new(1.5, POINTER_COLOR));
    }

    /// Draws the heading next to the center, on a white box so that it stays
    /// readable over any map.
    fn draw_readout(&self, painter: &egui::Painter, window: Rect) {
        let dial_size = window.size().min_elem();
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

        let rect = Rect::from_center_size(window.center() + offset, size);
        let border = Stroke::new(1.0, Color32::BLACK);
        painter.rect(rect, 0.0, Color32::WHITE, border, egui::StrokeKind::Middle);
        let label = layout(heading_label(self.state.heading));
        let corner = rect.center() - label.size() / 2.0;
        painter.galley(corner, label, POINTER_COLOR);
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

        let window = ui.max_rect();
        let (events, pointer) = ui.input(|i| (i.events.clone(), i.pointer.latest_pos()));
        for event in &events {
            if let Some(command) = self.state.handle(event, window.center()) {
                ui.ctx().send_viewport_cmd(command);
            }
        }
        // Unfreezing and resizing change the heading without the pointer moving.
        if let Some(pos) = pointer {
            self.state.point_at(pos, window.center());
        }

        let painter = ui.painter();
        self.draw_dial(painter, window);
        self.draw_pointer(painter, window);
        self.draw_readout(painter, window);
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Screen Protractor")
            .with_app_id("protractor")
            .with_icon(egui::IconData::default()) // instead of egui's logo
            .with_inner_size([INITIAL_SIZE; 2])
            .with_min_inner_size([MIN_SIZE; 2])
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
            let pixmap = render_dial(&tree, size);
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
}
