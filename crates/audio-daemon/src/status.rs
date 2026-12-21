use std::collections::{HashMap, HashSet};
use std::path::Path;

use audio_core::ipc::{DaemonStatus, EndpointStatus, LoopbackStatus, SessionStatus};
use audio_core::{
    resolve_app_display_name, resolve_root_exe_name, AudioEndpoint, AudioEnumerator, DataFlow,
    DeviceRole, EndpointVolumeState,
};

use crate::app_settings::{AppSettingsStore, KnownEndpoint};
use crate::state::DaemonState;

const INTERNAL_EXES: &[&str] = &[
    "winsounddeck.exe",
    "winsounddeck-daemon.exe",
    "winsounddeck-cli.exe",
    "winsounddeck-uri.exe",
    "winsounddeck-portable.exe",
    "audio-ui.exe",
    "audio-daemon.exe",
];

pub(crate) fn is_internal_exe(exe_name: &str) -> bool {
    let lower = exe_name.to_ascii_lowercase();
    INTERNAL_EXES.contains(&lower.as_str())
}

fn is_internal_session(exe_name: &str, root_exe_name: &str) -> bool {
    is_internal_exe(exe_name) || is_internal_exe(root_exe_name)
}

pub fn is_pid_active(eps: &[AudioEndpoint], pid: u32) -> bool {
    eps.iter().any(|ep| {
        ep.sessions()
            .map(|sessions| sessions.into_iter().any(|s| s.pid == pid && s.is_active))
            .unwrap_or(false)
    })
}

pub fn find_primary_session(eps: &[AudioEndpoint], pid: u32) -> Option<(String, f32)> {
    let mut fallback: Option<(String, f32)> = None;
    for ep in eps {
        if let Ok(sessions) = ep.sessions() {
            for s in sessions {
                if s.pid == pid {
                    let vol = s.volume().unwrap_or(1.0);
                    if s.is_active {
                        return Some((ep.id.clone(), vol));
                    }
                    if fallback.is_none() {
                        fallback = Some((ep.id.clone(), vol));
                    }
                }
            }
        }
    }
    fallback
}

pub fn merge_daemon_state(mut status: DaemonStatus, state: &DaemonState) -> DaemonStatus {
    status.include_disconnected = state.app_settings.include_disconnected;

    merge_known_offline_endpoints(&mut status.endpoints, &state.app_settings.known_endpoints);
    state
        .app_settings
        .apply_allowed_flags(&mut status.endpoints);

    for ep in &mut status.endpoints {
        if ep.last_seen.is_none() {
            ep.last_seen = state
                .app_settings
                .known_endpoints
                .get(&ep.id)
                .and_then(|k| k.last_seen);
        }
    }

    let mut merged_loopbacks: Vec<LoopbackStatus> = state
        .loopbacks
        .iter()
        .map(|((pid, ep_id), lb)| LoopbackStatus {
            pid: *pid,
            app_key: AppSettingsStore::key_for_pid(*pid).unwrap_or_default(),
            target_endpoint_id: ep_id.clone(),
            volume: lb.volume,
            muted: lb.muted,
        })
        .collect();

    let mut seen_keys = HashSet::new();
    for s in &mut status.sessions {
        let key = if !s.app_key.is_empty() {
            s.app_key.clone()
        } else if let Some(k) = AppSettingsStore::key_for_pid(s.pid) {
            s.app_key = k.clone();
            k
        } else {
            continue;
        };
        seen_keys.insert(key.clone());
        let Some(cfg) = state.app_settings.apps.get(&key) else {
            continue;
        };
        s.is_pinned = cfg.pinned;
        s.saved_volumes = cfg.output_volumes.clone();
        for sec in &cfg.secondary_outputs {
            let ep_disconnected = status
                .endpoints
                .iter()
                .find(|e| e.id == sec.endpoint_id)
                .map(|e| !e.is_connected)
                .unwrap_or(false);
            if (!s.is_active || ep_disconnected)
                && !merged_loopbacks
                    .iter()
                    .any(|lb| lb.pid == s.pid && lb.target_endpoint_id == sec.endpoint_id)
            {
                merged_loopbacks.push(LoopbackStatus {
                    pid: s.pid,
                    app_key: key.clone(),
                    target_endpoint_id: sec.endpoint_id.clone(),
                    volume: sec.volume,
                    muted: sec.muted,
                });
            }
        }
        if !s.is_active {
            if let Some(ref ep_id) = cfg.primary_endpoint_id {
                s.endpoint_id = ep_id.clone();
            }
            if let Some(&v) = cfg.output_volumes.get(&s.endpoint_id) {
                s.volume = v;
            } else if let Some(v) = cfg.volume {
                s.volume = v;
            }
            if let Some(m) = cfg.muted {
                s.muted = m;
            }
        }
    }

    let fallback_render_id = status
        .endpoints
        .iter()
        .find(|e| e.flow == DataFlow::Render && e.is_default_multimedia)
        .or_else(|| status.endpoints.iter().find(|e| e.flow == DataFlow::Render))
        .map(|e| e.id.clone())
        .unwrap_or_default();

    let mut offline_sessions: Vec<SessionStatus> = Vec::new();
    for (key, cfg) in &state.app_settings.apps {
        if seen_keys.contains(key) {
            continue;
        }
        let primary_ep = cfg
            .primary_endpoint_id
            .clone()
            .unwrap_or_else(|| fallback_render_id.clone());
        let vol = cfg
            .output_volumes
            .get(&primary_ep)
            .copied()
            .or(cfg.volume)
            .unwrap_or(1.0);
        let muted = cfg.muted.unwrap_or(false);
        let fallback_exe = Path::new(key)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(key.as_str())
            .to_string();
        let root_exe_name = cfg.root_exe_name.clone().unwrap_or(fallback_exe);
        let display_name = cfg
            .display_name
            .clone()
            .unwrap_or_else(|| root_exe_name.clone());

        for sec in &cfg.secondary_outputs {
            merged_loopbacks.push(LoopbackStatus {
                pid: 0,
                app_key: key.clone(),
                target_endpoint_id: sec.endpoint_id.clone(),
                volume: sec.volume,
                muted: sec.muted,
            });
        }

        offline_sessions.push(SessionStatus {
            endpoint_id: primary_ep,
            pid: 0,
            app_key: key.clone(),
            exe_name: root_exe_name.clone(),
            root_exe_name,
            display_name,
            is_active: false,
            is_pinned: cfg.pinned,
            volume: vol,
            muted,
            saved_volumes: cfg.output_volumes.clone(),
        });
    }
    offline_sessions.sort_by(|a, b| {
        a.display_name
            .to_ascii_lowercase()
            .cmp(&b.display_name.to_ascii_lowercase())
    });
    status.sessions.extend(offline_sessions);

    status.loopbacks = merged_loopbacks;
    status
}

fn resolve_default(
    enumerator: &AudioEnumerator,
    default_endpoints: &HashMap<(DataFlow, DeviceRole), String>,
    flow: DataFlow,
    role: DeviceRole,
) -> String {
    default_endpoints
        .get(&(flow, role))
        .cloned()
        .or_else(|| enumerator.default_endpoint_id(flow, role).ok())
        .unwrap_or_default()
}

pub fn collect_raw_status(
    enumerator: &AudioEnumerator,
    active_preset_id: Option<String>,
    default_endpoints: &HashMap<(DataFlow, DeviceRole), String>,
) -> audio_core::Result<DaemonStatus> {
    let def_render_mm = resolve_default(
        enumerator,
        default_endpoints,
        DataFlow::Render,
        DeviceRole::Multimedia,
    );
    let def_render_comm = resolve_default(
        enumerator,
        default_endpoints,
        DataFlow::Render,
        DeviceRole::Communications,
    );
    let def_cap_mm = resolve_default(
        enumerator,
        default_endpoints,
        DataFlow::Capture,
        DeviceRole::Multimedia,
    );
    let def_cap_comm = resolve_default(
        enumerator,
        default_endpoints,
        DataFlow::Capture,
        DeviceRole::Communications,
    );

    let mut endpoints = Vec::new();
    let mut sessions_by_pid: HashMap<u32, (bool, SessionStatus)> = HashMap::new();
    let mut session_order: Vec<u32> = Vec::new();

    for flow in [DataFlow::Render, DataFlow::Capture] {
        for ep in enumerator.list_endpoints(flow, true)? {
            let vol_state = if ep.is_connected {
                ep.master_volume().unwrap_or(EndpointVolumeState {
                    volume: 1.0,
                    muted: false,
                })
            } else {
                EndpointVolumeState {
                    volume: 1.0,
                    muted: false,
                }
            };
            let (mm_id, comm_id) = match flow {
                DataFlow::Render => (&def_render_mm, &def_render_comm),
                DataFlow::Capture => (&def_cap_mm, &def_cap_comm),
            };
            endpoints.push(EndpointStatus {
                id: ep.id.clone(),
                friendly_name: ep.friendly_name.clone(),
                flow,
                volume: vol_state.volume,
                muted: vol_state.muted,
                is_default_multimedia: ep.id == *mm_id,
                is_default_communications: ep.id == *comm_id,
                is_allowed: true,
                is_connected: ep.is_connected,
                is_bluetooth: ep.is_bluetooth,
                last_seen: None,
            });

            if flow != DataFlow::Render || !ep.is_connected {
                continue;
            }
            let Ok(ep_sessions) = ep.sessions() else {
                continue;
            };
            for s in ep_sessions {
                let root_exe_name =
                    resolve_root_exe_name(s.pid).unwrap_or_else(|| s.exe_name.clone());
                if is_internal_session(&s.exe_name, &root_exe_name) {
                    continue;
                }
                if let Some((existing_active, _)) = sessions_by_pid.get(&s.pid) {
                    if *existing_active || !s.is_active {
                        continue;
                    }
                } else {
                    session_order.push(s.pid);
                }
                let vol = s.volume().unwrap_or(1.0);
                let muted = s.is_muted().unwrap_or(false);
                let display_name =
                    resolve_app_display_name(s.pid).unwrap_or_else(|| root_exe_name.clone());
                sessions_by_pid.insert(
                    s.pid,
                    (
                        s.is_active,
                        SessionStatus {
                            endpoint_id: ep.id.clone(),
                            pid: s.pid,
                            app_key: AppSettingsStore::key_for_pid(s.pid).unwrap_or_default(),
                            exe_name: s.exe_name,
                            root_exe_name,
                            display_name,
                            is_active: s.is_active,
                            is_pinned: false,
                            volume: vol,
                            muted,
                            saved_volumes: HashMap::new(),
                        },
                    ),
                );
            }
        }
    }

    let sessions = session_order
        .into_iter()
        .filter_map(|pid| sessions_by_pid.remove(&pid).map(|(_, st)| st))
        .collect();

    Ok(DaemonStatus {
        active_preset_id,
        endpoints,
        sessions,
        loopbacks: Vec::new(),
        include_disconnected: false,
    })
}

fn merge_known_offline_endpoints(
    endpoints: &mut Vec<EndpointStatus>,
    known: &HashMap<String, KnownEndpoint>,
) {
    let present: HashSet<String> = endpoints.iter().map(|e| e.id.clone()).collect();
    for (id, meta) in known {
        if present.contains(id) {
            continue;
        }
        endpoints.push(EndpointStatus {
            id: id.clone(),
            friendly_name: meta.friendly_name.clone(),
            flow: meta.flow,
            volume: 1.0,
            muted: false,
            is_default_multimedia: false,
            is_default_communications: false,
            is_allowed: true,
            is_connected: false,
            is_bluetooth: meta.is_bluetooth,
            last_seen: meta.last_seen,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_known_offline_endpoints_adds_missing_without_duplicating_live() {
        let mut endpoints = vec![EndpointStatus {
            id: "live-1".to_string(),
            friendly_name: "Live Speakers".to_string(),
            flow: DataFlow::Render,
            volume: 0.5,
            muted: false,
            is_default_multimedia: true,
            is_default_communications: true,
            is_allowed: true,
            is_connected: true,
            is_bluetooth: false,
            last_seen: Some(1000),
        }];
        let mut known = HashMap::new();
        known.insert(
            "live-1".to_string(),
            KnownEndpoint {
                friendly_name: "Old Name".to_string(),
                flow: DataFlow::Render,
                is_bluetooth: false,
                last_seen: Some(500),
            },
        );
        known.insert(
            "dock-usb".to_string(),
            KnownEndpoint {
                friendly_name: "Dock Audio".to_string(),
                flow: DataFlow::Render,
                is_bluetooth: true,
                last_seen: Some(900),
            },
        );

        merge_known_offline_endpoints(&mut endpoints, &known);
        assert_eq!(endpoints.len(), 2);
        assert_eq!(endpoints[0].friendly_name, "Live Speakers");
        assert!(endpoints[0].is_connected);
        assert_eq!(endpoints[1].id, "dock-usb");
        assert_eq!(endpoints[1].friendly_name, "Dock Audio");
        assert!(!endpoints[1].is_connected);
        assert!(endpoints[1].is_bluetooth);
        assert_eq!(endpoints[1].last_seen, Some(900));
    }

    #[test]
    fn is_internal_exe_matches_new_and_legacy_names_case_insensitively() {
        for name in [
            "WinSoundDeck.exe",
            "winsounddeck.exe",
            "winsounddeck-daemon.exe",
            "WinSoundDeck-Daemon.EXE",
            "winsounddeck-cli.exe",
            "WinSoundDeck-Portable.exe",
            "audio-ui.exe",
            "AUDIO-DAEMON.EXE",
        ] {
            assert!(is_internal_exe(name), "expected internal exe: {name}");
        }
        for name in ["spotify.exe", "discord.exe", "explorer.exe"] {
            assert!(!is_internal_exe(name), "unexpected internal exe: {name}");
        }
    }
}
