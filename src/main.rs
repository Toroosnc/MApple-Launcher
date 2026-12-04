mod app;
mod auth;
mod game;
mod models;
mod modrinth;
mod settings;
mod skins;

#[cfg(test)]
mod tests;

use app::Launcher;
use eframe::egui;
use std::sync::Arc;

pub(crate) const ACCENT: egui::Color32 = egui::Color32::from_rgb(116, 128, 255);

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([860.0, 620.0])
            .with_icon(Arc::new(window_icon()))
            .with_title("MApple Launcher"),
        ..Default::default()
    };
    eframe::run_native(
        "MApple Launcher",
        options,
        Box::new(|cc| Ok(Box::new(Launcher::new(cc)))),
    )
}

fn window_icon() -> egui::IconData {
    let mut rgba = vec![0; 32 * 32 * 4];
    for y in 0..32 {
        for x in 0..32 {
            let point = egui::pos2(x as f32, y as f32);
            let color = if point_in_polygon(
                point,
                &[
                    egui::pos2(16.0, 3.0),
                    egui::pos2(29.0, 10.0),
                    egui::pos2(16.0, 17.0),
                    egui::pos2(3.0, 10.0),
                ],
            ) {
                [170, 179, 255, 255]
            } else if point_in_polygon(
                point,
                &[
                    egui::pos2(3.0, 10.0),
                    egui::pos2(16.0, 17.0),
                    egui::pos2(16.0, 29.0),
                    egui::pos2(3.0, 22.0),
                ],
            ) {
                [82, 94, 220, 255]
            } else if point_in_polygon(
                point,
                &[
                    egui::pos2(16.0, 17.0),
                    egui::pos2(29.0, 10.0),
                    egui::pos2(29.0, 22.0),
                    egui::pos2(16.0, 29.0),
                ],
            ) {
                [116, 128, 255, 255]
            } else {
                [0, 0, 0, 0]
            };
            rgba[(y * 32 + x) * 4..(y * 32 + x + 1) * 4].copy_from_slice(&color);
        }
    }
    egui::IconData {
        rgba,
        width: 32,
        height: 32,
    }
}

fn point_in_polygon(point: egui::Pos2, vertices: &[egui::Pos2]) -> bool {
    let mut inside = false;
    let mut previous = vertices.len() - 1;
    for current in 0..vertices.len() {
        let a = vertices[current];
        let b = vertices[previous];
        if (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
        {
            inside = !inside;
        }
        previous = current;
    }
    inside
}
