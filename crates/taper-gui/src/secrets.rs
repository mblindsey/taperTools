//! Passwords and keys, kept in the operating system's own keychain: the
//! macOS Keychain, the Windows Credential Manager, or the Secret Service
//! (GNOME Keyring, KWallet) on Linux. They are never written to TaperTools'
//! settings or project files, and never shown in the log.

use taper_core::upload::lma::Keys;

/// The keychain's name for TaperTools' entries.
const SERVICE: &str = "TaperTools";
/// The entry holding the archive.org S3 keys.
const ARCHIVE_ORG: &str = "archive.org S3 keys";

fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, ARCHIVE_ORG).map_err(why)
}

/// What went wrong, without echoing anything that was stored.
fn why(e: keyring::Error) -> String {
    match e {
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => {
            "the system keychain isn't available (on Linux, is GNOME Keyring or KWallet running?)".into()
        }
        keyring::Error::NoEntry => "nothing saved".into(),
        _ => "the system keychain refused".into(),
    }
}

/// The saved archive.org keys, if there are any.
pub fn load_archive_keys() -> Result<Option<Keys>, String> {
    match entry()?.get_password() {
        Ok(s) => {
            let (access, secret) = s.split_once('\n').unwrap_or((&s, ""));
            let keys = Keys { access: access.to_string(), secret: secret.to_string() };
            Ok(keys.complete().then_some(keys))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(why(e)),
    }
}

/// Save the archive.org keys in the system keychain.
pub fn save_archive_keys(keys: &Keys) -> Result<(), String> {
    entry()?.set_password(&format!("{}\n{}", keys.access.trim(), keys.secret.trim())).map_err(why)
}

/// Remove the saved archive.org keys.
pub fn forget_archive_keys() -> Result<(), String> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(why(e)),
    }
}
