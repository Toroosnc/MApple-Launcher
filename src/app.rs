use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

use directories::ProjectDirs;
use eframe::egui::{self, Align, Color32, Layout, RichText, Stroke, Vec2};
use image::GenericImageView;

use crate::{
    ACCENT, auth::microsoft_login, game::*, models::*, modrinth::*, settings::*, skins::*,
};

mod accounts;

pub(crate) struct Launcher {
    settings: Settings,
    total_ram_mb: u64,
    config_path: PathBuf,
    page: Page,
    status: String,
    versions: Vec<String>,
    version_rx: Option<Receiver<Result<Vec<String>, String>>>,
    mod_query: String,
    mods: Vec<Mod>,
    mod_rx: Option<Receiver<Result<Vec<Mod>, String>>>,
    install_rx: Option<Receiver<Result<String, String>>>,
    server_name: String,
    server_address: String,
    profile_name: String,
    skin_texture: Option<egui::TextureHandle>,
    skin_texture_key: String,
    skin_picker_rx: Option<Receiver<Option<PathBuf>>>,
    skin_upload_rx: Option<Receiver<Result<Vec<u8>, String>>>,
    skin_preview_rx: Option<Receiver<Result<Option<Vec<u8>>, String>>>,
    official_skin: Option<Vec<u8>>,
    editing_server: Option<usize>,
    system_dark: bool,
    account: Option<MinecraftAccount>,
    auth_code: Option<String>,
    auth_url: Option<String>,
    auth_rx: Option<Receiver<AuthEvent>>,
    launch_rx: Option<Receiver<LaunchEvent>>,
}

impl Launcher {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let total_ram_mb = detected_ram_mb();
        let config_path = ProjectDirs::from("com", "MApple", "MApple Launcher")
            .map(|dirs| dirs.config_dir().join("settings.json"))
            .unwrap_or_else(|| PathBuf::from("mapple-settings.json"));
        let mut settings: Settings = fs::read(&config_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if settings
            .profiles
            .get(settings.active_profile)
            .map(String::as_str)
            == Some("Local profile")
        {
            settings.profiles[settings.active_profile] = "Player".into();
        }
        if settings.memory_mb == 800 {
            settings.memory_mb = recommended_memory_mb_for(total_ram_mb);
        }
        let system_dark = cc.egui_ctx.input(|input| {
            input.raw.system_theme.unwrap_or(egui::Theme::Dark) == egui::Theme::Dark
        });
        let mut this = Self {
            settings,
            total_ram_mb,
            config_path,
            page: Page::Home,
            status: "Ready when you are.".into(),
            versions: vec![],
            version_rx: None,
            mod_query: String::new(),
            mods: vec![],
            mod_rx: None,
            install_rx: None,
            server_name: String::new(),
            server_address: String::new(),
            profile_name: String::new(),
            skin_texture: None,
            skin_texture_key: String::new(),
            skin_picker_rx: None,
            skin_upload_rx: None,
            skin_preview_rx: None,
            official_skin: None,
            editing_server: None,
            system_dark,
            account: None,
            auth_code: None,
            auth_url: None,
            auth_rx: None,
            launch_rx: None,
        };
        this.apply_theme(&cc.egui_ctx);
        this.load_versions();
        this
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        let dark = match self.settings.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => self.system_dark,
        };
        let mut style = (*ctx.style()).clone();
        style.visuals = if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        style.visuals.window_fill = if dark {
            Color32::from_rgb(25, 26, 30)
        } else {
            Color32::from_rgb(246, 247, 249)
        };
        style.visuals.panel_fill = if dark {
            Color32::from_rgb(30, 31, 36)
        } else {
            Color32::from_rgb(239, 241, 245)
        };
        style.visuals.extreme_bg_color = if dark {
            Color32::from_rgb(39, 40, 46)
        } else {
            Color32::WHITE
        };
        style.visuals.faint_bg_color = if dark {
            Color32::from_rgb(34, 35, 40)
        } else {
            Color32::from_rgb(248, 249, 251)
        };
        style.visuals.window_corner_radius = 16.into();
        style.visuals.widgets.noninteractive.corner_radius = 10.into();
        style.visuals.widgets.inactive.corner_radius = 9.into();
        style.visuals.widgets.hovered.corner_radius = 9.into();
        style.visuals.widgets.active.corner_radius = 9.into();
        style.visuals.widgets.inactive.bg_fill = if dark {
            Color32::from_rgb(47, 48, 54)
        } else {
            Color32::from_rgb(248, 249, 251)
        };
        style.visuals.widgets.hovered.bg_fill = if dark {
            Color32::from_rgb(59, 60, 68)
        } else {
            Color32::from_rgb(231, 234, 240)
        };
        style.visuals.selection.bg_fill = ACCENT;
        style.spacing.item_spacing = Vec2::new(10.0, 10.0);
        style.spacing.button_padding = Vec2::new(12.0, 8.0);
        ctx.set_style(style);
    }

    fn save(&mut self) {
        let result = (|| {
            if let Some(parent) = self.config_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(
                &self.config_path,
                serde_json::to_vec_pretty(&self.settings)?,
            )
        })();
        if let Err(error) = result {
            self.status = format!("Could not save settings: {error}");
        }
    }

    fn load_versions(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.version_rx = Some(rx);
        thread::spawn(move || {
            let result = reqwest::blocking::Client::new()
                .get("https://launchermeta.mojang.com/mc/game/version_manifest_v2.json")
                .header(reqwest::header::USER_AGENT, "MAppleLauncher/0.1.1")
                .send()
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.json::<serde_json::Value>())
                .map_err(|e| e.to_string())
                .map(|json| {
                    json["versions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|v| v["type"] == "release")
                        .filter_map(|v| v["id"].as_str().map(str::to_owned))
                        .take(100)
                        .collect::<Vec<_>>()
                });
            let _ = tx.send(result);
        });
    }

    fn load_official_skin(&mut self) {
        let Some(account) = self.account.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.skin_preview_rx = Some(rx);
        self.official_skin = None;
        self.skin_texture_key.clear();
        thread::spawn(move || {
            let _ = tx.send(fetch_official_skin(&account.access_token));
        });
    }

    fn begin_microsoft_login(&mut self) {
        let client_id = self.settings.microsoft_client_id.trim().to_owned();
        if client_id.is_empty() {
            self.status =
                "Add your Microsoft application client ID below to enable sign-in.".into();
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.auth_rx = Some(rx);
        self.auth_code = None;
        self.auth_url = None;
        self.status = "Starting Microsoft device sign-in…".into();
        thread::spawn(move || {
            let _ = tx.send(AuthEvent::Complete(microsoft_login(&client_id, &tx)));
        });
    }

    fn import_skin(&mut self, source: &std::path::Path) {
        let username = self.profile().to_owned();
        if !valid_offline_username(&username) {
            self.status = "Choose a valid offline profile name before importing a skin.".into();
            return;
        }
        if !source
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            self.status = "Minecraft skins must be PNG files.".into();
            return;
        }
        let result = (|| {
            let bytes = fs::read(source).map_err(|error| error.to_string())?;
            if bytes.len() > 2 * 1024 * 1024 {
                return Err("Skin PNGs must be smaller than 2 MB.".to_owned());
            }
            let skin = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
                .map_err(|error| format!("Could not read the skin PNG: {error}"))?;
            if skin.dimensions() != (64, 64) {
                return Err("Use a standard 64 × 64 Minecraft skin PNG.".into());
            }
            let path = offline_skin_path(&username)?;
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            fs::write(path, bytes).map_err(|error| error.to_string())
        })();
        match result {
            Ok(()) => {
                self.skin_texture = None;
                self.skin_texture_key.clear();
                self.status = format!("Imported a skin for {username}.");
            }
            Err(error) => self.status = format!("Could not import skin: {error}"),
        }
    }

    fn choose_skin(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.skin_picker_rx = Some(rx);
        thread::spawn(move || {
            let path = rfd::FileDialog::new()
                .add_filter("Minecraft skin", &["png"])
                .pick_file();
            let _ = tx.send(path);
        });
    }

    fn upload_skin(&mut self) {
        let Some(account) = self.account.clone() else {
            self.status = "Sign in with Microsoft before uploading a skin.".into();
            return;
        };
        let path = match offline_skin_path(&account.username) {
            Ok(path) if path.is_file() => path,
            Ok(_) => {
                self.status = "Choose a PNG skin before uploading it.".into();
                return;
            }
            Err(error) => {
                self.status = format!("Could not find the selected skin: {error}");
                return;
            }
        };
        let variant = self.settings.skin_variant.clone();
        let (tx, rx) = mpsc::channel();
        self.skin_upload_rx = Some(rx);
        self.status = "Uploading skin to your official Minecraft profile…".into();
        thread::spawn(move || {
            let result = fs::read(path)
                .map_err(|error| error.to_string())
                .and_then(|bytes| upload_minecraft_skin(&account.access_token, bytes, &variant));
            let _ = tx.send(result);
        });
    }

    fn refresh_skin_texture(&mut self, ctx: &egui::Context) {
        let local = offline_skin_path(self.profile())
            .ok()
            .filter(|path| path.is_file())
            .and_then(|path| fs::read(&path).ok().map(|bytes| (path, bytes)));
        let (key, skin_bytes) = if let Some((path, bytes)) = local {
            (format!("local:{}", path.display()), Some(bytes))
        } else if let Some(bytes) = &self.official_skin {
            (format!("official:{}", self.profile()), Some(bytes.clone()))
        } else {
            (format!("empty:{}", self.profile()), None)
        };
        if key == self.skin_texture_key {
            return;
        }
        self.skin_texture_key = key.clone();
        self.skin_texture = skin_bytes
            .and_then(|bytes| {
                image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()
            })
            .map(|skin| {
                let skin = skin.to_rgba8();
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [skin.width() as usize, skin.height() as usize],
                    skin.as_raw(),
                );
                ctx.load_texture("offline-player-skin", image, egui::TextureOptions::NEAREST)
            });
    }

    fn start_game(&mut self) {
        if self.versions.is_empty() || self.settings.version == "latest release" {
            self.status =
                "Wait for the Minecraft version list to load, then select a release.".into();
            return;
        }
        let account = self.account.clone();
        let username = self.profile().to_owned();
        if account.is_none() && !valid_offline_username(&username) {
            self.page = Page::Accounts;
            self.status =
                "Choose a Minecraft username (3–16 letters, numbers, or underscores) in Accounts."
                    .into();
            return;
        }
        let version = self.settings.version.clone();
        let use_fabric = self.settings.launch_mode == LaunchMode::Fabric;
        self.settings.memory_mb = self
            .settings
            .memory_mb
            .clamp(512, maximum_memory_mb(self.total_ram_mb));
        let memory_mb = self.settings.memory_mb;
        let java_path = self.settings.java_path.clone();
        let (tx, rx) = mpsc::channel();
        self.launch_rx = Some(rx);
        self.status = format!("Preparing Minecraft {version}…");
        thread::spawn(move || {
            let result = launch_minecraft(
                &version, memory_mb, &java_path, username, account, use_fabric, &tx,
            );
            match result {
                Ok(mut child) => {
                    let _ = tx.send(LaunchEvent::Progress(
                        "Minecraft started. MApple will close shortly…".into(),
                    ));
                    let deadline = Instant::now() + Duration::from_secs(5);
                    loop {
                        match child.try_wait() {
                            Ok(Some(exit)) => {
                                let _ = tx.send(LaunchEvent::Failed(game_exit_message(
                                    minecraft_dir(),
                                    exit,
                                )));
                                return;
                            }
                            Ok(None) if Instant::now() >= deadline => {
                                let _ = tx.send(LaunchEvent::Started);
                                return;
                            }
                            Ok(None) => thread::sleep(Duration::from_millis(200)),
                            Err(error) => {
                                let _ = tx.send(LaunchEvent::Failed(format!(
                                    "Could not monitor Minecraft startup: {error}"
                                )));
                                return;
                            }
                        }
                    }
                }
                Err(error) => {
                    let _ = tx.send(LaunchEvent::Failed(error));
                }
            }
        });
    }

    fn search_mods(&mut self) {
        if self.mod_query.trim().is_empty() {
            self.status = "Enter a search term first.".into();
            return;
        }
        let query = self.mod_query.trim().to_owned();
        let (tx, rx) = mpsc::channel();
        self.mod_rx = Some(rx);
        self.status = "Searching Modrinth…".into();
        thread::spawn(move || {
            let result = reqwest::blocking::Client::new()
                .get("https://api.modrinth.com/v2/search")
                .header(reqwest::header::USER_AGENT, "MAppleLauncher/0.1.1")
                .query(&[
                    ("query", query.as_str()),
                    ("facets", "[[\"project_type:mod\"]]"),
                    ("limit", "20"),
                ])
                .send()
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.json::<serde_json::Value>())
                .map_err(|e| e.to_string())
                .map(|data| {
                    data["hits"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|hit| Mod {
                            title: hit["title"].as_str().unwrap_or("Untitled mod").into(),
                            description: hit["description"].as_str().unwrap_or("").into(),
                            author: hit["author"].as_str().unwrap_or("Unknown author").into(),
                            downloads: hit["downloads"].as_u64().unwrap_or_default(),
                            project_id: hit["project_id"].as_str().unwrap_or_default().into(),
                        })
                        .collect()
                });
            let _ = tx.send(result);
        });
    }

    fn install_mod(&mut self, project_id: &str) {
        let id = project_id.to_owned();
        let version = self.settings.version.clone();
        let (tx, rx) = mpsc::channel();
        self.install_rx = Some(rx);
        self.status = "Getting compatible mod files…".into();
        thread::spawn(move || {
            let result = install_mod_project(&id, &version);
            let _ = tx.send(result);
        });
    }

    fn remove_mod(&mut self, filename: &str) {
        let safe_name = std::path::Path::new(filename)
            .file_name()
            .and_then(|name| name.to_str());
        if safe_name != Some(filename) {
            self.status = "Could not remove a mod with an invalid filename.".into();
            return;
        }
        match minecraft_dir()
            .map(|dir| dir.join("mods").join(filename))
            .and_then(|path| fs::remove_file(path).map_err(|error| error.to_string()))
        {
            Ok(()) => self.status = format!("Removed {filename}."),
            Err(error) => self.status = format!("Could not remove {filename}: {error}"),
        }
    }

    fn remove_skin(&mut self) {
        match offline_skin_path(self.profile())
            .and_then(|path| fs::remove_file(path).map_err(|error| error.to_string()))
        {
            Ok(()) => {
                self.skin_texture_key.clear();
                self.status = "Removed the selected local skin.".into();
            }
            Err(error) => self.status = format!("Could not remove the local skin: {error}"),
        }
    }

    fn check_background(&mut self, ctx: &egui::Context) {
        let picked_skin = self
            .skin_picker_rx
            .as_ref()
            .and_then(|rx| rx.try_recv().ok());
        if let Some(picked_skin) = picked_skin {
            self.skin_picker_rx = None;
            if let Some(path) = picked_skin {
                self.import_skin(&path);
            }
        }
        if let Some(rx) = &self.skin_upload_rx
            && let Ok(result) = rx.try_recv()
        {
            self.status = match result {
                Ok(bytes) => {
                    self.official_skin = Some(bytes);
                    self.skin_texture_key.clear();
                    "Uploaded skin to your official Minecraft profile.".into()
                }
                Err(error) => format!("Could not upload skin: {error}"),
            };
            self.skin_upload_rx = None;
        }
        if let Some(rx) = &self.skin_preview_rx
            && let Ok(result) = rx.try_recv()
        {
            match result {
                Ok(skin) => self.official_skin = skin,
                Err(error) => {
                    self.status = format!("Could not load the official skin preview: {error}")
                }
            }
            self.skin_preview_rx = None;
            self.skin_texture_key.clear();
        }
        if let Some(rx) = &self.version_rx
            && let Ok(result) = rx.try_recv()
        {
            match result {
                Ok(versions) => {
                    if self.settings.version == "latest release"
                        && let Some(version) = versions.first()
                    {
                        self.settings.version = version.clone();
                        self.save();
                    }
                    self.versions = versions;
                }
                Err(error) => self.status = format!("Could not load Minecraft versions: {error}"),
            }
            self.version_rx = None;
        }
        if let Some(rx) = &self.mod_rx
            && let Ok(result) = rx.try_recv()
        {
            match result {
                Ok(mods) => {
                    self.mods = mods;
                    self.status = format!("Found {} Modrinth projects.", self.mods.len());
                }
                Err(error) => self.status = format!("Modrinth request failed: {error}"),
            }
            self.mod_rx = None;
        }
        if let Some(rx) = &self.install_rx
            && let Ok(result) = rx.try_recv()
        {
            match result {
                Ok(message) => self.status = message,
                Err(error) => self.status = format!("Could not install mod: {error}"),
            }
            self.install_rx = None;
        }
        if let Some(rx) = &self.auth_rx {
            let events = rx.try_iter().collect::<Vec<_>>();
            for event in events {
                match event {
                    AuthEvent::DeviceCode {
                        user_code,
                        verification_uri,
                    } => {
                        self.auth_code = Some(user_code);
                        ctx.open_url(egui::OpenUrl {
                            url: verification_uri.clone(),
                            new_tab: true,
                        });
                        self.auth_url = Some(verification_uri);
                        self.status = "Enter the displayed code in the Microsoft browser page to continue sign-in.".into();
                    }
                    AuthEvent::Complete(Ok(account)) => {
                        self.status = format!(
                            "Signed in as {}. Minecraft ownership verified.",
                            account.username
                        );
                        self.account = Some(account);
                        self.load_official_skin();
                        self.auth_code = None;
                        self.auth_url = None;
                        self.auth_rx = None;
                    }
                    AuthEvent::Complete(Err(error)) => {
                        self.status = format!("Microsoft sign-in failed: {error}");
                        self.auth_code = None;
                        self.auth_url = None;
                        self.auth_rx = None;
                    }
                }
            }
        }
        if let Some(rx) = &self.launch_rx {
            let events = rx.try_iter().collect::<Vec<_>>();
            for event in events {
                match event {
                    LaunchEvent::Progress(message) => self.status = message,
                    LaunchEvent::Started => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        self.launch_rx = None;
                    }
                    LaunchEvent::Failed(error) => {
                        self.status = format!("Could not start Minecraft: {error}");
                        self.launch_rx = None;
                    }
                }
            }
        }
        if self.version_rx.is_some()
            || self.mod_rx.is_some()
            || self.install_rx.is_some()
            || self.auth_rx.is_some()
            || self.launch_rx.is_some()
            || self.skin_picker_rx.is_some()
            || self.skin_upload_rx.is_some()
            || self.skin_preview_rx.is_some()
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn card<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
        egui::Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .shadow(egui::Shadow {
                offset: [0, 4],
                blur: 16,
                spread: 0,
                color: Color32::from_black_alpha(28),
            })
            .stroke(Stroke::new(
                1.0_f32,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            ))
            .corner_radius(18)
            .inner_margin(22)
            .show(ui, content)
            .inner
    }

    fn heading(ui: &mut egui::Ui, title: &str, subtitle: &str) {
        ui.label(RichText::new(title).size(27.0).strong());
        ui.add_space(3.0);
        ui.label(
            RichText::new(subtitle)
                .size(13.0)
                .color(ui.visuals().weak_text_color()),
        );
        ui.add_space(18.0);
    }

    fn block_art(ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(132.0), egui::Sense::hover());
        let painter = ui.painter();
        let top = rect.left_top() + Vec2::new(66.0, 7.0);
        let left = rect.left_top() + Vec2::new(17.0, 34.0);
        let right = rect.left_top() + Vec2::new(115.0, 34.0);
        let mid = rect.left_top() + Vec2::new(66.0, 61.0);
        let bottom_left = rect.left_top() + Vec2::new(17.0, 94.0);
        let bottom = rect.left_top() + Vec2::new(66.0, 121.0);
        let bottom_right = rect.left_top() + Vec2::new(115.0, 94.0);
        painter.add(egui::Shape::convex_polygon(
            vec![top, right, mid, left],
            Color32::from_rgb(170, 179, 255),
            Stroke::NONE,
        ));
        painter.add(egui::Shape::convex_polygon(
            vec![left, mid, bottom, bottom_left],
            Color32::from_rgb(82, 94, 220),
            Stroke::NONE,
        ));
        painter.add(egui::Shape::convex_polygon(
            vec![mid, right, bottom_right, bottom],
            Color32::from_rgb(116, 128, 255),
            Stroke::NONE,
        ));
        painter.add(egui::Shape::convex_polygon(
            vec![top, right, mid, left],
            Color32::TRANSPARENT,
            Stroke::new(1.0_f32, Color32::from_white_alpha(90)),
        ));
    }

    fn skin_preview(ui: &mut egui::Ui, texture: &egui::TextureHandle) {
        ui.add(
            egui::Image::new(texture)
                .uv(egui::Rect::from_min_max(
                    egui::pos2(8.0 / 64.0, 8.0 / 64.0),
                    egui::pos2(16.0 / 64.0, 16.0 / 64.0),
                ))
                .fit_to_exact_size(Vec2::splat(88.0)),
        );
    }

    fn render_home(&mut self, ui: &mut egui::Ui) {
        self.refresh_skin_texture(ui.ctx());
        let skin_texture = self.skin_texture.clone();
        let profiles = self.settings.profiles.clone();
        let versions = self.versions.clone();
        Self::heading(
            ui,
            "Good to see you.",
            "Your worlds, versions, and community content in one place.",
        );
        Self::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("MAPPLE  /  JAVA EDITION")
                            .size(10.0)
                            .strong()
                            .color(ACCENT),
                    );
                    ui.add_space(9.0);
                    ui.label(RichText::new("Ready to play").size(28.0).strong());
                    ui.label(format!(
                        "{}  ·  {}  ·  {} MB RAM",
                        self.settings.version,
                        self.profile(),
                        self.settings.memory_mb
                    ));
                    ui.add_space(16.0);
                    if ui
                        .add_enabled(
                            self.launch_rx.is_none(),
                            egui::Button::new(
                                RichText::new(if self.launch_rx.is_some() {
                                    "Preparing…"
                                } else {
                                    "▶    Play Minecraft"
                                })
                                .strong()
                                .size(15.0),
                            )
                            .fill(ACCENT)
                            .corner_radius(12)
                            .min_size(Vec2::new(190.0, 44.0)),
                        )
                        .clicked()
                    {
                        self.start_game();
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(texture) = &skin_texture {
                        Self::skin_preview(ui, texture);
                    } else {
                        Self::block_art(ui);
                    }
                });
            });
        });
        ui.add_space(14.0);
        ui.columns(2, |cols| {
            Self::card(&mut cols[0], |ui| {
                ui.label(RichText::new("PLAY CONFIGURATION").strong());
                ui.add_space(8.0);
                ui.label("Minecraft version");
                egui::ComboBox::from_id_salt("home_version")
                    .selected_text(&self.settings.version)
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for version in &versions {
                            if ui
                                .selectable_value(
                                    &mut self.settings.version,
                                    version.clone(),
                                    version,
                                )
                                .changed()
                            {
                                self.save();
                            }
                        }
                    });
                ui.add_space(8.0);
                ui.label("Loader");
                ui.horizontal(|ui| {
                    let vanilla_changed = ui
                        .radio_value(
                            &mut self.settings.launch_mode,
                            LaunchMode::Vanilla,
                            "Vanilla",
                        )
                        .changed();
                    let fabric_changed = ui
                        .radio_value(&mut self.settings.launch_mode, LaunchMode::Fabric, "Fabric")
                        .changed();
                    if vanilla_changed || fabric_changed {
                        self.save();
                    }
                });
                if self.settings.launch_mode == LaunchMode::Vanilla
                    && offline_skin_path(self.profile()).is_ok_and(|path| path.is_file())
                    && self.account.is_none()
                {
                    ui.label(
                        RichText::new("Offline skin display in-game requires Fabric.")
                            .size(11.0)
                            .color(ui.visuals().weak_text_color()),
                    );
                }
            });
            Self::card(&mut cols[1], |ui| {
                ui.label(RichText::new("ACTIVE PROFILE").strong());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if let Some(texture) = &skin_texture {
                        Self::skin_preview(ui, texture);
                    } else {
                        ui.label(RichText::new("◉").size(34.0).color(ACCENT));
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(self.profile()).strong().size(17.0));
                        ui.label(if self.account.is_some() {
                            "Verified Microsoft account"
                        } else {
                            "Offline · single-player only"
                        });
                    });
                });
                if self.account.is_none() {
                    ui.add_space(8.0);
                    egui::ComboBox::from_id_salt("home_profile")
                        .selected_text(self.profile())
                        .show_ui(ui, |ui| {
                            for (i, profile) in profiles.iter().enumerate() {
                                if ui
                                    .selectable_value(&mut self.settings.active_profile, i, profile)
                                    .changed()
                                {
                                    self.save();
                                }
                            }
                        });
                }
                if ui.link("Manage profiles and skins  →").clicked() {
                    self.page = Page::Accounts;
                }
            });
        });
        ui.add_space(14.0);
        ui.columns(2, |cols| {
            Self::card(&mut cols[0], |ui| {
                ui.label(RichText::new("QUICK ACTIONS").strong());
                ui.add_space(8.0);
                for (page, label, detail) in [
                    (Page::Versions, "Versions", "Vanilla & Fabric"),
                    (Page::Mods, "Mods", "Browse Modrinth"),
                    (Page::Servers, "Servers", "Saved multiplayer"),
                ] {
                    if ui
                        .add_sized(
                            [ui.available_width(), 38.0],
                            egui::Button::new(format!("{label}   ·   {detail}")).corner_radius(10),
                        )
                        .clicked()
                    {
                        self.page = page;
                    }
                }
            });
            Self::card(&mut cols[1], |ui| {
                ui.label(RichText::new("YOUR PROFILE").strong());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if let Some(texture) = &skin_texture {
                        Self::skin_preview(ui, texture);
                    } else {
                        ui.label(RichText::new("◉").size(34.0).color(ACCENT));
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(self.profile()).strong().size(17.0));
                        ui.label(if self.account.is_some() {
                            "Microsoft account"
                        } else {
                            "Offline · single-player only"
                        });
                    });
                });
                if ui.link("Manage accounts and skins  →").clicked() {
                    self.page = Page::Accounts;
                }
            });
        });
        ui.add_space(14.0);
        Self::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("MODRINTH").strong());
                    ui.label("Browse community mods. Modpack installation is not yet available.");
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Explore mods  →").clicked() {
                        self.page = Page::Mods;
                    }
                });
            });
        });
    }

    fn render_versions(&mut self, ui: &mut egui::Ui) {
        let versions = self.versions.clone();
        Self::heading(
            ui,
            "Versions",
            "Choose the Minecraft release for your next session.",
        );
        Self::card(ui, |ui| {
            ui.label(
                RichText::new("MINECRAFT JAVA EDITION")
                    .size(11.0)
                    .strong()
                    .color(ACCENT),
            );
            ui.add_space(14.0);
            ui.label("Minecraft version");
            egui::ComboBox::from_id_salt("version_page")
                .selected_text(&self.settings.version)
                .width(230.0)
                .show_ui(ui, |ui| {
                    for version in &versions {
                        if ui
                            .selectable_value(&mut self.settings.version, version.clone(), version)
                            .changed()
                        {
                            self.save();
                        }
                    }
                });
            ui.add_space(16.0);
            ui.label(RichText::new("Game type").strong());
            ui.horizontal(|ui| {
                let vanilla_changed = ui
                    .radio_value(
                        &mut self.settings.launch_mode,
                        LaunchMode::Vanilla,
                        "Vanilla",
                    )
                    .changed();
                let fabric_changed = ui
                    .radio_value(&mut self.settings.launch_mode, LaunchMode::Fabric, "Fabric")
                    .changed();
                if vanilla_changed || fabric_changed {
                    self.save();
                }
            });
            ui.label(match self.settings.launch_mode {
                LaunchMode::Vanilla => "Launch the unmodified Minecraft client.",
                LaunchMode::Fabric => "Launch with Fabric Loader and installed compatible mods.",
            });
            ui.add_space(12.0);
            ui.label(RichText::new("Install status").strong());
            ui.label("Required game and loader files download automatically when you press Play.");
            ui.add_space(12.0);
            if ui.button("Refresh versions").clicked() {
                self.load_versions();
                self.status = "Refreshing the official version list…".into();
            }
        });
    }

    fn render_mods(&mut self, ui: &mut egui::Ui) {
        Self::heading(
            ui,
            "Modrinth Marketplace",
            "Find community mods compatible with your selected Minecraft version and Fabric.",
        );
        Self::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [ui.available_width() - 112.0, 38.0],
                    egui::TextEdit::singleline(&mut self.mod_query)
                        .hint_text("Search mods on Modrinth"),
                );
                if ui
                    .add_sized([100.0, 38.0], egui::Button::new("Search").fill(ACCENT))
                    .clicked()
                {
                    self.search_mods();
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("Search results are mods. Install selects a version compatible with your current Minecraft release and Fabric Loader.").size(12.0).color(ui.visuals().weak_text_color()));
        });
        ui.add_space(12.0);
        let installed = match installed_mod_files() {
            Ok(files) => files,
            Err(error) => {
                self.status = format!("Could not read the mods folder: {error}");
                vec![]
            }
        };
        Self::card(ui, |ui| {
            ui.label(RichText::new("MODS FOLDER").strong());
            ui.add_space(8.0);
            if installed.is_empty() {
                ui.label("No .jar files found in the default Minecraft mods folder.");
            }
            for filename in &installed {
                ui.horizontal(|ui| {
                    ui.label(filename);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Remove").clicked() {
                            self.remove_mod(filename);
                        }
                    });
                });
            }
        });
        ui.add_space(12.0);
        let mut installs = Vec::new();
        ui.columns(2, |columns| {
            for (index, item) in self.mods.clone().iter().enumerate() {
                let mut install = None;
                Self::card(&mut columns[index % 2], |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&item.title).strong().size(16.0));
                            ui.label(
                                RichText::new(format!("by {}", item.author))
                                    .size(11.0)
                                    .color(ui.visuals().weak_text_color()),
                            );
                            ui.label(
                                RichText::new(format!("{} downloads", item.downloads))
                                    .size(11.0)
                                    .color(ui.visuals().weak_text_color()),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Install").clicked() {
                                install = Some(item.project_id.clone());
                            }
                        });
                    });
                    ui.add_space(7.0);
                    ui.add(egui::Label::new(&item.description).wrap());
                });
                if let Some(id) = install {
                    installs.push(id);
                }
                columns[index % 2].add_space(10.0);
            }
        });
        for id in installs {
            self.install_mod(&id);
        }
    }

    fn render_servers(&mut self, ui: &mut egui::Ui) {
        Self::heading(
            ui,
            "Servers",
            "Keep your favorite multiplayer worlds close.",
        );
        Self::card(ui, |ui| {
            ui.label(
                RichText::new(if self.editing_server.is_some() {
                    "EDIT SERVER"
                } else {
                    "ADD A SERVER"
                })
                .strong(),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [ui.available_width() * 0.42, 36.0],
                    egui::TextEdit::singleline(&mut self.server_name).hint_text("Server name"),
                );
                ui.add_sized(
                    [ui.available_width() - 100.0, 36.0],
                    egui::TextEdit::singleline(&mut self.server_address)
                        .hint_text("Address (play.example.com)"),
                );
                if ui
                    .button(if self.editing_server.is_some() {
                        "Save"
                    } else {
                        "Add"
                    })
                    .clicked()
                {
                    if self.server_name.trim().is_empty() || self.server_address.trim().is_empty() {
                        self.status = "Enter both a server name and address.".into();
                    } else if let Some(index) = self.editing_server.take() {
                        if let Some(server) = self.settings.servers.get_mut(index) {
                            server.name = self.server_name.trim().into();
                            server.address = self.server_address.trim().into();
                        }
                        self.server_name.clear();
                        self.server_address.clear();
                        self.save();
                    } else {
                        self.settings.servers.push(Server {
                            name: self.server_name.trim().into(),
                            address: self.server_address.trim().into(),
                        });
                        self.server_name.clear();
                        self.server_address.clear();
                        self.save();
                    }
                }
            });
        });
        ui.add_space(12.0);
        if self.settings.servers.is_empty() {
            Self::card(ui, |ui| {
                ui.label("No saved servers yet.");
            });
        }
        let mut delete = None;
        for (i, server) in self.settings.servers.clone().iter().enumerate() {
            Self::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&server.name).strong());
                        ui.label(RichText::new(&server.address).color(ui.visuals().weak_text_color()));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Remove").clicked() {
                            delete = Some(i);
                        }
                        if ui.button("Edit").clicked() {
                            self.editing_server = Some(i);
                            self.server_name = server.name.clone();
                            self.server_address = server.address.clone();
                        }
                        if ui.button("Connect").clicked() {
                            self.status = format!("Direct connection to {} is not available until game launching is implemented.", server.address);
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }
        if let Some(i) = delete {
            self.settings.servers.remove(i);
            self.save();
        }
    }

    fn render_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        Self::heading(ui, "Settings", "Tune MApple to fit your setup.");
        Self::card(ui, |ui| {
            ui.label(RichText::new("APPEARANCE").strong());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (theme, label) in [
                    (Theme::Dark, "Dark"),
                    (Theme::Light, "Light"),
                    (Theme::System, "System"),
                ] {
                    if ui
                        .selectable_value(&mut self.settings.theme, theme, label)
                        .changed()
                    {
                        self.apply_theme(ctx);
                        self.save();
                    }
                }
            });
            ui.add_space(16.0);
            ui.separator();
            ui.label(RichText::new("MEMORY").strong());
            ui.add_space(5.0);
            let recommended_mb = recommended_memory_mb_for(self.total_ram_mb);
            let maximum_mb = maximum_memory_mb(self.total_ram_mb);
            ui.label(format!(
                "Detected RAM: {:.1} GB. Recommended Minecraft heap: {} MB; the rest stays available for your system and other apps.",
                self.total_ram_mb as f32 / 1024.0,
                recommended_mb
            ));
            if ui
                .add(
                    egui::Slider::new(&mut self.settings.memory_mb, 512..=maximum_mb)
                        .step_by(128.0)
                        .suffix(" MB"),
                )
                .changed()
            {
                self.save();
            }
            if ui.button("Use recommended memory").clicked() {
                self.settings.memory_mb = recommended_mb;
                self.save();
            }
            ui.add_space(12.0);
            ui.separator();
            ui.label(RichText::new("JAVA").strong());
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [ui.available_width() - 90.0, 36.0],
                    egui::TextEdit::singleline(&mut self.settings.java_path)
                        .hint_text("java executable path (optional)"),
                );
                if ui.button("Check Java").clicked() {
                    let executable = if self.settings.java_path.is_empty() {
                        "java"
                    } else {
                        &self.settings.java_path
                    };
                    self.status = match Command::new(executable).arg("-version").output() {
                        Ok(output) if output.status.success() => "Java is available.".into(),
                        Ok(output) => format!(
                            "Java check failed: {}",
                            String::from_utf8_lossy(&output.stderr).trim()
                        ),
                        Err(error) => format!("Java was not found: {error}"),
                    };
                }
            });
            ui.add_space(5.0);
            ui.label("Current Minecraft releases need Java 21. MApple uses your configured path or Java on PATH.");
            ui.add_space(12.0);
            ui.separator();
            ui.label(RichText::new("SAVED ON THIS PC").strong());
            ui.label("MApple keeps settings, profiles, skins, game versions, assets, and mods on this computer.");
            ui.label(
                RichText::new(format!("Settings: {}", self.config_path.display()))
                    .monospace()
                    .size(11.0),
            );
            if let Some(path) = application_data_directory() {
                ui.label(
                    RichText::new(format!("MApple files: {}", path.display()))
                        .monospace()
                        .size(11.0),
                );
            }
        });
    }

    fn profile(&self) -> &str {
        self.account.as_ref().map_or_else(
            || {
                self.settings
                    .profiles
                    .get(self.settings.active_profile)
                    .map(String::as_str)
                    .unwrap_or("Local profile")
            },
            |account| account.username.as_str(),
        )
    }

    fn render_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match self.page {
            Page::Home => self.render_home(ui),
            Page::Versions => self.render_versions(ui),
            Page::Mods => self.render_mods(ui),
            Page::Modpacks => {
                Self::heading(
                    ui,
                    "Modpacks",
                    "Curated collections from the Modrinth community.",
                );
                Self::card(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "Modpack browsing and dependency installation are coming soon.",
                        )
                        .strong(),
                    );
                    ui.add_space(5.0);
                    ui.hyperlink_to("Explore Modrinth modpacks", "https://modrinth.com/modpacks");
                });
            }
            Page::Servers => self.render_servers(ui),
            Page::Accounts => self.render_accounts(ui),
            Page::Settings => self.render_settings(ui, ctx),
        }
    }

    fn title(&self) -> &'static str {
        match self.page {
            Page::Home => "Home",
            Page::Versions => "Versions",
            Page::Mods => "Mods",
            Page::Modpacks => "Modpacks",
            Page::Servers => "Servers",
            Page::Accounts => "Accounts",
            Page::Settings => "Settings",
        }
    }

    fn nav_item(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool) -> bool {
        ui.add(
            egui::Button::new(RichText::new(format!("{icon}    {label}")).size(13.0))
                .selected(selected)
                .fill(if selected {
                    ui.visuals().selection.bg_fill
                } else {
                    Color32::TRANSPARENT
                })
                .stroke(Stroke::NONE)
                .corner_radius(9)
                .min_size(Vec2::new(ui.available_width(), 36.0)),
        )
        .clicked()
    }
}

impl eframe::App for Launcher {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let system_dark = ctx.input(|input| {
            input.raw.system_theme.unwrap_or(egui::Theme::Dark) == egui::Theme::Dark
        });
        if self.settings.theme == Theme::System && self.system_dark != system_dark {
            self.system_dark = system_dark;
            self.apply_theme(ctx);
        }
        if let Some(path) = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .find_map(|file| file.path.clone())
        }) {
            self.import_skin(&path);
        }
        self.check_background(ctx);
        egui::SidePanel::left("sidebar")
            .exact_width(212.0)
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(egui::Margin::same(16))
                    .stroke(Stroke::new(
                        1.0_f32,
                        ctx.style().visuals.widgets.noninteractive.bg_stroke.color,
                    )),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("M").size(28.0).strong().color(ACCENT));
                    ui.vertical(|ui| {
                        ui.label(RichText::new("MApple").size(16.0).strong());
                        ui.label(
                            RichText::new("JAVA LAUNCHER")
                                .size(9.0)
                                .strong()
                                .color(ui.visuals().weak_text_color()),
                        );
                    });
                });
                ui.add_space(28.0);
                ui.label(
                    RichText::new("PLAY")
                        .size(10.0)
                        .strong()
                        .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(6.0);
                for (page, icon, name) in [
                    (Page::Home, "⌂", "Home"),
                    (Page::Versions, "◷", "Versions"),
                    (Page::Mods, "◇", "Mods"),
                    (Page::Modpacks, "▦", "Modpacks"),
                    (Page::Servers, "◎", "Servers"),
                ] {
                    if Self::nav_item(ui, icon, name, self.page == page) {
                        self.page = page;
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    if Self::nav_item(ui, "⚙", "Settings", self.page == Page::Settings) {
                        self.page = Page::Settings;
                    }
                    if Self::nav_item(ui, "◉", "Accounts", self.page == Page::Accounts) {
                        self.page = Page::Accounts;
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!("MApple Launcher  ·  {}", env!("CARGO_PKG_VERSION")))
                            .size(10.0)
                            .color(ui.visuals().weak_text_color()),
                    );
                });
            });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.title()).size(19.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(format!("◉  {}", self.profile()))
                                .corner_radius(18)
                                .min_size(Vec2::new(112.0, 34.0)),
                        )
                        .clicked()
                    {
                        self.page = Page::Accounts;
                    }
                });
            });
            ui.separator();
            if self.status != "Ready when you are." {
                let failed = self.status.starts_with("Could not")
                    || self.status.contains("failed")
                    || self.status.contains("error");
                egui::Frame::new()
                    .fill(if failed {
                        Color32::from_rgb(70, 32, 36)
                    } else {
                        ui.visuals().extreme_bg_color
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if failed {
                            Color32::from_rgb(175, 72, 80)
                        } else {
                            ACCENT.gamma_multiply(0.45)
                        },
                    ))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(if failed {
                                    "!"
                                } else if self.launch_rx.is_some() {
                                    "▶"
                                } else {
                                    "●"
                                })
                                .strong()
                                .color(if failed {
                                    Color32::from_rgb(255, 130, 130)
                                } else {
                                    ACCENT
                                }),
                            );
                            ui.label(RichText::new(&self.status).color(if failed {
                                Color32::from_rgb(255, 210, 210)
                            } else {
                                ui.visuals().text_color()
                            }));
                        });
                    });
            }
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(12.0);
                    self.render_page(ui, ctx);
                });
        });
    }
}
