use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    process::Command,
    sync::mpsc::{self, Receiver},
    thread,
};

use directories::ProjectDirs;
use eframe::egui::{self, Align, Color32, Layout, RichText, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};

const ACCENT: Color32 = Color32::from_rgb(116, 128, 255);

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([860.0, 620.0])
            .with_title("MApple Launcher"),
        ..Default::default()
    };
    eframe::run_native(
        "MApple Launcher",
        options,
        Box::new(|cc| Ok(Box::new(Launcher::new(cc)))),
    )
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Theme {
    #[default]
    Dark,
    Light,
    System,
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
    memory_gb: u8,
    java_path: String,
    profiles: Vec<String>,
    active_profile: usize,
    servers: Vec<Server>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            version: "latest release".into(),
            memory_gb: 2,
            java_path: String::new(),
            profiles: vec!["Local profile".into()],
            active_profile: 0,
            servers: vec![],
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

struct Launcher {
    settings: Settings,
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
    editing_server: Option<usize>,
    system_dark: bool,
}

impl Launcher {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let config_path = ProjectDirs::from("com", "MApple", "MApple Launcher")
            .map(|dirs| dirs.config_dir().join("settings.json"))
            .unwrap_or_else(|| PathBuf::from("mapple-settings.json"));
        let settings = fs::read(&config_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let system_dark = cc.egui_ctx.input(|input| {
            input.raw.system_theme.unwrap_or(egui::Theme::Dark) == egui::Theme::Dark
        });
        let mut this = Self {
            settings,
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
            editing_server: None,
            system_dark,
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

    fn check_background(&mut self, ctx: &egui::Context) {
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
        if self.version_rx.is_some() || self.mod_rx.is_some() || self.install_rx.is_some() {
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

    fn render_home(&mut self, ui: &mut egui::Ui) {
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
                    ui.label(RichText::new("READY FOR ANOTHER WORLD?").size(11.0).strong().color(ACCENT));
                    ui.add_space(10.0);
                    ui.label(RichText::new(&self.settings.version).size(28.0).strong());
                    ui.label(format!("Playing as {}", self.profile()));
                    ui.add_space(20.0);
                    if ui.add_sized([168.0, 48.0], egui::Button::new(RichText::new("▶   Play").size(17.0).strong()).fill(ACCENT).corner_radius(13)).clicked() {
                        self.status = "Game launching is not implemented yet. MApple will not bypass Minecraft ownership or authentication.".into();
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("M").size(116.0).strong().color(ACCENT));
                });
            });
        });
        ui.add_space(14.0);
        ui.columns(2, |cols| {
            Self::card(&mut cols[0], |ui| {
                ui.label(RichText::new("QUICK ACCESS").strong());
                ui.add_space(10.0);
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
            });
            Self::card(&mut cols[1], |ui| {
                ui.label(RichText::new("RECENTLY PLAYED").strong());
                ui.add_space(12.0);
                ui.label(
                    RichText::new("Your next adventure starts here.")
                        .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(5.0);
                ui.label("Recently played profiles will show up here.");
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
            ui.label(RichText::new("Fabric Loader").strong());
            ui.label("Fabric installation and loader version selection are not available yet.");
            ui.add_space(12.0);
            ui.label(RichText::new("Install status").strong());
            ui.label("Versions are read from Mojang's official version manifest. Game files are not downloaded by this preview.");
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
        let profiles = self.settings.profiles.clone();
        Self::heading(ui, "Accounts", "Your profiles stay on this device.");
        Self::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("LOCAL PROFILE").strong().color(ACCENT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label("Testing only");
                });
            });
            ui.add_space(5.0);
            ui.label("Local profiles are saved for future single-player testing. Game launching is not implemented yet, and these profiles cannot authenticate to official online multiplayer or verify ownership.");
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [ui.available_width() - 90.0, 36.0],
                    egui::TextEdit::singleline(&mut self.profile_name).hint_text("Profile name"),
                );
                if ui.button("Add profile").clicked() {
                    let name = self.profile_name.trim();
                    if name.is_empty() {
                        self.status = "Enter a profile name.".into();
                    } else {
                        self.settings.profiles.push(name.to_owned());
                        self.settings.active_profile = self.settings.profiles.len() - 1;
                        self.profile_name.clear();
                        self.save();
                    }
                }
            });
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
        });
        ui.add_space(12.0);
        Self::card(ui, |ui| {
            ui.label(RichText::new("MICROSOFT ACCOUNT").strong());
            ui.add_space(5.0);
            ui.label("Microsoft sign-in is not configured in this build. No passwords or tokens are requested or stored.");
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
            ui.label("Allocate memory to Minecraft (GB). 2 GB is a sensible starting point for low-memory computers.");
            ui.add(egui::Slider::new(&mut self.settings.memory_gb, 1..=16).suffix(" GB"));
            if ui.button("Save memory setting").clicked() {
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
            ui.label("Use Java 21 for current Minecraft releases. The launcher does not install Java automatically yet.");
        });
    }

    fn profile(&self) -> &str {
        self.settings
            .profiles
            .get(self.settings.active_profile)
            .map(String::as_str)
            .unwrap_or("Local profile")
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
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(12.0);
                    self.render_page(ui, ctx);
                });
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&self.status)
                        .size(11.0)
                        .color(ui.visuals().weak_text_color()),
                );
            });
        });
    }
}

fn minecraft_dir() -> Result<PathBuf, String> {
    let path = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .ok_or_else(|| "Could not locate the Windows application data folder.".to_owned())?
            .join(".minecraft")
    } else if cfg!(target_os = "macos") {
        directories::BaseDirs::new()
            .ok_or_else(|| "Could not locate the home folder.".to_owned())?
            .home_dir()
            .join("Library/Application Support/minecraft")
    } else {
        directories::BaseDirs::new()
            .ok_or_else(|| "Could not locate the home folder.".to_owned())?
            .home_dir()
            .join(".minecraft")
    };
    Ok(path)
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
                .and_then(|versions| versions.first())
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
        fs::write(mods_dir.join(filename), bytes).map_err(|error| error.to_string())?;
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
