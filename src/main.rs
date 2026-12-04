use std::{
    collections::HashSet,
    fs,
    io::{Cursor, Read, Write},
    path::PathBuf,
    process::{Child, Command, ExitStatus},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use directories::ProjectDirs;
use eframe::egui::{self, Align, Color32, Layout, RichText, Stroke, Vec2};
use image::GenericImageView;
use md5::Md5;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use sysinfo::System;

const ACCENT: Color32 = Color32::from_rgb(116, 128, 255);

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

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum LaunchMode {
    #[default]
    Vanilla,
    Fabric,
}

#[derive(Clone, Serialize, Deserialize)]
struct Server {
    name: String,
    address: String,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    theme: Theme,
    version: String,
    launch_mode: LaunchMode,
    memory_mb: u16,
    java_path: String,
    microsoft_client_id: String,
    profiles: Vec<String>,
    active_profile: usize,
    servers: Vec<Server>,
    skin_variant: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            version: "latest release".into(),
            launch_mode: LaunchMode::Vanilla,
            memory_mb: recommended_memory_mb_for(detected_ram_mb()),
            java_path: String::new(),
            microsoft_client_id: String::new(),
            profiles: vec!["Player".into()],
            active_profile: 0,
            servers: vec![],
            skin_variant: "classic".into(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Versions,
    Mods,
    Modpacks,
    Servers,
    Accounts,
    Settings,
}

#[derive(Clone)]
struct Mod {
    title: String,
    description: String,
    author: String,
    downloads: u64,
    project_id: String,
}

#[derive(Clone)]
struct MinecraftAccount {
    username: String,
    uuid: String,
    xuid: String,
    client_id: String,
    access_token: String,
}

enum AuthEvent {
    DeviceCode {
        user_code: String,
        verification_uri: String,
    },
    Complete(Result<MinecraftAccount, String>),
}

enum LaunchEvent {
    Progress(String),
    Started,
    Failed(String),
}

struct Launcher {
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
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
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
        style.visuals.window_corner_radius = 16.into();
        style.visuals.widgets.noninteractive.corner_radius = 10.into();
        style.visuals.widgets.inactive.corner_radius = 9.into();
        style.visuals.widgets.hovered.corner_radius = 9.into();
        style.visuals.widgets.active.corner_radius = 9.into();
        style.visuals.selection.bg_fill = ACCENT;
        style.spacing.item_spacing = Vec2::new(10.0, 10.0);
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
                .header(reqwest::header::USER_AGENT, "MAppleLauncher/0.1.0")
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
                .header(reqwest::header::USER_AGENT, "MAppleLauncher/0.1.0")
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

    fn card<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
        egui::Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .shadow(egui::Shadow {
                offset: [0, 3],
                blur: 12,
                spread: 0,
                color: Color32::from_black_alpha(22),
            })
            .stroke(Stroke::new(
                1.0_f32,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            ))
            .corner_radius(16)
            .inner_margin(20)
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
            "Your Minecraft, just the way you like it.",
        );
        Self::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("MAPPLE  /  JAVA EDITION")
                            .size(11.0)
                            .strong()
                            .color(ACCENT),
                    );
                    ui.add_space(10.0);
                    ui.label(RichText::new(&self.settings.version).size(28.0).strong());
                    ui.label(format!(
                        "{}  ·  {}",
                        self.profile(),
                        if self.account.is_some() {
                            "Microsoft account"
                        } else {
                            "Offline single-player"
                        }
                    ));
                    ui.add_space(16.0);
                    if ui
                        .add_enabled(
                            self.launch_rx.is_none(),
                            egui::Button::new(
                                RichText::new(if self.launch_rx.is_some() {
                                    "Starting Minecraft…"
                                } else {
                                    "▶   Play"
                                })
                                .size(16.0)
                                .strong(),
                            )
                            .fill(ACCENT)
                            .corner_radius(11)
                            .min_size(Vec2::new(150.0, 40.0)),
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
                ui.label(RichText::new("QUICK ACCESS").strong());
                ui.add_space(10.0);
                if self.account.is_some() {
                    ui.label(format!("Microsoft account · {}", self.profile()));
                } else {
                    ui.label("Profile");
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
                ui.add_space(8.0);
                ui.label("Version");
                egui::ComboBox::from_id_salt("home_version")
                    .selected_text(&self.settings.version)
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
                ui.label("Game type");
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
                        RichText::new("Offline skin display requires Fabric.")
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
                        if ui.link("Manage profile  →").clicked() {
                            self.page = Page::Accounts;
                        }
                    });
                });
            });
        });
        ui.add_space(14.0);
        Self::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("FROM THE COMMUNITY").strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.hyperlink_to("Modrinth", "https://modrinth.com");
                });
            });
            ui.add_space(7.0);
            ui.label("Discover community-made mods and modpacks from Modrinth.");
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
            "Mods",
            "Browse Modrinth projects. Install requires a compatible Fabric setup.",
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
            ui.label(RichText::new("Search results are mods; install selects a version compatible with the selected Minecraft release and Fabric.").size(12.0).color(ui.visuals().weak_text_color()));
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
        for item in self.mods.clone() {
            let mut install = None;
            Self::card(ui, |ui| {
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
                ui.label(&item.description);
            });
            if let Some(id) = install {
                self.install_mod(&id);
            }
            ui.add_space(8.0);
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

    fn render_accounts(&mut self, ui: &mut egui::Ui) {
        self.refresh_skin_texture(ui.ctx());
        let skin_texture = self.skin_texture.clone();
        let profiles = self.settings.profiles.clone();
        let has_local_skin = offline_skin_path(self.profile()).is_ok_and(|path| path.is_file());
        Self::heading(ui, "Accounts", "Your profiles stay on this device.");
        Self::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("OFFLINE PROFILE").strong().color(ACCENT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label("No sign-in needed");
                });
            });
            ui.add_space(5.0);
            ui.label("Enter a Minecraft username and press Play to start single-player offline. This does not sign you in or authenticate with online servers; use Microsoft sign-in below for authenticated play.");
            if let Some(texture) = &skin_texture {
                Self::skin_preview(ui, texture);
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [ui.available_width() - 90.0, 36.0],
                    egui::TextEdit::singleline(&mut self.profile_name)
                        .hint_text("Minecraft username (3-16 letters, numbers, _)"),
                );
                if ui.button("Add profile").clicked() {
                    let name = self.profile_name.trim();
                    if !valid_offline_username(name) {
                        self.status =
                            "Use a Minecraft username with 3–16 letters, numbers, or underscores."
                                .into();
                    } else {
                        self.settings.profiles.push(name.to_owned());
                        self.settings.active_profile = self.settings.profiles.len() - 1;
                        self.profile_name.clear();
                        self.save();
                    }
                }
            });
            if self.account.is_none() {
                ui.add_space(10.0);
                egui::ComboBox::from_id_salt("account_profile")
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
                ui.add_space(8.0);
                ui.label("Offline skin");
                if ui
                    .add_enabled(
                        self.skin_picker_rx.is_none(),
                        egui::Button::new(if self.skin_picker_rx.is_some() {
                            "Choose a skin…"
                        } else {
                            "Choose PNG skin…"
                        }),
                    )
                    .clicked()
                {
                    self.choose_skin();
                }
                if has_local_skin && ui.button("Remove local skin").clicked() {
                    self.remove_skin();
                }
                ui.label(
                    RichText::new("Your skin appears in the launcher preview. For supported Minecraft versions, MApple automatically installs Fabric and a client-only skin mod so it also appears in offline single-player.")
                        .size(12.0)
                        .color(ui.visuals().weak_text_color()),
                );
            }
        });
        ui.add_space(12.0);
        Self::card(ui, |ui| {
            ui.label(RichText::new("MICROSOFT ACCOUNT").strong());
            ui.add_space(8.0);
            if let Some(account) = &self.account {
                ui.label(RichText::new(&account.username).strong().size(17.0));
                ui.label(
                    RichText::new(format!("Minecraft profile · {}", account.uuid))
                        .color(ui.visuals().weak_text_color()),
                );
                if let Some(texture) = &skin_texture {
                    Self::skin_preview(ui, texture);
                }
                ui.add_space(8.0);
                if ui
                    .add_enabled(
                        self.skin_picker_rx.is_none(),
                        egui::Button::new("Choose PNG skin…"),
                    )
                    .clicked()
                {
                    self.choose_skin();
                }
                if has_local_skin && ui.button("Remove selected PNG").clicked() {
                    self.remove_skin();
                }
                egui::ComboBox::from_id_salt("official_skin_variant")
                    .selected_text(if self.settings.skin_variant == "slim" {
                        "Alex model (slim)"
                    } else {
                        "Steve model (classic)"
                    })
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_value(
                                &mut self.settings.skin_variant,
                                "classic".into(),
                                "Steve model (classic)",
                            )
                            .clicked()
                        {
                            self.save();
                        }
                        if ui
                            .selectable_value(
                                &mut self.settings.skin_variant,
                                "slim".into(),
                                "Alex model (slim)",
                            )
                            .clicked()
                        {
                            self.save();
                        }
                    });
                if ui
                    .add_enabled(
                        self.skin_upload_rx.is_none(),
                        egui::Button::new(if self.skin_upload_rx.is_some() {
                            "Uploading…"
                        } else {
                            "Upload to Minecraft profile"
                        })
                        .fill(ACCENT),
                    )
                    .clicked()
                {
                    self.upload_skin();
                }
                ui.label(
                    RichText::new("Uploading changes the skin on your official Minecraft account. A selected PNG is only uploaded when you press the button.")
                        .size(12.0)
                        .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(10.0);
                if ui.button("Sign out and use offline profile").clicked() {
                    self.account = None;
                    self.official_skin = None;
                    self.skin_preview_rx = None;
                    self.skin_upload_rx = None;
                    self.skin_texture_key.clear();
                    self.status =
                        "Signed out. Microsoft access tokens are only held in memory.".into();
                }
            } else {
                ui.label("One-time setup: register a Microsoft public-client app for personal Microsoft accounts, then paste its Application (client) ID here. This opens Microsoft's app-registration portal; if it reports AADSTS50058, sign in again in the browser.");
                ui.add_space(8.0);
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.microsoft_client_id)
                            .hint_text("Microsoft Application (client) ID"),
                    )
                    .changed()
                {
                    self.save();
                }
                ui.label(
                    RichText::new(
                        "Register for Personal Microsoft accounts only. Then open Authentication → Advanced settings, enable Allow public client flows, and copy the Application (client) ID from Overview.",
                    )
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
                );
                if ui
                    .add_enabled(
                        self.auth_rx.is_none(),
                        egui::Button::new(if self.settings.microsoft_client_id.trim().is_empty() {
                            "Set up Microsoft in browser"
                        } else {
                            "Continue with Microsoft"
                        })
                        .fill(ACCENT),
                    )
                    .clicked()
                {
                    if self.settings.microsoft_client_id.trim().is_empty() {
                        ui.ctx().open_url(egui::OpenUrl {
                            url: "https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade".into(),
                            new_tab: true,
                        });
                        self.status = "In App registrations, create an app for personal Microsoft accounts. If Microsoft shows AADSTS50058, click Sign in again in the browser.".into();
                    } else {
                        self.begin_microsoft_login();
                    }
                }
                if let (Some(code), Some(url)) = (&self.auth_code, &self.auth_url) {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(format!("Your sign-in code: {code}"))
                            .strong()
                            .size(19.0),
                    );
                    ui.hyperlink_to("Open Microsoft device login", url);
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Tokens are never saved to launcher settings. You'll sign in again after restarting MApple.").size(12.0).color(ui.visuals().weak_text_color()));
            }
        });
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

    fn nav_item(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool) -> bool {
        ui.add_sized(
            [ui.available_width(), 40.0],
            egui::Button::new(RichText::new(format!("{icon}   {label}")).size(14.0))
                .selected(selected)
                .fill(if selected {
                    ui.visuals().selection.bg_fill
                } else {
                    Color32::TRANSPARENT
                })
                .stroke(Stroke::NONE)
                .corner_radius(10),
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
            .exact_width(228.0)
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(egui::Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("M").size(30.0).strong().color(ACCENT));
                    ui.vertical(|ui| {
                        ui.label(RichText::new("MApple").size(18.0).strong());
                        ui.label(
                            RichText::new("LAUNCHER")
                                .size(9.0)
                                .strong()
                                .color(ui.visuals().weak_text_color()),
                        );
                    });
                });
                ui.add_space(30.0);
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
                ui.add_space(18.0);
                ui.label(
                    RichText::new("LIBRARY")
                        .size(10.0)
                        .strong()
                        .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(7.0);
                for (page, icon, name) in [
                    (Page::Accounts, "◉", "Accounts"),
                    (Page::Settings, "⚙", "Settings"),
                ] {
                    if Self::nav_item(ui, icon, name, self.page == page) {
                        self.page = page;
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.label(
                        RichText::new("Independent & open source")
                            .size(10.0)
                            .color(ui.visuals().weak_text_color()),
                    );
                    ui.label(
                        RichText::new("MAPPLE LAUNCHER  •  0.1.0")
                            .size(9.0)
                            .color(ui.visuals().weak_text_color()),
                    );
                });
            });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(self.title());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(self.profile()).color(ui.visuals().weak_text_color()));
                    ui.label("◉");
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

fn minecraft_dir() -> Result<PathBuf, String> {
    minecraft_data_directory().ok_or_else(|| "Could not locate MApple's data folder.".into())
}

fn offline_skin_path(username: &str) -> Result<PathBuf, String> {
    if !valid_offline_username(username) {
        return Err("Invalid offline profile name.".into());
    }
    Ok(minecraft_dir()?
        .join("skins")
        .join(format!("{username}.png")))
}

fn upload_minecraft_skin(
    access_token: &str,
    bytes: Vec<u8>,
    variant: &str,
) -> Result<Vec<u8>, String> {
    if !matches!(variant, "classic" | "slim") {
        return Err("Choose either the classic or slim skin model.".into());
    }
    if bytes.len() > 2 * 1024 * 1024
        || image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .map(|skin| skin.dimensions() != (64, 64))
            .unwrap_or(true)
    {
        return Err("Choose a valid 64 × 64 PNG skin smaller than 2 MB.".into());
    }
    let file = reqwest::blocking::multipart::Part::bytes(bytes.clone())
        .file_name("skin.png")
        .mime_str("image/png")
        .map_err(|error| error.to_string())?;
    let response = reqwest::blocking::Client::new()
        .post("https://api.minecraftservices.com/minecraft/profile/skins")
        .bearer_auth(access_token)
        .multipart(
            reqwest::blocking::multipart::Form::new()
                .text("variant", variant.to_owned())
                .part("file", file),
        )
        .send()
        .map_err(|error| format!("Could not reach Minecraft's skin service: {error}"))?;
    if response.status().is_success() {
        Ok(bytes)
    } else {
        let status = response.status();
        let message = response
            .json::<serde_json::Value>()
            .ok()
            .and_then(|body| body["errorMessage"].as_str().map(str::to_owned))
            .unwrap_or_else(|| status.to_string());
        Err(format!(
            "Minecraft's skin service rejected the upload: {message}"
        ))
    }
}

fn fetch_official_skin(access_token: &str) -> Result<Option<Vec<u8>>, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("MAppleLauncher/0.1.0")
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())?;
    let profile = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(access_token)
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json::<serde_json::Value>())
        .map_err(|error| format!("Could not read the Minecraft profile: {error}"))?;
    let Some(url) = profile["skins"]
        .as_array()
        .and_then(|skins| skins.iter().find(|skin| skin["state"] == "ACTIVE"))
        .and_then(|skin| skin["url"].as_str())
    else {
        return Ok(None);
    };
    if !url.starts_with("https://textures.minecraft.net/texture/") {
        return Err("Minecraft returned an unexpected skin image URL.".into());
    }
    let bytes = client
        .get(url)
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.bytes())
        .map_err(|error| format!("Could not download the Minecraft skin image: {error}"))?
        .to_vec();
    image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .map_err(|error| format!("Minecraft returned an invalid skin image: {error}"))?;
    Ok(Some(bytes))
}

fn fabric_library_path(coordinate: &str) -> Result<PathBuf, String> {
    let parts = coordinate.split(':').collect::<Vec<_>>();
    if parts.len() != 3 || parts.iter().any(|part| part.is_empty()) {
        return Err(format!(
            "Fabric returned an invalid library coordinate: {coordinate}"
        ));
    }
    let relative = format!(
        "{}/{}/{}/{}-{}.jar",
        parts[0].replace('.', "/"),
        parts[1],
        parts[2],
        parts[1],
        parts[2]
    );
    safe_child(&minecraft_dir()?, &format!("libraries/{relative}"))
}

fn rimskin_selection(username: &str, path: &std::path::Path, bytes: &[u8]) -> serde_json::Value {
    let hash = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    serde_json::json!({
        "hash": hash,
        "file": path.to_string_lossy(),
        "name": username,
        "modelMode": "AUTO",
        "model": "CLASSIC"
    })
}

fn prepare_offline_skin_runtime(
    client: &reqwest::blocking::Client,
    version_id: &str,
    username: &str,
    game_dir: &std::path::Path,
) -> Result<serde_json::Value, String> {
    let profile = prepare_fabric_profile(client, version_id)?;
    install_mod_project("P7dR8mSH", version_id)
        .map_err(|error| format!("Could not install required Fabric API: {error}"))?;
    install_mod_project("3Ncia1Ot", version_id)
        .map_err(|error| format!("Could not install first-person skin support: {error}"))?;
    let mods_dir = game_dir.join("mods");
    for entry in fs::read_dir(&mods_dir).map_err(|error| error.to_string())? {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("offline-skins-") && name.ends_with(".jar"))
        {
            fs::remove_file(path).map_err(|error| error.to_string())?;
        }
    }
    let skin_path = offline_skin_path(username)?;
    let skin_bytes = fs::read(&skin_path)
        .map_err(|error| format!("Could not read the selected offline skin: {error}"))?;
    let skins_dir = game_dir.join("config/rimskin/skins");
    fs::create_dir_all(&skins_dir).map_err(|error| error.to_string())?;
    let rimskin_path = skins_dir.join(format!("{username}.png"));
    fs::write(&rimskin_path, skin_bytes.clone()).map_err(|error| error.to_string())?;
    fs::write(
        game_dir.join("config/rimskin/selected_skin.json"),
        serde_json::to_vec_pretty(&rimskin_selection(username, &rimskin_path, &skin_bytes))
            .map_err(|error| error.to_string())?,
    )
    .map_err(|error| format!("Could not configure the offline skin: {error}"))?;
    Ok(profile)
}

fn prepare_fabric_profile(
    client: &reqwest::blocking::Client,
    version_id: &str,
) -> Result<serde_json::Value, String> {
    let loaders = fetch_json(
        client,
        &format!("https://meta.fabricmc.net/v2/versions/loader/{version_id}"),
    )?;
    let loader_version = loaders
        .as_array()
        .and_then(|loaders| {
            loaders
                .iter()
                .find(|loader| loader["loader"]["stable"] == true)
                .or_else(|| loaders.first())
        })
        .and_then(|loader| loader["loader"]["version"].as_str())
        .ok_or_else(|| format!("No Fabric loader is available for Minecraft {version_id}."))?;
    let profile = fetch_json(
        client,
        &format!(
            "https://meta.fabricmc.net/v2/versions/loader/{version_id}/{loader_version}/profile/json"
        ),
    )?;
    Ok(profile)
}

fn launch_minecraft(
    version_id: &str,
    memory_mb: u16,
    java_path: &str,
    offline_username: String,
    account: Option<MinecraftAccount>,
    use_fabric: bool,
    events: &Sender<LaunchEvent>,
) -> Result<Child, String> {
    let use_offline_skin =
        account.is_none() && offline_skin_path(&offline_username).is_ok_and(|path| path.is_file());
    let send = |message: String| {
        let _ = events.send(LaunchEvent::Progress(message));
    };
    let client = reqwest::blocking::Client::builder()
        .user_agent("MAppleLauncher/0.1.0")
        .build()
        .map_err(|error| error.to_string())?;
    let game_dir = minecraft_dir()?;
    let manifest = fetch_json(
        &client,
        "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json",
    )?;
    let version = manifest["versions"]
        .as_array()
        .and_then(|versions| {
            versions
                .iter()
                .find(|version| version["id"].as_str() == Some(version_id))
        })
        .ok_or_else(|| {
            format!("Minecraft version {version_id} is no longer in Mojang's manifest.")
        })?;
    let version_url = version["url"]
        .as_str()
        .ok_or("Mojang's version entry has no metadata URL.")?;
    let metadata = fetch_json(&client, version_url)?;
    let fabric_profile = if use_fabric {
        send(if use_offline_skin {
            "Preparing Fabric and offline skin support…".into()
        } else {
            "Preparing Fabric Loader…".into()
        });
        if use_offline_skin {
            Some(prepare_offline_skin_runtime(
                &client,
                version_id,
                &offline_username,
                &game_dir,
            )?)
        } else {
            Some(prepare_fabric_profile(&client, version_id)?)
        }
    } else {
        None
    };
    drop(manifest);
    let version_dir = game_dir.join("versions").join(version_id);
    fs::create_dir_all(&version_dir).map_err(|error| error.to_string())?;
    let metadata_path = version_dir.join(format!("{version_id}.json"));
    fs::write(
        &metadata_path,
        serde_json::to_vec_pretty(&metadata).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;

    send(format!("Checking Minecraft {version_id} cache…"));
    let client_jar = version_dir.join(format!("{version_id}.jar"));
    let client_download = &metadata["downloads"]["client"];
    let mut downloaded_files = download_verified(
        &client,
        client_download["url"]
            .as_str()
            .ok_or("This Minecraft version has no client download.")?,
        &client_jar,
        client_download["sha1"].as_str(),
    )?;

    let libraries_dir = game_dir.join("libraries");
    let natives_dir = version_dir.join("natives");
    fs::create_dir_all(&natives_dir).map_err(|error| error.to_string())?;
    let os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "x86_64") {
        "64"
    } else {
        "32"
    };
    let mut classpath = Vec::new();
    for library in metadata["libraries"].as_array().into_iter().flatten() {
        if !library_allowed(library, os) {
            continue;
        }
        if let Some(artifact) = library["downloads"]["artifact"].as_object() {
            let relative = artifact["path"]
                .as_str()
                .ok_or("A Minecraft library has no artifact path.")?;
            let path = safe_child(&libraries_dir, relative)?;
            downloaded_files |= download_verified(
                &client,
                artifact["url"]
                    .as_str()
                    .ok_or("A Minecraft library has no download URL.")?,
                &path,
                artifact["sha1"].as_str(),
            )?;
            if is_native_library(library) {
                extract_natives(&path, &natives_dir)?;
            } else {
                classpath.push(path);
            }
        }
        if let Some(native_key) = library["natives"][os].as_str() {
            let native_key = native_key.replace("${arch}", arch);
            if let Some(native) = library["downloads"]["classifiers"][&native_key].as_object() {
                let relative = native["path"]
                    .as_str()
                    .ok_or("A Minecraft native library has no path.")?;
                let path = safe_child(&libraries_dir, relative)?;
                downloaded_files |= download_verified(
                    &client,
                    native["url"]
                        .as_str()
                        .ok_or("A Minecraft native library has no URL.")?,
                    &path,
                    native["sha1"].as_str(),
                )?;
                extract_natives(&path, &natives_dir)?;
            }
        }
        if let Some(profile) = &fabric_profile {
            for library in profile["libraries"].as_array().into_iter().flatten() {
                if !library_allowed(library, os) {
                    continue;
                }
                let coordinate = library["name"]
                    .as_str()
                    .ok_or("Fabric returned a library without a Maven coordinate.")?;
                let path = fabric_library_path(coordinate)?;
                let relative = path
                    .strip_prefix(game_dir.join("libraries"))
                    .map_err(|error| error.to_string())?;
                let url = format!(
                    "{}/{}",
                    library["url"]
                        .as_str()
                        .ok_or("Fabric returned a library without a Maven repository.")?
                        .trim_end_matches('/'),
                    relative.to_string_lossy().replace('\\', "/")
                );
                downloaded_files |=
                    download_verified(&client, &url, &path, library["sha1"].as_str())?;
                classpath.push(path);
            }
        }
    }

    if downloaded_files {
        send("Downloaded required Minecraft files.".into());
    }
    send("Checking required Minecraft asset cache…".into());
    let assets_id = metadata["assetIndex"]["id"]
        .as_str()
        .ok_or("Mojang's version metadata has no asset index.")?;
    let asset_index = &metadata["assetIndex"];
    let asset_index_path = game_dir
        .join("assets")
        .join("indexes")
        .join(format!("{assets_id}.json"));
    download_verified(
        &client,
        asset_index["url"]
            .as_str()
            .ok_or("Mojang's asset index has no download URL.")?,
        &asset_index_path,
        asset_index["sha1"].as_str(),
    )?;
    let index: serde_json::Value =
        serde_json::from_slice(&fs::read(&asset_index_path).map_err(|error| error.to_string())?)
            .map_err(|error| format!("Invalid Minecraft asset index: {error}"))?;
    let mut seen_assets = HashSet::new();
    let assets = index["objects"]
        .as_object()
        .ok_or("Mojang's asset index contains no asset objects.")?
        .values()
        .filter_map(|asset| {
            let hash = asset["hash"].as_str()?;
            seen_assets.insert(hash.to_owned()).then(|| hash.to_owned())
        })
        .collect::<Vec<_>>();
    drop(index);
    download_assets(&game_dir, &assets, events)?;
    drop(assets);

    let classpath = classpath
        .iter()
        .chain(std::iter::once(&client_jar))
        .map(|path| path.to_string_lossy())
        .collect::<Vec<_>>()
        .join(if cfg!(target_os = "windows") {
            ";"
        } else {
            ":"
        });
    let game_dir_string = game_dir.to_string_lossy().into_owned();
    let assets_root = game_dir.join("assets").to_string_lossy().into_owned();
    let natives_directory = natives_dir.to_string_lossy().into_owned();
    let lwjgl_native_path = lwjgl_native_directory(&natives_dir, os)
        .to_string_lossy()
        .into_owned();
    let (player_name, player_uuid, access_token, client_id, xuid, user_type) =
        if let Some(account) = &account {
            (
                account.username.as_str(),
                account.uuid.clone(),
                account.access_token.as_str(),
                account.client_id.as_str(),
                account.xuid.as_str(),
                "msa",
            )
        } else {
            (
                offline_username.as_str(),
                offline_uuid(&offline_username),
                "0",
                "",
                "",
                "legacy",
            )
        };
    let replacements = [
        ("${auth_player_name}", player_name),
        (
            "${version_name}",
            fabric_profile
                .as_ref()
                .and_then(|profile| profile["id"].as_str())
                .unwrap_or(version_id),
        ),
        ("${game_directory}", game_dir_string.as_str()),
        ("${assets_root}", assets_root.as_str()),
        ("${assets_index_name}", assets_id),
        ("${auth_uuid}", player_uuid.as_str()),
        ("${auth_access_token}", access_token),
        ("${clientid}", client_id),
        ("${auth_xuid}", xuid),
        ("${user_type}", user_type),
        ("${auth_session}", access_token),
        ("${user_properties}", "{}"),
        ("${auth_player_properties}", "{}"),
        (
            "${version_type}",
            metadata["type"].as_str().unwrap_or("release"),
        ),
        ("${natives_directory}", natives_directory.as_str()),
        ("${launcher_name}", "MApple Launcher"),
        ("${launcher_version}", env!("CARGO_PKG_VERSION")),
        ("${classpath}", classpath.as_str()),
        (
            "${classpath_separator}",
            if cfg!(target_os = "windows") {
                ";"
            } else {
                ":"
            },
        ),
        ("${resolution_width}", "854"),
        ("${resolution_height}", "480"),
    ];
    let mut java_args = vec![
        "-Xms256M".to_owned(),
        format!("-Xmx{memory_mb}M"),
        format!("-Djava.library.path={}", natives_dir.display()),
        "-cp".into(),
        classpath.clone(),
    ];
    if let Some(args) = metadata["arguments"]["jvm"].as_array() {
        java_args.extend(expand_arguments(args, os, &replacements));
    }
    if let Some(args) = fabric_profile
        .as_ref()
        .and_then(|profile| profile["arguments"]["jvm"].as_array())
    {
        java_args.extend(expand_arguments(args, os, &replacements));
    }
    let library_path_separator = if cfg!(target_os = "windows") {
        ";"
    } else {
        ":"
    };
    java_args.push(format!(
        "-Djava.library.path={}{library_path_separator}{natives_directory}{library_path_separator}{lwjgl_native_path}",
        natives_dir.join("java").display()
    ));
    java_args.push(format!("-Dorg.lwjgl.librarypath={lwjgl_native_path}"));
    let mut game_args = Vec::new();
    if let Some(args) = metadata["arguments"]["game"].as_array() {
        game_args.extend(expand_arguments(args, os, &replacements));
    } else if let Some(args) = metadata["minecraftArguments"].as_str() {
        game_args.extend(
            args.split_whitespace()
                .map(|arg| replace_arguments(arg.to_owned(), &replacements)),
        );
    } else {
        return Err("This Minecraft version has no supported launch arguments.".into());
    }
    if let Some(args) = fabric_profile
        .as_ref()
        .and_then(|profile| profile["arguments"]["game"].as_array())
    {
        game_args.extend(expand_arguments(args, os, &replacements));
    }
    let main_class = fabric_profile
        .as_ref()
        .and_then(|profile| profile["mainClass"].as_str())
        .or_else(|| metadata["mainClass"].as_str())
        .ok_or("Mojang's version metadata has no main class.")?;
    java_args.push(main_class.to_owned());
    java_args.extend(game_args);
    let required_java = metadata["javaVersion"]["majorVersion"]
        .as_u64()
        .unwrap_or(8);
    drop(metadata);
    drop(classpath);
    drop(client);
    drop(account);
    let java = if java_path.trim().is_empty() {
        "java"
    } else {
        java_path.trim()
    };
    let java_output = Command::new(java)
        .arg("-version")
        .output()
        .map_err(|error| format!("Java was not found ({java}): {error}. Install Java {required_java} or set its path in Settings."))?;
    let java_text = format!(
        "{}{}",
        String::from_utf8_lossy(&java_output.stdout),
        String::from_utf8_lossy(&java_output.stderr)
    );
    let installed_java = java_major_version(&java_text)
        .ok_or_else(|| format!("Could not read the Java version from {java_text}"))?;
    if installed_java < required_java {
        return Err(format!(
            "Minecraft {version_id} needs Java {required_java} or newer; Java {installed_java} was found."
        ));
    }
    send(format!("Starting Minecraft {version_id}…"));
    let child = Command::new(java)
        .args(java_args)
        .current_dir(&game_dir)
        .spawn()
        .map_err(|error| format!("Could not start Java ({java}): {error}"))?;
    Ok(child)
}

fn game_exit_message(game_dir: Result<PathBuf, String>, exit: ExitStatus) -> String {
    if exit.success() {
        "Minecraft closed normally.".into()
    } else {
        let game_dir = match game_dir {
            Ok(path) => path,
            Err(error) => {
                return format!(
                    "Minecraft closed with exit code {}. Could not locate its game folder: {error}",
                    exit.code()
                        .map_or_else(|| "unknown".into(), |code| code.to_string())
                );
            }
        };
        let log = game_dir.join("logs/latest.log");
        let details = fs::read_to_string(&log)
            .ok()
            .and_then(|contents| {
                contents
                    .lines()
                    .filter(|line| {
                        let line = line.to_ascii_lowercase();
                        ["error", "exception", "failed", "fatal", "unsatisfiedlink"]
                            .iter()
                            .any(|needle| line.contains(needle))
                    })
                    .rev()
                    .take(3)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .map(str::to_owned)
                    .reduce(|summary, line| format!("{summary} | {line}"))
            })
            .unwrap_or_else(|| format!("See {}", log.display()));
        format!(
            "Minecraft closed with exit code {}. {details}",
            exit.code()
                .map_or_else(|| "unknown".into(), |code| code.to_string())
        )
    }
}

fn java_major_version(output: &str) -> Option<u64> {
    let quoted = output.split('"').nth(1)?;
    let version = quoted.strip_prefix("1.").unwrap_or(quoted);
    version.split(['.', '-', '+']).next()?.parse().ok()
}

fn valid_offline_username(username: &str) -> bool {
    (3..=16).contains(&username.len())
        && username
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn detected_ram_mb() -> u64 {
    let mut system = System::new();
    system.refresh_memory();
    system.total_memory() / 1024 / 1024
}

fn maximum_memory_mb(total_ram_mb: u64) -> u16 {
    total_ram_mb.saturating_sub(2048).clamp(512, 16_384) as u16
}

fn recommended_memory_mb_for(total_ram_mb: u64) -> u16 {
    (total_ram_mb / 2).clamp(512, u64::from(maximum_memory_mb(total_ram_mb))) as u16
}

fn application_data_directory() -> Option<PathBuf> {
    ProjectDirs::from("com", "MApple", "MApple Launcher").map(|dirs| dirs.data_dir().to_path_buf())
}

fn minecraft_data_directory() -> Option<PathBuf> {
    application_data_directory().map(|path| path.join("game"))
}

fn lwjgl_native_directory(natives_dir: &std::path::Path, os: &str) -> PathBuf {
    let platform = if os == "osx" { "macos" } else { os };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    natives_dir.join(platform).join(arch).join("org/lwjgl")
}

fn offline_uuid(username: &str) -> String {
    let mut bytes: [u8; 16] = Md5::digest(format!("OfflinePlayer:{username}")).into();
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

fn fetch_json(client: &reqwest::blocking::Client, url: &str) -> Result<serde_json::Value, String> {
    client
        .get(url)
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Could not download metadata: {error}"))
}

fn safe_child(root: &std::path::Path, relative: &str) -> Result<PathBuf, String> {
    let path = std::path::Path::new(relative);
    if path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Err("Minecraft metadata contains an unsafe file path.".into());
    }
    Ok(root.join(path))
}

fn download_verified(
    client: &reqwest::blocking::Client,
    url: &str,
    path: &std::path::Path,
    expected_sha1: Option<&str>,
) -> Result<bool, String> {
    if let Some(expected) = expected_sha1
        && path.is_file()
        && sha1_file(path)? == expected
    {
        return Ok(false);
    }
    let checksum_path = path.with_extension("mapple-sha1");
    if expected_sha1.is_none() && cache_unverified_file(path, &checksum_path)? {
        return Ok(false);
    }
    if path.is_file() {
        fs::remove_file(path).map_err(|error| error.to_string())?;
    }
    if checksum_path.is_file() {
        fs::remove_file(&checksum_path).map_err(|error| error.to_string())?;
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let temporary = path.with_extension("mapple-download");
    let mut response = client
        .get(url)
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| format!("Download failed: {error}"))?;
    let mut output = fs::File::create(&temporary).map_err(|error| error.to_string())?;
    let mut hasher = Sha1::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let read = response
            .read(&mut buffer)
            .map_err(|error| format!("Could not read download: {error}"))?;
        if read == 0 {
            break;
        }
        output
            .write_all(&buffer[..read])
            .map_err(|error| error.to_string())?;
        hasher.update(&buffer[..read]);
    }
    output.flush().map_err(|error| error.to_string())?;
    let actual_sha1 = format!("{:x}", hasher.finalize());
    if expected_sha1.is_some_and(|expected| actual_sha1 != expected) {
        let _ = fs::remove_file(&temporary);
        return Err("A downloaded Minecraft file failed its SHA-1 checksum.".into());
    }
    fs::rename(&temporary, path).map_err(|error| error.to_string())?;
    if expected_sha1.is_none() {
        fs::write(checksum_path, actual_sha1).map_err(|error| error.to_string())?;
    }
    Ok(true)
}

fn cache_unverified_file(
    path: &std::path::Path,
    checksum_path: &std::path::Path,
) -> Result<bool, String> {
    if !path.is_file() || fs::metadata(path).map_err(|error| error.to_string())?.len() == 0 {
        return Ok(false);
    }
    let actual = sha1_file(path)?;
    match fs::read_to_string(checksum_path) {
        Ok(checksum) => Ok(checksum.trim() == actual),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::write(checksum_path, actual).map_err(|error| error.to_string())?;
            Ok(true)
        }
        Err(error) => Err(error.to_string()),
    }
}

fn sha1_file(path: &std::path::Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut hasher = Sha1::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn library_allowed(library: &serde_json::Value, os: &str) -> bool {
    let name = library["name"].as_str().unwrap_or_default();
    let arch = std::env::consts::ARCH;
    if (name.contains("aarch_64") || name.contains("arm64")) && arch != "aarch64"
        || name.contains("x86_64") && arch != "x86_64"
        || name.contains("linux-x86") && !name.contains("linux-x86_64") && arch != "x86"
    {
        return false;
    }
    let Some(rules) = library["rules"].as_array() else {
        return true;
    };
    let mut allowed = false;
    for rule in rules {
        let platform = rule["os"]["name"].as_str();
        let features_match = rule["features"]
            .as_object()
            .is_none_or(|features| features.values().all(|enabled| enabled == false));
        if platform.is_none_or(|platform| platform == os) && features_match {
            allowed = rule["action"] == "allow";
        }
    }
    allowed
}

fn is_native_library(library: &serde_json::Value) -> bool {
    let name = library["name"].as_str().unwrap_or_default();
    name.contains(":natives-")
        || name.contains(":linux-")
        || name.contains(":osx-")
        || name.contains(":windows-")
}

fn expand_arguments(
    args: &[serde_json::Value],
    os: &str,
    replacements: &[(&str, &str)],
) -> Vec<String> {
    let mut result = Vec::new();
    for argument in args {
        let values = if argument.is_string() {
            Some(vec![argument.as_str().unwrap_or_default().to_owned()])
        } else if library_allowed(argument, os) {
            argument["value"]
                .as_str()
                .map(|value| vec![value.to_owned()])
                .or_else(|| {
                    argument["value"].as_array().map(|values| {
                        values
                            .iter()
                            .filter_map(|value| value.as_str().map(str::to_owned))
                            .collect()
                    })
                })
        } else {
            None
        };
        if let Some(values) = values {
            result.extend(
                values
                    .into_iter()
                    .map(|value| replace_arguments(value, replacements)),
            );
        }
    }
    result
}

fn replace_arguments(mut value: String, replacements: &[(&str, &str)]) -> String {
    for (key, replacement) in replacements {
        value = value.replace(key, replacement);
    }
    value
}

fn extract_natives(path: &std::path::Path, destination: &std::path::Path) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| format!("Invalid Minecraft native archive: {error}"))?;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(|error| error.to_string())?;
        let Some(name) = file.enclosed_name() else {
            continue;
        };
        if name.starts_with("META-INF") || file.is_dir() {
            continue;
        }
        let output = destination.join(name);
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let mut target = fs::File::create(output).map_err(|error| error.to_string())?;
        std::io::copy(&mut file, &mut target).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn download_assets(
    game_dir: &std::path::Path,
    assets: &[String],
    events: &Sender<LaunchEvent>,
) -> Result<(), String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("MAppleLauncher/0.1.0")
        .build()
        .map_err(|error| error.to_string())?;
    let queue = Arc::new(Mutex::new(assets.to_vec()));
    let downloaded = Arc::new(AtomicUsize::new(0));
    let failure = Arc::new(Mutex::new(None::<String>));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            let queue = Arc::clone(&queue);
            let downloaded = Arc::clone(&downloaded);
            let failure = Arc::clone(&failure);
            let client = client.clone();
            let game_dir = game_dir.to_owned();
            let events = events.clone();
            scope.spawn(move || {
                loop {
                    if failure
                        .lock()
                        .map(|failure| failure.is_some())
                        .unwrap_or(true)
                    {
                        break;
                    }
                    let asset = queue.lock().ok().and_then(|mut queue| queue.pop());
                    let Some(hash) = asset else {
                        break;
                    };
                    if hash.len() != 40 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                        if let Ok(mut failure) = failure.lock() {
                            *failure =
                                Some("Mojang's asset index contains an invalid hash.".into());
                        }
                        break;
                    }
                    let path = game_dir.join("assets/objects").join(&hash[..2]).join(&hash);
                    let url = format!(
                        "https://resources.download.minecraft.net/{}/{}",
                        &hash[..2],
                        hash
                    );
                    match download_verified(&client, &url, &path, Some(&hash)) {
                        Ok(true) => {
                            let count = downloaded.fetch_add(1, Ordering::Relaxed) + 1;
                            if count.is_multiple_of(50) {
                                let _ = events.send(LaunchEvent::Progress(format!(
                                    "Downloaded {count} Minecraft assets…"
                                )));
                            }
                        }
                        Ok(false) => {}
                        Err(error) => {
                            if let Ok(mut failure) = failure.lock() {
                                *failure = Some(error);
                            }
                            break;
                        }
                    }
                }
            });
        }
    });
    failure
        .lock()
        .map_err(|_| "Asset download worker failed.".to_owned())?
        .take()
        .map_or_else(
            || {
                let count = downloaded.load(Ordering::Relaxed);
                if count > 0 {
                    let _ = events.send(LaunchEvent::Progress(format!(
                        "Downloaded {count} Minecraft assets."
                    )));
                }
                Ok(())
            },
            Err,
        )
}

fn microsoft_login(
    client_id: &str,
    events: &Sender<AuthEvent>,
) -> Result<MinecraftAccount, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("MAppleLauncher/0.1.0")
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())?;
    let device: serde_json::Value = client
        .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode")
        .form(&[
            ("client_id", client_id),
            ("scope", "XboxLive.signin offline_access"),
        ])
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Could not start Microsoft device login: {error}"))?;
    let device_code = device["device_code"]
        .as_str()
        .ok_or("Microsoft did not return a device code.")?;
    let user_code = device["user_code"]
        .as_str()
        .ok_or("Microsoft did not return a user code.")?;
    let verification_uri = device["verification_uri"]
        .as_str()
        .unwrap_or("https://microsoft.com/devicelogin");
    let _ = events.send(AuthEvent::DeviceCode {
        user_code: user_code.to_owned(),
        verification_uri: verification_uri.to_owned(),
    });
    let interval = device["interval"].as_u64().unwrap_or(5).max(1);
    let expires_in = device["expires_in"].as_u64().unwrap_or(900);
    let expires_at = Instant::now() + Duration::from_secs(expires_in);
    let microsoft_token = loop {
        if Instant::now() >= expires_at {
            return Err("The Microsoft sign-in code expired. Please try again.".into());
        }
        thread::sleep(Duration::from_secs(interval));
        let response = client
            .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", client_id),
                ("device_code", device_code),
            ])
            .send()
            .map_err(|error| format!("Microsoft sign-in request failed: {error}"))?;
        let body: serde_json::Value = response
            .json()
            .map_err(|error| format!("Microsoft returned an invalid sign-in response: {error}"))?;
        if let Some(token) = body["access_token"].as_str() {
            break token.to_owned();
        }
        match body["error"].as_str().unwrap_or_default() {
            "authorization_pending" => {}
            "slow_down" => thread::sleep(Duration::from_secs(5)),
            "authorization_declined" => return Err("Microsoft sign-in was declined.".into()),
            "expired_token" => {
                return Err("The Microsoft sign-in code expired. Please try again.".into());
            }
            _ => {
                return Err(body["error_description"]
                    .as_str()
                    .unwrap_or("Microsoft could not complete sign-in.")
                    .to_owned());
            }
        }
    };

    let xbox: serde_json::Value = client
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .json(&serde_json::json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={microsoft_token}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        }))
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Xbox authentication failed: {error}"))?;
    let xbox_token = xbox["Token"]
        .as_str()
        .ok_or("Xbox returned no user token.")?;
    let user_hash = xbox["DisplayClaims"]["xui"][0]["uhs"]
        .as_str()
        .ok_or("Xbox returned no user identifier.")?;
    let xsts: serde_json::Value = client
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .json(&serde_json::json!({
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [xbox_token]
            },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }))
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Xbox security verification failed. Check that the account has an Xbox profile: {error}"))?;
    let xsts_token = xsts["Token"]
        .as_str()
        .ok_or("Xbox security check returned no token.")?;
    let xuid = xsts["DisplayClaims"]["xui"][0]["xid"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let minecraft: serde_json::Value = client
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .json(&serde_json::json!({
            "identityToken": format!("XBL3.0 x={user_hash};{xsts_token}")
        }))
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Minecraft account verification failed: {error}"))?;
    let minecraft_token = minecraft["access_token"]
        .as_str()
        .ok_or("Minecraft did not return an access token.")?;
    let entitlements: serde_json::Value = client
        .get("https://api.minecraftservices.com/entitlements/mcstore")
        .bearer_auth(minecraft_token)
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Could not verify Minecraft ownership: {error}"))?;
    if !entitlements["items"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            matches!(
                item["name"].as_str(),
                Some("product_minecraft" | "game_minecraft")
            )
        })
    }) {
        return Err("This Microsoft account does not own Minecraft Java Edition.".into());
    }
    let profile: serde_json::Value = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(minecraft_token)
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Could not load the Minecraft profile: {error}"))?;
    Ok(MinecraftAccount {
        username: profile["name"]
            .as_str()
            .ok_or("Minecraft profile has no player name.")?
            .to_owned(),
        uuid: profile["id"]
            .as_str()
            .ok_or("Minecraft profile has no player ID.")?
            .to_owned(),
        xuid,
        client_id: client_id.to_owned(),
        access_token: minecraft_token.to_owned(),
    })
}

fn installed_mod_files() -> Result<Vec<String>, String> {
    let path = minecraft_dir()?.join("mods");
    if !path.exists() {
        return Ok(vec![]);
    }
    let entries = fs::read_dir(path)
        .map_err(|error| error.to_string())?
        .map(|entry| entry.map_err(|error| error.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut files = entries
        .into_iter()
        .filter_map(|entry| {
            let path = entry.path();
            (path.is_file() && path.extension().is_some_and(|ext| ext == "jar"))
                .then(|| path.file_name()?.to_str().map(str::to_owned))
                .flatten()
        })
        .collect::<Vec<_>>();
    files.sort_unstable();
    Ok(files)
}

fn install_mod_project(project_id: &str, game_version: &str) -> Result<String, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("MAppleLauncher/0.1.0")
        .build()
        .map_err(|error| error.to_string())?;
    let mods_dir = minecraft_dir()?.join("mods");
    fs::create_dir_all(&mods_dir).map_err(|error| error.to_string())?;
    let game_versions =
        serde_json::to_string(&[game_version]).map_err(|error| error.to_string())?;
    let mut pending = vec![(project_id.to_owned(), None::<String>)];
    let mut visited_projects = HashSet::new();
    let mut visited_versions = HashSet::new();
    let mut installed = Vec::new();

    while let Some((project, version_id)) = pending.pop() {
        let version = if let Some(version_id) = version_id {
            if !visited_versions.insert(version_id.clone()) {
                continue;
            }

            client
                .get(format!("https://api.modrinth.com/v2/version/{version_id}"))
                .send()
                .and_then(|response| response.error_for_status())
                .and_then(|response| response.json::<serde_json::Value>())
                .map_err(|error| error.to_string())?
        } else {
            if !visited_projects.insert(project.clone()) {
                continue;
            }
            let versions = client
                .get(format!(
                    "https://api.modrinth.com/v2/project/{project}/version"
                ))
                .query(&[
                    ("game_versions", game_versions.as_str()),
                    ("loaders", "[\"fabric\"]"),
                ])
                .send()
                .and_then(|response| response.error_for_status())
                .and_then(|response| response.json::<serde_json::Value>())
                .map_err(|error| error.to_string())?;
            versions
                .as_array()
                .and_then(|versions| {
                    versions
                        .iter()
                        .find(|version| version["version_type"] == "release")
                        .or_else(|| versions.first())
                })
                .cloned()
                .ok_or_else(|| {
                    format!("No Fabric version for Minecraft {game_version} was found.")
                })?
        };

        let files = version["files"]
            .as_array()
            .ok_or_else(|| "Modrinth returned a version without files.".to_owned())?;
        let file = files
            .iter()
            .find(|file| file["primary"] == true)
            .or_else(|| files.first())
            .ok_or_else(|| "The selected mod version contains no files.".to_owned())?;
        let filename = file["filename"]
            .as_str()
            .ok_or_else(|| "The mod download has no filename.".to_owned())?;
        if std::path::Path::new(filename)
            .file_name()
            .and_then(|name| name.to_str())
            != Some(filename)
        {
            return Err("The mod download has an unsafe filename.".into());
        }
        let expected_hash = file["hashes"]["sha512"]
            .as_str()
            .ok_or_else(|| "The mod download has no SHA-512 checksum.".to_owned())?;
        let mod_path = mods_dir.join(filename);
        let cached = fs::read(&mod_path).ok().is_some_and(|bytes| {
            Sha512::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
                == expected_hash
        });
        if !cached {
            let bytes = client
                .get(
                    file["url"]
                        .as_str()
                        .ok_or("Mod file has no download URL.")?,
                )
                .send()
                .and_then(|response| response.error_for_status())
                .and_then(|response| response.bytes())
                .map_err(|error| error.to_string())?;
            let actual_hash = Sha512::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            if actual_hash != expected_hash {
                return Err(format!("{filename} failed its SHA-512 checksum."));
            }
            fs::write(mod_path, bytes).map_err(|error| error.to_string())?;
        }
        installed.push(filename.to_owned());

        for dependency in version["dependencies"].as_array().into_iter().flatten() {
            if dependency["dependency_type"] == "required" {
                let version_id = dependency["version_id"].as_str().map(str::to_owned);
                let project_id = dependency["project_id"].as_str().map(str::to_owned);
                if let Some(project_id) = project_id {
                    pending.push((project_id, version_id));
                } else if let Some(version_id) = version_id {
                    pending.push((String::new(), Some(version_id)));
                } else {
                    return Err("A required mod dependency has no project or version ID.".into());
                }
            }
        }
    }

    Ok(format!(
        "Installed {} mod file(s), including required dependencies.",
        installed.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_version_parser_supports_old_and_current_formats() {
        assert_eq!(java_major_version("java version \"1.8.0_402\""), Some(8));
        assert_eq!(java_major_version("openjdk version \"25.0.1\""), Some(25));
        assert_eq!(java_major_version("java version unavailable"), None);
    }

    #[test]
    fn offline_profiles_use_valid_names_and_standard_offline_uuids() {
        assert!(valid_offline_username("Steve_123"));
        assert!(!valid_offline_username("ab"));
        assert!(!valid_offline_username("name with spaces"));
        assert_eq!(
            offline_uuid("Steve"),
            "5627dd98-e6be-3c21-b8a8-e92344183641"
        );
    }

    #[test]
    fn vanilla_launch_rules_respect_os_and_features() {
        let windows_only = serde_json::json!({
            "rules": [
                {"action": "allow", "os": {"name": "windows"}}
            ]
        });
        assert!(library_allowed(&windows_only, "windows"));
        assert!(!library_allowed(&windows_only, "linux"));

        let demo_only = serde_json::json!({
            "rules": [
                {"action": "allow", "features": {"is_demo_user": true}}
            ]
        });
        assert!(!library_allowed(&demo_only, "linux"));
    }

    #[test]
    fn libraries_identify_native_archives() {
        let lwjgl = serde_json::json!({"name": "org.lwjgl:lwjgl-freetype:3:natives-linux"});
        let netty =
            serde_json::json!({"name": "io.netty:netty-transport-native-epoll:4:linux-x86_64"});
        assert!(is_native_library(&lwjgl));
        assert!(is_native_library(&netty));
    }

    #[test]
    fn native_libraries_extract_to_the_java_search_directory() {
        let root = std::env::temp_dir().join(format!(
            "mapple-native-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let archive_path = root.join("native.zip");
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        archive
            .start_file("liblwjgl.so", zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"test native").unwrap();
        fs::write(&archive_path, archive.finish().unwrap().into_inner()).unwrap();

        extract_natives(&archive_path, &root).unwrap();
        assert_eq!(fs::read(root.join("liblwjgl.so")).unwrap(), b"test native");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn game_files_use_mapple_data_directory() {
        let path = minecraft_data_directory().unwrap();
        assert!(path.ends_with("game"));
        assert!(!path.ends_with(".minecraft"));
    }

    #[test]
    fn memory_recommendation_scales_with_detected_ram_and_reserves_system_memory() {
        assert_eq!(recommended_memory_mb_for(4096), 2048);
        assert_eq!(maximum_memory_mb(4096), 2048);
        assert_eq!(recommended_memory_mb_for(8192), 4096);
        assert_eq!(maximum_memory_mb(8192), 6144);
        assert_eq!(recommended_memory_mb_for(2048), 512);
    }

    #[test]
    fn lwjgl_search_path_matches_native_archive_layout() {
        let path = lwjgl_native_directory(std::path::Path::new("/game/natives"), "linux");
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else if cfg!(target_arch = "x86") {
            "x86"
        } else {
            "x64"
        };
        assert_eq!(
            path,
            PathBuf::from(format!("/game/natives/linux/{arch}/org/lwjgl"))
        );
    }

    #[test]
    fn launch_arguments_expand_placeholders_without_splitting_values() {
        let args = vec![
            serde_json::json!("--username"),
            serde_json::json!("${auth_player_name}"),
        ];
        let expanded = expand_arguments(&args, "linux", &[("${auth_player_name}", "Maple Player")]);
        assert_eq!(expanded, ["--username", "Maple Player"]);
    }

    #[test]
    fn minecraft_paths_reject_parent_traversal() {
        assert!(safe_child(std::path::Path::new("/game"), "../outside.jar").is_err());
        assert_eq!(
            safe_child(std::path::Path::new("/game"), "org/example/lib.jar").unwrap(),
            PathBuf::from("/game/org/example/lib.jar")
        );
    }

    #[test]
    fn fabric_maven_coordinates_map_to_safe_library_paths() {
        let path = fabric_library_path("org.ow2.asm:asm:9.10.1").unwrap();
        assert!(path.ends_with("libraries/org/ow2/asm/asm/9.10.1/asm-9.10.1.jar"));
        assert!(fabric_library_path("org.example:../bad:1").is_err());
    }

    #[test]
    fn unchecksummed_fabric_files_are_reused_and_local_changes_are_detected() {
        let root = std::env::temp_dir().join(format!(
            "mapple-cache-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("fabric-loader.jar");
        let checksum = root.join("fabric-loader.mapple-sha1");
        fs::write(&file, b"cached artifact").unwrap();

        assert!(cache_unverified_file(&file, &checksum).unwrap());
        assert!(cache_unverified_file(&file, &checksum).unwrap());
        fs::write(&file, b"changed artifact").unwrap();
        assert!(!cache_unverified_file(&file, &checksum).unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rimskin_selection_points_at_the_copied_skin_and_autodetects_model() {
        let selection =
            rimskin_selection("Player", std::path::Path::new("/game/Player.png"), b"skin");
        assert_eq!(selection["name"], "Player");
        assert_eq!(selection["file"], "/game/Player.png");
        assert_eq!(selection["modelMode"], "AUTO");
        assert_eq!(selection["hash"].as_str().unwrap().len(), 64);
    }

    #[test]
    fn existing_settings_default_to_the_classic_skin_model() {
        let settings: Settings = serde_json::from_str(r#"{"version":"1.21.11"}"#).unwrap();
        assert_eq!(settings.skin_variant, "classic");
        assert!(matches!(settings.launch_mode, LaunchMode::Vanilla));
    }

    #[test]
    fn app_icon_is_a_complete_rgba_image() {
        let icon = window_icon();
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
        assert!(
            icon.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] != 0)
        );
    }
}
