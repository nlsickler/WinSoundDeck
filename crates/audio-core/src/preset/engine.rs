use crate::{AudioEnumerator, DataFlow, DeviceRole, EndpointVolumeState, Result};

use super::backend::{PresetBackend, PresetEndpoint, PresetSession, WasapiPresetBackend};
use super::model::{AppRouteRule, EndpointTarget, Preset};

/// Captures pre-preset OS defaults, endpoint master levels, and session levels for clean undo.
pub struct PresetSnapshot {
    pub(super) default_roles: Vec<(DeviceRole, DataFlow, String)>,
    endpoint_volumes: Vec<(DataFlow, String, EndpointVolumeState)>,
    session_volumes: Vec<(DataFlow, String, u32, f32, bool)>,
    app_routes: Vec<(u32, DataFlow, DeviceRole, String)>,
}

impl PresetSnapshot {
    pub fn restore(self, enumerator: &AudioEnumerator) -> Result<()> {
        let backend = WasapiPresetBackend::new(enumerator);
        self.restore_with(&backend)
    }

    pub(super) fn restore_with<B: PresetBackend>(self, backend: &B) -> Result<()> {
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

pub(super) fn apply_preset_with<B: PresetBackend>(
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

pub(super) fn handle_session_created_with<B: PresetBackend>(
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

pub(super) fn should_apply_default_endpoint(
    current_default_id: Option<&str>,
    target_endpoint_id: &str,
) -> bool {
    current_default_id != Some(target_endpoint_id)
}

pub(super) fn resolve_rule_for_app(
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

pub(super) fn match_endpoint_index<'a, I>(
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
