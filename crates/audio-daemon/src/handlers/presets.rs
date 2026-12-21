use std::sync::{Arc, Mutex};

use audio_core::ipc::IpcResponse;
use audio_core::{
    log_error, log_info, resolve_root_exe_name, AppLoopbackRule, AppRouteRule, AppVolumeRule,
    AudioEnumerator, DataFlow, DeviceRole, EndpointTarget, LoopbackTee, Preset, PresetConfig,
    PresetEngine,
};

use super::ipc_ok;
use crate::state::DaemonState;
use crate::status::is_internal_exe;

pub(super) fn resolve_preset<'a>(
    presets: &'a [Preset],
    target: &str,
) -> Result<&'a Preset, String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err("Preset target cannot be empty".to_string());
    }
    if let Some(exact) = presets.iter().find(|p| p.id == trimmed) {
        return Ok(exact);
    }
    let needle = trimmed.to_lowercase();
    let matches: Vec<&Preset> = presets
        .iter()
        .filter(|p| p.name.trim().to_lowercase() == needle)
        .collect();
    match matches.as_slice() {
        [] => Err(format!("Preset '{trimmed}' not found")),
        [single] => Ok(*single),
        many => {
            let ids = many
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            Err(format!(
                "Preset name '{trimmed}' is ambiguous (matches IDs: {ids}). Specify a preset ID instead."
            ))
        }
    }
}

pub(super) fn activate_preset_selection(
    config: &mut PresetConfig,
    target: &str,
) -> Result<Preset, String> {
    let preset = resolve_preset(&config.presets, target)?.clone();
    config.active_preset_id = Some(preset.id.clone());
    Ok(preset)
}

pub(super) fn rename_preset(
    presets: &mut [Preset],
    id: &str,
    new_name: &str,
) -> Result<(), String> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err("Preset name cannot be empty".to_string());
    }
    let Some(preset) = presets.iter_mut().find(|p| p.id == id) else {
        return Err(format!("Preset '{id}' not found"));
    };
    preset.name = trimmed.to_string();
    Ok(())
}

pub(super) fn reorder_presets(presets: &mut Vec<Preset>, ids: &[String]) {
    let mut remaining = std::mem::take(presets);
    let mut ordered = Vec::with_capacity(remaining.len());
    for id in ids {
        if let Some(pos) = remaining.iter().position(|p| &p.id == id) {
            ordered.push(remaining.remove(pos));
        }
    }
    ordered.extend(remaining);
    *presets = ordered;
}

pub(super) fn handle_rename_preset(
    state: &Arc<Mutex<DaemonState>>,
    id: String,
    new_name: String,
) -> (IpcResponse, bool) {
    let mut guard = state.lock().expect("state lock");
    let res = rename_preset(&mut guard.config.presets, &id, &new_name).and_then(|()| {
        let path = guard.config_path.clone();
        guard.config.save_to_file(&path).map_err(|e| e.to_string())
    });
    match res {
        Ok(()) => {
            log_info!("RenamePreset(id={id}, new_name='{}')", new_name.trim());
            (IpcResponse::Ok, false)
        }
        Err(message) => (IpcResponse::Error { message }, false),
    }
}

pub(super) fn handle_reorder_presets(
    state: &Arc<Mutex<DaemonState>>,
    ids: Vec<String>,
) -> (IpcResponse, bool) {
    let mut guard = state.lock().expect("state lock");
    reorder_presets(&mut guard.config.presets, &ids);
    let path = guard.config_path.clone();
    let res = guard.config.save_to_file(&path);
    log_info!("ReorderPresets(count={})", guard.config.presets.len());
    ipc_ok(res)
}

fn unique_preset_id(existing: &[Preset], name: &str) -> String {
    let mut base = String::new();
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            base.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !base.is_empty() {
            base.push('-');
            prev_dash = true;
        }
    }
    let base = base.trim_matches('-').to_string();
    let base = if base.is_empty() {
        "preset".to_string()
    } else {
        base
    };

    if let Some(found) = existing.iter().find(|p| p.name == name) {
        return found.id.clone();
    }

    if !existing.iter().any(|p| p.id == base) {
        return base;
    }

    let mut suffix = 2u32;
    loop {
        let candidate = format!("{base}-{suffix}");
        if !existing.iter().any(|p| p.id == candidate) {
            return candidate;
        }
        suffix += 1;
    }
}

pub(super) fn handle_apply_preset(
    enumerator: &AudioEnumerator,
    state: &Arc<Mutex<DaemonState>>,
    target: String,
) -> (IpcResponse, bool) {
    let preset = {
        let mut guard = state.lock().expect("state lock");
        let preset = match activate_preset_selection(&mut guard.config, &target) {
            Ok(p) => p,
            Err(message) => {
                return (IpcResponse::Error { message }, false);
            }
        };
        let path = guard.config_path.clone();
        let _ = guard.config.save_to_file(&path);
        preset
    };
    let resolved_id = preset.id.clone();

    let snapshot = match PresetEngine::new(enumerator).apply_preset(&preset) {
        Ok(s) => s,
        Err(e) => {
            log_error!("ApplyPreset(id={resolved_id}) failed: {e}");
            return (
                IpcResponse::Error {
                    message: e.to_string(),
                },
                false,
            );
        }
    };

    // Re-apply secondary loopback outputs declared in the preset.
    if let Ok(eps) = enumerator.list_active_endpoints(DataFlow::Render) {
        let mut guard = state.lock().expect("state lock");
        if guard.pre_preset_snapshot.is_none() {
            guard.pre_preset_snapshot = Some(snapshot);
        }
        for target in &preset.endpoints {
            if let Some(ep) = eps.iter().find(|e| {
                target.endpoint_id.as_deref() == Some(e.id.as_str())
                    || target
                        .friendly_name_pattern
                        .as_deref()
                        .map(|pat| e.friendly_name.to_lowercase().contains(&pat.to_lowercase()))
                        .unwrap_or(false)
            }) {
                for &role in &target.default_roles {
                    guard
                        .default_endpoints
                        .insert((target.flow, role), ep.id.clone());
                }
            }
        }
        let old_loopbacks = guard.loopbacks.take_all();
        for rule in &preset.app_loopbacks {
            let needle = rule.executable_name.to_lowercase();
            let Some(target_ep) = eps.iter().find(|e| e.id == rule.target_endpoint_id) else {
                continue;
            };
            let mut matched_pid: Option<(u32, f32)> = None;
            for ep in &eps {
                if let Ok(sessions) = ep.sessions() {
                    for s in sessions {
                        if s.pid == 0 {
                            continue;
                        }
                        let root =
                            resolve_root_exe_name(s.pid).unwrap_or_else(|| s.exe_name.clone());
                        if s.exe_name.to_lowercase() == needle || root.to_lowercase() == needle {
                            let vol = s.volume().unwrap_or(1.0);
                            if s.is_active || matched_pid.is_none() {
                                matched_pid = Some((s.pid, vol));
                            }
                        }
                    }
                }
            }
            if let Some((pid, primary_vol)) = matched_pid {
                let vol = rule.volume.clamp(0.0, 1.0);
                if let Ok(handle) = LoopbackTee::start(pid, target_ep, vol) {
                    guard.loopbacks.insert_started(
                        pid,
                        target_ep.id.clone(),
                        handle,
                        vol,
                        rule.muted,
                        primary_vol,
                    );
                }
            }
        }
        drop(guard);
        drop(old_loopbacks);
    }

    log_info!("ApplyPreset(id={resolved_id}) applied");
    (IpcResponse::Ok, false)
}

pub(super) fn handle_save_current_as_preset(
    enumerator: &AudioEnumerator,
    state: &Arc<Mutex<DaemonState>>,
    raw_name: String,
) -> (IpcResponse, bool) {
    let name = raw_name.trim().to_string();
    if name.is_empty() {
        return (
            IpcResponse::Error {
                message: "Preset name cannot be empty".to_string(),
            },
            false,
        );
    }

    let mut endpoints = Vec::new();
    let mut app_routes = Vec::new();
    let mut seen_route_exes = std::collections::HashSet::new();

    let cached_defaults = state
        .lock()
        .map(|g| g.default_endpoints.clone())
        .unwrap_or_default();

    for flow in [DataFlow::Render, DataFlow::Capture] {
        let def_console = cached_defaults
            .get(&(flow, DeviceRole::Console))
            .cloned()
            .or_else(|| {
                enumerator
                    .default_endpoint_id(flow, DeviceRole::Console)
                    .ok()
            });
        let def_mm = cached_defaults
            .get(&(flow, DeviceRole::Multimedia))
            .cloned()
            .or_else(|| {
                enumerator
                    .default_endpoint_id(flow, DeviceRole::Multimedia)
                    .ok()
            });
        let def_comm = cached_defaults
            .get(&(flow, DeviceRole::Communications))
            .cloned()
            .or_else(|| {
                enumerator
                    .default_endpoint_id(flow, DeviceRole::Communications)
                    .ok()
            });

        let Ok(eps) = enumerator.list_active_endpoints(flow) else {
            continue;
        };
        for ep in eps {
            let mut default_roles = Vec::new();
            if def_console.as_deref() == Some(ep.id.as_str()) {
                default_roles.push(DeviceRole::Console);
            }
            if def_mm.as_deref() == Some(ep.id.as_str()) {
                default_roles.push(DeviceRole::Multimedia);
            }
            if def_comm.as_deref() == Some(ep.id.as_str()) {
                default_roles.push(DeviceRole::Communications);
            }

            let vol_state = ep.master_volume().ok();
            let mut app_rules = Vec::new();

            if flow == DataFlow::Render {
                if let Ok(sessions) = ep.sessions() {
                    let mut seen_ep_exes = std::collections::HashSet::new();
                    for s in sessions {
                        if s.pid == 0 {
                            continue;
                        }
                        let root =
                            resolve_root_exe_name(s.pid).unwrap_or_else(|| s.exe_name.clone());
                        if is_internal_exe(&root) {
                            continue;
                        }
                        let lower = root.to_ascii_lowercase();
                        if seen_ep_exes.insert(lower.clone()) {
                            app_rules.push(AppVolumeRule {
                                executable_name: root.clone(),
                                target_volume_scalar: s.volume().unwrap_or(1.0),
                                is_muted: s.is_muted().unwrap_or(false),
                            });
                        }
                        if s.is_active && seen_route_exes.insert(lower) {
                            app_routes.push(AppRouteRule {
                                executable_name: root,
                                flow: DataFlow::Render,
                                roles: vec![DeviceRole::Console, DeviceRole::Multimedia],
                                target_endpoint_id: Some(ep.id.clone()),
                                target_friendly_name_pattern: Some(ep.friendly_name.clone()),
                            });
                        }
                    }
                }
            }

            endpoints.push(EndpointTarget {
                flow,
                endpoint_id: Some(ep.id.clone()),
                friendly_name_pattern: Some(ep.friendly_name.clone()),
                default_roles,
                master_volume: vol_state.map(|v| v.volume),
                master_mute: vol_state.map(|v| v.muted),
                default_fallback_volume: None,
                app_rules,
            });
        }
    }

    let mut guard = state.lock().expect("state lock");
    let mut app_loopbacks = Vec::new();
    let mut seen_lb_keys = std::collections::HashSet::new();
    for ((pid, target_ep_id), lb) in guard.loopbacks.iter() {
        if let Some(root) = resolve_root_exe_name(*pid) {
            seen_lb_keys.insert((root.to_ascii_lowercase(), target_ep_id.clone()));
            app_loopbacks.push(AppLoopbackRule {
                executable_name: root,
                target_endpoint_id: target_ep_id.clone(),
                volume: lb.volume,
                muted: lb.muted,
            });
        }
    }
    for (exe_path, app_cfg) in &guard.app_settings.apps {
        let exe_name = std::path::Path::new(exe_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(exe_path)
            .to_string();
        for sec in &app_cfg.secondary_outputs {
            if seen_lb_keys.insert((exe_name.to_ascii_lowercase(), sec.endpoint_id.clone())) {
                app_loopbacks.push(AppLoopbackRule {
                    executable_name: exe_name.clone(),
                    target_endpoint_id: sec.endpoint_id.clone(),
                    volume: sec.volume,
                    muted: sec.muted,
                });
            }
        }
    }

    let id = unique_preset_id(&guard.config.presets, &name);
    let preset = Preset {
        id: id.clone(),
        name: name.clone(),
        endpoints,
        app_routes,
        app_loopbacks,
    };

    if let Some(existing) = guard.config.presets.iter_mut().find(|p| p.id == id) {
        *existing = preset;
    } else {
        guard.config.presets.push(preset);
    }
    guard.config.active_preset_id = Some(id.clone());
    let path = guard.config_path.clone();
    let res = guard.config.save_to_file(&path);
    log_info!("SaveCurrentAsPreset(id={id}, name='{name}')");
    ipc_ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(id: &str, name: &str) -> Preset {
        Preset {
            id: id.to_string(),
            name: name.to_string(),
            endpoints: Vec::new(),
            app_routes: Vec::new(),
            app_loopbacks: Vec::new(),
        }
    }

    #[test]
    fn unique_preset_id_slugifies_and_handles_collisions() {
        let existing = vec![
            preset("gaming-mode", "Gaming Mode"),
            preset("gaming-mode-2", "Gaming Mode!"),
        ];
        assert_eq!(unique_preset_id(&existing, "Gaming Mode"), "gaming-mode");
        assert_eq!(unique_preset_id(&existing, "Gaming  Mode"), "gaming-mode-3");
        assert_eq!(unique_preset_id(&existing, "   "), "preset");
    }

    #[test]
    fn rename_preset_updates_trimmed_name_and_rejects_empty_or_missing() {
        let mut presets = vec![preset("a", "Alpha"), preset("b", "Beta")];
        assert!(rename_preset(&mut presets, "a", "  Headset Only  ").is_ok());
        assert_eq!(presets[0].name, "Headset Only");
        assert_eq!(presets[0].id, "a");

        assert!(rename_preset(&mut presets, "a", "   ").is_err());
        assert!(rename_preset(&mut presets, "missing", "Gamma").is_err());
    }

    #[test]
    fn reorder_presets_orders_by_ids_and_preserves_unlisted_tail() {
        let mut presets = vec![
            preset("a", "Alpha"),
            preset("b", "Beta"),
            preset("c", "Gamma"),
        ];
        reorder_presets(&mut presets, &["c".into(), "a".into()]);
        let ids: Vec<&str> = presets.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec!["c", "a", "b"]);
    }

    #[test]
    fn resolve_preset_matches_exact_id_first() {
        let presets = vec![preset("speakers", "Renamed"), preset("other", "speakers")];
        let matched = resolve_preset(&presets, "speakers").expect("exact id match");
        assert_eq!(matched.id, "speakers");
        let trimmed = resolve_preset(&presets, "  speakers  ").expect("trimmed id match");
        assert_eq!(trimmed.id, "speakers");
    }

    #[test]
    fn resolve_preset_matches_case_insensitive_and_unicode_names() {
        let presets = vec![
            preset("spkr", "Speakers"),
            preset("cafe", "Café Mode"),
            preset("desk-spk", "🔈 Desk"),
            preset("desk-hp", "🎧 Desk"),
        ];
        assert_eq!(resolve_preset(&presets, "speakers").unwrap().id, "spkr");
        assert_eq!(resolve_preset(&presets, "  SPEAKERS ").unwrap().id, "spkr");
        assert_eq!(resolve_preset(&presets, "café mode").unwrap().id, "cafe");
        assert_eq!(resolve_preset(&presets, "CAFÉ MODE").unwrap().id, "cafe");
        assert_eq!(resolve_preset(&presets, "🔈 desk").unwrap().id, "desk-spk");
        assert_eq!(resolve_preset(&presets, "🎧 Desk").unwrap().id, "desk-hp");
    }

    #[test]
    fn resolve_preset_reports_ambiguity_empty_and_not_found() {
        let presets = vec![
            preset("gaming", "Gaming"),
            preset("gaming-2", "gaming"),
            preset("work", "Work"),
        ];
        let err = resolve_preset(&presets, "GAMING").unwrap_err();
        assert!(err.contains("gaming"), "error should list first id: {err}");
        assert!(
            err.contains("gaming-2"),
            "error should list second id: {err}"
        );
        assert!(resolve_preset(&presets, "   ").is_err());
        assert_eq!(
            resolve_preset(&presets, "missing").unwrap_err(),
            "Preset 'missing' not found"
        );
    }

    #[test]
    fn activate_preset_selection_stores_canonical_id_and_is_idempotent() {
        let mut config = audio_core::PresetConfig {
            version: "1.0.0".to_string(),
            active_preset_id: None,
            presets: vec![preset("preset-1", "Speakers")],
        };

        let first = activate_preset_selection(&mut config, "speakers").expect("first apply");
        assert_eq!(first.id, "preset-1");
        assert_eq!(config.active_preset_id.as_deref(), Some("preset-1"));

        let second = activate_preset_selection(&mut config, "SPEAKERS").expect("second apply");
        assert_eq!(second.id, "preset-1");
        assert_eq!(config.active_preset_id.as_deref(), Some("preset-1"));
    }
}
