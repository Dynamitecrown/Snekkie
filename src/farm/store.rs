//! The farm in `farm.json`, beside settings.json; saved the same way as
//! Invade's `invade.json`.
//!
//! A file that can't be read, isn't valid, or comes from a newer version
//! is left exactly as it is; the farm then plays from memory and says so.

use std::fs;
use std::io::Read;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::Farm;
use crate::config;

pub const VERSION: u32 = 1;
const MAX_FILE_BYTES: u64 = 1024 * 1024;

#[derive(Serialize)]
struct FileOut<'a> {
    version: u32,
    #[serde(flatten)]
    farm: &'a Farm,
}

#[derive(Deserialize)]
struct FileIn {
    version: u32,
    #[serde(flatten)]
    farm: Farm,
}

pub fn parse(bytes: &[u8]) -> Result<Farm, String> {
    let file: FileIn = serde_json::from_slice(bytes).map_err(|e| format!("it is not a valid farm ({e})"))?;
    if file.version != VERSION {
        return Err(format!("it was written by a different version of Network Farm (format {})", file.version));
    }
    Ok(file.farm)
}

pub fn encode(farm: &Farm) -> Result<String, String> {
    serde_json::to_string_pretty(&FileOut { version: VERSION, farm }).map_err(|e| e.to_string())
}

pub struct FarmStore {
    pub path: PathBuf,
    pub farm: Farm,
    /// Loading failed: play continues from memory and the file is never
    /// written, so nothing in it is lost.
    pub load_error: Option<String>,
    /// The last save failed; the next one tries again.
    pub save_error: Option<String>,
}

impl FarmStore {
    pub fn open(path: PathBuf) -> FarmStore {
        let mut store = FarmStore { path, farm: Farm::default(), load_error: None, save_error: None };
        let result = (|| {
            let file = match fs::File::open(&store.path) {
                Ok(file) => file,
                Err(error)
                    if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) =>
                {
                    return Ok(Farm::default());
                }
                Err(error) => return Err(format!("it could not be read ({error})")),
            };
            let mut bytes = Vec::new();
            file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("it could not be read ({e})"))?;
            if bytes.len() as u64 > MAX_FILE_BYTES {
                return Err("it is larger than 1 MiB".into());
            }
            parse(&bytes)
        })();
        match result {
            Ok(farm) => store.farm = farm,
            Err(error) => store.load_error = Some(error),
        }
        store
    }

    pub fn writable(&self) -> bool {
        self.load_error.is_none()
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.apply_sync(Farm { saved_at: crate::sync::now(), ..self.farm.clone() })
    }

    pub(crate) fn apply_sync(&mut self, farm: Farm) -> Result<(), String> {
        if !self.writable() {
            return Err("The farm is read-only this session".into());
        }
        let result = encode(&farm).and_then(|text| config::write_atomic(&self.path, &text).map_err(|e| e.to_string()));
        if result.is_ok() {
            self.farm = farm;
        }
        self.save_error = result.as_ref().err().cloned();
        result
    }

    /// The one warning the farm should show about its file, if any.
    pub fn warning(&self) -> Option<String> {
        if let Some(error) = &self.load_error {
            return Some(format!(
                "The farm in {} could not be loaded: {error}. The file has not been changed; \
                 this session's farming will not be saved.",
                self.path.display()
            ));
        }
        self.save_error.as_ref().map(|error| {
            format!(
                "Could not save the farm to {}: {error}. Snekkie keeps it and tries again at the next save.",
                self.path.display()
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::farm::{Crop, Source};

    #[test]
    fn missing_file_starts_fresh_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("farm.json");
        let mut store = FarmStore::open(path.clone());
        assert!(store.writable() && store.warning().is_none());
        assert_eq!(store.farm, Farm::default());
        assert!(!path.exists(), "opening never creates the file");
        store.farm.plant(1, Crop::Wheat, 42).unwrap();
        store.farm.earn(Source::Snippet, "", 42, "2026-12-11");
        store.save().unwrap();
        let reopened = FarmStore::open(path.clone());
        assert_eq!(reopened.farm, store.farm);
        assert_eq!(reopened.farm.ledger.today, 5, "the cap survives a restart");
        assert!(std::fs::read_to_string(path).unwrap().contains("\"version\": 1"));
    }

    #[test]
    fn partial_files_get_defaults_and_unknown_data_survives() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("farm.json");
        std::fs::write(&path, r#"{"version":1,"bits":7,"future_field":{"x":1}}"#).unwrap();
        let mut store = FarmStore::open(path.clone());
        assert_eq!((store.farm.bits, store.farm.coins, store.farm.plots.len()), (7, 10, 4));
        store.save().unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("future_field"));
    }

    #[test]
    fn corrupt_and_future_files_are_preserved() {
        for contents in [&b"{not json"[..], br#"{"version":2,"bits":1}"#, br#"{"bits":1}"#] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("farm.json");
            std::fs::write(&path, contents).unwrap();
            let mut store = FarmStore::open(path.clone());
            assert!(!store.writable());
            assert!(store.warning().unwrap().contains("has not been changed"));
            store.farm.bits = 99;
            assert!(store.save().is_err());
            assert_eq!(std::fs::read(&path).unwrap(), contents);
        }
    }
}
