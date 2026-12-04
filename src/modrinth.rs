use std::{collections::HashSet, fs};

use sha2::{Digest, Sha512};

use crate::game::minecraft_dir;

pub(crate) fn installed_mod_files() -> Result<Vec<String>, String> {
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
