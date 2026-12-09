#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod auth;
mod commands;
mod game;
mod models;
mod modrinth;
mod settings;
mod skins;

#[cfg(test)]
mod tests;

#[cfg(test)]
use eframe::egui;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(commands::AuthState::default())
        .invoke_handler(tauri::generate_handler![
            commands::get_launcher_state,
            commands::update_launcher_settings,
            commands::get_release_versions,
            commands::get_fabric_versions,
            commands::get_installed_mods,
            commands::set_installed_mod_enabled,
            commands::delete_installed_mod,
            commands::get_mods_directory,
            commands::search_modrinth_projects,
            commands::install_modrinth_mod,
            commands::install_modrinth_modpack,
            commands::get_installed_modpacks,
            commands::launch_modpack,
            commands::set_game_version,
            commands::set_offline_profile,
            commands::set_auth_client_id,
            commands::get_skin_preview,
            commands::import_skin,
            commands::remove_skin,
            commands::set_skin_variant,
            commands::upload_selected_skin,
            commands::start_microsoft_login,
            commands::sign_out,
            commands::launch_game,
        ])
        .run(tauri::generate_context!())
        .expect("error while running MApple Launcher");
}

#[cfg(test)]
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

#[cfg(test)]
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
