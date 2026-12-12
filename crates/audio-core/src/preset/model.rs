use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{DataFlow, DeviceRole};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetConfig {
    pub version: String,
    pub active_preset_id: Option<String>,
    pub presets: Vec<Preset>,
}

impl PresetConfig {
    pub fn load_from_file(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let raw = fs::read_to_string(path)?;
        serde_json::from_str(&raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }

    pub fn save_to_file(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(path, json)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub endpoints: Vec<EndpointTarget>,
    #[serde(default)]
    pub app_routes: Vec<AppRouteRule>,
    #[serde(default)]
    pub app_loopbacks: Vec<AppLoopbackRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppLoopbackRule {
    pub executable_name: String,
    pub target_endpoint_id: String,
    pub volume: f32,
    #[serde(default)]
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointTarget {
    pub flow: DataFlow,
    #[serde(default)]
    pub endpoint_id: Option<String>,
    #[serde(default)]
    pub friendly_name_pattern: Option<String>,
    #[serde(default)]
    pub default_roles: Vec<DeviceRole>,
    #[serde(default)]
    pub master_volume: Option<f32>,
    #[serde(default)]
    pub master_mute: Option<bool>,
    #[serde(default)]
    pub default_fallback_volume: Option<f32>,
    #[serde(default)]
    pub app_rules: Vec<AppVolumeRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppVolumeRule {
    pub executable_name: String,
    pub target_volume_scalar: f32,
    #[serde(default)]
    pub is_muted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppRouteRule {
    pub executable_name: String,
    pub flow: DataFlow,
    #[serde(default)]
    pub roles: Vec<DeviceRole>,
    #[serde(default)]
    pub target_endpoint_id: Option<String>,
    #[serde(default)]
    pub target_friendly_name_pattern: Option<String>,
}
