use std::cell::RefCell;

use crate::{
    resolve_root_exe_name, AppPolicyClient, AudioEndpoint, AudioEnumerator, AudioSession, DataFlow,
    DeviceRole, EndpointVolumeState, PolicyClient, Result,
};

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

pub(crate) struct WasapiPresetBackend<'a> {
    enumerator: &'a AudioEnumerator,
    policy: RefCell<Option<PolicyClient>>,
    app_policy: RefCell<Option<AppPolicyClient>>,
}

impl<'a> WasapiPresetBackend<'a> {
    pub(crate) fn new(enumerator: &'a AudioEnumerator) -> Self {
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
