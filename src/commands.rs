use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

use directories::ProjectDirs;
use image::GenericImageView;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

const NETWORK_RETRIES: usize = 3;

use crate::{
    auth::microsoft_login,
    game::{game_start_failure_message, launch_minecraft_in_directory, minecraft_dir},
    models::{AuthEvent, LaunchEvent, LaunchMode, MinecraftAccount, Settings, Theme},
    modrinth::{
        InstalledMod, InstalledModpack, ModrinthProject, delete_mod, install_mod_project,
        install_modpack, installed_modpacks, installed_mods, modpack_instance, search_modrinth,
        set_mod_enabled,
    },
    settings::{detected_ram_mb, maximum_memory_mb, valid_offline_username},
    skins::{fetch_official_skin, offline_skin_path, upload_minecraft_skin},
};

#[derive(Clone, Default)]
pub(crate) struct AuthState {
    account: Arc<Mutex<Option<MinecraftAccount>>>,
}

#[derive(Serialize)]
pub(crate) struct LauncherState {
    username: String,
    version: String,
    launch_mode: &'static str,
    memory_mb: u16,
    recommended_memory_mb: u16,
    total_ram_mb: u64,
    maximum_memory_mb: u16,
    theme: &'static str,
    java_path: String,
    client_id: String,
    authenticated: bool,
    skin_variant: String,
    game_directory: String,
    settings_directory: String,
}

#[derive(Serialize)]
pub(crate) struct SkinPreview {
    bytes: Option<Vec<u8>>,
    local: bool,
}

fn settings_path() -> PathBuf {
    ProjectDirs::from("com", "MApple", "MApple Launcher")
        .map(|dirs| dirs.config_dir().join("settings.json"))
        .unwrap_or_else(|| PathBuf::from("mapple-settings.json"))
}

fn read_settings() -> Result<Settings, String> {
    match fs::read(settings_path()) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("Could not parse launcher settings: {error}")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(format!("Could not read launcher settings: {error}")),
    }
}

fn write_settings(settings: &Settings) -> Result<(), String> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(
        path,
        serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())
}

static RELEASE_VERSIONS: OnceLock<Mutex<Option<Vec<String>>>> = OnceLock::new();
static FABRIC_VERSIONS: OnceLock<Mutex<Option<Vec<String>>>> = OnceLock::new();

async fn fetch_json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, String> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|error| error.to_string())?;
    for attempt in 0..NETWORK_RETRIES {
        let response = match client
            .get(url)
            .header(reqwest::header::USER_AGENT, "MAppleLauncher/0.1.1")
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => response,
            Ok(response)
                if attempt + 1 < NETWORK_RETRIES
                    && (response.status().is_server_error()
                        || response.status().as_u16() == 429) =>
            {
                tokio::time::sleep(Duration::from_secs((attempt + 1) as u64)).await;
                continue;
            }
            Ok(response) => {
                return Err(format!("Server {url} returned HTTP {}.", response.status()));
            }
            Err(error)
                if attempt + 1 < NETWORK_RETRIES
                    && (error.is_timeout() || error.is_connect() || error.is_request()) =>
            {
                tokio::time::sleep(Duration::from_secs((attempt + 1) as u64)).await;
                continue;
            }
            Err(error) => {
                return Err(format!(
                    "Could not connect to {url}: {error:#}. Check this computer's proxy, VPN, and system certificates."
                ));
            }
        };
        return response
            .json()
            .await
            .map_err(|error| format!("Could not read the response from {url}: {error:#}"));
    }
    unreachable!()
}

async fn release_versions() -> Result<Vec<String>, String> {
    let cache = RELEASE_VERSIONS.get_or_init(|| Mutex::new(None));
    if let Some(versions) = cache.lock().map_err(|error| error.to_string())?.clone() {
        return Ok(versions);
    }
    let manifest: serde_json::Value =
        fetch_json("https://launchermeta.mojang.com/mc/game/version_manifest_v2.json").await?;
    let versions: Vec<String> = manifest["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|version| version["type"] == "release")
        .filter_map(|version| version["id"].as_str().map(str::to_owned))
        .collect();
    *cache.lock().map_err(|error| error.to_string())? = Some(versions.clone());
    Ok(versions)
}

async fn fabric_versions() -> Result<Vec<String>, String> {
    let cache = FABRIC_VERSIONS.get_or_init(|| Mutex::new(None));
    if let Some(versions) = cache.lock().map_err(|error| error.to_string())?.clone() {
        return Ok(versions);
    }
    let versions: Vec<serde_json::Value> =
        fetch_json("https://meta.fabricmc.net/v2/versions/game").await?;
    let versions = versions
        .into_iter()
        .filter_map(|entry| entry["version"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    *cache.lock().map_err(|error| error.to_string())? = Some(versions.clone());
    Ok(versions)
}

#[tauri::command]
pub(crate) fn get_launcher_state(auth: State<'_, AuthState>) -> Result<LauncherState, String> {
    let settings = read_settings()?;
    let total_ram_mb = detected_ram_mb();
    let account = auth
        .account
        .lock()
        .map_err(|error| error.to_string())?
        .clone();
    let username = account.map_or_else(
        || {
            settings
                .profiles
                .get(settings.active_profile)
                .cloned()
                .unwrap_or_else(|| "Player".into())
        },
        |account| account.username,
    );
    let game_directory = minecraft_dir()?.display().to_string();
    let settings_directory = settings_path()
        .parent()
        .map(|path| path.display().to_string())
        .unwrap_or_default();

    Ok(LauncherState {
        username,
        version: settings.version,
        launch_mode: match settings.launch_mode {
            LaunchMode::Vanilla => "Vanilla",
            LaunchMode::Fabric => "Fabric",
        },
        memory_mb: settings.memory_mb,
        recommended_memory_mb: crate::settings::recommended_memory_mb_for(total_ram_mb),
        total_ram_mb,
        maximum_memory_mb: maximum_memory_mb(total_ram_mb),
        theme: match settings.theme {
            Theme::Dark => "dark",
            Theme::Light => "light",
            Theme::System => "system",
        },
        java_path: settings.java_path,
        client_id: settings.microsoft_client_id,
        authenticated: auth
            .account
            .lock()
            .map_err(|error| error.to_string())?
            .is_some(),
        skin_variant: settings.skin_variant,
        game_directory,
        settings_directory,
    })
}

#[tauri::command]
pub(crate) fn update_launcher_settings(
    memory_mb: u16,
    java_path: String,
    theme: String,
) -> Result<(), String> {
    let mut settings = read_settings()?;
    let maximum = maximum_memory_mb(detected_ram_mb());
    if !(512..=maximum).contains(&memory_mb) {
        return Err(format!(
            "Memory allocation must be between 512 and {maximum} MB."
        ));
    }
    settings.memory_mb = memory_mb;
    settings.java_path = java_path;
    settings.theme = match theme.as_str() {
        "dark" => Theme::Dark,
        "light" => Theme::Light,
        "system" => Theme::System,
        _ => return Err("Theme must be dark, light, or system.".into()),
    };
    write_settings(&settings)
}

#[tauri::command]
pub(crate) async fn get_release_versions() -> Result<Vec<String>, String> {
    release_versions().await
}

#[tauri::command]
pub(crate) async fn get_fabric_versions() -> Result<Vec<String>, String> {
    fabric_versions().await
}

#[tauri::command]
pub(crate) fn get_installed_mods(
    game_version: String,
    launch_mode: String,
) -> Result<Vec<InstalledMod>, String> {
    if !matches!(launch_mode.as_str(), "Vanilla" | "Fabric") {
        return Err("Launch mode must be Vanilla or Fabric.".into());
    }
    installed_mods(&game_version, &launch_mode)
}

#[tauri::command]
pub(crate) fn set_installed_mod_enabled(filename: String, enabled: bool) -> Result<(), String> {
    set_mod_enabled(&filename, enabled)
}

#[tauri::command]
pub(crate) fn delete_installed_mod(filename: String) -> Result<(), String> {
    delete_mod(&filename)
}

#[tauri::command]
pub(crate) fn get_mods_directory() -> Result<String, String> {
    let path = minecraft_dir()?.join("mods");
    fs::create_dir_all(&path).map_err(|error| error.to_string())?;
    Ok(path.display().to_string())
}

#[tauri::command]
pub(crate) fn search_modrinth_projects(
    query: String,
    project_type: String,
    game_version: String,
) -> Result<Vec<ModrinthProject>, String> {
    search_modrinth(&query, &project_type, &game_version)
}

#[tauri::command]
pub(crate) fn install_modrinth_mod(
    project_id: String,
    game_version: String,
) -> Result<String, String> {
    install_mod_project(&project_id, &game_version)
}

#[tauri::command]
pub(crate) fn install_modrinth_modpack(
    project_id: String,
    game_version: String,
    icon_url: Option<String>,
) -> Result<InstalledModpack, String> {
    install_modpack(&project_id, &game_version, icon_url.as_deref())
}

#[tauri::command]
pub(crate) fn get_installed_modpacks() -> Result<Vec<InstalledModpack>, String> {
    installed_modpacks()
}

#[tauri::command]
pub(crate) async fn set_game_version(version: String, launch_mode: String) -> Result<(), String> {
    let mut settings = read_settings()?;
    let releases = release_versions().await?;
    if !releases.iter().any(|release| release == &version) {
        return Err(format!("Minecraft release {version} was not found."));
    }
    let mode = match launch_mode.as_str() {
        "Vanilla" => LaunchMode::Vanilla,
        "Fabric" => {
            if !fabric_versions().await?.contains(&version) {
                return Err(format!(
                    "Fabric does not support Minecraft {version}. Choose a compatible release."
                ));
            }
            LaunchMode::Fabric
        }
        _ => return Err("Launch mode must be Vanilla or Fabric.".into()),
    };
    settings.version = version;
    settings.launch_mode = mode;
    write_settings(&settings)
}

#[tauri::command]
pub(crate) fn set_auth_client_id(client_id: String) -> Result<(), String> {
    let mut settings = read_settings()?;
    settings.microsoft_client_id = client_id.trim().to_owned();
    write_settings(&settings)
}

#[tauri::command]
pub(crate) fn set_offline_profile(username: String) -> Result<(), String> {
    let username = username.trim();
    if !valid_offline_username(username) {
        return Err("Profile names must be 3–16 letters, numbers, or underscores.".into());
    }
    let mut settings = read_settings()?;
    let profile = if let Some(index) = settings.profiles.iter().position(|name| name == username) {
        index
    } else {
        settings.profiles.push(username.to_owned());
        settings.profiles.len() - 1
    };
    settings.active_profile = profile;
    write_settings(&settings)
}

fn active_skin_owner(
    settings: &Settings,
    auth: &State<'_, AuthState>,
) -> Result<(String, Option<MinecraftAccount>), String> {
    let account = auth
        .account
        .lock()
        .map_err(|error| error.to_string())?
        .clone();
    let username = account.as_ref().map_or_else(
        || {
            settings
                .profiles
                .get(settings.active_profile)
                .cloned()
                .unwrap_or_else(|| "Player".into())
        },
        |account| account.username.clone(),
    );
    Ok((username, account))
}

#[tauri::command]
pub(crate) fn get_skin_preview(auth: State<'_, AuthState>) -> Result<SkinPreview, String> {
    let settings = read_settings()?;
    let (username, account) = active_skin_owner(&settings, &auth)?;
    let path = offline_skin_path(&username)?;
    if path.is_file() {
        return Ok(SkinPreview {
            bytes: Some(
                fs::read(path)
                    .map_err(|error| format!("Could not read the selected skin: {error}"))?,
            ),
            local: true,
        });
    }
    let bytes = account
        .map(|account| fetch_official_skin(&account.access_token))
        .transpose()
        .map(Option::flatten)?;
    Ok(SkinPreview {
        bytes,
        local: false,
    })
}

#[tauri::command]
pub(crate) fn import_skin(bytes: Vec<u8>, auth: State<'_, AuthState>) -> Result<(), String> {
    if bytes.len() > 2 * 1024 * 1024
        || image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .map(|image| image.dimensions() != (64, 64))
            .unwrap_or(true)
    {
        return Err("Choose a valid 64 × 64 PNG skin smaller than 2 MB.".into());
    }
    let settings = read_settings()?;
    let (username, _) = active_skin_owner(&settings, &auth)?;
    let path = offline_skin_path(&username)?;
    let parent = path.parent().ok_or("Could not locate the skin folder.")?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    fs::write(path, bytes).map_err(|error| format!("Could not save the selected skin: {error}"))
}

#[tauri::command]
pub(crate) fn remove_skin(auth: State<'_, AuthState>) -> Result<(), String> {
    let settings = read_settings()?;
    let (username, _) = active_skin_owner(&settings, &auth)?;
    let path = offline_skin_path(&username)?;
    if path.exists() {
        fs::remove_file(path)
            .map_err(|error| format!("Could not remove the selected skin: {error}"))?;
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn set_skin_variant(variant: String) -> Result<(), String> {
    if !matches!(variant.as_str(), "classic" | "slim") {
        return Err("Skin model must be classic or slim.".into());
    }
    let mut settings = read_settings()?;
    settings.skin_variant = variant;
    write_settings(&settings)
}

#[tauri::command]
pub(crate) fn upload_selected_skin(
    app: AppHandle,
    auth: State<'_, AuthState>,
) -> Result<(), String> {
    let settings = read_settings()?;
    let (_, account) = active_skin_owner(&settings, &auth)?;
    let account = account.ok_or("Sign in with Microsoft before uploading a skin.")?;
    let path = offline_skin_path(&account.username)?;
    let bytes = fs::read(path).map_err(|_| "Choose a PNG skin before uploading it.".to_owned())?;
    let variant = settings.skin_variant;
    thread::spawn(
        move || match upload_minecraft_skin(&account.access_token, bytes, &variant) {
            Ok(_) => {
                let _ = app.emit(
                    "skin-upload-complete",
                    "Skin uploaded to your Minecraft profile.",
                );
            }
            Err(error) => {
                let _ = app.emit("skin-upload-error", error);
            }
        },
    );
    Ok(())
}

#[tauri::command]
pub(crate) fn start_microsoft_login(
    app: AppHandle,
    auth: State<'_, AuthState>,
) -> Result<(), String> {
    let client_id = read_settings()?.microsoft_client_id;
    if client_id.trim().is_empty() {
        return Err("Add your Microsoft application client ID in Accounts first.".into());
    }
    let account_state = Arc::clone(&auth.account);
    let (sender, receiver) = mpsc::channel();
    let event_app = app.clone();
    thread::spawn(move || {
        for event in receiver {
            if let AuthEvent::DeviceCode {
                user_code,
                verification_uri,
            } = event
            {
                let _ = event_app.emit(
                    "microsoft-device-code",
                    serde_json::json!({ "userCode": user_code, "verificationUri": verification_uri }),
                );
            }
        }
    });
    thread::spawn(move || match microsoft_login(&client_id, &sender) {
        Ok(account) => {
            if let Ok(mut current) = account_state.lock() {
                *current = Some(account.clone());
            }
            let _ = app.emit("microsoft-login-complete", account.username);
        }
        Err(error) => {
            let _ = app.emit("microsoft-login-error", error);
        }
    });
    Ok(())
}

#[tauri::command]
pub(crate) fn sign_out(auth: State<'_, AuthState>) -> Result<(), String> {
    *auth.account.lock().map_err(|error| error.to_string())? = None;
    Ok(())
}

#[tauri::command]
pub(crate) fn launch_game(app: AppHandle, auth: State<'_, AuthState>) -> Result<(), String> {
    let settings = read_settings()?;
    let account = auth
        .account
        .lock()
        .map_err(|error| error.to_string())?
        .clone();
    let username = settings
        .profiles
        .get(settings.active_profile)
        .cloned()
        .unwrap_or_else(|| "Player".into());
    if account.is_none() && !valid_offline_username(&username) {
        return Err("Choose a valid offline profile name in Accounts before playing.".into());
    }
    let version = settings.version;
    let memory_mb = settings.memory_mb;
    let java_path = settings.java_path;
    let use_fabric = matches!(settings.launch_mode, LaunchMode::Fabric);
    start_game(
        app,
        version,
        memory_mb,
        java_path,
        username,
        account,
        use_fabric.then(|| "fabric".to_owned()),
        minecraft_dir()?,
        None,
        true,
    )
}

#[tauri::command]
pub(crate) fn launch_modpack(
    app: AppHandle,
    auth: State<'_, AuthState>,
    project_id: String,
) -> Result<(), String> {
    let (modpack, game_dir) = modpack_instance(&project_id)?;
    let settings = read_settings()?;
    let account = auth
        .account
        .lock()
        .map_err(|error| error.to_string())?
        .clone();
    let username = account.as_ref().map_or_else(
        || {
            settings
                .profiles
                .get(settings.active_profile)
                .cloned()
                .unwrap_or_else(|| "Player".into())
        },
        |account| account.username.clone(),
    );
    if account.is_none() && !valid_offline_username(&username) {
        return Err("Choose a valid offline profile name in Accounts before playing.".into());
    }
    start_game(
        app,
        modpack.game_version,
        settings.memory_mb,
        settings.java_path,
        username,
        account,
        Some(modpack.loader),
        game_dir,
        Some(modpack.loader_version),
        false,
    )
}

fn start_game(
    app: AppHandle,
    version: String,
    memory_mb: u16,
    java_path: String,
    username: String,
    account: Option<MinecraftAccount>,
    loader: Option<String>,
    game_dir: PathBuf,
    loader_version: Option<String>,
    offline_skin: bool,
) -> Result<(), String> {
    thread::spawn(move || {
        let (sender, receiver) = mpsc::channel();
        let progress_app = app.clone();
        thread::spawn(move || {
            for event in receiver {
                if let LaunchEvent::Progress(message) = event {
                    let _ = progress_app.emit("launcher-progress", message);
                }
            }
        });

        match launch_minecraft_in_directory(
            &version,
            memory_mb,
            &java_path,
            username,
            account,
            loader.as_deref(),
            game_dir.clone(),
            loader_version.as_deref(),
            offline_skin,
            &sender,
        ) {
            Ok(mut child) => {
                let _ = app.emit("launcher-progress", "Waiting for Minecraft to initialize…");
                let deadline = Instant::now() + Duration::from_secs(60);
                loop {
                    match child.try_wait() {
                        Ok(Some(exit)) => {
                            drop(sender);
                            let _ = app.emit(
                                "launcher-error",
                                game_start_failure_message(Ok(game_dir), exit),
                            );
                            return;
                        }
                        Ok(None) if Instant::now() >= deadline => break,
                        Ok(None) => thread::sleep(Duration::from_millis(200)),
                        Err(error) => {
                            drop(sender);
                            let _ = app.emit(
                                "launcher-error",
                                format!("Could not monitor Minecraft startup: {error}"),
                            );
                            return;
                        }
                    }
                }
                drop(sender);
                let _ = app.emit("launcher-started", ());
                app.exit(0);
            }
            Err(error) => {
                drop(sender);
                let _ = app.emit("launcher-error", error);
            }
        }
    });
    Ok(())
}
