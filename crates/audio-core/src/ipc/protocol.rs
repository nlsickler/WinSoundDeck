use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{DataFlow, DeviceRole};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcRequest {
    Ping,
    GetStatus,
    GetPeaks,
    ListPresets,
    ApplyPreset {
        id: String,
    },
    SaveCurrentAsPreset {
        name: String,
    },
    DeletePreset {
        id: String,
    },
    RenamePreset {
        id: String,
        new_name: String,
    },
    ReorderPresets {
        ids: Vec<String>,
    },
    ClearActivePreset,
    SetEndpointVolume {
        flow: DataFlow,
        endpoint_id: String,
        volume: f32,
    },
    SetEndpointMute {
        flow: DataFlow,
        endpoint_id: String,
        muted: bool,
    },
    SetSessionMute {
        endpoint_id: String,
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        muted: bool,
    },
    RouteApp {
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        flow: DataFlow,
        endpoint_id: String,
    },
    StartLoopback {
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        target_endpoint_id: String,
        volume: f32,
    },
    StopLoopback {
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        target_endpoint_id: String,
    },
    SetAppOutputVolume {
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        endpoint_id: String,
        volume: f32,
        finalize: bool,
    },
    SetAppPinned {
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        pinned: bool,
    },
    ClearUnpinnedApps,
    SetEndpointAllowed {
        endpoint_id: String,
        allowed: bool,
    },
    ForgetEndpoint {
        endpoint_id: String,
    },
    ForgetOfflineEndpoints,
    SetDefaultEndpoint {
        endpoint_id: String,
        role: DeviceRole,
    },
    SetIncludeDisconnected {
        include: bool,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointStatus {
    pub id: String,
    pub friendly_name: String,
    pub flow: DataFlow,
    pub volume: f32,
    pub muted: bool,
    pub is_default_multimedia: bool,
    pub is_default_communications: bool,
    #[serde(default = "default_true")]
    pub is_allowed: bool,
    #[serde(default = "default_true")]
    pub is_connected: bool,
    #[serde(default)]
    pub is_bluetooth: bool,
    #[serde(default)]
    pub last_seen: Option<u64>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionStatus {
    pub endpoint_id: String,
    pub pid: u32,
    #[serde(default)]
    pub app_key: String,
    pub exe_name: String,
    pub root_exe_name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub is_pinned: bool,
    pub volume: f32,
    pub muted: bool,
    #[serde(default)]
    pub saved_volumes: HashMap<String, f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoopbackStatus {
    pub pid: u32,
    #[serde(default)]
    pub app_key: String,
    pub target_endpoint_id: String,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub active_preset_id: Option<String>,
    pub endpoints: Vec<EndpointStatus>,
    pub sessions: Vec<SessionStatus>,
    #[serde(default)]
    pub loopbacks: Vec<LoopbackStatus>,
    #[serde(default)]
    pub include_disconnected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetSummary {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PeakLevels {
    pub endpoints: HashMap<String, f32>,
    pub sessions: HashMap<String, f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcResponse {
    Pong,
    Status(DaemonStatus),
    Peaks(PeakLevels),
    Presets {
        active_preset_id: Option<String>,
        presets: Vec<PresetSummary>,
    },
    Ok,
    Error {
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_request_round_trips_with_optional_app_key() {
        let legacy_json = r#"{"type":"set_app_output_volume","pid":42,"endpoint_id":"ep1","volume":0.75,"finalize":true}"#;
        let parsed: IpcRequest = serde_json::from_str(legacy_json).expect("deserialize legacy");
        match parsed {
            IpcRequest::SetAppOutputVolume {
                pid,
                app_key,
                endpoint_id,
                volume,
                finalize,
            } => {
                assert_eq!(pid, 42);
                assert_eq!(app_key, None);
                assert_eq!(endpoint_id, "ep1");
                assert!((volume - 0.75).abs() < f32::EPSILON);
                assert!(finalize);
            }
            other => panic!("unexpected variant: {other:?}"),
        }

        let pinned_req = IpcRequest::SetAppPinned {
            pid: 0,
            app_key: Some("c:\\app.exe".to_string()),
            pinned: true,
        };
        let encoded = serde_json::to_string(&pinned_req).expect("serialize");
        let decoded: IpcRequest = serde_json::from_str(&encoded).expect("deserialize");
        assert!(matches!(
            decoded,
            IpcRequest::SetAppPinned {
                pid: 0,
                app_key: Some(_),
                pinned: true
            }
        ));
    }

    #[test]
    fn peak_levels_response_round_trips() {
        let mut peaks = PeakLevels::default();
        peaks.endpoints.insert("ep-render".to_string(), 0.42);
        peaks.sessions.insert("8484".to_string(), 0.28);

        let resp = IpcResponse::Peaks(peaks);
        let json = serde_json::to_string(&resp).expect("serialize");
        let decoded: IpcResponse = serde_json::from_str(&json).expect("deserialize");
        match decoded {
            IpcResponse::Peaks(p) => {
                assert!((p.endpoints["ep-render"] - 0.42).abs() < 1e-6);
                assert!((p.sessions["8484"] - 0.28).abs() < 1e-6);
            }
            other => panic!("unexpected response: {other:?}"),
        }
    }
}
