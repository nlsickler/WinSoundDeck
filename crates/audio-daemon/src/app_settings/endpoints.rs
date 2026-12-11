use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use audio_core::ipc::EndpointStatus;

use super::{AppSettingsStore, KnownEndpoint};

impl AppSettingsStore {
    pub fn apply_allowed_flags(&self, endpoints: &mut [EndpointStatus]) {
        for ep in endpoints {
            ep.is_allowed = match self.allowed_endpoints {
                Some(ref set) => set.contains(&ep.id),
                None => ep.is_connected,
            };
        }
    }

    pub fn remember_known_endpoints(&mut self, endpoints: &[EndpointStatus], path: &Path) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut changed = false;
        for ep in endpoints {
            if !ep.is_connected
                || ep.id.is_empty()
                || ep.friendly_name.is_empty()
                || ep.friendly_name == "<unknown>"
            {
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
}

#[cfg(test)]
mod tests {
    use std::fs;

    use audio_core::DataFlow;

    use super::*;
    use crate::app_settings::tests::temp_settings_path;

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
            test_endpoint("ep-stale", "Disconnected Ghost", false),
        ];

        store.remember_known_endpoints(&eps, &path);
        let reloaded = AppSettingsStore::load(&path);
        assert_eq!(reloaded.known_endpoints.len(), 1);
        assert_eq!(
            reloaded.known_endpoints["ep-dock"].friendly_name,
            "Dock Speakers"
        );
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
    fn remember_known_endpoints_marks_newly_connected_device_allowed_but_keeps_hidden_device_hidden(
    ) {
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
