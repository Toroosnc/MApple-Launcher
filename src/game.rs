use std::{
    collections::HashSet,
    fs,
    io::{Cursor, Read, Write},
    path::PathBuf,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::Sender,
    },
};

use md5::{Digest, Md5};
use sha1::Sha1;

use crate::{
    models::{LaunchEvent, MinecraftAccount},
    settings::minecraft_data_directory,
    skins::offline_skin_path,
    skins::prepare_offline_skin_runtime,
    skins::remove_offline_skin_mods,
};

pub(crate) fn minecraft_dir() -> Result<PathBuf, String> {
    minecraft_data_directory().ok_or_else(|| "Could not locate MApple's data folder.".into())
}

pub(crate) fn fabric_library_path(coordinate: &str) -> Result<PathBuf, String> {
    fabric_library_path_in(&minecraft_dir()?, coordinate)
}

fn fabric_library_path_in(directory: &PathBuf, coordinate: &str) -> Result<PathBuf, String> {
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
    safe_child(directory, &format!("libraries/{relative}"))
}

fn prepare_forge_profile(
    client: &reqwest::blocking::Client,
    java_path: &str,
    version_id: &str,
    forge_version: &str,
    game_dir: &PathBuf,
) -> Result<serde_json::Value, String> {
    let full_version = if forge_version.contains('-') {
        forge_version.to_owned()
    } else {
        format!("{version_id}-{forge_version}")
    };
    let installer = game_dir.join("forge-installer.jar");
    let installer_url = format!(
        "https://maven.minecraftforge.net/net/minecraftforge/forge/{full_version}/forge-{full_version}-installer.jar"
    );
    download_verified(client, &installer_url, &installer, None)?;

    let java = java_candidates(java_path)
        .into_iter()
        .find(|candidate| Command::new(candidate).arg("-version").output().is_ok())
        .ok_or("A Java runtime is required to install Forge.")?;
    let output = Command::new(java)
        .arg("-jar")
        .arg(&installer)
        .arg("--installClient")
        .arg(game_dir)
        .output()
        .map_err(|error| format!("Could not run the Forge installer: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Forge installation failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    let versions = game_dir.join("versions");
    let mut profiles = fs::read_dir(&versions)
        .map_err(|error| format!("Could not read Forge installations: {error}"))?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let id = entry.file_name().to_string_lossy().into_owned();
            if !id.starts_with(&format!("{version_id}-forge-")) {
                return None;
            }
            let path = entry.path().join(format!("{id}.json"));
            fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        })
        .collect::<Vec<serde_json::Value>>();
    profiles.sort_by_key(|profile| profile["id"].as_str().unwrap_or_default().to_owned());
    profiles
        .pop()
        .ok_or_else(|| "Forge installation did not create a launch profile.".to_owned())
}

pub(crate) fn prepare_loader_profile(
    client: &reqwest::blocking::Client,
    loader: &str,
    version_id: &str,
    requested_loader: Option<&str>,
) -> Result<serde_json::Value, String> {
    let loader_version = if let Some(loader_version) = requested_loader {
        loader_version.to_owned()
    } else {
        if loader != "fabric" {
            return Err(format!("A {loader} loader version must be specified."));
        }
        let loaders = fetch_json(
            client,
            &format!("https://meta.fabricmc.net/v2/versions/loader/{version_id}"),
        )?;
        loaders
            .as_array()
            .and_then(|loaders| {
                loaders
                    .iter()
                    .find(|loader| loader["loader"]["stable"] == true)
                    .or_else(|| loaders.first())
            })
            .and_then(|loader| loader["loader"]["version"].as_str())
            .ok_or_else(|| format!("No Fabric loader is available for Minecraft {version_id}."))?
            .to_owned()
    };
    let profile_url = match loader {
        "fabric" => format!(
            "https://meta.fabricmc.net/v2/versions/loader/{version_id}/{loader_version}/profile/json"
        ),
        _ => return Err(format!("Unsupported modpack loader: {loader}.")),
    };
    let profile = fetch_json(client, &profile_url)?;
    let main_class_prefix = match loader {
        "fabric" => "net.fabricmc.loader",
        _ => return Err(format!("Unsupported modpack loader: {loader}.")),
    };
    if !profile["mainClass"]
        .as_str()
        .is_some_and(|main_class| main_class.starts_with(main_class_prefix))
        || !profile["libraries"]
            .as_array()
            .is_some_and(|libraries| !libraries.is_empty())
    {
        return Err(format!(
            "{loader} returned an incomplete launch profile for Minecraft {version_id}."
        ));
    }
    Ok(profile)
}

pub(crate) fn launch_minecraft(
    version_id: &str,
    memory_mb: u16,
    java_path: &str,
    offline_username: String,
    account: Option<MinecraftAccount>,
    use_fabric: bool,
    events: &Sender<LaunchEvent>,
) -> Result<Child, String> {
    launch_minecraft_in_directory(
        version_id,
        memory_mb,
        java_path,
        offline_username,
        account,
        if use_fabric { Some("fabric") } else { None },
        minecraft_dir()?,
        None,
        true,
        events,
    )
}

pub(crate) fn launch_minecraft_in_directory(
    version_id: &str,
    memory_mb: u16,
    java_path: &str,
    offline_username: String,
    account: Option<MinecraftAccount>,
    loader: Option<&str>,
    game_dir: PathBuf,
    loader_version: Option<&str>,
    offline_skin: bool,
    events: &Sender<LaunchEvent>,
) -> Result<Child, String> {
    let use_offline_skin = offline_skin
        && loader == Some("fabric")
        && account.is_none()
        && offline_skin_path(&offline_username).is_ok_and(|path| path.is_file());
    let send = |message: String| {
        let _ = events.send(LaunchEvent::Progress(message));
    };
    let client = reqwest::blocking::Client::builder()
        .user_agent("MAppleLauncher/0.1.1")
        .connect_timeout(std::time::Duration::from_secs(30))
        .timeout(std::time::Duration::from_secs(300))
        .build()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&game_dir).map_err(|error| error.to_string())?;
    let manifest = fetch_json(
        &client,
        "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json",
    )?;
    let version = manifest["versions"]
        .as_array()
        .and_then(|versions| {
            versions.iter().find(|version| {
                if version_id == "latest release" {
                    version["type"] == "release"
                } else {
                    version["id"].as_str() == Some(version_id)
                }
            })
        })
        .ok_or_else(|| {
            format!("Minecraft version {version_id} is no longer in Mojang's manifest.")
        })?;
    let version_id = version["id"]
        .as_str()
        .ok_or("Mojang's version entry has no ID.")?
        .to_owned();
    let version_url = version["url"]
        .as_str()
        .ok_or("Mojang's version entry has no metadata URL.")?;
    let metadata = fetch_json(&client, version_url)?;
    let loader_profile = if let Some(loader) = loader {
        let profile = if loader == "fabric" {
            send("Preparing Fabric Loader…".into());
            prepare_loader_profile(&client, loader, &version_id, loader_version)?
        } else if loader == "forge" {
            send("Preparing Forge Loader…".into());
            prepare_forge_profile(
                &client,
                java_path,
                &version_id,
                loader_version.ok_or("Forge Loader version is missing.")?,
                &game_dir,
            )?
        } else {
            return Err(format!("Unsupported modpack loader: {loader}."));
        };
        if offline_skin && loader == "fabric" {
            remove_offline_skin_mods(&game_dir, &version_id)?;
        }
        if use_offline_skin {
            match prepare_offline_skin_runtime(&version_id, &offline_username, &game_dir) {
                Ok(()) => Some(profile),
                Err(error) => {
                    send(format!(
                        "Offline skin is unavailable for Minecraft {version_id}; launching without skin support. {error}"
                    ));
                    Some(profile)
                }
            }
        } else {
            Some(profile)
        }
    } else {
        None
    };
    drop(manifest);
    let version_dir = game_dir.join("versions").join(&version_id);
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
    let mut seen_classpath = HashSet::new();
    if let Some(profile) = &loader_profile {
        for library in profile["libraries"].as_array().into_iter().flatten() {
            if !library_allowed(library, os) {
                continue;
            }
            let coordinate = library["name"]
                .as_str()
                .ok_or("Loader returned a library without a Maven coordinate.")?;
            let path = fabric_library_path_in(&game_dir, coordinate)?;
            let relative = path
                .strip_prefix(game_dir.join("libraries"))
                .map_err(|error| error.to_string())?;
            let url = format!(
                "{}/{}",
                library["url"]
                    .as_str()
                    .ok_or("Loader returned a library without a Maven repository.")?
                    .trim_end_matches('/'),
                relative.to_string_lossy().replace('\\', "/")
            );
            downloaded_files |= download_verified(&client, &url, &path, library["sha1"].as_str())?;
            if seen_classpath.insert(path.clone()) {
                classpath.push(path);
            }
        }
    }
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
                if seen_classpath.insert(path.clone()) {
                    classpath.push(path);
                }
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
    if let Some(profile) = &loader_profile {
        verify_loader_main_class(profile, loader.unwrap(), &classpath, &game_dir)?;
    }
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
            loader_profile
                .as_ref()
                .and_then(|profile| profile["id"].as_str())
                .unwrap_or(&version_id),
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
    ];
    if let Some(args) = metadata["arguments"]["jvm"].as_array() {
        java_args.extend(expand_arguments(args, os, &replacements));
    }
    if let Some(args) = loader_profile
        .as_ref()
        .and_then(|profile| profile["arguments"]["jvm"].as_array())
    {
        java_args.extend(expand_arguments(args, os, &replacements));
    }
    replace_classpath_argument(&mut java_args, &classpath);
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
    if let Some(args) = loader_profile
        .as_ref()
        .and_then(|profile| profile["arguments"]["game"].as_array())
    {
        game_args.extend(expand_arguments(args, os, &replacements));
    }
    let main_class = loader_profile
        .as_ref()
        .and_then(|profile| profile["mainClass"].as_str())
        .or_else(|| metadata["mainClass"].as_str())
        .ok_or("Mojang's version metadata has no main class.")?
        .to_owned();
    java_args.push(main_class.clone());
    java_args.extend(game_args);
    let required_java = metadata["javaVersion"]["majorVersion"]
        .as_u64()
        .unwrap_or(8);
    drop(metadata);
    drop(client);
    drop(account);
    let java_candidates = java_candidates(java_path);
    let mut java = None;
    let mut installed_java = None;
    let mut java_error = None;
    for candidate in &java_candidates {
        match Command::new(candidate).arg("-version").output() {
            Ok(output) => {
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
                if let Some(major) = java_major_version(&text) {
                    if major >= required_java {
                        java = Some(candidate.clone());
                        installed_java = Some(major);
                        break;
                    }
                    installed_java.get_or_insert(major);
                    java.get_or_insert_with(|| candidate.clone());
                }
            }
            Err(error) => java_error = Some(error),
        }
    }
    let java = java.ok_or_else(|| {
        if let Some(installed) = installed_java {
            format!("Minecraft {version_id} needs Java {required_java} or newer; Java {installed} was found. Install a 64-bit Java {required_java} runtime or set its executable path in Settings → Java runtime.")
        } else {
            format!(
                "Java {required_java} or newer was not found ({}). Install 64-bit Java {required_java}, restart MApple, or set the full executable path in Settings → Java runtime. Download Java: https://adoptium.net/temurin/releases/?version={required_java}.{}",
                java_candidates.first().map_or_else(|| "java".into(), |path| path.display().to_string()),
                java_error.map_or_else(String::new, |error| format!(" ({error})"))
            )
        }
    })?;
    if let Some(installed) = installed_java
        && installed < required_java
    {
        return Err(format!(
            "Minecraft {version_id} needs Java {required_java} or newer; Java {installed} was found. Install a 64-bit Java {required_java} runtime or set its executable path in Settings → Java runtime."
        ));
    }
    #[cfg(windows)]
    if required_java >= 9 {
        let launch_args = game_dir.join("minecraft-launch.args");
        let contents = java_args
            .iter()
            .map(|argument| java_argfile_line(argument))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&launch_args, format!("{contents}\n")).map_err(|error| {
            format!("Could not prepare Minecraft's launch argument file: {error}")
        })?;
        java_args = vec![format!("@{}", launch_args.to_string_lossy())];
    }
    send(format!("Starting Minecraft {version_id}…"));
    let mut command = Command::new(&java);
    command.args(java_args).current_dir(&game_dir);
    let launch_log = game_dir.join("logs/launcher-java.log");
    fs::create_dir_all(launch_log.parent().unwrap()).map_err(|error| error.to_string())?;
    let mut stdout = fs::File::create(&launch_log).map_err(|error| error.to_string())?;
    writeln!(
        stdout,
        "MApple launch: mainClass={main_class}\nClasspath:\n{}",
        classpath.replace(
            if cfg!(target_os = "windows") {
                ";"
            } else {
                ":"
            },
            "\n"
        )
    )
    .map_err(|error| error.to_string())?;
    let stderr = stdout.try_clone().map_err(|error| error.to_string())?;
    command
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let child = command
        .spawn()
        .map_err(|error| format!("Could not start Java ({}): {error}", java.display()))?;
    Ok(child)
}

pub(crate) fn java_argfile_line(argument: &str) -> String {
    format!(
        "\"{}\"",
        argument
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\r', "")
            .replace('\n', " ")
    )
}

pub(crate) fn replace_classpath_argument(arguments: &mut Vec<String>, classpath: &str) {
    let mut index = 0;
    while index < arguments.len() {
        if matches!(
            arguments[index].as_str(),
            "-cp" | "-classpath" | "--class-path"
        ) {
            arguments.remove(index);
            if index < arguments.len() {
                arguments.remove(index);
            }
        } else {
            index += 1;
        }
    }
    arguments.extend(["-cp".into(), classpath.into()]);
}

fn verify_loader_main_class(
    profile: &serde_json::Value,
    loader_name: &str,
    classpath: &str,
    game_dir: &PathBuf,
) -> Result<(), String> {
    let main_class = profile["mainClass"]
        .as_str()
        .ok_or("Loader returned a launch profile without a main class.")?;
    let class_file = format!("{}.class", main_class.replace('.', "/"));
    let loader_coordinate = match loader_name {
        "fabric" => "net.fabricmc:fabric-loader:",
        "forge" => "net.minecraftforge:forge:",
        _ => return Err(format!("Unsupported modpack loader: {loader_name}.")),
    };
    let loader = profile["libraries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|library| {
            library["name"]
                .as_str()
                .is_some_and(|name| name.starts_with(loader_coordinate))
        })
        .and_then(|library| library["name"].as_str())
        .ok_or("Loader's launch profile has no loader library.")?;
    let loader_path = fabric_library_path_in(game_dir, loader)?;
    if !classpath
        .split(if cfg!(target_os = "windows") {
            ';'
        } else {
            ':'
        })
        .any(|path| PathBuf::from(path) == loader_path)
    {
        return Err("Loader is missing from Minecraft's classpath.".into());
    }
    let file = fs::File::open(&loader_path).map_err(|error| {
        format!(
            "Could not open loader library {}: {error}",
            loader_path.display()
        )
    })?;
    if loader_name != "forge" {
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|error| format!("Loader library is invalid: {error}"))?;
        archive
            .by_name(&class_file)
            .map_err(|error| format!("Loader library does not contain {class_file}: {error}"))?;
    }
    Ok(())
}

fn java_candidates(configured: &str) -> Vec<PathBuf> {
    if !configured.trim().is_empty() {
        return vec![PathBuf::from(configured.trim())];
    }
    #[cfg(windows)]
    let mut candidates = vec![PathBuf::from("java")];
    #[cfg(not(windows))]
    let candidates = vec![PathBuf::from("java")];
    #[cfg(windows)]
    {
        if let Some(home) = std::env::var_os("JAVA_HOME") {
            candidates.push(PathBuf::from(home).join("bin/java.exe"));
        }
        for root in std::env::var_os("ProgramFiles")
            .into_iter()
            .map(PathBuf::from)
        {
            for vendor in [
                "Eclipse Adoptium",
                "Java",
                "Microsoft",
                "Amazon Corretto",
                "Zulu",
                "BellSoft",
            ] {
                if let Ok(entries) = fs::read_dir(root.join(vendor)) {
                    let mut paths = entries
                        .filter_map(Result::ok)
                        .map(|entry| entry.path().join("bin/java.exe"))
                        .filter(|path| path.is_file())
                        .collect::<Vec<_>>();
                    paths.sort_unstable_by(|a, b| b.cmp(a));
                    candidates.extend(paths);
                }
            }
        }
    }
    candidates
}

pub(crate) fn game_exit_message(game_dir: Result<PathBuf, String>, exit: ExitStatus) -> String {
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

pub(crate) fn game_start_failure_message(
    game_dir: Result<PathBuf, String>,
    exit: ExitStatus,
) -> String {
    let code = exit
        .code()
        .map_or_else(|| "unknown".into(), |code| code.to_string());
    let Ok(game_dir) = game_dir else {
        return format!(
            "Minecraft exited before startup completed (exit code {code}). Could not locate its game folder."
        );
    };
    let details = ["logs/latest.log", "logs/launcher-java.log"]
        .into_iter()
        .filter_map(|path| {
            fs::read_to_string(game_dir.join(path))
                .ok()
                .map(|contents| {
                    contents
                        .lines()
                        .filter(|line| {
                            let line = line.to_ascii_lowercase();
                            ["error", "exception", "failed", "fatal", "unsatisfiedlink"]
                                .iter()
                                .any(|needle| line.contains(needle))
                        })
                        .rev()
                        .take(5)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .map(str::to_owned)
                        .reduce(|summary, line| format!("{summary} | {line}"))
                        .unwrap_or_else(|| format!("See {}", game_dir.join(path).display()))
                })
        })
        .collect::<Vec<_>>()
        .join(" | ");
    format!(
        "Minecraft exited before startup completed (exit code {code}). {}",
        if details.is_empty() {
            format!("See {}", game_dir.join("logs/launcher-java.log").display())
        } else {
            details
        }
    )
}

pub(crate) fn java_major_version(output: &str) -> Option<u64> {
    let quoted = output.split('"').nth(1)?;
    let version = quoted.strip_prefix("1.").unwrap_or(quoted);
    version.split(['.', '-', '+']).next()?.parse().ok()
}

pub(crate) fn lwjgl_native_directory(natives_dir: &std::path::Path, os: &str) -> PathBuf {
    let platform = if os == "osx" { "macos" } else { os };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    natives_dir.join(platform).join(arch).join("org/lwjgl")
}

pub(crate) fn offline_uuid(username: &str) -> String {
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

pub(crate) fn fetch_json(
    client: &reqwest::blocking::Client,
    url: &str,
) -> Result<serde_json::Value, String> {
    client
        .get(url)
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Could not download metadata: {error}"))
}

pub(crate) fn safe_child(root: &std::path::Path, relative: &str) -> Result<PathBuf, String> {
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

pub(crate) fn download_verified(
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
    for attempt in 0..3 {
        let mut response = match client
            .get(url)
            .send()
            .and_then(|response| response.error_for_status())
        {
            Ok(response) => response,
            Err(error)
                if attempt < 2
                    && (error.is_timeout()
                        || error.is_connect()
                        || error.is_request()
                        || error.status().is_some_and(|status| {
                            status.is_server_error() || status.as_u16() == 429
                        })) =>
            {
                std::thread::sleep(std::time::Duration::from_secs(attempt + 1));
                continue;
            }
            Err(error) => {
                let _ = fs::remove_file(&temporary);
                return Err(format!("Download failed from {url}: {error}"));
            }
        };
        let mut output = fs::File::create(&temporary).map_err(|error| error.to_string())?;
        let mut hasher = Sha1::new();
        let mut buffer = [0; 64 * 1024];
        let result = loop {
            match response.read(&mut buffer) {
                Ok(0) => break Ok(()),
                Ok(read) => {
                    output
                        .write_all(&buffer[..read])
                        .map_err(|error| error.to_string())?;
                    hasher.update(&buffer[..read]);
                }
                Err(error) => break Err(error.to_string()),
            }
        };
        if let Err(error) = result {
            let _ = fs::remove_file(&temporary);
            if attempt < 2 {
                std::thread::sleep(std::time::Duration::from_secs(attempt + 1));
                continue;
            }
            return Err(format!("Download was interrupted from {url}: {error}"));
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
        return Ok(true);
    }
    unreachable!()
}

pub(crate) fn cache_unverified_file(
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

pub(crate) fn sha1_file(path: &std::path::Path) -> Result<String, String> {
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

pub(crate) fn library_allowed(library: &serde_json::Value, os: &str) -> bool {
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

pub(crate) fn is_native_library(library: &serde_json::Value) -> bool {
    let name = library["name"].as_str().unwrap_or_default();
    name.contains(":natives-")
        || name.contains(":linux-")
        || name.contains(":osx-")
        || name.contains(":windows-")
}

pub(crate) fn expand_arguments(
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

pub(crate) fn replace_arguments(mut value: String, replacements: &[(&str, &str)]) -> String {
    for (key, replacement) in replacements {
        value = value.replace(key, replacement);
    }
    value
}

pub(crate) fn extract_natives(
    path: &std::path::Path,
    destination: &std::path::Path,
) -> Result<(), String> {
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

pub(crate) fn download_assets(
    game_dir: &std::path::Path,
    assets: &[String],
    events: &Sender<LaunchEvent>,
) -> Result<(), String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("MAppleLauncher/0.1.1")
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
