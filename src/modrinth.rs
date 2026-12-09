use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use semver::{Version, VersionReq};
use serde::Serialize;
use sha2::{Digest, Sha512};

use crate::game::minecraft_dir;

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
