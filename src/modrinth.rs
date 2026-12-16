use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};

use crate::game::minecraft_dir;

#[derive(Serialize)]
pub(crate) struct ModrinthProject {
    id: String,
    title: String,
    description: String,
    author: String,
    downloads: u64,
    icon_url: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct InstalledModpack {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) game_version: String,
    pub(crate) loader: String,
    pub(crate) loader_version: String,
    pub(crate) icon_url: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct ModpackMetadata {
    id: String,
    name: String,
    version: String,
    game_version: String,
    #[serde(default = "fabric_loader")]
    loader: String,
    loader_version: String,
    icon_url: Option<String>,
}

fn modrinth_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent("MAppleLauncher/0.1.1")
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|error| error.to_string())
}

pub(crate) fn search_modrinth(
    query: &str,
    project_type: &str,
    game_version: &str,
) -> Result<Vec<ModrinthProject>, String> {
    if !matches!(project_type, "mod" | "modpack") {
        return Err("Project type must be mod or modpack.".into());
    }
    let client = modrinth_client()?;
    let loader_facets = if project_type == "modpack" {
        vec![
            "categories:fabric".to_owned(),
            "categories:forge".to_owned(),
        ]
    } else {
        vec!["categories:fabric".to_owned()]
    };
    let facets = serde_json::to_string(&[
        vec![format!("project_type:{project_type}")],
        vec![format!("versions:{game_version}")],
        loader_facets,
    ])
    .map_err(|error| error.to_string())?;
    let response: serde_json::Value = client
        .get("https://api.modrinth.com/v2/search")
        .query(&[("query", query), ("facets", &facets), ("limit", "20")])
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(|response| response.json())
        .map_err(|error| format!("Modrinth search failed: {error}"))?;
    response["hits"]
        .as_array()
        .ok_or("Modrinth returned invalid search results.")?
        .iter()
        .map(|hit| {
            Ok(ModrinthProject {
                id: hit["project_id"]
                    .as_str()
                    .ok_or("Modrinth result has no project ID.")?
                    .to_owned(),
                title: hit["title"]
                    .as_str()
                    .ok_or("Modrinth result has no title.")?
                    .to_owned(),
                description: hit["description"].as_str().unwrap_or_default().to_owned(),
                author: hit["author"].as_str().unwrap_or_default().to_owned(),
                downloads: hit["downloads"].as_u64().unwrap_or_default(),
                icon_url: hit["icon_url"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ModCompatibility {
    Compatible,
    PotentiallyIncompatible,
    Unknown,
}

#[derive(Serialize)]
pub(crate) struct InstalledMod {
    filename: String,
    name: String,
    id: Option<String>,
    version: Option<String>,
    description: Option<String>,
    icon: Option<Vec<u8>>,
    enabled: bool,
    compatibility: ModCompatibility,
}

fn is_mod_file(path: &Path) -> bool {
    path.is_file()
        && (path.extension().is_some_and(|ext| ext == "jar")
            || path.to_string_lossy().ends_with(".jar.disabled"))
}

fn read_mod_metadata(path: &Path) -> (Option<serde_json::Value>, Option<Vec<u8>>) {
    let Ok(file) = fs::File::open(path) else {
        return (None, None);
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return (None, None);
    };
    let metadata: Option<serde_json::Value> =
        archive.by_name("fabric.mod.json").ok().and_then(|entry| {
            let mut bytes = Vec::new();
            entry.take(1024 * 1024).read_to_end(&mut bytes).ok()?;
            serde_json::from_slice(&bytes).ok()
        });
    let icon_path = metadata
        .as_ref()
        .and_then(|metadata| {
            metadata["icon"].as_str().or_else(|| {
                ["128", "64", "32", "16"]
                    .iter()
                    .find_map(|size| metadata["icon"][size].as_str())
            })
        })
        .map(str::to_owned);
    let icon = icon_path.and_then(|icon_path| {
        let entry = archive.by_name(&icon_path).ok()?;
        if entry.size() > 64 * 1024 {
            return None;
        }
        let mut bytes = Vec::new();
        entry.take(64 * 1024).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    });
    (metadata, icon)
}

pub(crate) fn installed_mods(
    game_version: &str,
    launch_mode: &str,
) -> Result<Vec<InstalledMod>, String> {
    installed_mods_in(&minecraft_dir()?.join("mods"), game_version, launch_mode)
}

fn installed_mods_in(
    directory: &Path,
    game_version: &str,
    launch_mode: &str,
) -> Result<Vec<InstalledMod>, String> {
    if !directory.exists() {
        return Ok(vec![]);
    }
    let mut mods = fs::read_dir(directory)
        .map_err(|error| error.to_string())?
        .map(|entry| entry.map_err(|error| error.to_string()))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter_map(|entry| {
            let path = entry.path();
            is_mod_file(&path).then_some(path)
        })
        .map(|path| {
            let filename = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| format!("Mod filename is not valid UTF-8: {}", path.display()))?
                .to_owned();
            let enabled = filename.ends_with(".jar");
            let fallback = filename
                .strip_suffix(".disabled")
                .unwrap_or(&filename)
                .strip_suffix(".jar")
                .unwrap_or(&filename)
                .to_owned();
            let (metadata, icon) = read_mod_metadata(&path);
            Ok(InstalledMod {
                name: metadata
                    .as_ref()
                    .and_then(|metadata| metadata["name"].as_str())
                    .unwrap_or(&fallback)
                    .to_owned(),
                id: metadata
                    .as_ref()
                    .and_then(|metadata| metadata["id"].as_str())
                    .map(str::to_owned),
                version: metadata
                    .as_ref()
                    .and_then(|metadata| metadata["version"].as_str())
                    .map(str::to_owned),
                description: metadata
                    .as_ref()
                    .and_then(|metadata| metadata["description"].as_str())
                    .map(str::to_owned),
                filename,
                icon,
                enabled,
                compatibility: mod_compatibility(metadata.as_ref(), game_version, launch_mode),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    mods.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
    Ok(mods)
}

fn mod_compatibility(
    metadata: Option<&serde_json::Value>,
    game_version: &str,
    launch_mode: &str,
) -> ModCompatibility {
    let Some(metadata) = metadata else {
        return ModCompatibility::Unknown;
    };
    if launch_mode == "Vanilla" {
        return ModCompatibility::PotentiallyIncompatible;
    }
    let Some(dependencies) = metadata["depends"].as_object() else {
        return ModCompatibility::Unknown;
    };
    if dependencies
        .keys()
        .any(|dependency| dependency != "minecraft")
    {
        return ModCompatibility::Unknown;
    }
    let Some(requirement) = dependencies
        .get("minecraft")
        .and_then(|value| value.as_str())
    else {
        return ModCompatibility::Unknown;
    };
    let Some(version) = Version::parse(game_version)
        .ok()
        .or_else(|| Version::parse(&format!("{game_version}.0")).ok())
    else {
        return ModCompatibility::Unknown;
    };
    let Some(requirement) = normalize_minecraft_requirement(requirement) else {
        return ModCompatibility::Unknown;
    };
    let Ok(requirement) = VersionReq::parse(&requirement) else {
        return ModCompatibility::Unknown;
    };
    if requirement.matches(&version) {
        ModCompatibility::Compatible
    } else {
        ModCompatibility::PotentiallyIncompatible
    }
}

fn normalize_minecraft_requirement(requirement: &str) -> Option<String> {
    requirement
        .split(|character: char| character.is_whitespace() || character == ',')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let version_start =
                part.find(|character: char| character.is_ascii_digit() || character == '*')?;
            let (operator, version) = part.split_at(version_start);
            let version = if version.split('.').count() == 2
                && version.split('.').all(|part| part.parse::<u64>().is_ok())
            {
                format!("{version}.0")
            } else {
                version.to_owned()
            };
            Some(format!("{operator}{version}"))
        })
        .collect::<Option<Vec<_>>>()
        .filter(|parts| !parts.is_empty())
        .map(|parts| parts.join(","))
}

fn mod_path(filename: &str) -> Result<PathBuf, String> {
    let path = Path::new(filename);
    if path.file_name().and_then(|name| name.to_str()) != Some(filename)
        || !(filename.ends_with(".jar") || filename.ends_with(".jar.disabled"))
    {
        return Err("Invalid mod filename.".into());
    }
    let path = minecraft_dir()?.join("mods").join(filename);
    if !is_mod_file(&path) {
        return Err(format!("Mod file {filename} was not found."));
    }
    Ok(path)
}

pub(crate) fn set_mod_enabled(filename: &str, enabled: bool) -> Result<(), String> {
    let path = mod_path(filename)?;
    if enabled == filename.ends_with(".jar") {
        return Ok(());
    }
    let target = if enabled {
        path.with_file_name(filename.strip_suffix(".disabled").unwrap_or(filename))
    } else {
        path.with_file_name(format!("{filename}.disabled"))
    };
    fs::rename(path, target).map_err(|error| format!("Could not update {filename}: {error}"))
}

pub(crate) fn delete_mod(filename: &str) -> Result<(), String> {
    let path = mod_path(filename)?;
    fs::remove_file(path).map_err(|error| format!("Could not delete {filename}: {error}"))
}

fn instances_dir() -> Result<PathBuf, String> {
    Ok(minecraft_dir()?.join("instances"))
}

fn safe_instance_id(id: &str) -> Result<&str, String> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err("Invalid Modrinth project ID.".into());
    }
    Ok(id)
}

fn modpack_loader(loaders: &serde_json::Value) -> Option<&'static str> {
    let loaders = loaders.as_array()?;
    ["fabric", "forge"]
        .into_iter()
        .find(|loader| loaders.iter().any(|value| value.as_str() == Some(loader)))
}

fn fabric_loader() -> String {
    "fabric".into()
}

fn safe_pack_path(root: &Path, path: &str) -> Result<PathBuf, String> {
    if path.contains('\\') {
        return Err("Modpack contains an unsafe file path.".into());
    }
    let relative = Path::new(path);
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Err(format!("Modpack contains an unsafe file path: {path}"));
    }
    Ok(root.join(relative))
}

fn write_pack_file(
    client: &reqwest::blocking::Client,
    root: &Path,
    file: &serde_json::Value,
) -> Result<(), String> {
    let path = file["path"]
        .as_str()
        .ok_or("Modrinth modpack file has no path.")?;
    let destination = safe_pack_path(root, path)?;
    let url = file["downloads"]
        .as_array()
        .and_then(|downloads| downloads.first())
        .and_then(serde_json::Value::as_str)
        .ok_or("Modrinth modpack file has no download URL.")?;
    if reqwest::Url::parse(url)
        .map_err(|error| error.to_string())?
        .scheme()
        != "https"
    {
        return Err("Modpack files must use HTTPS download URLs.".into());
    }
    let response = client
        .get(url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| format!("Could not download modpack file {path}: {error}"))?;
    if response.url().scheme() != "https" {
        return Err("Modpack download redirected to a non-HTTPS URL.".into());
    }
    if response
        .content_length()
        .is_some_and(|length| length > 256 * 1024 * 1024)
    {
        return Err(format!("Modpack file {path} exceeds the 256 MiB limit."));
    }
    let bytes = response
        .bytes()
        .map_err(|error| format!("Could not read modpack file {path}: {error}"))?;
    if bytes.len() > 256 * 1024 * 1024 {
        return Err(format!("Modpack file {path} exceeds the 256 MiB limit."));
    }
    let hashes = &file["hashes"];
    let valid = hashes["sha512"].as_str().is_some_and(|expected| {
        Sha512::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            == expected
    }) || hashes["sha1"].as_str().is_some_and(|expected| {
        sha1::Sha1::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            == expected
    });
    if !valid {
        return Err(format!("Modpack file {path} failed its checksum."));
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(destination, bytes).map_err(|error| error.to_string())
}

fn extract_pack_overrides(
    archive: &mut zip::ZipArchive<impl Read + std::io::Seek>,
    instance_dir: &Path,
) -> Result<(), String> {
    for index in 0..archive.len() {
        let file = archive.by_index(index).map_err(|error| error.to_string())?;
        let name = file.name().to_owned();
        let relative = ["overrides/", "client-overrides/"]
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix));
        let Some(relative) = relative else {
            continue;
        };
        let destination = safe_pack_path(instance_dir, relative)?;
        if file.is_dir() {
            fs::create_dir_all(destination).map_err(|error| error.to_string())?;
            continue;
        }
        if file.size() > 256 * 1024 * 1024 {
            return Err(format!(
                "Modpack override {relative} exceeds the 256 MiB limit."
            ));
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let mut output = fs::File::create(destination).map_err(|error| error.to_string())?;
        std::io::copy(&mut file.take(256 * 1024 * 1024), &mut output)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(crate) fn install_modpack(
    project_id: &str,
    game_version: &str,
    icon_url: Option<&str>,
) -> Result<InstalledModpack, String> {
    safe_instance_id(project_id)?;
    let client = modrinth_client()?;
    let versions: serde_json::Value = client
        .get(format!(
            "https://api.modrinth.com/v2/project/{project_id}/version"
        ))
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(|response| response.json())
        .map_err(|error| format!("Could not load Modrinth modpack versions: {error}"))?;
    let version = versions
        .as_array()
        .and_then(|versions| {
            versions.iter().find(|version| {
                version["game_versions"]
                    .as_array()
                    .is_some_and(|versions| versions.iter().any(|entry| entry == game_version))
                    && modpack_loader(&version["loaders"]).is_some()
            })
        })
        .ok_or("This modpack has no Fabric or Forge version for the selected Minecraft version.")?;
    let file = version["files"]
        .as_array()
        .and_then(|files| {
            files.iter().find(|file| {
                file["filename"]
                    .as_str()
                    .is_some_and(|name| name.ends_with(".mrpack"))
            })
        })
        .ok_or("Modrinth did not provide a .mrpack file.")?;
    let pack_url = file["url"]
        .as_str()
        .ok_or("Modrinth modpack has no download URL.")?;
    if reqwest::Url::parse(pack_url)
        .map_err(|error| error.to_string())?
        .scheme()
        != "https"
    {
        return Err("Modpack downloads must use HTTPS.".into());
    }
    let response = client
        .get(pack_url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| format!("Could not download the modpack: {error}"))?;
    if response.url().scheme() != "https" {
        return Err("Modpack download redirected to a non-HTTPS URL.".into());
    }
    if response
        .content_length()
        .is_some_and(|length| length > 512 * 1024 * 1024)
    {
        return Err("Modpack archive exceeds the 512 MiB limit.".into());
    }
    let pack_bytes = response
        .bytes()
        .map_err(|error| format!("Could not read the modpack archive: {error}"))?;
    if pack_bytes.len() > 512 * 1024 * 1024 {
        return Err("Modpack archive exceeds the 512 MiB limit.".into());
    }
    let expected_hash = file["hashes"]["sha512"]
        .as_str()
        .ok_or("Modrinth modpack archive has no SHA-512 checksum.")?;
    let actual_hash = Sha512::digest(&pack_bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if actual_hash != expected_hash {
        return Err("Modrinth modpack archive failed its SHA-512 checksum.".into());
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(pack_bytes))
        .map_err(|error| format!("Invalid Modrinth modpack archive: {error}"))?;
    let index: serde_json::Value = serde_json::from_reader(
        archive
            .by_name("modrinth.index.json")
            .map_err(|error| format!("Modrinth pack has no index: {error}"))?,
    )
    .map_err(|error| format!("Invalid Modrinth pack index: {error}"))?;
    if index["formatVersion"]
        .as_u64()
        .is_none_or(|format| !(1..=2).contains(&format))
    {
        return Err("Unsupported Modrinth modpack format.".into());
    }
    let dependencies = index["dependencies"]
        .as_object()
        .ok_or("Modrinth pack has no dependencies.")?;
    if dependencies
        .keys()
        .any(|key| key != "minecraft" && key != "fabric-loader" && key != "forge")
    {
        return Err("This modpack uses an unsupported loader. Only Fabric and Forge modpacks are currently supported.".into());
    }
    let game_version = dependencies
        .get("minecraft")
        .and_then(serde_json::Value::as_str)
        .ok_or("Modrinth pack does not specify a Minecraft version.")?
        .to_owned();
    let loader = ["fabric", "forge"]
        .into_iter()
        .find(|loader| {
            dependencies.contains_key(if *loader == "forge" {
                "forge"
            } else {
                "fabric-loader"
            })
        })
        .ok_or("This modpack does not specify a supported loader.")?;
    if !version["loaders"]
        .as_array()
        .is_some_and(|loaders| loaders.iter().any(|value| value == loader))
    {
        return Err("Modrinth pack loader metadata does not match its selected version.".into());
    }
    let loader_key = if loader == "forge" {
        "forge"
    } else {
        "fabric-loader"
    };
    let loader_version = dependencies
        .get(loader_key)
        .and_then(serde_json::Value::as_str)
        .ok_or("This modpack does not specify its selected loader version.")?
        .to_owned();
    if loader_version.is_empty()
        || !loader_version
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'-' | b'+'))
    {
        return Err("Modrinth pack contains an invalid loader version.".into());
    }
    if dependencies.contains_key("fabric-loader") != (loader == "fabric")
        || dependencies.contains_key("forge") != (loader == "forge")
    {
        return Err("Modrinth pack loader metadata does not match its selected version.".into());
    }
    let root = instances_dir()?;
    let instance_dir = root.join(project_id);
    if instance_dir.exists() {
        return Err("This modpack is already installed.".into());
    }
    fs::create_dir_all(&instance_dir).map_err(|error| error.to_string())?;
    let result = (|| {
        extract_pack_overrides(&mut archive, &instance_dir)?;
        for file in index["files"].as_array().into_iter().flatten() {
            if file["env"]["client"] == "unsupported" {
                continue;
            }
            write_pack_file(&client, &instance_dir, file)?;
        }
        let metadata = ModpackMetadata {
            id: project_id.to_owned(),
            name: index["name"]
                .as_str()
                .ok_or("Modrinth pack has no name.")?
                .to_owned(),
            version: version["version_number"]
                .as_str()
                .unwrap_or("unknown")
                .to_owned(),
            game_version,
            loader: loader.to_owned(),
            loader_version: loader_version.clone(),
            icon_url: icon_url.map(str::to_owned),
        };
        fs::write(
            instance_dir.join("mapple-modpack.json"),
            serde_json::to_vec_pretty(&metadata).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        Ok(InstalledModpack {
            id: metadata.id,
            name: metadata.name,
            version: metadata.version,
            game_version: metadata.game_version,
            loader: metadata.loader,
            loader_version: metadata.loader_version,
            icon_url: metadata.icon_url,
        })
    })();
    if result.is_err() {
        fs::remove_dir_all(&instance_dir).map_err(|error| {
            format!("Could not clean up incomplete modpack installation: {error}")
        })?;
    }
    result
}

pub(crate) fn installed_modpacks() -> Result<Vec<InstalledModpack>, String> {
    let root = instances_dir()?;
    if !root.exists() {
        return Ok(vec![]);
    }
    let entries = fs::read_dir(root)
        .map_err(|error| error.to_string())?
        .map(|entry| entry.map_err(|error| error.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut packs = entries
        .into_iter()
        .filter_map(|entry| {
            let path = entry.path().join("mapple-modpack.json");
            path.is_file().then_some(path)
        })
        .map(|path| {
            let bytes = fs::read(path).map_err(|error| error.to_string())?;
            serde_json::from_slice(&bytes).map_err(|error| error.to_string())
        })
        .collect::<Result<Vec<ModpackMetadata>, String>>()?
        .into_iter()
        .map(|metadata| InstalledModpack {
            id: metadata.id,
            name: metadata.name,
            version: metadata.version,
            game_version: metadata.game_version,
            loader: metadata.loader,
            loader_version: metadata.loader_version,
            icon_url: metadata.icon_url,
        })
        .collect::<Vec<_>>();
    packs.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
    Ok(packs)
}

pub(crate) fn modpack_instance(project_id: &str) -> Result<(InstalledModpack, PathBuf), String> {
    safe_instance_id(project_id)?;
    let instance_dir = instances_dir()?.join(project_id);
    let metadata: ModpackMetadata = serde_json::from_slice(
        &fs::read(instance_dir.join("mapple-modpack.json"))
            .map_err(|error| format!("Could not read installed modpack: {error}"))?,
    )
    .map_err(|error| format!("Installed modpack metadata is invalid: {error}"))?;
    if metadata.id != project_id {
        return Err("Installed modpack ID does not match its directory.".into());
    }
    Ok((
        InstalledModpack {
            id: metadata.id,
            name: metadata.name,
            version: metadata.version,
            game_version: metadata.game_version,
            loader: metadata.loader,
            loader_version: metadata.loader_version,
            icon_url: metadata.icon_url,
        },
        instance_dir,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, time::SystemTime};

    #[test]
    fn installed_mods_include_disabled_files_and_fabric_metadata() {
        let directory = std::env::temp_dir().join(format!(
            "mapple-installed-mods-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&directory).unwrap();
        let mut archive =
            zip::ZipWriter::new(fs::File::create(directory.join("test.jar")).unwrap());
        archive
            .start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(br#"{"id":"testmod","name":"Test Mod","version":"1.2.3","description":"Example","icon":{"64":"icon.png"},"depends":{"minecraft":">=1.21 <1.22"}}"#)
            .unwrap();
        archive
            .start_file("icon.png", zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"icon").unwrap();
        archive.finish().unwrap();
        fs::write(directory.join("plain.jar.disabled"), b"not a zip").unwrap();

        let mods = installed_mods_in(&directory, "1.21.4", "Fabric").unwrap();
        assert_eq!(mods.len(), 2);
        let metadata_mod = mods
            .iter()
            .find(|mod_file| mod_file.name == "Test Mod")
            .unwrap();
        assert_eq!(metadata_mod.id.as_deref(), Some("testmod"));
        assert_eq!(metadata_mod.version.as_deref(), Some("1.2.3"));
        assert_eq!(metadata_mod.description.as_deref(), Some("Example"));
        assert_eq!(metadata_mod.icon.as_deref(), Some(b"icon".as_slice()));
        assert!(metadata_mod.enabled);
        assert!(matches!(
            metadata_mod.compatibility,
            ModCompatibility::Compatible
        ));
        let fallback_mod = mods
            .iter()
            .find(|mod_file| mod_file.filename == "plain.jar.disabled")
            .unwrap();
        assert_eq!(fallback_mod.name, "plain");
        assert!(!fallback_mod.enabled);
        assert!(matches!(
            fallback_mod.compatibility,
            ModCompatibility::Unknown
        ));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn mod_compatibility_only_flags_known_mismatches() {
        let metadata = serde_json::json!({"depends": {"minecraft": ">=1.21 <1.22"}});
        assert!(matches!(
            mod_compatibility(Some(&metadata), "1.20.6", "Fabric"),
            ModCompatibility::PotentiallyIncompatible
        ));
        assert!(matches!(
            mod_compatibility(Some(&metadata), "1.21.4", "Vanilla"),
            ModCompatibility::PotentiallyIncompatible
        ));
        assert!(matches!(
            mod_compatibility(Some(&metadata), "26.1", "Fabric"),
            ModCompatibility::PotentiallyIncompatible
        ));
        assert!(matches!(
            mod_compatibility(Some(&serde_json::json!({})), "1.21.4", "Fabric"),
            ModCompatibility::Unknown
        ));
        assert!(matches!(
            mod_compatibility(
                Some(
                    &serde_json::json!({"depends": {"minecraft": ">=1.21", "fabricloader": ">=0.16"}})
                ),
                "1.21.4",
                "Fabric"
            ),
            ModCompatibility::Unknown
        ));
        assert!(matches!(
            mod_compatibility(Some(&metadata), "invalid", "Fabric"),
            ModCompatibility::Unknown
        ));
    }

    #[test]
    fn modpack_paths_and_ids_reject_traversal() {
        let root = Path::new("/instances/test");
        assert_eq!(
            safe_pack_path(root, "mods/example.jar").unwrap(),
            root.join("mods/example.jar")
        );
        assert!(safe_pack_path(root, "../outside.jar").is_err());
        assert!(safe_pack_path(root, r"..\outside.jar").is_err());
        assert!(safe_instance_id("../pack").is_err());
        assert!(safe_instance_id("valid-pack_123").is_ok());
    }

    #[test]
    fn modpack_loader_selection_supports_forge_and_legacy_metadata_defaults_to_fabric() {
        assert_eq!(modpack_loader(&serde_json::json!(["forge"])), Some("forge"));
        assert_eq!(modpack_loader(&serde_json::json!(["neoforge"])), None);

        let metadata: ModpackMetadata = serde_json::from_value(serde_json::json!({
            "id": "legacy-pack",
            "name": "Legacy Pack",
            "version": "1.0",
            "game_version": "1.20.1",
            "loader_version": "0.15.0",
            "icon_url": null
        }))
        .unwrap();
        assert_eq!(metadata.loader, "fabric");
    }
}

pub(crate) fn mod_project_supports(project_id: &str, game_version: &str) -> Result<bool, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("MAppleLauncher/0.1.1")
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|error| error.to_string())?;
    let game_versions =
        serde_json::to_string(&[game_version]).map_err(|error| error.to_string())?;
    let versions = client
        .get(format!(
            "https://api.modrinth.com/v2/project/{project_id}/version"
        ))
        .query(&[
            ("game_versions", game_versions.as_str()),
            ("loaders", "[\"fabric\"]"),
        ])
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json::<serde_json::Value>())
        .map_err(|error| error.to_string())?;
    Ok(versions
        .as_array()
        .is_some_and(|versions| !versions.is_empty()))
}

pub(crate) fn install_mod_project(project_id: &str, game_version: &str) -> Result<String, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("MAppleLauncher/0.1.1")
        .timeout(std::time::Duration::from_secs(15))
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
