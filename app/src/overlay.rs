// SPDX-License-Identifier: MIT
//! What is drawn over the game's picture: the menu, and how fast it goes.

#[cfg(not(target_family = "wasm"))]
use crate::first::Shown;
use crate::menu::{bar, Menu, Page, Rect, Row, PAGES, SIZE};
use crate::pad::{button_label, ACTIONS};
use crate::settings::{Aspect, Background, Rate, Settings, SYSTEM};
use crate::words::{self, Word};
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Stroke};
use rc_platform::{wgpu, Frame, Gpu, Key};

const TEXT: Color32 = Color32::from_rgb(235, 240, 255);
const QUIET: Color32 = Color32::from_rgb(150, 165, 200);
const PANEL: Color32 = Color32::from_rgba_premultiplied(16, 21, 42, 225);
const PLACE: Color32 = Color32::from_rgb(34, 44, 82);
const CHOSEN: Color32 = Color32::from_rgb(255, 203, 5);
const DARK: Color32 = Color32::from_rgb(20, 20, 30);
const GROUND: Color32 = Color32::from_rgb(24, 52, 110);
const WRONG: Color32 = Color32::from_rgb(255, 150, 120);

/// The buttons before the game, in the menu's units: choose an image, quit.
pub const FIRST: [Rect; 2] = [[110.0, 400.0, 310.0, 44.0], [440.0, 400.0, 170.0, 44.0]];

/// What there is to draw.
pub struct Scene<'a> {
    pub menu: Option<&'a Menu>,
    pub settings: &'a Settings,
    /// The number of the game's language.
    pub language: u8,
    /// In percent of the console's, and pictures a second.
    pub speed: Option<(u32, u32)>,
    /// The picture's width, of its height; how many pixels are drawn.
    pub ratio: f32,
    pub pixels: [u32; 2],
    /// The game can take another language now.
    pub title: bool,
    /// A button for the menu, for fingers.
    pub button: bool,
    /// A video is being ended: how much of the time for that is over, of 1.
    pub skips: Option<f32>,
}

/// How large that is, and how far from the window's corner, in parts of the window's shorter side.
const BUTTON: [f32; 2] = [0.085, 0.02];

/// Whether a place of the window is on it.
pub fn on_button((width, height): (u32, u32), x: f32, y: f32) -> bool {
    let side = width.min(height) as f32;
    // (A finger is not so exact.)
    let end = side * (BUTTON[0] + 2.0 * BUTTON[1]);
    x < end && y < end
}

/// What a picture's ratio is called.
fn shape(ratio: f32) -> String {
    let known = [(4, 3), (3, 2), (16, 10), (16, 9), (21, 9), (32, 9)];
    let near = |&(w, h): &(i32, i32)| (w as f32 / h as f32 - ratio).abs() < 0.01;
    match known.into_iter().find(near) {
        Some((w, h)) => format!("{w}:{h}"),
        None => format!("{ratio:.2}:1"),
    }
}

pub struct Overlay {
    ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
}

/// How many pixels one of the menu's units has in a window, and where the menu's corner is in it.
fn fit((width, height): (u32, u32)) -> (f32, [f32; 2]) {
    let (width, height) = (width.max(1) as f32, height.max(1) as f32);
    let scale = (width / SIZE[0]).min(height / SIZE[1]);
    let corner = [width - SIZE[0] * scale, height - SIZE[1] * scale].map(|v| v / 2.0);
    (scale, corner)
}

/// A place in the window in the menu's units.
pub fn place(window: (u32, u32), x: f32, y: f32) -> [f32; 2] {
    let (scale, [left, top]) = fit(window);
    [(x - left) / scale, (y - top) / scale]
}

impl Overlay {
    pub fn new(gpu: &Gpu) -> Overlay {
        let options = egui_wgpu::RendererOptions::default();
        Overlay {
            ctx: egui::Context::default(),
            renderer: egui_wgpu::Renderer::new(&gpu.device, gpu.format, options),
        }
    }

    /// The menu, and what else is over the game.
    pub fn draw(&mut self, frame: &Frame<'_>, scene: &Scene<'_>) {
        let pen = |painter, corner| Pen {
            painter,
            corner,
            language: usize::from(scene.language),
            ratio: scene.ratio,
            pixels: scene.pixels,
            title: scene.title,
        };
        self.paint(frame, |painter, corner, window| {
            pen(painter, corner).scene(scene, window);
        });
    }

    #[cfg(not(target_family = "wasm"))]
    /// What is there before the game; none: only its ground.
    pub fn draw_first(&mut self, frame: &Frame<'_>, language: usize, shown: Option<&Shown>) {
        self.paint(frame, |painter, corner, window| {
            painter.rect_filled(window, 0.0, GROUND);
            let pen = Pen {
                painter,
                corner,
                language,
                ratio: 0.0,
                pixels: [0; 2],
                title: false,
            };
            if let Some(shown) = shown {
                pen.first(shown);
            }
        });
    }

    fn paint(&mut self, frame: &Frame<'_>, draw: impl Fn(Painter, Pos2, egui::Rect)) {
        let (device, queue) = (&frame.gpu.device, &frame.gpu.queue);
        let (scale, [left, top]) = fit(frame.size);
        let (w, h) = frame.size;
        let window = egui::Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32) / scale);
        self.ctx.set_pixels_per_point(scale);
        let input = egui::RawInput {
            screen_rect: Some(window),
            max_texture_side: Some(device.limits().max_texture_dimension_2d as usize),
            ..Default::default()
        };
        let out = self.ctx.run_ui(input, |ui| {
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("overlay"));
            draw(
                ui.ctx().layer_painter(layer),
                pos2(left, top) / scale,
                window,
            );
        });
        let mut textures = out.textures_delta;
        for (id, deltas) in &textures.set {
            for delta in deltas {
                self.renderer.update_texture(device, queue, *id, delta);
            }
        }
        let shapes = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: out.pixels_per_point,
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut commands =
            self.renderer
                .update_buffers(device, queue, &mut encoder, &shapes, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &frame.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.renderer
                .render(&mut pass.forget_lifetime(), &shapes, &screen);
        }
        commands.push(encoder.finish());
        queue.submit(commands);
        for id in &textures.free {
            self.renderer.free_texture(id);
        }
        // (It wants to be told that they were taken.)
        textures.clear();
    }
}

struct Pen {
    painter: Painter,
    corner: Pos2,
    language: usize,
    ratio: f32,
    pixels: [u32; 2],
    title: bool,
}

impl Pen {
    fn rect(&self, [l, t, w, h]: Rect) -> egui::Rect {
        egui::Rect::from_min_size(self.corner + vec2(l, t), vec2(w, h))
    }

    fn word(&self, w: Word) -> &'static str {
        w[self.language.min(w.len() - 1)]
    }

    /// Text in a place, as large as `size` if there is room for that.
    fn text(&self, rect: egui::Rect, align: Align2, text: &str, size: f32, colour: Color32) {
        let lay = |size| {
            let font = FontId::proportional(size);
            self.painter.layout_no_wrap(text.to_owned(), font, colour)
        };
        let mut laid = lay(size);
        if laid.size().x > rect.width() {
            laid = lay(size * rect.width() / laid.size().x * 0.98);
        }
        let at = align.align_size_within_rect(laid.size(), rect).min;
        self.painter.galley(at, laid, colour);
    }

    /// Text in a place, in as many lines as it needs.
    fn lines(&self, rect: egui::Rect, text: &str, size: f32, colour: Color32) {
        let font = FontId::proportional(size);
        let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, colour, rect.width());
        job.halign = egui::Align::Center;
        let laid = self.painter.layout_job(job);
        self.painter.galley(rect.center_top(), laid, colour);
    }

    #[cfg(not(target_family = "wasm"))]
    fn first(&self, shown: &Shown) {
        let edge = Stroke::new(2.0, Color32::from_rgb(60, 90, 180));
        let all = self.rect([40.0, 130.0, SIZE[0] - 80.0, 330.0]);
        self.painter
            .rect(all, 14.0, PANEL, edge, egui::StrokeKind::Inside);
        let wide = SIZE[0] - 140.0;
        let title = self.rect([70.0, 150.0, wide, 44.0]);
        self.text(title, Align2::CENTER_CENTER, "Pkmn Channel", 30.0, CHOSEN);
        let (wrong, button) = match shown {
            Shown::Work(part) => {
                let place = self.rect([70.0, 230.0, wide, 60.0]);
                self.lines(place, self.word(words::TRANSLATING), 18.0, TEXT);
                let bar = |width, colour| {
                    let place = self.rect([110.0, 320.0, (wide - 80.0) * width, 16.0]);
                    self.painter.rect_filled(place, 8.0, colour);
                };
                bar(1.0, DARK);
                bar(part.clamp(0.0, 1.0), CHOSEN);
                let number = self.rect([70.0, 350.0, wide, 30.0]);
                let text = format!("{:.0} %", part * 100.0);
                self.text(number, Align2::CENTER_CENTER, &text, 16.0, QUIET);
                return;
            }
            Shown::Ask(wrong, button) => (wrong, *button),
        };
        let place = self.rect([70.0, 206.0, wide, 30.0]);
        self.lines(place, self.word(words::NEED_DISC), 19.0, TEXT);
        let place = self.rect([70.0, 240.0, wide, 50.0]);
        self.lines(place, self.word(words::WHICH_DISC), 16.0, QUIET);
        if let Some((word, detail)) = wrong {
            let place = self.rect([70.0, 300.0, wide, 80.0]);
            // (A path may be longer than the room there is.)
            let detail: String = detail.chars().take(150).collect();
            let text = format!("{}\n{detail}", self.word(*word));
            self.lines(place, text.trim_end(), 16.0, WRONG);
        }
        for (i, word) in [words::CHOOSE_DISC, words::QUIT].into_iter().enumerate() {
            let place = self.rect(FIRST[i]);
            let colour = self.choice(place, i == button, false);
            self.text(place, Align2::CENTER_CENTER, self.word(word), 18.0, colour);
        }
    }

    fn scene(&self, scene: &Scene<'_>, window: egui::Rect) {
        if let Some(menu) = scene.menu {
            let shade = Color32::from_black_alpha(90);
            self.painter.rect_filled(window, 0.0, shade);
            self.menu(menu, scene.settings);
        }
        let label = |align: Align2, text: String| {
            let font = FontId::proportional(16.0);
            let laid = self.painter.layout_no_wrap(text, font, TEXT);
            let place = align.align_size_within_rect(laid.size(), window.shrink(14.0));
            let shade = Color32::from_black_alpha(170);
            self.painter.rect_filled(place.expand(6.0), 5.0, shade);
            self.painter.galley(place.min, laid, TEXT);
        };
        if scene.button {
            let side = window.width().min(window.height());
            let [size, gap] = BUTTON.map(|b| b * side);
            let place = egui::Rect::from_min_size(window.min + vec2(gap, gap), vec2(size, size));
            let shade = Color32::from_black_alpha(90);
            self.painter.rect_filled(place, size / 5.0, shade);
            let bar = Stroke::new(size / 12.0, Color32::from_white_alpha(170));
            for part in [0.3, 0.5, 0.7] {
                let y = place.top() + size * part;
                let x = place.x_range().shrink(size * 0.25);
                self.painter.hline(x, y, bar);
            }
        }
        if let Some(part) = scene.skips {
            self.skips(part, window);
        }
        if let (Some((speed, pictures)), None) = (scene.speed, scene.menu) {
            let s = scene.settings;
            let speed = s.show_speed.then(|| format!("{speed} %"));
            let pictures = s.show_fps.then(|| format!("{pictures} FPS"));
            let all: Vec<String> = speed.into_iter().chain(pictures).collect();
            label(Align2::RIGHT_TOP, all.join("   "));
        }
    }

    /// A ring that fills, from the top to the right, around the sign for "on to the next".
    fn skips(&self, part: f32, window: egui::Rect) {
        let size = window.width().min(window.height()) * 0.045;
        let middle = window.max - vec2(size, size) * 1.8;
        let shade = Color32::from_black_alpha(130);
        self.painter.circle_filled(middle, size * 1.25, shade);
        let (wide, pale) = (size * 0.17, Color32::from_white_alpha(60));
        self.painter
            .circle_stroke(middle, size, Stroke::new(wide, pale));
        let steps = (part * 64.0).ceil().max(1.0);
        let ring = (0..=steps as u32).map(|i| {
            let angle = part * i as f32 / steps * std::f32::consts::TAU;
            middle + vec2(angle.sin(), -angle.cos()) * size
        });
        self.painter
            .line(ring.collect(), Stroke::new(wide, Color32::WHITE));
        let at = |x: f32, y: f32| middle + vec2(x, y) * size;
        for x in [-0.42, -0.02] {
            let sign = vec![at(x, -0.36), at(x + 0.4, 0.0), at(x, 0.36)];
            let sign = egui::Shape::convex_polygon(sign, Color32::WHITE, Stroke::NONE);
            self.painter.add(sign);
        }
        let bar = egui::Rect::from_two_pos(at(0.4, -0.36), at(0.5, 0.36));
        self.painter.rect_filled(bar, 0.0, Color32::WHITE);
    }

    fn menu(&self, menu: &Menu, s: &Settings) {
        let edge = Stroke::new(2.0, Color32::from_rgb(60, 90, 180));
        let all = self.rect([0.0, 0.0, SIZE[0], menu.high()]).shrink(2.0);
        self.painter
            .rect(all, 14.0, PANEL, edge, egui::StrokeKind::Inside);
        let rows = menu.rows();
        for (r, &row) in rows.iter().enumerate() {
            let chosen = |c: usize| (menu.row, menu.column) == (r, c);
            let place = |c: usize| self.rect(menu.place(r, c));
            match row {
                Row::Pages => {
                    for (c, (page, word)) in PAGES.iter().enumerate() {
                        let open = *page == menu.page;
                        let colour = self.choice(place(c), chosen(c), open);
                        self.text(
                            place(c),
                            Align2::CENTER_CENTER,
                            self.word(*word),
                            19.0,
                            colour,
                        );
                    }
                }
                Row::End => {
                    let quit = if menu.sure {
                        words::REALLY
                    } else {
                        words::QUIT
                    };
                    for (c, word) in [words::RESUME, words::DEFAULTS, quit].iter().enumerate() {
                        let colour = self.choice(place(c), chosen(c), false);
                        let word = self.word(*word);
                        self.text(
                            place(c).shrink(6.0),
                            Align2::CENTER_CENTER,
                            word,
                            18.0,
                            colour,
                        );
                    }
                    if menu.sure {
                        let above = place(0).union(place(2)).translate(vec2(0.0, -28.0));
                        let word = self.word(words::UNSAVED);
                        self.text(above, Align2::CENTER_CENTER, word, 15.0, CHOSEN);
                    }
                }
                Row::Action(a) => {
                    let names = [&s.keyboard, &s.gamepad];
                    self.name(menu, r, &self.action(a), 14.0);
                    for (c, names) in names.into_iter().enumerate() {
                        let colour = self.choice(place(c).shrink(0.5), chosen(c), false);
                        let name = names.get(ACTIONS[a].name).map_or("", |n| n.as_str());
                        let what = match (menu.waiting && chosen(c), c) {
                            (true, _) => self.word(words::PRESS_IT).to_owned(),
                            (_, 0) => Key::from_name(name).map_or(String::new(), Key::label),
                            _ => format!("{} {}", button_label(name), self.way(name)),
                        };
                        let what = if what.trim().is_empty() {
                            "–"
                        } else {
                            what.trim()
                        };
                        self.text(place(c), Align2::CENTER_CENTER, what, 14.0, colour);
                    }
                }
                _ => self.value(menu, r, row, s),
            }
        }
        if menu.page == Page::Controls {
            for (c, word) in [words::KEYBOARD, words::GAMEPAD].into_iter().enumerate() {
                let place = self.rect(menu.place(1, c)).translate(vec2(0.0, -24.0));
                self.text(place, Align2::CENTER_CENTER, self.word(word), 14.0, QUIET);
            }
        }
    }

    /// Something to choose: the colour of what is written on it.
    fn choice(&self, place: egui::Rect, chosen: bool, open: bool) -> Color32 {
        let fill = match (chosen, open) {
            (true, _) => CHOSEN,
            (_, true) => Color32::from_rgb(60, 90, 180),
            _ => PLACE,
        };
        self.painter.rect_filled(place, 6.0, fill);
        if chosen {
            DARK
        } else {
            TEXT
        }
    }

    /// What a row is for.
    fn name(&self, menu: &Menu, row: usize, name: &str, size: f32) {
        let [left, top, _, high] = menu.place(row, 0);
        let place = self.rect([32.0, top, left - 40.0, high]);
        let colour = if menu.row == row { CHOSEN } else { TEXT };
        self.text(place, Align2::LEFT_CENTER, name, size, colour);
    }

    fn way(&self, name: &str) -> &'static str {
        match name {
            "up" => self.word(words::UP),
            "down" => self.word(words::DOWN),
            "left" => self.word(words::LEFT),
            "right" => self.word(words::RIGHT),
            _ => "",
        }
    }

    fn action(&self, action: usize) -> String {
        let name = ACTIONS[action].name;
        let (what, way) = name.split_once('_').unwrap_or((name, ""));
        let way = self.way(way);
        let what = match what {
            "stick" => self.word(words::STICK),
            "c" => self.word(words::C_STICK),
            "cross" => self.word(words::CROSS),
            button => return button.to_uppercase(),
        };
        format!("{what} {way}")
    }

    fn value(&self, menu: &Menu, r: usize, row: Row, s: &Settings) {
        let chosen = menu.row == r;
        let on = |on| {
            self.word(if on { words::ON } else { words::OFF })
                .to_owned()
        };
        let (name, value) = match row {
            Row::Fullscreen => (words::FULLSCREEN, on(s.fullscreen)),
            Row::Shape => {
                let shape = shape(self.ratio);
                let value = match s.aspect {
                    Aspect::Auto => format!("{} ({shape})", self.word(words::BY_WINDOW)),
                    Aspect::Usual => "4:3".to_owned(),
                    Aspect::Wide => "16:9".to_owned(),
                };
                (words::SHAPE, value)
            }
            Row::Resolution => {
                let value = match s.resolution {
                    0 => {
                        let [w, h] = self.pixels;
                        format!("{} ({w}×{h})", self.word(words::AUTOMATIC))
                    }
                    n => format!("{n}×"),
                };
                (words::RESOLUTION, value)
            }
            Row::Smooth => (words::SMOOTH, on(s.smooth_textures)),
            Row::Anisotropic => (words::ANISOTROPIC, on(s.anisotropic_filtering)),
            Row::Antialiasing => (words::ANTIALIASING, on(s.antialiasing)),
            Row::Rate => {
                let value = match (s.fps, s.fps.most()) {
                    (_, Some(most)) => most.to_string(),
                    (Rate::Vsync, _) => self.word(words::VSYNC).to_owned(),
                    _ => self.word(words::UNLIMITED).to_owned(),
                };
                (words::RATE, value)
            }
            Row::Speed => (words::SPEED, on(s.show_speed)),
            Row::Fps => (words::FPS, on(s.show_fps)),
            Row::Volume => (words::VOLUME, format!("{} %", s.volume)),
            Row::Surround => (words::SURROUND, on(s.surround)),
            Row::Background => {
                let value = match s.background {
                    Background::Runs => words::RUNS,
                    Background::Silent => words::SILENT,
                    Background::Paused => words::PAUSED,
                };
                (words::BACKGROUND, self.word(value).to_owned())
            }
            Row::Mouse => (words::MOUSE, on(s.mouse)),
            Row::DeadZone => (words::DEAD_ZONE, format!("{} %", s.dead_zone)),
            Row::Rumble => (words::RUMBLE, on(s.rumble)),
            Row::Language => {
                let value = match s.language.as_str() {
                    SYSTEM => self.word(words::LIKE_SYSTEM),
                    "en" => "English",
                    "de" => "Deutsch",
                    "fr" => "Français",
                    "es" => "Español",
                    _ => "Italiano",
                };
                let name = if self.title {
                    words::LANGUAGE
                } else {
                    words::LANGUAGE_LATER
                };
                (name, value.to_owned())
            }
            Row::Pages | Row::Action(_) | Row::End => return,
        };
        self.name(menu, r, self.word(name), 18.0);
        let all = menu.place(r, 0);
        let place = self.rect(all);
        self.choice(place, false, false);
        if chosen {
            let edge = Stroke::new(2.0, CHOSEN);
            self.painter
                .rect_stroke(place, 6.0, edge, egui::StrokeKind::Inside);
        }
        if let Some(part) = row.bar(s) {
            let [left, top, width, high] = bar(all);
            let line = |width, colour| {
                self.painter
                    .rect_filled(self.rect([left, top, width, high]), 4.0, colour);
            };
            line(width, DARK);
            line(width * part, CHOSEN);
            let knob = self.corner + vec2(left + width * part, top + high / 2.0);
            self.painter.circle_filled(knob, 9.0, TEXT);
            let number = place.with_min_x(place.right() - 68.0);
            self.text(number, Align2::CENTER_CENTER, &value, 17.0, TEXT);
            return;
        }
        let colour = if chosen { CHOSEN } else { QUIET };
        for (x, way) in [(place.left() + 18.0, -1.0), (place.right() - 18.0, 1.0)] {
            let y = place.center().y;
            let corners = [
                pos2(x + 5.0 * way, y),
                pos2(x - 4.0 * way, y - 7.0),
                pos2(x - 4.0 * way, y + 7.0),
            ];
            let arrow = egui::Shape::convex_polygon(corners.to_vec(), colour, Stroke::NONE);
            self.painter.add(arrow);
        }
        let middle = place.shrink2(vec2(34.0, 0.0));
        self.text(middle, Align2::CENTER_CENTER, &value, 17.0, TEXT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_the_middle_of_any_window() {
        let middle = [SIZE[0] / 2.0, SIZE[1] / 2.0];
        for window in [(960, 720), (1920, 600), (400, 1000)] {
            let (w, h) = (window.0 as f32, window.1 as f32);
            let at = place(window, w / 2.0, h / 2.0);
            assert!((at[0] - middle[0]).abs() < 0.01 && (at[1] - middle[1]).abs() < 0.01);
            assert!(on_button(window, 5.0, 5.0) && !on_button(window, w / 2.0, 5.0));
            let corner = place(window, 0.0, 0.0);
            assert!(corner[0] <= 0.01 && corner[1] <= 0.01, "{corner:?}");
        }
    }
}
