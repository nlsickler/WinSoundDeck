use std::cell::RefCell;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{
    resolve_root_exe_name, AppPolicyClient, AudioEndpoint, AudioEnumerator, AudioSession, DataFlow,
    DeviceRole, EndpointVolumeState, PolicyClient, Result,
};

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

/// Abstracted audio session operations for deterministic `PresetEngine` testing.
pub(crate) trait PresetSession {
    fn pid(&self) -> u32;
    fn exe_name(&self) -> &str;
    fn root_exe_name(&self) -> String;
    fn volume(&self) -> Result<f32>;
    fn is_muted(&self) -> Result<bool>;
    fn set_volume(&self, volume: f32) -> Result<()>;
    fn set_mute(&self, muted: bool) -> Result<()>;
}

/// Abstracted audio endpoint operations for deterministic `PresetEngine` testing.
pub(crate) trait PresetEndpoint {
    type Session: PresetSession;

    fn id(&self) -> &str;
    fn friendly_name(&self) -> &str;
    fn master_volume(&self) -> Result<EndpointVolumeState>;
    fn set_master_volume(&self, volume: f32) -> Result<()>;
    fn set_master_mute(&self, muted: bool) -> Result<()>;
    fn sessions(&self) -> Result<Vec<Self::Session>>;
}

/// Abstracted enumerator and policy operations for deterministic `PresetEngine` testing.
pub(crate) trait PresetBackend {
    type Endpoint: PresetEndpoint;

    fn prepare_policy(&self) -> Result<()>;
    fn prepare_app_policy(&self) -> Result<()>;
    fn list_active_endpoints(&self, flow: DataFlow) -> Result<Vec<Self::Endpoint>>;
    fn default_endpoint_id(&self, flow: DataFlow, role: DeviceRole) -> Result<String>;
    fn set_default_endpoint(&self, endpoint_id: &str, role: DeviceRole) -> Result<()>;
    fn get_app_endpoint(&self, pid: u32, flow: DataFlow, role: DeviceRole) -> Result<String>;
    fn set_app_endpoint(
        &self,
        pid: u32,
        flow: DataFlow,
        role: DeviceRole,
        endpoint_id: &str,
    ) -> Result<()>;
    fn set_app_endpoint_swd(
        &self,
        pid: u32,
        flow: DataFlow,
        role: DeviceRole,
        swd_id: &str,
    ) -> Result<()>;
}

impl PresetSession for AudioSession {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn exe_name(&self) -> &str {
        &self.exe_name
    }

    fn root_exe_name(&self) -> String {
        resolve_root_exe_name(self.pid).unwrap_or_else(|| self.exe_name.clone())
    }

    fn volume(&self) -> Result<f32> {
        AudioSession::volume(self)
    }

    fn is_muted(&self) -> Result<bool> {
        AudioSession::is_muted(self)
    }

    fn set_volume(&self, volume: f32) -> Result<()> {
        AudioSession::set_volume(self, volume)
    }

    fn set_mute(&self, muted: bool) -> Result<()> {
        AudioSession::set_mute(self, muted)
    }
}

impl PresetEndpoint for AudioEndpoint {
    type Session = AudioSession;

    fn id(&self) -> &str {
        &self.id
    }

    fn friendly_name(&self) -> &str {
        &self.friendly_name
    }

    fn master_volume(&self) -> Result<EndpointVolumeState> {
        AudioEndpoint::master_volume(self)
    }

    fn set_master_volume(&self, volume: f32) -> Result<()> {
        AudioEndpoint::set_master_volume(self, volume)
    }

    fn set_master_mute(&self, muted: bool) -> Result<()> {
        AudioEndpoint::set_master_mute(self, muted)
    }

    fn sessions(&self) -> Result<Vec<Self::Session>> {
        AudioEndpoint::sessions(self)
    }
}

struct WasapiPresetBackend<'a> {
    enumerator: &'a AudioEnumerator,
    policy: RefCell<Option<PolicyClient>>,
    app_policy: RefCell<Option<AppPolicyClient>>,
}

impl<'a> WasapiPresetBackend<'a> {
    fn new(enumerator: &'a AudioEnumerator) -> Self {
        Self {
            enumerator,
            policy: RefCell::new(None),
            app_policy: RefCell::new(None),
        }
    }

    fn with_policy<T>(&self, f: impl FnOnce(&PolicyClient) -> Result<T>) -> Result<T> {
        let mut slot = self.policy.borrow_mut();
        if slot.is_none() {
            *slot = Some(PolicyClient::new()?);
        }
        f(slot.as_ref().expect("policy initialized"))
    }

    fn with_app_policy<T>(&self, f: impl FnOnce(&AppPolicyClient) -> Result<T>) -> Result<T> {
        let mut slot = self.app_policy.borrow_mut();
        if slot.is_none() {
            *slot = Some(AppPolicyClient::new()?);
        }
        f(slot.as_ref().expect("app policy initialized"))
    }
}

impl PresetBackend for WasapiPresetBackend<'_> {
    type Endpoint = AudioEndpoint;

    fn prepare_policy(&self) -> Result<()> {
        self.with_policy(|_| Ok(()))
    }

    fn prepare_app_policy(&self) -> Result<()> {
        self.with_app_policy(|_| Ok(()))
    }

    fn list_active_endpoints(&self, flow: DataFlow) -> Result<Vec<Self::Endpoint>> {
        self.enumerator.list_active_endpoints(flow)
    }

    fn default_endpoint_id(&self, flow: DataFlow, role: DeviceRole) -> Result<String> {
        self.enumerator.default_endpoint_id(flow, role)
    }

    fn set_default_endpoint(&self, endpoint_id: &str, role: DeviceRole) -> Result<()> {
        self.with_policy(|p| p.set_default_endpoint(endpoint_id, role))
    }

    fn get_app_endpoint(&self, pid: u32, flow: DataFlow, role: DeviceRole) -> Result<String> {
        self.with_app_policy(|p| p.get_app_endpoint(pid, flow, role))
    }

    fn set_app_endpoint(
        &self,
        pid: u32,
        flow: DataFlow,
        role: DeviceRole,
        endpoint_id: &str,
    ) -> Result<()> {
        self.with_app_policy(|p| p.set_app_endpoint(pid, flow, role, endpoint_id))
    }

    fn set_app_endpoint_swd(
        &self,
        pid: u32,
        flow: DataFlow,
        role: DeviceRole,
        swd_id: &str,
    ) -> Result<()> {
        self.with_app_policy(|p| p.set_app_endpoint_swd(pid, flow, role, swd_id))
    }
}

/// Captures pre-preset OS defaults, endpoint master levels, and session levels for clean undo.
pub struct PresetSnapshot {
    default_roles: Vec<(DeviceRole, DataFlow, String)>,
    endpoint_volumes: Vec<(DataFlow, String, EndpointVolumeState)>,
    session_volumes: Vec<(DataFlow, String, u32, f32, bool)>,
    app_routes: Vec<(u32, DataFlow, DeviceRole, String)>,
}

impl PresetSnapshot {
    pub fn restore(self, enumerator: &AudioEnumerator) -> Result<()> {
        let backend = WasapiPresetBackend::new(enumerator);
        self.restore_with(&backend)
    }

    pub(crate) fn restore_with<B: PresetBackend>(self, backend: &B) -> Result<()> {
        if !self.app_routes.is_empty() && backend.prepare_app_policy().is_ok() {
            for (pid, flow, role, orig_swd) in self.app_routes {
                let _ = backend.set_app_endpoint_swd(pid, flow, role, &orig_swd);
            }
        }

        if !self.default_roles.is_empty() {
            backend.prepare_policy()?;
            for (role, _flow, orig_id) in self.default_roles {
                let _ = backend.set_default_endpoint(&orig_id, role);
            }
        }

        for (flow, ep_id, state) in self.endpoint_volumes {
            if let Some(ep) = find_endpoint_by_id(backend, flow, &ep_id)? {
                let _ = ep.set_master_volume(state.volume);
                let _ = ep.set_master_mute(state.muted);
            }
        }

        for (flow, ep_id, pid, vol, muted) in self.session_volumes {
            if let Some(ep) = find_endpoint_by_id(backend, flow, &ep_id)? {
                if let Ok(sessions) = ep.sessions() {
                    for s in sessions.into_iter().filter(|s| s.pid() == pid) {
                        let _ = s.set_volume(vol);
                        let _ = s.set_mute(muted);
                    }
                }
            }
        }

        Ok(())
    }
}

/// Deterministic enforcement engine for multi-endpoint `Preset` configurations.
pub struct PresetEngine<'a> {
    enumerator: &'a AudioEnumerator,
}

impl<'a> PresetEngine<'a> {
    pub fn new(enumerator: &'a AudioEnumerator) -> Self {
        Self { enumerator }
    }

    pub fn apply_preset(&self, preset: &Preset) -> Result<PresetSnapshot> {
        let backend = WasapiPresetBackend::new(self.enumerator);
        apply_preset_with(&backend, preset)
    }

    /// Reactive catch for `AudioEvent::SessionCreated`: applies matching preset rules to the new session.
    pub fn handle_session_created(
        &self,
        preset: &Preset,
        endpoint_id: &str,
        pid: u32,
        exe_name: &str,
        root_exe_name: &str,
    ) -> Result<bool> {
        let backend = WasapiPresetBackend::new(self.enumerator);
        handle_session_created_with(&backend, preset, endpoint_id, pid, exe_name, root_exe_name)
    }
}

pub(crate) fn apply_preset_with<B: PresetBackend>(
    backend: &B,
    preset: &Preset,
) -> Result<PresetSnapshot> {
    let render_eps = backend.list_active_endpoints(DataFlow::Render)?;
    let capture_eps = backend.list_active_endpoints(DataFlow::Capture)?;

    let mut snapshot = PresetSnapshot {
        default_roles: Vec::new(),
        endpoint_volumes: Vec::new(),
        session_volumes: Vec::new(),
        app_routes: Vec::new(),
    };

    backend.prepare_policy()?;

    for target in &preset.endpoints {
        let pool = endpoint_pool(target.flow, &render_eps, &capture_eps);
        let Some(ep) = match_endpoint(
            pool,
            target.endpoint_id.as_deref(),
            target.friendly_name_pattern.as_deref(),
        ) else {
            continue;
        };
        apply_endpoint_target(backend, ep, target, &mut snapshot);
    }

    if !preset.app_routes.is_empty() {
        backend.prepare_app_policy()?;
        for route in &preset.app_routes {
            let pool = endpoint_pool(route.flow, &render_eps, &capture_eps);
            apply_app_route(backend, pool, route, &mut snapshot);
        }
    }

    Ok(snapshot)
}

fn endpoint_pool<'a, E>(flow: DataFlow, render_eps: &'a [E], capture_eps: &'a [E]) -> &'a [E] {
    match flow {
        DataFlow::Render => render_eps,
        DataFlow::Capture => capture_eps,
    }
}

fn apply_endpoint_target<B: PresetBackend>(
    backend: &B,
    ep: &B::Endpoint,
    target: &EndpointTarget,
    snapshot: &mut PresetSnapshot,
) {
    for &role in &target.default_roles {
        let orig_id = backend.default_endpoint_id(target.flow, role).ok();
        if let Some(ref id) = orig_id {
            snapshot.default_roles.push((role, target.flow, id.clone()));
        }
        if !should_apply_default_endpoint(orig_id.as_deref(), ep.id()) {
            continue;
        }
        if let Err(e) = backend.set_default_endpoint(ep.id(), role) {
            crate::log_warn!(
                "apply_preset: failed to set default {:?} for '{}': {e}",
                role,
                ep.friendly_name()
            );
        }
    }

    if target.master_volume.is_some() || target.master_mute.is_some() {
        if let Ok(orig_state) = ep.master_volume() {
            snapshot
                .endpoint_volumes
                .push((target.flow, ep.id().to_string(), orig_state));
        }
        if let Some(vol) = target.master_volume {
            if let Err(e) = ep.set_master_volume(vol) {
                crate::log_warn!(
                    "apply_preset: failed to set volume for '{}': {e}",
                    ep.friendly_name()
                );
            }
        }
        if let Some(mute) = target.master_mute {
            if let Err(e) = ep.set_master_mute(mute) {
                crate::log_warn!(
                    "apply_preset: failed to set mute for '{}': {e}",
                    ep.friendly_name()
                );
            }
        }
    }

    if target.flow == DataFlow::Render
        && (!target.app_rules.is_empty() || target.default_fallback_volume.is_some())
    {
        if let Ok(sessions) = ep.sessions() {
            for session in sessions {
                let root = session.root_exe_name();
                if let Some((vol, muted)) = resolve_rule_for_app(target, session.exe_name(), &root)
                {
                    if let (Ok(orig_v), Ok(orig_m)) = (session.volume(), session.is_muted()) {
                        snapshot.session_volumes.push((
                            target.flow,
                            ep.id().to_string(),
                            session.pid(),
                            orig_v,
                            orig_m,
                        ));
                    }
                    let _ = session.set_volume(vol);
                    let _ = session.set_mute(muted);
                }
            }
        }
    }
}

fn apply_app_route<B: PresetBackend>(
    backend: &B,
    pool: &[B::Endpoint],
    route: &AppRouteRule,
    snapshot: &mut PresetSnapshot,
) {
    let Some(target_ep) = match_endpoint(
        pool,
        route.target_endpoint_id.as_deref(),
        route.target_friendly_name_pattern.as_deref(),
    ) else {
        return;
    };

    let needle = route.executable_name.to_lowercase();
    let roles = if route.roles.is_empty() {
        &[DeviceRole::Console, DeviceRole::Multimedia][..]
    } else {
        &route.roles[..]
    };

    for ep in pool {
        let Ok(sessions) = ep.sessions() else {
            continue;
        };
        for s in sessions {
            let root = s.root_exe_name();
            if s.exe_name().to_lowercase() != needle && root.to_lowercase() != needle {
                continue;
            }
            for &role in roles {
                if let Ok(orig_swd) = backend.get_app_endpoint(s.pid(), route.flow, role) {
                    snapshot
                        .app_routes
                        .push((s.pid(), route.flow, role, orig_swd));
                }
                if let Err(e) = backend.set_app_endpoint(s.pid(), route.flow, role, target_ep.id())
                {
                    crate::log_warn!(
                        "apply_preset: failed to route pid={} to '{}': {e}",
                        s.pid(),
                        target_ep.friendly_name()
                    );
                }
            }
        }
    }
}

pub(crate) fn handle_session_created_with<B: PresetBackend>(
    backend: &B,
    preset: &Preset,
    endpoint_id: &str,
    pid: u32,
    exe_name: &str,
    root_exe_name: &str,
) -> Result<bool> {
    let Some(ep) = find_endpoint_by_id(backend, DataFlow::Render, endpoint_id)? else {
        return Ok(false);
    };
    let Some(target) = preset.endpoints.iter().find(|t| {
        t.flow == DataFlow::Render
            && (t.endpoint_id.as_deref() == Some(endpoint_id)
                || t.friendly_name_pattern.as_deref().is_some_and(|p| {
                    ep.friendly_name()
                        .to_lowercase()
                        .contains(&p.to_lowercase())
                }))
    }) else {
        return Ok(false);
    };

    let Some((vol, muted)) = resolve_rule_for_app(target, exe_name, root_exe_name) else {
        return Ok(false);
    };

    let mut applied = false;
    for session in ep.sessions()? {
        if session.pid() == pid {
            session.set_volume(vol)?;
            session.set_mute(muted)?;
            applied = true;
        }
    }
    Ok(applied)
}

fn should_apply_default_endpoint(
    current_default_id: Option<&str>,
    target_endpoint_id: &str,
) -> bool {
    current_default_id != Some(target_endpoint_id)
}

fn resolve_rule_for_app(
    target: &EndpointTarget,
    exe_name: &str,
    root_exe_name: &str,
) -> Option<(f32, bool)> {
    let exe_l = exe_name.to_lowercase();
    let root_l = root_exe_name.to_lowercase();
    if let Some(rule) = target.app_rules.iter().find(|r| {
        let rule_l = r.executable_name.to_lowercase();
        rule_l == exe_l || rule_l == root_l
    }) {
        return Some((rule.target_volume_scalar, rule.is_muted));
    }
    target.default_fallback_volume.map(|v| (v, false))
}

fn match_endpoint_index<'a, I>(
    pool: I,
    endpoint_id: Option<&str>,
    pattern: Option<&str>,
) -> Option<usize>
where
    I: IntoIterator<Item = (&'a str, &'a str)> + Clone,
{
    if let Some(id) = endpoint_id {
        if let Some(idx) = pool.clone().into_iter().position(|(ep_id, _)| ep_id == id) {
            return Some(idx);
        }
    }
    if let Some(pat) = pattern {
        let needle = pat.to_lowercase();
        return pool
            .into_iter()
            .position(|(_, name)| name.to_lowercase().contains(&needle));
    }
    None
}

fn match_endpoint<'a, E: PresetEndpoint>(
    pool: &'a [E],
    endpoint_id: Option<&str>,
    pattern: Option<&str>,
) -> Option<&'a E> {
    let idx = match_endpoint_index(
        pool.iter().map(|ep| (ep.id(), ep.friendly_name())),
        endpoint_id,
        pattern,
    )?;
    pool.get(idx)
}

fn find_endpoint_by_id<B: PresetBackend>(
    backend: &B,
    flow: DataFlow,
    endpoint_id: &str,
) -> Result<Option<B::Endpoint>> {
    let eps = backend.list_active_endpoints(flow)?;
    Ok(eps.into_iter().find(|ep| ep.id() == endpoint_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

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

        let applied = handle_session_created_with(
            &backend,
            &preset,
            "ep-2",
            404,
            "helper.exe",
            "Spotify.exe",
        )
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
}
