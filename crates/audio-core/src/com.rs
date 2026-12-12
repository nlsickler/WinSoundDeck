use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::Result;

/// RAII guard that initializes COM on the current thread with `COINIT_MULTITHREADED`
/// and uninitializes it when dropped.
pub struct ComGuard;

impl ComGuard {
    pub fn new() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn com_guard_initializes_mta_and_supports_nested_guards() {
        let outer = ComGuard::new().expect("outer ComGuard MTA init");
        let inner = ComGuard::new().expect("nested ComGuard MTA init (S_FALSE)");
        drop(inner);
        drop(outer);
    }
}
