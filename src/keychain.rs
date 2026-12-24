//! Secrets, in the system's keychain and nowhere else.

use comet_core::ssh::Auth;
use comet_link::identity::Identity;

const SERVICE: &str = "com.mrzrb.comet";

pub fn write(id: &str, auth: &Auth) -> Result<(), String> {
    let secret = match auth {
        Auth::Password(password) => format!("p{password}"),
        Auth::Key(key) => format!("k{key}"),
    };
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    return security_framework::passwords::set_generic_password(SERVICE, id, secret.as_bytes())
        .map_err(|error| error.to_string());
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    Err(format!("no keychain for {SERVICE} {id} {}", secret.len()))
}

pub fn read(id: &str) -> Option<Auth> {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    let secret = security_framework::passwords::get_generic_password(SERVICE, id).ok()?;
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    let secret = id.as_bytes().to_vec();
    let secret = String::from_utf8(secret).ok()?;
    match secret.split_at_checked(1)? {
        ("p", password) => Some(Auth::Password(password.into())),
        ("k", key) => Some(Auth::Key(key.into())),
        _ => None,
    }
}

pub fn remove(id: &str) {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    if let Err(error) = security_framework::passwords::delete_generic_password(SERVICE, id) {
        log::warn!("a secret was not removed: {error}");
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    let _ = id;
}

/// What paired computers know this phone by, made the first time.
pub fn identity() -> Result<Identity, String> {
    const ID: &str = "phone-identity";
    if let Some(Auth::Key(saved)) = read(ID) {
        return Identity::load(&saved).map_err(|e| e.to_string());
    }
    let made = Identity::new();
    write(ID, &Auth::Key(made.save()))?;
    Ok(made)
}

/// The key this phone signs in with, made the first time it is asked for.
pub fn phone_key() -> Result<String, String> {
    const ID: &str = "phone-key";
    if let Some(Auth::Key(key)) = read(ID) {
        return Ok(key);
    }
    let made = comet_core::ssh::generate_key("Comet").map_err(|e| e.to_string())?;
    write(ID, &Auth::Key(made.private.clone()))?;
    Ok(made.private)
}
