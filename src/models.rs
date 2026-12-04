use crate::settings::{detected_ram_mb, recommended_memory_mb_for};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum LaunchMode {
    #[default]
    Vanilla,
    Fabric,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Server {
    pub(crate) name: String,
    pub(crate) address: String,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) theme: Theme,
    pub(crate) version: String,
    pub(crate) launch_mode: LaunchMode,
    pub(crate) memory_mb: u16,
    pub(crate) java_path: String,
    pub(crate) microsoft_client_id: String,
    pub(crate) profiles: Vec<String>,
    pub(crate) active_profile: usize,
    pub(crate) servers: Vec<Server>,
    pub(crate) skin_variant: String,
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
pub(crate) enum Page {
    Home,
    Versions,
    Mods,
    Modpacks,
    Servers,
    Accounts,
    Settings,
}

#[derive(Clone)]
pub(crate) struct Mod {
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) author: String,
    pub(crate) downloads: u64,
    pub(crate) project_id: String,
}

#[derive(Clone)]
pub(crate) struct MinecraftAccount {
    pub(crate) username: String,
    pub(crate) uuid: String,
    pub(crate) xuid: String,
    pub(crate) client_id: String,
    pub(crate) access_token: String,
}

pub(crate) enum AuthEvent {
    DeviceCode {
        user_code: String,
        verification_uri: String,
    },
    Complete(Result<MinecraftAccount, String>),
}

pub(crate) enum LaunchEvent {
    Progress(String),
    Started,
    Failed(String),
}
