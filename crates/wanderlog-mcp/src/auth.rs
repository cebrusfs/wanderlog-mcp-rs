//! Session loading and access to the platform credential store.
use std::env::{self, VarError};

use anyhow::{Result, anyhow, bail};
use wanderlog_client::session::normalize;

#[cfg(target_os = "macos")]
mod macos;

/// Environment variable that injects a session instead of the stored one.
pub const ENV_VAR: &str = "WANDERLOG_COOKIE";

/// Where the session came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The [`ENV_VAR`] environment variable.
    Env,
    /// The OS credential store.
    Stored,
}

/// Persistent session storage; tests substitute an in-memory store.
pub trait CredentialStore {
    /// The stored session, if any.
    fn load(&self) -> Result<Option<String>>;
    /// Replace the stored session.
    fn store(&self, value: &str) -> Result<()>;
    /// Delete the stored session; `false` if there was none.
    fn clear(&self) -> Result<bool>;
}

// Selecting an adapter does no I/O. Store implementations handle access to the service.
fn platform_store() -> Option<&'static dyn CredentialStore> {
    #[cfg(target_os = "macos")]
    {
        Some(&macos::Keychain)
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

fn setup_hint_for(store: Option<&dyn CredentialStore>) -> &'static str {
    if store.is_some() {
        "run `wanderlog-mcp auth login` or `wanderlog-mcp auth set`, or configure WANDERLOG_COOKIE"
    } else {
        "supply the session cookie through WANDERLOG_COOKIE"
    }
}

/// How to supply a session with the active platform configuration.
pub fn setup_hint() -> &'static str {
    setup_hint_for(platform_store())
}

fn load_with(raw: Option<&str>, store: Option<&dyn CredentialStore>) -> Result<(String, Source)> {
    if let Some(raw) = raw.filter(|s| !s.trim().is_empty()) {
        return Ok((normalize(raw)?, Source::Env));
    }

    if let Some(store) = store
        && let Some(raw) = store.load().map_err(|_| {
            anyhow!("cannot read the OS credential store; set {ENV_VAR} to inject a session")
        })?
    {
        return Ok((normalize(&raw)?, Source::Stored));
    }
    bail!("no Wanderlog session configured; {}", setup_hint_for(store))
}

/// The session from [`ENV_VAR`] or the OS credential store.
pub fn load() -> Result<(String, Source)> {
    let raw = match env::var(ENV_VAR) {
        Ok(value) => Some(value),
        Err(VarError::NotPresent) => None,
        Err(VarError::NotUnicode(_)) => bail!("{ENV_VAR} must contain a valid session cookie"),
    };
    load_with(raw.as_deref(), platform_store())
}

/// Select a credential store before collecting credentials for a save command.
pub fn require_persistent_store() -> Result<&'static dyn CredentialStore> {
    platform_store().ok_or_else(|| {
        anyhow!(
            "persistent credential storage is unsupported on this platform; {}",
            setup_hint_for(None)
        )
    })
}

/// Normalize and save a session in the OS credential store.
pub fn save(store: &dyn CredentialStore, value: &str) -> Result<()> {
    store
        .store(&normalize(value)?)
        .map_err(|_| anyhow!("cannot save the session to the OS credential store"))
}

/// Delete the stored session; `false` if there was none.
pub fn clear() -> Result<bool> {
    match platform_store() {
        Some(store) => store
            .clear()
            .map_err(|_| anyhow!("cannot delete the stored session")),
        None => Ok(false),
    }
}

#[cfg(test)]
#[path = "tests/auth.rs"]
mod tests;
