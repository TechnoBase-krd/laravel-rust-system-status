//! Signs the package's own requests to risky paths, such as `/.env`, so the security monitor
//! doesn't report the server as a scanner. A signature is valid for its path for 5 to 10 minutes.

use hmac::{Hmac, KeyInit, Mac};
use laravel::http::Request;
use sha2::Sha256;

pub const HEADER: &str = "x-status-probe-signature";
const WINDOW: i64 = 300;

pub fn hmac(secret: &str, text: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("a key of any length is valid");
    mac.update(text.as_bytes());

    hex::encode(mac.finalize().into_bytes())
}

/// Compares in the same time wherever the texts differ.
pub fn same(one: &str, other: &str) -> bool {
    one.len() == other.len()
        && one
            .bytes()
            .zip(other.bytes())
            .fold(0, |difference, (one, other)| difference | (one ^ other))
            == 0
}

/// The signature for a path, or `None` without an `APP_KEY`.
pub fn sign(path: &str) -> Option<String> {
    for_window(path, slot())
}

pub fn is_valid(request: &Request) -> bool {
    let Some(given) = request.header(HEADER) else {
        return false;
    };

    [slot(), slot() - 1]
        .into_iter()
        .filter_map(|window| for_window(request.path(), window))
        .any(|expected| same(&expected, given))
}

fn slot() -> i64 {
    super::time::now().as_second() / WINDOW
}

fn for_window(path: &str, window: i64) -> Option<String> {
    let config = laravel::config();
    let key = config.app.key.as_deref().filter(|key| !key.is_empty())?;

    Some(hmac(
        key,
        &format!("system-status-probe|/{}|{window}", path.trim_start_matches('/')),
    ))
}
