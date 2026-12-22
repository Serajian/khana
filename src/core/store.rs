//! Keeps settings and the open projects on disk as JSON.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::{env, process};

use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};

/// The folder where Khana keeps everything. `KHANA_DATA` moves it.
pub fn folder() -> PathBuf {
    if let Some(folder) = env::var_os("KHANA_DATA") {
        return folder.into();
    }
    let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
    if cfg!(target_os = "macos") {
        return home.join("Library/Application Support/Khana");
    }
    match env::var_os("XDG_DATA_HOME") {
        Some(data) if !data.is_empty() => PathBuf::from(data).join("khana"),
        _ => home.join(".local/share/khana"),
    }
}

/// A folder of its own for each project, named so that people can recognise it.
pub fn project_folder(data: &Path, root: &Path) -> PathBuf {
    let name = root.file_name().unwrap_or_default().to_string_lossy();
    // FNV-1a: the name has to stay the same in every version of Khana.
    let hash = (root.as_os_str().as_encoded_bytes().iter())
        .fold(0xcbf29ce484222325u64, |hash, byte| (hash ^ *byte as u64).wrapping_mul(0x100000001b3));
    data.join("projects").join(format!("{name}-{hash:016x}"))
}

/// Reads a file. A missing file gives the default. A broken one is moved
/// aside, so nothing the user had is overwritten.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let text = match fs::read(path) {
        Ok(text) => text,
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("khana: {}: {error}", path.display());
            }
            return T::default();
        }
    };
    serde_json::from_slice(&text).unwrap_or_else(|error| {
        eprintln!("khana: {}: {error}", path.display());
        let _ = fs::rename(path, format!("{}.broken", path.display()));
        T::default()
    })
}

/// Only for the user: the files in it hold code from private projects.
pub fn make_folder(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

/// Writes the whole file or nothing.
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let folder = path.parent().context("a file needs a folder")?;
    make_folder(folder)?;
    let draft = path.with_extension(format!("{}.tmp", process::id()));
    fs::write(&draft, serde_json::to_vec(value)?)?;
    fs::rename(&draft, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::fs;

    type Values = BTreeMap<String, u32>;

    #[test]
    fn values_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/folder/a.json");
        let values = Values::from([("a".into(), 1)]);
        save(&path, &values).unwrap();
        save(&path, &values).unwrap();
        assert_eq!(load::<Values>(&path), values);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_missing_file_gives_the_default() {
        assert_eq!(load::<Values>(Path::new("/nowhere/a.json")), Values::new());
    }

    #[test]
    fn a_broken_file_is_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        fs::write(&path, "{broken").unwrap();
        assert_eq!(load::<Values>(&path), Values::new());
        assert_eq!(fs::read_to_string(dir.path().join("a.json.broken")).unwrap(), "{broken");
    }

    #[test]
    fn projects_with_the_same_name_have_their_own_folder() {
        let data = Path::new("/data");
        let (a, b) = (project_folder(data, Path::new("/x/api")), project_folder(data, Path::new("/y/api")));
        assert_ne!(a, b);
        assert_eq!(a, project_folder(data, Path::new("/x/api")));
        assert!(a.file_name().unwrap().to_str().unwrap().starts_with("api-"));
    }
}
