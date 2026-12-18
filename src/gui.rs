//! Shows the program in an eframe window, which can be transparent on Linux
//! and macOS. It only passes input on and shows the frame as one image.

use eframe::egui::{self, Event, Pos2, Rect, ViewportCommand, pos2, vec2};

use crate::{App, Button, Command, INITIAL_SIZE, Input, Key, MIN_SIZE, TITLE, point, status};

struct Shell {
    app: App,
    texture: Option<egui::TextureHandle>,
}

/// Converts an egui event to input, with positions converted by `to_pixels`.
fn input(event: &Event, to_pixels: impl Fn(Pos2) -> crate::Point) -> Option<Input> {
    Some(match *event {
        Event::PointerMoved(pos) => Input::PointerMoved(to_pixels(pos)),
        Event::PointerButton {
            button,
            pressed,
            pos,
            ..
        } => Input::Button {
            button: match button {
                egui::PointerButton::Primary => Button::Primary,
                egui::PointerButton::Secondary => Button::Secondary,
                _ => return None,
            },
            pressed,
            pos: to_pixels(pos),
        },
        Event::WindowFocused(false) => Input::FocusLost,
        Event::Key {
            key,
            pressed: true,
            repeat,
            ..
        } => Input::Key {
            key: match key {
                egui::Key::Minus => Key::Minus,
                egui::Key::Equals | egui::Key::Plus => Key::Plus,
                egui::Key::Num0 => Key::Zero,
                egui::Key::N => Key::N,
                egui::Key::S => Key::S,
                egui::Key::D => Key::D,
                egui::Key::Q => Key::Q,
                egui::Key::Escape => Key::Escape,
                _ => return None,
            },
            repeat,
        },
        _ => return None,
    })
}

impl eframe::App for Shell {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4] // transparent
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Stay above other windows. Asking for this when creating the window does
        // nothing on X11, because eframe keeps it hidden until the first frame is
        // done. Wayland has no such request, so there it never has an effect.
        match ctx.cumulative_frame_nr() {
            0 => ctx.request_repaint(),
            1 => {
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop))
            }
            _ => {}
        }

        // Whole physical pixels keep the frame sharp.
        let scale = ctx.pixels_per_point();
        let window = ui.max_rect();
        let size = (window.size() * scale).round();
        let layout = self.app.layout(size.x as u32, size.y as u32, scale);
        let to_pixels = |pos: Pos2| {
            point(
                (pos.x - window.min.x) * scale,
                (pos.y - window.min.y) * scale,
            )
        };

        let (events, pointer) = ui.input(|i| (i.events.clone(), i.pointer.latest_pos()));
        for event in &events {
            let Some(input) = input(event, to_pixels) else {
                continue;
            };
            match self.app.handle(input, layout) {
                Some(Command::Decorations(on)) => {
                    ctx.send_viewport_cmd(ViewportCommand::Decorations(on))
                }
                Some(Command::Close) => ctx.send_viewport_cmd(ViewportCommand::Close),
                None => {}
            }
        }
        if let Some(pos) = pointer {
            self.app.point_at(to_pixels(pos), layout);
        }

        if let Some(frame) = self.app.render(layout) {
            let pixels = [frame.width() as usize, frame.height() as usize];
            let image = egui::ColorImage::from_rgba_premultiplied(pixels, frame.data());
            let options = egui::TextureOptions::NEAREST;
            match &mut self.texture {
                Some(texture) => texture.set(image, options),
                None => self.texture = Some(ctx.load_texture("frame", image, options)),
            }
        }
        if let Some(texture) = &self.texture {
            let [width, height] = texture.resolution();
            let rect = Rect::from_min_size(window.min, vec2(width as f32, height as f32) / scale);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter()
                .image(texture.id(), rect, uv, egui::Color32::WHITE);
        }
    }
}

pub fn run(app: App) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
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
        Box::new(|cc| {
            // Ctrl with plus, minus and zero would scale the window's contents.
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            Ok(Box::new(Shell { app, texture: None }))
        }),
    )
}
