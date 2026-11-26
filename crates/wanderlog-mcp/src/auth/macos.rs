//! macOS Keychain storage for the Wanderlog session.

use anyhow::Result;

use super::CredentialStore;

pub(super) struct Keychain;

fn entry() -> Result<keyring::Entry> {
    Ok(keyring::Entry::new("wanderlog-mcp", "connect.sid")?)
}

impl CredentialStore for Keychain {
    fn load(&self) -> Result<Option<String>> {
        match entry()?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn store(&self, value: &str) -> Result<()> {
        entry()?.set_password(value)?;
        Ok(())
    }

    fn clear(&self) -> Result<bool> {
        match entry()?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}
