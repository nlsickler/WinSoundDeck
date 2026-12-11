use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use audio_core::ipc::{EndpointStatus, SessionStatus};
use audio_core::{
    resolve_root_exe_path, AppPolicyClient, AudioEnumerator, DataFlow, DeviceRole, LoopbackTee,
};
use serde::{Deserialize, Serialize};

use crate::loopback_registry::LoopbackRegistry;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecondaryOutputSetting {
    pub endpoint_id: String,
    pub volume: f32,
    #[serde(default)]
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppPersistentSettings {
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub root_exe_name: Option<String>,
    #[serde(default)]
    pub primary_endpoint_id: Option<String>,
    #[serde(default)]
    pub volume: Option<f32>,
    #[serde(default)]
    pub muted: Option<bool>,
    #[serde(default)]
    pub secondary_outputs: Vec<SecondaryOutputSetting>,
    #[serde(default)]
    pub output_volumes: HashMap<String, f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnownEndpoint {
    pub friendly_name: String,
    pub flow: DataFlow,
    #[serde(default)]
    pub is_bluetooth: bool,
    #[serde(default)]
    pub last_seen: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppSettingsStore {
    #[serde(default)]
    pub apps: HashMap<String, AppPersistentSettings>,
    #[serde(default)]
    pub allowed_endpoints: Option<HashSet<String>>,
    #[serde(default)]
    pub known_endpoints: HashMap<String, KnownEndpoint>,
    #[serde(default)]
    pub include_disconnected: bool,
}

impl AppSettingsStore {
    pub fn path_beside_config(config_path: &Path) -> PathBuf {
        config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .join("app_settings.json")
    }

    pub fn load(path: &Path) -> Self {
        if let Ok(raw) = fs::read_to_string(path) {
            if let Ok(store) = serde_json::from_str(&raw) {
                return store;
            }
        }
        Self::default()
    }

    pub fn save(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        // Only persist pinned applications to disk; unpinned apps stay in memory only.
        let persisted = AppSettingsStore {
            apps: self
                .apps
                .iter()
                .filter(|(_, cfg)| cfg.pinned)
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            allowed_endpoints: self.allowed_endpoints.clone(),
            known_endpoints: self.known_endpoints.clone(),
            include_disconnected: self.include_disconnected,
        };
        if let Ok(json) = serde_json::to_string_pretty(&persisted) {
            let _ = fs::write(path, json);
        }
    }

    pub fn key_for_pid(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        resolve_root_exe_path(pid).map(|p| p.to_ascii_lowercase())
    }

    pub fn resolve_key(pid: u32, app_key: Option<&str>) -> Option<String> {
        Self::key_for_pid(pid)
            .or_else(|| app_key.filter(|k| !k.is_empty()).map(|k| k.to_string()))
    }

    pub fn upsert_for_pid(&mut self, pid: u32, path: &Path, f: impl FnOnce(&mut AppPersistentSettings)) {
        self.upsert_by_key_or_pid(pid, None, path, f);
    }

    pub fn upsert_by_key_or_pid(
        &mut self,
        pid: u32,
        app_key: Option<&str>,
        path: &Path,
        f: impl FnOnce(&mut AppPersistentSettings),
    ) {
        let Some(key) = Self::resolve_key(pid, app_key) else {
            return;
        };
        let entry = self.apps.entry(key).or_default();
        f(entry);
        if entry.pinned {
            self.save(path);
        }
    }

    pub fn set_app_pinned(&mut self, pid: u32, app_key: Option<&str>, pinned: bool, path: &Path) {
        let Some(key) = Self::resolve_key(pid, app_key) else {
            return;
        };
        let entry = self.apps.entry(key).or_default();
        entry.pinned = pinned;
        self.save(path);
    }

    pub fn clear_unpinned(&mut self) {
        self.apps.retain(|_, cfg| cfg.pinned);
    }

    pub fn remember_seen_sessions(&mut self, sessions: &[SessionStatus], path: &Path) {
        let mut save_needed = false;
        for s in sessions {
            if s.pid == 0 || s.app_key.is_empty() {
                continue;
            }
            if self.migrate_orphaned_pin_if_needed(&s.app_key, Some(&s.root_exe_name), path) {
                save_needed = true;
            }
            let entry = self.apps.entry(s.app_key.clone()).or_default();
            let mut changed = false;
            if !s.display_name.is_empty()
                && entry.display_name.as_deref() != Some(s.display_name.as_str())
            {
                entry.display_name = Some(s.display_name.clone());
                changed = true;
            }
            if !s.root_exe_name.is_empty()
                && entry.root_exe_name.as_deref() != Some(s.root_exe_name.as_str())
            {
                entry.root_exe_name = Some(s.root_exe_name.clone());
                changed = true;
            }
            if entry.primary_endpoint_id.is_none() && !s.endpoint_id.is_empty() {
                entry.primary_endpoint_id = Some(s.endpoint_id.clone());
                changed = true;
            }
            if entry.volume.is_none() {
                entry.volume = Some(s.volume);
                changed = true;
            }
            if entry.muted.is_none() {
                entry.muted = Some(s.muted);
                changed = true;
            }
            if changed && entry.pinned {
                save_needed = true;
            }
        }
        if save_needed {
            self.save(path);
        }
    }

    pub fn remember_known_endpoints(&mut self, endpoints: &[EndpointStatus], path: &Path) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut changed = false;
        for ep in endpoints {
            if !ep.is_connected || ep.id.is_empty() || ep.friendly_name.is_empty() || ep.friendly_name == "<unknown>" {
                continue;
            }
            let prev = self.known_endpoints.get(&ep.id);
            let is_new = prev.is_none();
            let metadata_changed = prev
                .map(|p| {
                    p.friendly_name != ep.friendly_name
                        || p.flow != ep.flow
                        || p.is_bluetooth != ep.is_bluetooth
                })
                .unwrap_or(true);
            let stale_ts = prev
                .and_then(|p| p.last_seen)
                .map(|ts| now.saturating_sub(ts) >= 60)
                .unwrap_or(true);
            if is_new {
                if let Some(ref mut allowed) = self.allowed_endpoints {
                    if allowed.insert(ep.id.clone()) {
                        audio_core::log_info!(
                            "Auto-allowing newly connected endpoint '{}' ({})",
                            ep.friendly_name,
                            ep.id
                        );
                        changed = true;
                    }
                }
            }
            if metadata_changed || stale_ts {
                self.known_endpoints.insert(
                    ep.id.clone(),
                    KnownEndpoint {
                        friendly_name: ep.friendly_name.clone(),
                        flow: ep.flow,
                        is_bluetooth: ep.is_bluetooth,
                        last_seen: Some(now),
                    },
                );
                changed = true;
            }
        }
        if changed {
            self.save(path);
        }
    }

    pub fn forget_endpoint(&mut self, endpoint_id: &str, path: &Path) {
        let removed_known = self.known_endpoints.remove(endpoint_id).is_some();
        let removed_allowed = self
            .allowed_endpoints
            .as_mut()
            .is_some_and(|set| set.remove(endpoint_id));
        if removed_known || removed_allowed {
            self.save(path);
        }
    }

    /// Migrates an orphaned pinned entry (same `root_exe_name`, old `.exe` missing on disk)
    /// to `new_app_key` when a new version of an auto-updating app spawns.
    pub fn migrate_orphaned_pin_if_needed(
        &mut self,
        new_app_key: &str,
        root_exe_name: Option<&str>,
        path: &Path,
    ) -> bool {
        if new_app_key.is_empty() || self.apps.contains_key(new_app_key) {
            return false;
        }
        let target_root = root_exe_name
            .filter(|r| !r.is_empty())
            .or_else(|| Path::new(new_app_key).file_name().and_then(|n| n.to_str()))
            .map(str::to_ascii_lowercase);
        let Some(target_root) = target_root else {
            return false;
        };

        let old_key = self
            .apps
            .iter()
            .find(|(old_key, cfg)| {
                if !cfg.pinned || old_key.as_str() == new_app_key {
                    return false;
                }
                let candidate_root = cfg
                    .root_exe_name
                    .as_deref()
                    .filter(|r| !r.is_empty())
                    .or_else(|| Path::new(old_key.as_str()).file_name().and_then(|n| n.to_str()))
                    .map(str::to_ascii_lowercase);
                candidate_root.as_deref() == Some(target_root.as_str())
                    && !Path::new(old_key.as_str()).is_file()
            })
            .map(|(k, _)| k.clone());

        let Some(old_key) = old_key else {
            return false;
        };
        if let Some(migrated) = self.apps.remove(&old_key) {
            self.apps.insert(new_app_key.to_string(), migrated);
            self.save(path);
            return true;
        }
        false
    }

    /// Applies saved per-app settings to `pid` (if present in `self.apps` and not yet applied),
    /// migrating any orphaned pinned entry for an updated executable path first.
    pub fn apply_to_pid(
        &mut self,
        enumerator: &AudioEnumerator,
        pid: u32,
        root_exe_name: Option<&str>,
        path: &Path,
        applied_pids: &mut HashSet<u32>,
        loopbacks: &mut LoopbackRegistry,
    ) {
        if pid == 0 || !applied_pids.insert(pid) {
            return;
        }
        let Some(key) = Self::key_for_pid(pid) else {
            return;
        };
        self.migrate_orphaned_pin_if_needed(&key, root_exe_name, path);
        let Some(settings) = self.apps.get(&key) else {
            return;
        };

        if let Some(ref ep_id) = settings.primary_endpoint_id {
            if let Ok(ap) = AppPolicyClient::new() {
                let _ = ap.set_app_endpoint(pid, DataFlow::Render, DeviceRole::Console, ep_id);
                let _ = ap.set_app_endpoint(pid, DataFlow::Render, DeviceRole::Multimedia, ep_id);
            }
        }

        let target_vol = settings
            .primary_endpoint_id
            .as_ref()
            .and_then(|ep_id| settings.output_volumes.get(ep_id).copied())
            .or(settings.volume);

        if let Ok(eps) = enumerator.list_active_endpoints(DataFlow::Render) {
            if target_vol.is_some() || settings.muted.is_some() {
                for ep in &eps {
                    if let Ok(sessions) = ep.sessions() {
                        for s in sessions {
                            if s.pid == pid {
                                if let Some(v) = target_vol {
                                    let _ = s.set_volume(v.clamp(0.0, 1.0));
                                }
                                if let Some(m) = settings.muted {
                                    let _ = s.set_mute(m);
                                }
                            }
                        }
                    }
                }
            }

            for sec in &settings.secondary_outputs {
                if loopbacks.contains(pid, &sec.endpoint_id) {
                    continue;
                }
                if let Some(ep) = eps.iter().find(|e| e.id == sec.endpoint_id) {
                    let vol = sec.volume.clamp(0.0, 1.0);
                    if let Ok(handle) = LoopbackTee::start(pid, ep, vol) {
                        loopbacks.insert_started(
                            pid,
                            sec.endpoint_id.clone(),
                            handle,
                            vol,
                            sec.muted,
                            1.0,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_settings_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("winsounddeck_test_{name}_{nanos}"))
            .join("app_settings.json")
    }

    #[test]
    fn save_persists_only_pinned_apps_and_preserves_visibility_flags() {
        let path = temp_settings_path("pinned_only");
        let mut store = AppSettingsStore {
            include_disconnected: true,
            allowed_endpoints: Some(["ep-1".to_string()].into_iter().collect()),
            ..Default::default()
        };

        store.apps.insert(
            "c:\\pinned.exe".to_string(),
            AppPersistentSettings {
                pinned: true,
                display_name: Some("Pinned".to_string()),
                volume: Some(0.8),
                ..Default::default()
            },
        );
        store.apps.insert(
            "c:\\ephemeral.exe".to_string(),
            AppPersistentSettings {
                pinned: false,
                display_name: Some("Ephemeral".to_string()),
                volume: Some(0.3),
                ..Default::default()
            },
        );

        store.save(&path);
        let reloaded = AppSettingsStore::load(&path);
        assert!(reloaded.include_disconnected);
        assert!(reloaded
            .allowed_endpoints
            .as_ref()
            .is_some_and(|s| s.contains("ep-1")));
        assert!(reloaded.apps.contains_key("c:\\pinned.exe"));
        assert!(!reloaded.apps.contains_key("c:\\ephemeral.exe"));

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn clear_unpinned_and_offline_upsert_work_by_app_key() {
        let path = temp_settings_path("clear_unpinned");
        let mut store = AppSettingsStore::default();

        store.upsert_by_key_or_pid(0, Some("c:\\offline.exe"), &path, |s| {
            s.volume = Some(0.5);
        });
        store.set_app_pinned(0, Some("c:\\pinned.exe"), true, &path);

        assert_eq!(store.apps.len(), 2);
        store.clear_unpinned();
        assert_eq!(store.apps.len(), 1);
        assert!(store.apps.contains_key("c:\\pinned.exe"));
        assert!(!store.apps.contains_key("c:\\offline.exe"));

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn remember_seen_sessions_ignores_pid_zero_and_populates_metadata() {
        let path = temp_settings_path("remember");
        let mut store = AppSettingsStore::default();
        let sessions = vec![
            SessionStatus {
                endpoint_id: "ep1".to_string(),
                pid: 0,
                app_key: "".to_string(),
                exe_name: "System Sounds".to_string(),
                root_exe_name: "System Sounds".to_string(),
                display_name: "System Sounds".to_string(),
                is_active: false,
                is_pinned: false,
                volume: 1.0,
                muted: false,
                saved_volumes: HashMap::new(),
            },
            SessionStatus {
                endpoint_id: "ep1".to_string(),
                pid: 1234,
                app_key: "c:\\vivaldi.exe".to_string(),
                exe_name: "vivaldi.exe".to_string(),
                root_exe_name: "vivaldi.exe".to_string(),
                display_name: "Vivaldi".to_string(),
                is_active: true,
                is_pinned: false,
                volume: 0.65,
                muted: false,
                saved_volumes: HashMap::new(),
            },
        ];

        store.remember_seen_sessions(&sessions, &path);
        assert_eq!(store.apps.len(), 1);
        let cfg = &store.apps["c:\\vivaldi.exe"];
        assert_eq!(cfg.display_name.as_deref(), Some("Vivaldi"));
        assert_eq!(cfg.primary_endpoint_id.as_deref(), Some("ep1"));
        assert_eq!(cfg.volume, Some(0.65));
    }

    #[test]
    fn remember_known_endpoints_caches_connected_devices_for_offline_reuse() {
        let path = temp_settings_path("known_endpoints");
        let mut store = AppSettingsStore::default();
        let eps = vec![
            EndpointStatus {
                id: "ep-dock".to_string(),
                friendly_name: "Dock Speakers".to_string(),
                flow: DataFlow::Render,
                volume: 0.7,
                muted: false,
                is_default_multimedia: true,
                is_default_communications: true,
                is_allowed: true,
                is_connected: true,
                is_bluetooth: false,
                last_seen: None,
            },
            EndpointStatus {
                id: "ep-stale".to_string(),
                friendly_name: "Disconnected Ghost".to_string(),
                flow: DataFlow::Render,
                volume: 1.0,
                muted: false,
                is_default_multimedia: false,
                is_default_communications: false,
                is_allowed: false,
                is_connected: false,
                is_bluetooth: false,
                last_seen: None,
            },
        ];

        store.remember_known_endpoints(&eps, &path);
        let reloaded = AppSettingsStore::load(&path);
        assert_eq!(reloaded.known_endpoints.len(), 1);
        assert_eq!(reloaded.known_endpoints["ep-dock"].friendly_name, "Dock Speakers");
        assert!(reloaded.known_endpoints["ep-dock"].last_seen.is_some());
        assert!(!reloaded.known_endpoints.contains_key("ep-stale"));

        let mut store2 = reloaded;
        store2.allowed_endpoints = Some(["ep-dock".to_string()].into_iter().collect());
        store2.forget_endpoint("ep-dock", &path);
        let reloaded2 = AppSettingsStore::load(&path);
        assert!(!reloaded2.known_endpoints.contains_key("ep-dock"));
        assert!(!reloaded2
            .allowed_endpoints
            .as_ref()
            .unwrap()
            .contains("ep-dock"));

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn migrate_orphaned_pin_moves_settings_when_old_exe_missing() {
        let path = temp_settings_path("migrate_missing");
        let mut store = AppSettingsStore::default();
        let old_key = r"C:\Users\test\AppData\Local\Discord\app-1.0.9001\Discord.exe";
        let new_key = r"C:\Users\test\AppData\Local\Discord\app-1.0.9002\Discord.exe";

        let mut output_volumes = HashMap::new();
        output_volumes.insert("ep-headset".to_string(), 0.45);
        output_volumes.insert("ep-speakers".to_string(), 0.25);

        store.apps.insert(
            old_key.to_string(),
            AppPersistentSettings {
                pinned: true,
                display_name: Some("Discord".to_string()),
                root_exe_name: Some("Discord.exe".to_string()),
                primary_endpoint_id: Some("ep-headset".to_string()),
                volume: Some(0.45),
                muted: Some(false),
                secondary_outputs: vec![SecondaryOutputSetting {
                    endpoint_id: "ep-speakers".to_string(),
                    volume: 0.25,
                    muted: false,
                }],
                output_volumes,
            },
        );

        let migrated =
            store.migrate_orphaned_pin_if_needed(new_key, Some("discord.exe"), &path);
        assert!(migrated);
        assert!(!store.apps.contains_key(old_key));
        let moved = store.apps.get(new_key).expect("migrated entry");
        assert!(moved.pinned);
        assert_eq!(moved.primary_endpoint_id.as_deref(), Some("ep-headset"));
        assert_eq!(moved.volume, Some(0.45));
        assert_eq!(moved.muted, Some(false));
        assert_eq!(moved.secondary_outputs.len(), 1);
        assert_eq!(moved.output_volumes.get("ep-speakers"), Some(&0.25));

        let reloaded = AppSettingsStore::load(&path);
        assert!(!reloaded.apps.contains_key(old_key));
        assert!(reloaded.apps.get(new_key).is_some_and(|s| s.pinned));

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn migrate_orphaned_pin_keeps_both_when_old_exe_still_exists() {
        let path = temp_settings_path("migrate_exists");
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir).unwrap();
        let existing_old_exe = dir.join("Discord.exe");
        fs::write(&existing_old_exe, b"stub").unwrap();
        let old_key = existing_old_exe.to_string_lossy().to_string();
        let new_key = r"C:\Other\Discord.exe";

        let mut store = AppSettingsStore::default();
        store.apps.insert(
            old_key.clone(),
            AppPersistentSettings {
                pinned: true,
                root_exe_name: Some("Discord.exe".to_string()),
                volume: Some(0.5),
                ..Default::default()
            },
        );

        let migrated =
            store.migrate_orphaned_pin_if_needed(new_key, Some("Discord.exe"), &path);
        assert!(!migrated);
        assert!(store.apps.contains_key(&old_key));
        assert!(!store.apps.contains_key(new_key));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn migrate_orphaned_pin_ignores_unpinned_or_already_present_entries() {
        let path = temp_settings_path("migrate_ignore");
        let mut store = AppSettingsStore::default();
        let old_unpinned = r"C:\Missing\v1\App.exe";
        let new_key = r"C:\Missing\v2\App.exe";

        store.apps.insert(
            old_unpinned.to_string(),
            AppPersistentSettings {
                pinned: false,
                root_exe_name: Some("App.exe".to_string()),
                volume: Some(0.3),
                ..Default::default()
            },
        );
        assert!(!store.migrate_orphaned_pin_if_needed(new_key, Some("App.exe"), &path));

        store.apps.insert(
            old_unpinned.to_string(),
            AppPersistentSettings {
                pinned: true,
                root_exe_name: Some("App.exe".to_string()),
                volume: Some(0.3),
                ..Default::default()
            },
        );
        store.apps.insert(
            new_key.to_string(),
            AppPersistentSettings {
                pinned: true,
                root_exe_name: Some("App.exe".to_string()),
                volume: Some(0.9),
                ..Default::default()
            },
        );
        assert!(!store.migrate_orphaned_pin_if_needed(new_key, Some("App.exe"), &path));
        assert_eq!(store.apps[new_key].volume, Some(0.9));
        assert!(store.apps.contains_key(old_unpinned));

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    fn test_endpoint(id: &str, friendly_name: &str, is_connected: bool) -> EndpointStatus {
        EndpointStatus {
            id: id.to_string(),
            friendly_name: friendly_name.to_string(),
            flow: DataFlow::Render,
            volume: 1.0,
            muted: false,
            is_default_multimedia: false,
            is_default_communications: false,
            is_allowed: true,
            is_connected,
            is_bluetooth: false,
            last_seen: None,
        }
    }

    #[test]
    fn remember_known_endpoints_marks_newly_connected_device_allowed_but_keeps_hidden_device_hidden() {
        let path = temp_settings_path("new_device_visible");
        let mut store = AppSettingsStore {
            allowed_endpoints: Some(["ep-existing".to_string()].into_iter().collect()),
            ..Default::default()
        };
        store.known_endpoints.insert(
            "ep-existing".to_string(),
            KnownEndpoint {
                friendly_name: "Existing".to_string(),
                flow: DataFlow::Render,
                is_bluetooth: false,
                last_seen: Some(100),
            },
        );
        store.known_endpoints.insert(
            "ep-hidden".to_string(),
            KnownEndpoint {
                friendly_name: "Previously Hidden".to_string(),
                flow: DataFlow::Render,
                is_bluetooth: false,
                last_seen: Some(100),
            },
        );

        let eps = vec![
            test_endpoint("ep-existing", "Existing", true),
            test_endpoint("ep-hidden", "Previously Hidden", true),
            test_endpoint("ep-brand-new", "New USB DAC", true),
            test_endpoint("ep-unplugged-new", "Stereo Mix", false),
        ];

        store.remember_known_endpoints(&eps, &path);

        let allowed = store.allowed_endpoints.as_ref().expect("allowlist present");
        assert!(allowed.contains("ep-existing"));
        assert!(
            allowed.contains("ep-brand-new"),
            "newly connected device should be auto-marked visible"
        );
        assert!(
            !allowed.contains("ep-hidden"),
            "previously hidden device must stay hidden on reconnect"
        );
        assert!(
            !allowed.contains("ep-unplugged-new"),
            "disconnected/disabled device must not be auto-marked visible"
        );
        assert!(store.known_endpoints.contains_key("ep-brand-new"));
        assert!(!store.known_endpoints.contains_key("ep-unplugged-new"));

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
