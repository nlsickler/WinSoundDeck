use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{DataFlow, DeviceRole, EndpointVolumeState, Result};

use super::backend::{PresetBackend, PresetEndpoint, PresetSession};
use super::engine::{
    apply_preset_with, handle_session_created_with, match_endpoint_index, resolve_rule_for_app,
    should_apply_default_endpoint,
};
use super::model::{AppRouteRule, AppVolumeRule, EndpointTarget, Preset, PresetConfig};

fn fake_err() -> windows::core::Error {
    windows::core::Error::from(windows::core::HRESULT(-1))
}

#[derive(Clone, Debug)]
struct MockSessionState {
    pid: u32,
    exe_name: String,
    root_exe_name: String,
    volume: f32,
    muted: bool,
}

#[derive(Clone, Debug)]
struct MockEndpointState {
    id: String,
    friendly_name: String,
    flow: DataFlow,
    volume: f32,
    muted: bool,
    sessions: Vec<MockSessionState>,
}

#[derive(Default)]
struct MockAudioState {
    endpoints: Vec<MockEndpointState>,
    defaults: HashMap<(DataFlow, DeviceRole), String>,
    default_set_calls: Vec<(String, DeviceRole)>,
    app_routes: HashMap<(u32, DataFlow, DeviceRole), String>,
    app_route_swd_calls: Vec<(u32, DataFlow, DeviceRole, String)>,
    failing_endpoints: HashSet<String>,
    failing_default_set_endpoints: HashSet<String>,
}

#[derive(Clone)]
struct MockBackend {
    state: Rc<RefCell<MockAudioState>>,
}

impl MockBackend {
    fn new(state: MockAudioState) -> Self {
        Self {
            state: Rc::new(RefCell::new(state)),
        }
    }
}

struct MockEndpoint {
    id: String,
    friendly_name: String,
    state: Rc<RefCell<MockAudioState>>,
}

struct MockSession {
    endpoint_id: String,
    pid: u32,
    exe_name: String,
    root_exe_name: String,
    state: Rc<RefCell<MockAudioState>>,
}

impl PresetSession for MockSession {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn exe_name(&self) -> &str {
        &self.exe_name
    }

    fn root_exe_name(&self) -> String {
        self.root_exe_name.clone()
    }

    fn volume(&self) -> Result<f32> {
        let st = self.state.borrow();
        let ep = st
            .endpoints
            .iter()
            .find(|e| e.id == self.endpoint_id)
            .ok_or_else(fake_err)?;
        let s = ep
            .sessions
            .iter()
            .find(|s| s.pid == self.pid)
            .ok_or_else(fake_err)?;
        Ok(s.volume)
    }

    fn is_muted(&self) -> Result<bool> {
        let st = self.state.borrow();
        let ep = st
            .endpoints
            .iter()
            .find(|e| e.id == self.endpoint_id)
            .ok_or_else(fake_err)?;
        let s = ep
            .sessions
            .iter()
            .find(|s| s.pid == self.pid)
            .ok_or_else(fake_err)?;
        Ok(s.muted)
    }

    fn set_volume(&self, volume: f32) -> Result<()> {
        let mut st = self.state.borrow_mut();
        let ep = st
            .endpoints
            .iter_mut()
            .find(|e| e.id == self.endpoint_id)
            .ok_or_else(fake_err)?;
        let s = ep
            .sessions
            .iter_mut()
            .find(|s| s.pid == self.pid)
            .ok_or_else(fake_err)?;
        s.volume = volume;
        Ok(())
    }

    fn set_mute(&self, muted: bool) -> Result<()> {
        let mut st = self.state.borrow_mut();
        let ep = st
            .endpoints
            .iter_mut()
            .find(|e| e.id == self.endpoint_id)
            .ok_or_else(fake_err)?;
        let s = ep
            .sessions
            .iter_mut()
            .find(|s| s.pid == self.pid)
            .ok_or_else(fake_err)?;
        s.muted = muted;
        Ok(())
    }
}

impl PresetEndpoint for MockEndpoint {
    type Session = MockSession;

    fn id(&self) -> &str {
        &self.id
    }

    fn friendly_name(&self) -> &str {
        &self.friendly_name
    }

    fn master_volume(&self) -> Result<EndpointVolumeState> {
        let st = self.state.borrow();
        if st.failing_endpoints.contains(&self.id) {
            return Err(fake_err());
        }
        let ep = st
            .endpoints
            .iter()
            .find(|e| e.id == self.id)
            .ok_or_else(fake_err)?;
        Ok(EndpointVolumeState {
            volume: ep.volume,
            muted: ep.muted,
        })
    }

    fn set_master_volume(&self, volume: f32) -> Result<()> {
        let mut st = self.state.borrow_mut();
        if st.failing_endpoints.contains(&self.id) {
            return Err(fake_err());
        }
        let ep = st
            .endpoints
            .iter_mut()
            .find(|e| e.id == self.id)
            .ok_or_else(fake_err)?;
        ep.volume = volume;
        Ok(())
    }

    fn set_master_mute(&self, muted: bool) -> Result<()> {
        let mut st = self.state.borrow_mut();
        if st.failing_endpoints.contains(&self.id) {
            return Err(fake_err());
        }
        let ep = st
            .endpoints
            .iter_mut()
            .find(|e| e.id == self.id)
            .ok_or_else(fake_err)?;
        ep.muted = muted;
        Ok(())
    }

    fn sessions(&self) -> Result<Vec<Self::Session>> {
        let st = self.state.borrow();
        if st.failing_endpoints.contains(&self.id) {
            return Err(fake_err());
        }
        let ep = st
            .endpoints
            .iter()
            .find(|e| e.id == self.id)
            .ok_or_else(fake_err)?;
        Ok(ep
            .sessions
            .iter()
            .map(|s| MockSession {
                endpoint_id: self.id.clone(),
                pid: s.pid,
                exe_name: s.exe_name.clone(),
                root_exe_name: s.root_exe_name.clone(),
                state: Rc::clone(&self.state),
            })
            .collect())
    }
}

impl PresetBackend for MockBackend {
    type Endpoint = MockEndpoint;

    fn prepare_policy(&self) -> Result<()> {
        Ok(())
    }

    fn prepare_app_policy(&self) -> Result<()> {
        Ok(())
    }

    fn list_active_endpoints(&self, flow: DataFlow) -> Result<Vec<Self::Endpoint>> {
        let st = self.state.borrow();
        Ok(st
            .endpoints
            .iter()
            .filter(|e| e.flow == flow)
            .map(|e| MockEndpoint {
                id: e.id.clone(),
                friendly_name: e.friendly_name.clone(),
                state: Rc::clone(&self.state),
            })
            .collect())
    }

    fn default_endpoint_id(&self, flow: DataFlow, role: DeviceRole) -> Result<String> {
        self.state
            .borrow()
            .defaults
            .get(&(flow, role))
            .cloned()
            .ok_or_else(fake_err)
    }

    fn set_default_endpoint(&self, endpoint_id: &str, role: DeviceRole) -> Result<()> {
        let mut st = self.state.borrow_mut();
        if st.failing_default_set_endpoints.contains(endpoint_id) {
            return Err(fake_err());
        }
        let flow = st
            .endpoints
            .iter()
            .find(|e| e.id == endpoint_id)
            .map(|e| e.flow)
            .ok_or_else(fake_err)?;
        st.default_set_calls.push((endpoint_id.to_string(), role));
        st.defaults.insert((flow, role), endpoint_id.to_string());
        Ok(())
    }

    fn get_app_endpoint(&self, pid: u32, flow: DataFlow, role: DeviceRole) -> Result<String> {
        self.state
            .borrow()
            .app_routes
            .get(&(pid, flow, role))
            .cloned()
            .ok_or_else(fake_err)
    }

    fn set_app_endpoint(
        &self,
        pid: u32,
        flow: DataFlow,
        role: DeviceRole,
        endpoint_id: &str,
    ) -> Result<()> {
        let mut st = self.state.borrow_mut();
        st.app_routes
            .insert((pid, flow, role), endpoint_id.to_string());
        Ok(())
    }

    fn set_app_endpoint_swd(
        &self,
        pid: u32,
        flow: DataFlow,
        role: DeviceRole,
        swd_id: &str,
    ) -> Result<()> {
        let mut st = self.state.borrow_mut();
        st.app_route_swd_calls
            .push((pid, flow, role, swd_id.to_string()));
        st.app_routes.insert((pid, flow, role), swd_id.to_string());
        Ok(())
    }
}

#[test]
fn preset_config_round_trips_json() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("winsounddeck_preset_test_{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("presets.json");

    let cfg = PresetConfig {
        version: "1.0.0".to_string(),
        active_preset_id: Some("call".to_string()),
        presets: vec![Preset {
            id: "call".to_string(),
            name: "Call".to_string(),
            endpoints: vec![EndpointTarget {
                flow: DataFlow::Render,
                endpoint_id: Some("ep1".to_string()),
                friendly_name_pattern: Some("Zone Vibe".to_string()),
                default_roles: vec![DeviceRole::Multimedia],
                master_volume: Some(0.8),
                master_mute: Some(false),
                default_fallback_volume: Some(0.5),
                app_rules: vec![AppVolumeRule {
                    executable_name: "Spotify.exe".to_string(),
                    target_volume_scalar: 0.4,
                    is_muted: false,
                }],
            }],
            app_routes: vec![],
            app_loopbacks: vec![],
        }],
    };

    cfg.save_to_file(&path).expect("save_to_file");
    let loaded = PresetConfig::load_from_file(&path).expect("load_from_file");
    assert_eq!(loaded.active_preset_id.as_deref(), Some("call"));
    assert_eq!(loaded.presets.len(), 1);
    assert_eq!(loaded.presets[0].endpoints[0].app_rules.len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn resolve_rule_for_app_matches_exact_root_and_fallback() {
    let target = EndpointTarget {
        flow: DataFlow::Render,
        endpoint_id: None,
        friendly_name_pattern: None,
        default_roles: vec![],
        master_volume: None,
        master_mute: None,
        default_fallback_volume: Some(0.35),
        app_rules: vec![AppVolumeRule {
            executable_name: "Spotify.exe".to_string(),
            target_volume_scalar: 0.6,
            is_muted: true,
        }],
    };

    assert_eq!(
        resolve_rule_for_app(&target, "spotify.exe", "spotify.exe"),
        Some((0.6, true))
    );
    assert_eq!(
        resolve_rule_for_app(&target, "helper.exe", "Spotify.exe"),
        Some((0.6, true))
    );
    assert_eq!(
        resolve_rule_for_app(&target, "vlc.exe", "vlc.exe"),
        Some((0.35, false))
    );
}

#[test]
fn match_endpoint_prefers_exact_id_then_case_insensitive_pattern() {
    let pool = [
        ("ep-1", "Speakers (Realtek)"),
        ("ep-2", "Headphones (Zone Vibe 100)"),
    ];
    assert_eq!(
        match_endpoint_index(pool, Some("ep-2"), Some("Realtek")),
        Some(1)
    );
    assert_eq!(
        match_endpoint_index(pool, Some("ep-missing"), Some("zone vibe")),
        Some(1)
    );
    assert_eq!(
        match_endpoint_index(pool, Some("ep-missing"), Some("nonexistent")),
        None
    );
}

#[test]
fn should_apply_default_endpoint_skips_matching_current_default() {
    assert!(!should_apply_default_endpoint(Some("ep-1"), "ep-1"));
    assert!(should_apply_default_endpoint(Some("ep-2"), "ep-1"));
    assert!(should_apply_default_endpoint(None, "ep-1"));
}

#[test]
fn apply_and_restore_captures_and_restores_full_snapshot() {
    let mut state = MockAudioState {
        endpoints: vec![
            MockEndpointState {
                id: "ep-1".to_string(),
                friendly_name: "Speakers (Realtek)".to_string(),
                flow: DataFlow::Render,
                volume: 0.9,
                muted: false,
                sessions: vec![MockSessionState {
                    pid: 101,
                    exe_name: "Spotify.exe".to_string(),
                    root_exe_name: "Spotify.exe".to_string(),
                    volume: 0.9,
                    muted: false,
                }],
            },
            MockEndpointState {
                id: "ep-2".to_string(),
                friendly_name: "Headphones (Zone Vibe 100)".to_string(),
                flow: DataFlow::Render,
                volume: 0.25,
                muted: true,
                sessions: vec![
                    MockSessionState {
                        pid: 202,
                        exe_name: "Discord.exe".to_string(),
                        root_exe_name: "Discord.exe".to_string(),
                        volume: 0.8,
                        muted: false,
                    },
                    MockSessionState {
                        pid: 303,
                        exe_name: "chrome.exe".to_string(),
                        root_exe_name: "chrome.exe".to_string(),
                        volume: 0.7,
                        muted: true,
                    },
                ],
            },
        ],
        ..Default::default()
    };
    state
        .defaults
        .insert((DataFlow::Render, DeviceRole::Console), "ep-1".to_string());
    state.defaults.insert(
        (DataFlow::Render, DeviceRole::Multimedia),
        "ep-1".to_string(),
    );
    state.app_routes.insert(
        (101, DataFlow::Render, DeviceRole::Console),
        "swd-orig-spotify".to_string(),
    );
    state.app_routes.insert(
        (101, DataFlow::Render, DeviceRole::Multimedia),
        "swd-orig-spotify".to_string(),
    );

    let backend = MockBackend::new(state);
    let preset = Preset {
        id: "call".to_string(),
        name: "Call".to_string(),
        endpoints: vec![EndpointTarget {
            flow: DataFlow::Render,
            endpoint_id: Some("ep-2".to_string()),
            friendly_name_pattern: None,
            default_roles: vec![DeviceRole::Console, DeviceRole::Multimedia],
            master_volume: Some(0.6),
            master_mute: Some(false),
            default_fallback_volume: Some(0.3),
            app_rules: vec![AppVolumeRule {
                executable_name: "Discord.exe".to_string(),
                target_volume_scalar: 0.5,
                is_muted: false,
            }],
        }],
        app_routes: vec![AppRouteRule {
            executable_name: "Spotify.exe".to_string(),
            flow: DataFlow::Render,
            roles: vec![],
            target_endpoint_id: Some("ep-2".to_string()),
            target_friendly_name_pattern: None,
        }],
        app_loopbacks: vec![],
    };

    let snapshot = apply_preset_with(&backend, &preset).expect("apply_preset_with");

    {
        let st = backend.state.borrow();
        assert_eq!(
            st.defaults.get(&(DataFlow::Render, DeviceRole::Console)),
            Some(&"ep-2".to_string())
        );
        assert_eq!(
            st.defaults.get(&(DataFlow::Render, DeviceRole::Multimedia)),
            Some(&"ep-2".to_string())
        );
        let ep2 = st.endpoints.iter().find(|e| e.id == "ep-2").unwrap();
        assert!((ep2.volume - 0.6).abs() < 1e-6);
        assert!(!ep2.muted);
        let discord = ep2.sessions.iter().find(|s| s.pid == 202).unwrap();
        assert!((discord.volume - 0.5).abs() < 1e-6);
        assert!(!discord.muted);
        let chrome = ep2.sessions.iter().find(|s| s.pid == 303).unwrap();
        assert!((chrome.volume - 0.3).abs() < 1e-6);
        assert!(!chrome.muted);
        assert_eq!(
            st.app_routes
                .get(&(101, DataFlow::Render, DeviceRole::Console)),
            Some(&"ep-2".to_string())
        );
        assert_eq!(
            st.app_routes
                .get(&(101, DataFlow::Render, DeviceRole::Multimedia)),
            Some(&"ep-2".to_string())
        );
    }

    snapshot.restore_with(&backend).expect("restore_with");

    {
        let st = backend.state.borrow();
        assert_eq!(
            st.defaults.get(&(DataFlow::Render, DeviceRole::Console)),
            Some(&"ep-1".to_string())
        );
        assert_eq!(
            st.defaults.get(&(DataFlow::Render, DeviceRole::Multimedia)),
            Some(&"ep-1".to_string())
        );
        let ep2 = st.endpoints.iter().find(|e| e.id == "ep-2").unwrap();
        assert!((ep2.volume - 0.25).abs() < 1e-6);
        assert!(ep2.muted);
        let discord = ep2.sessions.iter().find(|s| s.pid == 202).unwrap();
        assert!((discord.volume - 0.8).abs() < 1e-6);
        assert!(!discord.muted);
        let chrome = ep2.sessions.iter().find(|s| s.pid == 303).unwrap();
        assert!((chrome.volume - 0.7).abs() < 1e-6);
        assert!(chrome.muted);
        assert_eq!(
            st.app_route_swd_calls,
            vec![
                (
                    101,
                    DataFlow::Render,
                    DeviceRole::Console,
                    "swd-orig-spotify".to_string()
                ),
                (
                    101,
                    DataFlow::Render,
                    DeviceRole::Multimedia,
                    "swd-orig-spotify".to_string()
                ),
            ]
        );
    }
}

#[test]
fn apply_preset_skips_noop_set_default_endpoint_when_already_default() {
    let mut state = MockAudioState {
        endpoints: vec![MockEndpointState {
            id: "ep-1".to_string(),
            friendly_name: "Speakers".to_string(),
            flow: DataFlow::Render,
            volume: 0.5,
            muted: false,
            sessions: vec![],
        }],
        ..Default::default()
    };
    state.defaults.insert(
        (DataFlow::Render, DeviceRole::Multimedia),
        "ep-1".to_string(),
    );
    state.defaults.insert(
        (DataFlow::Render, DeviceRole::Communications),
        "ep-2".to_string(),
    );

    let backend = MockBackend::new(state);
    let preset = Preset {
        id: "p1".to_string(),
        name: "P1".to_string(),
        endpoints: vec![EndpointTarget {
            flow: DataFlow::Render,
            endpoint_id: Some("ep-1".to_string()),
            friendly_name_pattern: None,
            default_roles: vec![DeviceRole::Multimedia, DeviceRole::Communications],
            master_volume: None,
            master_mute: None,
            default_fallback_volume: None,
            app_rules: vec![],
        }],
        app_routes: vec![],
        app_loopbacks: vec![],
    };

    let snapshot = apply_preset_with(&backend, &preset).expect("apply_preset_with");
    assert_eq!(
        backend.state.borrow().default_set_calls,
        vec![("ep-1".to_string(), DeviceRole::Communications)]
    );
    assert_eq!(snapshot.default_roles.len(), 2);
}

#[test]
fn apply_preset_survives_mid_preset_endpoint_errors_and_continues() {
    let mut state = MockAudioState {
        endpoints: vec![
            MockEndpointState {
                id: "ep-fail".to_string(),
                friendly_name: "Disconnected BT".to_string(),
                flow: DataFlow::Render,
                volume: 0.5,
                muted: false,
                sessions: vec![],
            },
            MockEndpointState {
                id: "ep-ok".to_string(),
                friendly_name: "Speakers".to_string(),
                flow: DataFlow::Render,
                volume: 0.4,
                muted: true,
                sessions: vec![],
            },
        ],
        ..Default::default()
    };
    state.failing_endpoints.insert("ep-fail".to_string());
    state
        .failing_default_set_endpoints
        .insert("ep-fail".to_string());

    let backend = MockBackend::new(state);
    let preset = Preset {
        id: "resilient".to_string(),
        name: "Resilient".to_string(),
        endpoints: vec![
            EndpointTarget {
                flow: DataFlow::Render,
                endpoint_id: Some("ep-fail".to_string()),
                friendly_name_pattern: None,
                default_roles: vec![DeviceRole::Multimedia],
                master_volume: Some(0.9),
                master_mute: Some(false),
                default_fallback_volume: Some(0.5),
                app_rules: vec![],
            },
            EndpointTarget {
                flow: DataFlow::Render,
                endpoint_id: Some("ep-ok".to_string()),
                friendly_name_pattern: None,
                default_roles: vec![DeviceRole::Multimedia],
                master_volume: Some(0.75),
                master_mute: Some(false),
                default_fallback_volume: None,
                app_rules: vec![],
            },
        ],
        app_routes: vec![],
        app_loopbacks: vec![],
    };

    apply_preset_with(&backend, &preset).expect("should continue past failing endpoint");

    let st = backend.state.borrow();
    let ep_ok = st.endpoints.iter().find(|e| e.id == "ep-ok").unwrap();
    assert!((ep_ok.volume - 0.75).abs() < 1e-6);
    assert!(!ep_ok.muted);
    assert_eq!(
        st.defaults.get(&(DataFlow::Render, DeviceRole::Multimedia)),
        Some(&"ep-ok".to_string())
    );
}

#[test]
fn handle_session_created_applies_matching_rule_by_friendly_name_and_root_exe() {
    let state = MockAudioState {
        endpoints: vec![MockEndpointState {
            id: "ep-2".to_string(),
            friendly_name: "Headphones (Zone Vibe 100)".to_string(),
            flow: DataFlow::Render,
            volume: 0.5,
            muted: false,
            sessions: vec![MockSessionState {
                pid: 404,
                exe_name: "helper.exe".to_string(),
                root_exe_name: "Spotify.exe".to_string(),
                volume: 1.0,
                muted: false,
            }],
        }],
        ..Default::default()
    };
    let backend = MockBackend::new(state);
    let preset = Preset {
        id: "p".to_string(),
        name: "P".to_string(),
        endpoints: vec![EndpointTarget {
            flow: DataFlow::Render,
            endpoint_id: None,
            friendly_name_pattern: Some("zone vibe".to_string()),
            default_roles: vec![],
            master_volume: None,
            master_mute: None,
            default_fallback_volume: None,
            app_rules: vec![AppVolumeRule {
                executable_name: "Spotify.exe".to_string(),
                target_volume_scalar: 0.42,
                is_muted: true,
            }],
        }],
        app_routes: vec![],
        app_loopbacks: vec![],
    };

    let applied =
        handle_session_created_with(&backend, &preset, "ep-2", 404, "helper.exe", "Spotify.exe")
            .expect("handle_session_created_with");
    assert!(applied);

    let st = backend.state.borrow();
    let s = &st.endpoints[0].sessions[0];
    assert!((s.volume - 0.42).abs() < 1e-6);
    assert!(s.muted);

    let not_applied = handle_session_created_with(
        &backend,
        &preset,
        "ep-missing",
        404,
        "helper.exe",
        "Spotify.exe",
    )
    .expect("missing endpoint should return Ok(false)");
    assert!(!not_applied);
}

#[test]
fn apply_preset_with_app_route_matches_friendly_name_and_root_exe() {
    let state = MockAudioState {
        endpoints: vec![
            MockEndpointState {
                id: "ep-1".to_string(),
                friendly_name: "Speakers".to_string(),
                flow: DataFlow::Render,
                volume: 0.5,
                muted: false,
                sessions: vec![MockSessionState {
                    pid: 555,
                    exe_name: "renderer.exe".to_string(),
                    root_exe_name: "Teams.exe".to_string(),
                    volume: 0.8,
                    muted: false,
                }],
            },
            MockEndpointState {
                id: "ep-bt".to_string(),
                friendly_name: "Logi Zone Vibe 100".to_string(),
                flow: DataFlow::Render,
                volume: 0.5,
                muted: false,
                sessions: vec![],
            },
        ],
        ..Default::default()
    };
    let backend = MockBackend::new(state);
    let preset = Preset {
        id: "route".to_string(),
        name: "Route".to_string(),
        endpoints: vec![],
        app_routes: vec![AppRouteRule {
            executable_name: "teams.exe".to_string(),
            flow: DataFlow::Render,
            roles: vec![DeviceRole::Communications],
            target_endpoint_id: None,
            target_friendly_name_pattern: Some("zone vibe".to_string()),
        }],
        app_loopbacks: vec![],
    };

    apply_preset_with(&backend, &preset).expect("apply_preset_with");

    let st = backend.state.borrow();
    assert_eq!(
        st.app_routes
            .get(&(555, DataFlow::Render, DeviceRole::Communications)),
        Some(&"ep-bt".to_string())
    );
}
