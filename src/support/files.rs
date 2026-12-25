//! Hashes of the files that a deploy brings, saved at the deploy and compared afterwards.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use laravel::task;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::settings;
use crate::support::time;

const MAX_FILES: usize = 50_000;
/// The name of the running program in the baseline.
const EXECUTABLE: &str = "(the program)";

#[derive(Serialize, Deserialize)]
pub struct Baseline {
    pub saved_at: String,
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Difference {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

/// Saves the current hashes. Returns how many files there are.
pub async fn save_baseline() -> laravel::Result<usize> {
    let (path, saved_at) = (baseline_path(), time::iso(time::now()));
    let search = Search::from_settings();

    task::spawn_blocking(move || {
        let baseline = Baseline {
            saved_at,
            files: search.hashes(),
        };
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&path, serde_json::to_vec(&baseline)?)?;

        laravel::Result::Ok(baseline.files.len())
    })
    .await?
}

/// The saved hashes, or `None` when there are none yet.
pub fn baseline() -> Option<Baseline> {
    serde_json::from_slice(&fs::read(baseline_path()).ok()?).ok()
}

/// What changed since the baseline, or `None` without one.
pub async fn compare() -> laravel::Result<Option<Difference>> {
    let Some(before) = baseline() else {
        return Ok(None);
    };
    let search = Search::from_settings();
    let now = task::spawn_blocking(move || search.hashes()).await?;

    Ok(Some(difference(&before.files, &now)))
}

fn difference(before: &BTreeMap<String, String>, now: &BTreeMap<String, String>) -> Difference {
    let missing = |from: &BTreeMap<String, String>, other: &BTreeMap<String, String>| {
        from.keys().filter(|path| !other.contains_key(*path)).cloned().collect()
    };

    Difference {
        added: missing(now, before),
        changed: now
            .iter()
            .filter(|(path, hash)| before.get(*path).is_some_and(|old| old != *hash))
            .map(|(path, _)| path.clone())
            .collect(),
        removed: missing(before, now),
    }
}

/// A path in the application, or an absolute one as it is.
pub fn absolute(path: &str) -> PathBuf {
    laravel::config().app.base_path.join(path)
}

pub fn baseline_path() -> PathBuf {
    absolute(&settings().security.files.baseline)
}

/// The regular files below a path. Symbolic links are never followed: `public/storage` is one.
pub fn below(path: &Path, limit: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![path.to_owned()];

    while let Some(path) = folders.pop() {
        let Ok(kind) = fs::symlink_metadata(&path) else {
            continue;
        };
        if kind.is_file() {
            found.push(path);
        } else if kind.is_dir()
            && let Ok(entries) = fs::read_dir(&path)
        {
            folders.extend(entries.flatten().map(|entry| entry.path()));
        }
        if found.len() >= limit {
            break;
        }
    }

    found
}

pub fn has_extension(path: &Path, extensions: &[String]) -> bool {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    extensions
        .iter()
        .any(|extension| name.ends_with(&format!(".{extension}")))
}

struct Search {
    root: PathBuf,
    paths: Vec<PathBuf>,
    extensions: Option<Vec<String>>,
    executable: bool,
}

impl Search {
    fn from_settings() -> Self {
        let settings = settings();
        let files = &settings.security.files;

        Self {
            root: laravel::config().app.base_path.clone(),
            paths: files.paths.iter().map(|path| absolute(path)).collect(),
            extensions: files.extensions.clone(),
            executable: files.executable,
        }
    }

    fn hashes(&self) -> BTreeMap<String, String> {
        let mut hashes: BTreeMap<_, _> = self
            .paths
            .iter()
            .flat_map(|path| below(path, MAX_FILES))
            .filter(|path| {
                self.extensions
                    .as_ref()
                    .is_none_or(|extensions| has_extension(path, extensions))
            })
            .take(MAX_FILES)
            .filter_map(|path| {
                let name = path.strip_prefix(&self.root).unwrap_or(&path);

                Some((name.to_string_lossy().into_owned(), hash(&path)?))
            })
            .collect();
        if self.executable
            && let Some(hash) = std::env::current_exe().ok().and_then(|path| hash(&path))
        {
            hashes.insert(EXECUTABLE.into(), hash);
        }

        hashes
    }
}

fn hash(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer).ok()? {
            0 => return Some(hex::encode(hasher.finalize())),
            read => hasher.update(&buffer[..read]),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Difference, difference};

    #[test]
    fn a_file_is_added_changed_or_removed() {
        let files = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(path, hash)| ((*path).into(), (*hash).into()))
                .collect()
        };
        let before = files(&[("a", "1"), ("b", "1"), ("c", "1")]);
        let now = files(&[("a", "1"), ("b", "2"), ("d", "1")]);

        assert_eq!(
            difference(&before, &now),
            Difference {
                added: vec!["d".into()],
                changed: vec!["b".into()],
                removed: vec!["c".into()]
            }
        );
    }
}
