use std::io::ErrorKind;
use std::path::Path;

use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

pub const DEFAULT_URI_REG_SUBKEY: &str = r"Software\Classes\winsounddeck";
const PROTOCOL_DESCRIPTION: &str = "URL:WinSoundDeck Protocol";

pub fn build_uri_open_command(cli_exe: &Path) -> String {
    if let Some(dir) = cli_exe.parent() {
        let uri_shim = dir.join("winsounddeck-uri.exe");
        if uri_shim.exists() {
            return format!("\"{}\" \"%1\"", uri_shim.display());
        }
    }
    format!("\"{}\" --uri \"%1\"", cli_exe.display())
}

trait UriRegistryStore {
    fn set_values(&mut self, subkey: &str, values: &[(&str, &str)]) -> Result<(), String>;
    fn get_value(&self, subkey: &str, name: &str) -> Result<Option<String>, String>;
    fn delete_tree(&mut self, subkey: &str) -> Result<(), String>;
}

struct HkcuStore;

impl UriRegistryStore for HkcuStore {
    fn set_values(&mut self, subkey: &str, values: &[(&str, &str)]) -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu
            .create_subkey(subkey)
            .map_err(|e| format!("Failed to create registry key 'HKCU\\{subkey}': {e}"))?;
        for (name, value) in values {
            key.set_value(*name, value).map_err(|e| {
                format!("Failed to set registry value '{name}' on 'HKCU\\{subkey}': {e}")
            })?;
        }
        Ok(())
    }

    fn get_value(&self, subkey: &str, name: &str) -> Result<Option<String>, String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = match hkcu.open_subkey(subkey) {
            Ok(key) => key,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(format!(
                    "Failed to open registry key 'HKCU\\{subkey}': {err}"
                ))
            }
        };
        match key.get_value::<String, _>(name) {
            Ok(value) => Ok(Some(value)),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!(
                "Failed to read registry value '{name}' on 'HKCU\\{subkey}': {err}"
            )),
        }
    }

    fn delete_tree(&mut self, subkey: &str) -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        match hkcu.delete_subkey_all(subkey) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!(
                "Failed to delete registry key 'HKCU\\{subkey}': {err}"
            )),
        }
    }
}

fn register_uri_handler_with<S: UriRegistryStore>(
    store: &mut S,
    subkey: &str,
    handler_command: &str,
) -> Result<(), String> {
    store.set_values(subkey, &[("", PROTOCOL_DESCRIPTION), ("URL Protocol", "")])?;
    let command_subkey = format!(r"{subkey}\shell\open\command");
    store.set_values(&command_subkey, &[("", handler_command)])?;
    Ok(())
}

fn unregister_uri_handler_with<S: UriRegistryStore>(
    store: &mut S,
    subkey: &str,
) -> Result<(), String> {
    store.delete_tree(subkey)
}

fn query_uri_handler_with<S: UriRegistryStore>(
    store: &S,
    subkey: &str,
) -> Result<Option<String>, String> {
    let command_subkey = format!(r"{subkey}\shell\open\command");
    store.get_value(&command_subkey, "")
}

pub fn register_uri_handler_at(subkey: &str, handler_command: &str) -> Result<(), String> {
    register_uri_handler_with(&mut HkcuStore, subkey, handler_command)
}

pub fn unregister_uri_handler_at(subkey: &str) -> Result<(), String> {
    unregister_uri_handler_with(&mut HkcuStore, subkey)
}

pub fn query_uri_handler_at(subkey: &str) -> Result<Option<String>, String> {
    query_uri_handler_with(&HkcuStore, subkey)
}

pub fn register_uri_handler(cli_exe: &Path) -> Result<String, String> {
    let cmd = build_uri_open_command(cli_exe);
    register_uri_handler_at(DEFAULT_URI_REG_SUBKEY, &cmd)?;
    Ok(cmd)
}

pub fn unregister_uri_handler() -> Result<(), String> {
    unregister_uri_handler_at(DEFAULT_URI_REG_SUBKEY)
}

pub fn query_uri_handler() -> Result<Option<String>, String> {
    query_uri_handler_at(DEFAULT_URI_REG_SUBKEY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_KEY_COUNTER: AtomicUsize = AtomicUsize::new(0);

    #[derive(Default)]
    struct MemoryRegistryStore {
        entries: BTreeMap<(String, String), String>,
    }

    impl UriRegistryStore for MemoryRegistryStore {
        fn set_values(&mut self, subkey: &str, values: &[(&str, &str)]) -> Result<(), String> {
            for (name, value) in values {
                self.entries.insert(
                    (subkey.to_string(), (*name).to_string()),
                    (*value).to_string(),
                );
            }
            Ok(())
        }

        fn get_value(&self, subkey: &str, name: &str) -> Result<Option<String>, String> {
            Ok(self
                .entries
                .get(&(subkey.to_string(), name.to_string()))
                .cloned())
        }

        fn delete_tree(&mut self, subkey: &str) -> Result<(), String> {
            let prefix = format!(r"{subkey}\");
            self.entries
                .retain(|(k, _), _| k != subkey && !k.starts_with(&prefix));
            Ok(())
        }
    }

    fn is_access_denied(err: &std::io::Error) -> bool {
        err.kind() == ErrorKind::PermissionDenied || err.raw_os_error() == Some(5)
    }

    struct TempRegKey {
        subkey: String,
    }

    impl TempRegKey {
        fn new() -> Self {
            let n = TEST_KEY_COUNTER.fetch_add(1, Ordering::Relaxed);
            let subkey = format!(
                r"Software\Classes\winsounddeck-test-{}-{n}",
                std::process::id()
            );
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let _ = hkcu.delete_subkey_all(&subkey);
            Self { subkey }
        }
    }

    impl Drop for TempRegKey {
        fn drop(&mut self) {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let _ = hkcu.delete_subkey_all(&self.subkey);
        }
    }

    #[test]
    fn build_uri_open_command_prefers_sibling_gui_shim() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("wsd_uri_cmd_{}_{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cli_exe = dir.join("winsounddeck-cli.exe");
        std::fs::write(&cli_exe, b"").unwrap();

        assert_eq!(
            build_uri_open_command(&cli_exe),
            format!("\"{}\" --uri \"%1\"", cli_exe.display())
        );

        let uri_exe = dir.join("winsounddeck-uri.exe");
        std::fs::write(&uri_exe, b"").unwrap();
        assert_eq!(
            build_uri_open_command(&cli_exe),
            format!("\"{}\" \"%1\"", uri_exe.display())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn memory_store_writes_exact_uri_protocol_keys_and_cleans_up() {
        let mut store = MemoryRegistryStore::default();
        let subkey = DEFAULT_URI_REG_SUBKEY;
        let cmd = r#""C:\Program Files\WinSoundDeck\winsounddeck-uri.exe" "%1""#;

        assert_eq!(query_uri_handler_with(&store, subkey), Ok(None));

        register_uri_handler_with(&mut store, subkey, cmd).expect("register in memory");
        assert_eq!(
            store.get_value(subkey, ""),
            Ok(Some("URL:WinSoundDeck Protocol".to_string()))
        );
        assert_eq!(
            store.get_value(subkey, "URL Protocol"),
            Ok(Some(String::new()))
        );
        assert_eq!(
            store.get_value(&format!(r"{subkey}\shell\open\command"), ""),
            Ok(Some(cmd.to_string()))
        );
        assert_eq!(
            query_uri_handler_with(&store, subkey),
            Ok(Some(cmd.to_string()))
        );

        let cmd2 = r#""C:\Other\winsounddeck-cli.exe" --uri "%1""#;
        register_uri_handler_with(&mut store, subkey, cmd2).expect("re-register in memory");
        assert_eq!(
            query_uri_handler_with(&store, subkey),
            Ok(Some(cmd2.to_string()))
        );

        unregister_uri_handler_with(&mut store, subkey).expect("unregister in memory");
        assert!(store.entries.is_empty());
        assert_eq!(query_uri_handler_with(&store, subkey), Ok(None));

        // Unregistering when absent must be idempotent.
        unregister_uri_handler_with(&mut store, subkey).expect("second unregister in memory");
    }

    #[test]
    fn hkcu_register_query_and_unregister_round_trip() {
        let temp = TempRegKey::new();
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Err(err) = hkcu.create_subkey(&temp.subkey) {
            if is_access_denied(&err) {
                eprintln!(
                    "Skipping live HKCU round-trip test in restricted sandbox (HKCU\\{}): {err}",
                    temp.subkey
                );
                return;
            }
            panic!("create temp registry key 'HKCU\\{}': {err}", temp.subkey);
        }

        assert_eq!(query_uri_handler_at(&temp.subkey), Ok(None));

        let cmd = r#""C:\Program Files\WinSoundDeck\winsounddeck-uri.exe" "%1""#;
        register_uri_handler_at(&temp.subkey, cmd).expect("register handler");
        assert_eq!(
            query_uri_handler_at(&temp.subkey),
            Ok(Some(cmd.to_string()))
        );

        let key = hkcu.open_subkey(&temp.subkey).expect("open root key");
        let desc: String = key.get_value("").expect("default description");
        let proto: String = key.get_value("URL Protocol").expect("URL Protocol");
        assert_eq!(desc, "URL:WinSoundDeck Protocol");
        assert_eq!(proto, "");

        let cmd2 = r#""C:\Other\winsounddeck-cli.exe" --uri "%1""#;
        register_uri_handler_at(&temp.subkey, cmd2).expect("re-register handler");
        assert_eq!(
            query_uri_handler_at(&temp.subkey),
            Ok(Some(cmd2.to_string()))
        );

        unregister_uri_handler_at(&temp.subkey).expect("unregister handler");
        assert_eq!(query_uri_handler_at(&temp.subkey), Ok(None));

        // Unregistering when absent must be idempotent.
        unregister_uri_handler_at(&temp.subkey).expect("second unregister");
    }
}
