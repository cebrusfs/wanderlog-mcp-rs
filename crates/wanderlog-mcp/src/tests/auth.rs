use super::*;
use std::cell::RefCell;
#[derive(Default)]
struct MockStore {
    value: RefCell<Option<String>>,
    fail: bool,
}
impl CredentialStore for MockStore {
    fn load(&self) -> Result<Option<String>> {
        if self.fail {
            bail!("secret-from-native-error")
        }
        Ok(self.value.borrow().clone())
    }
    fn store(&self, v: &str) -> Result<()> {
        *self.value.borrow_mut() = Some(v.into());
        Ok(())
    }
    fn clear(&self) -> Result<bool> {
        Ok(self.value.borrow_mut().take().is_some())
    }
}
#[test]
fn injected_credentials_precedence_lifecycle_and_errors() {
    let store = MockStore::default();
    assert!(load_with(None, Some(&store)).is_err());
    store.store("connect.sid=mock-stored; Path=/").unwrap();
    assert_eq!(
        load_with(Some(" "), Some(&store)).unwrap(),
        ("mock-stored".into(), Source::Stored)
    );
    assert_eq!(
        load_with(Some("mock-env"), Some(&store)).unwrap(),
        ("mock-env".into(), Source::Env)
    );
    assert!(load_with(Some("bad\ncookie"), Some(&store)).is_err());
    assert!(store.clear().unwrap());
    assert!(!store.clear().unwrap());
    let failing = MockStore {
        fail: true,
        ..Default::default()
    };
    assert!(
        !load_with(None, Some(&failing))
            .unwrap_err()
            .to_string()
            .contains("secret-from-native-error")
    );
    assert_eq!(
        load_with(Some("mock-env"), Some(&failing)).unwrap().1,
        Source::Env
    );
}
#[cfg(not(target_os = "macos"))]
#[test]
fn unsupported_platform_loads_only_injected_credentials() {
    let store = platform_store();
    assert!(store.is_none());
    assert_eq!(
        load_with(Some("mock-env"), store).unwrap(),
        ("mock-env".into(), Source::Env)
    );
    let missing = load_with(None, store).unwrap_err().to_string();
    assert!(missing.contains(ENV_VAR));
    assert!(!missing.contains("auth login"));
    let unsupported = require_persistent_store().err().unwrap().to_string();
    assert!(unsupported.contains("persistent credential storage is unsupported"));
    assert!(unsupported.contains(ENV_VAR));
    assert!(!clear().unwrap());
}
