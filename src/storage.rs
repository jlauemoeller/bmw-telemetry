use std::{fs, path::Path};

use serde::{Serialize, de::DeserializeOwned};

pub fn load_from_file_as_json<T: DeserializeOwned>(path: impl AsRef<Path>) -> anyhow::Result<Option<T>> {
    match fs::read_to_string(path) {
        Ok(contents) => Ok(Some(serde_json::from_str(&contents)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn save_to_file_as_json<T: Serialize>(data: &T, path: impl AsRef<Path>) -> anyhow::Result<()> {
    let json = serde_json::to_string_pretty(data)?;
    fs::write(path, &json)?;

    Ok(())
}
