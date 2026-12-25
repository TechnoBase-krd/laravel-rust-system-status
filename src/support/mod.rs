pub(crate) mod error;
pub(crate) mod files;
pub(crate) mod ip;
pub(crate) mod latency;
pub(crate) mod pattern;
pub(crate) mod signature;
pub(crate) mod time;

use laravel::cache::{self, Repository};

/// A cache store by its name, or the default one.
pub(crate) fn store(name: Option<&str>) -> laravel::Result<Repository> {
    match name {
        Some(name) => cache::store(name),
        None => cache::manager().default_store(),
    }
}

/// The first characters of a text, for a column of that length.
pub(crate) fn cut(text: &str, length: usize) -> String {
    text.chars().take(length).collect()
}
