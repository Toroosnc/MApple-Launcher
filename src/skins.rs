use std::{fs, path::PathBuf, time::Duration};

use image::GenericImageView;
use sha2::{Digest, Sha256};

use crate::{
    game::minecraft_dir,
    modrinth::{install_mod_project, mod_project_supports},
    settings::valid_offline_username,
};

pub(crate) fn offline_skin_path(username: &str) -> Result<PathBuf, String> {
    if !valid_offline_username(username) {
        return Err("Invalid offline profile name.".into());
    }
    Ok(minecraft_dir()?
        .join("skins")
        .join(format!("{username}.png")))
}

pub(crate) fn upload_minecraft_skin(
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

pub(crate) fn fetch_official_skin(access_token: &str) -> Result<Option<Vec<u8>>, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("MAppleLauncher/0.1.1")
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

pub(crate) fn rimskin_selection(
    username: &str,
    path: &std::path::Path,
    bytes: &[u8],
) -> serde_json::Value {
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

pub(crate) fn prepare_offline_skin_runtime(
    version_id: &str,
    username: &str,
    game_dir: &std::path::Path,
) -> Result<(), String> {
    for (project, name) in [("P7dR8mSH", "Fabric API"), ("3Ncia1Ot", "RimSkin")] {
        if !mod_project_supports(project, version_id)? {
            return Err(format!("{name} does not support Minecraft {version_id}."));
        }
    }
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
    Ok(())
}

pub(crate) fn remove_offline_skin_mods(
    game_dir: &std::path::Path,
    version_id: &str,
) -> Result<(), String> {
    let mods_dir = game_dir.join("mods");
    if !mods_dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(mods_dir).map_err(|error| error.to_string())? {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                (name.starts_with("fabric-api-") && !name.ends_with(&format!("+{version_id}.jar")))
                    || (name.starts_with("rimskin-")
                        && !name.ends_with(&format!("-{version_id}.jar")))
            })
        {
            fs::remove_file(path).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}
