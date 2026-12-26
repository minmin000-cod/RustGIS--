//! HarmonyOS secret store ([`HarmonySecret`]): the ArkTS half keeps each secret in the system's
//! Asset Store (`@ohos.security.asset`), encrypted under keys the system's keystore holds and
//! bound to this app — the counterpart of Android's `EncryptedFile` + Keystore vault.
//!
//! The answers follow the same one-line protocol as Android's `SecretVault` (`ok`, `ok\t<secret>`,
//! `none`, `unavailable\t<why>`, `failed\t<code>\t<detail>`), read by [`crate::vaultanswer`].
//! When the Asset Store can't be used it answers `unavailable`, and a secret then lasts for the
//! session, as on a computer with no keychain: nothing is kept unencrypted.

use rustgis_engine::data::secrets::{Secret, SecretError, SecretStore, check_account};

use crate::vaultanswer;

/// The secret store on HarmonyOS: every call is one synchronous request to the ArkTS handler
/// (`secret_load` / `secret_save` / `secret_delete`), which uses the Asset Store's synchronous API.
pub struct HarmonySecret;

fn transport(why: String) -> SecretError {
    SecretError::Unavailable(why)
}

impl SecretStore for HarmonySecret {
    fn load(&self, account: &str) -> Result<Option<Secret>, SecretError> {
        check_account(account)?;
        let reply = super::bridge::call("secret_load", account).map_err(transport)?;
        vaultanswer::answer(&reply)
    }

    fn save(&self, account: &str, value: &Secret) -> Result<(), SecretError> {
        check_account(account)?;
        let arg = serde_json::json!({ "account": account, "secret": value.expose() }).to_string();
        let reply = super::bridge::call("secret_save", &arg).map_err(transport)?;
        // `ok` means the Asset Store holds the secret now; `unavailable` / `failed` become errors.
        vaultanswer::answer(&reply).map(|_| ())
    }

    fn delete(&self, account: &str) -> Result<(), SecretError> {
        check_account(account)?;
        let reply = super::bridge::call("secret_delete", account).map_err(transport)?;
        if reply == "ok" || reply == "none" {
            // Removing an account that isn't kept is as good as removing one that is.
            return Ok(());
        }
        vaultanswer::answer(&reply).map(|_| ())
    }
}