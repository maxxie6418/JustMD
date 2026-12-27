use std::{fs, io::Write, path::PathBuf, sync::Mutex};

use serde::{Deserialize, Serialize};
#[cfg(target_os = "android")]
use tauri::{AppHandle, Manager};

use crate::android_attachment::supported_position;

const POSITION_LIMIT: usize = 250;
// Keep unsupported records opaque so a rollback can still read their original fields.
type StoredEntries = Vec<(String, serde_json::Value)>;
type Entries = Vec<(String, ReadingPosition)>;

#[derive(Serialize, Deserialize)]
pub struct ReadingPosition {
    block: usize,
    fraction: f64,
    ratio: f64,
}

pub struct ReadingMemory {
    path: PathBuf,
    entries: Mutex<StoredEntries>,
}

impl ReadingMemory {
    pub fn load(path: PathBuf) -> Self {
        let entries = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path,
            entries: Mutex::new(entries),
        }
    }

    fn positions(&self) -> Result<Entries, String> {
        let entries = self.entries.lock().map_err(|_| "无法读取阅读位置。")?;
        Ok(entries
            .iter()
            .filter(|(key, _)| supported_position(key))
            .filter_map(|(key, value)| {
                Some((key.clone(), serde_json::from_value(value.clone()).ok()?))
            })
            .collect())
    }

    fn store(&self, key: String, position: ReadingPosition) -> Result<(), String> {
        if key.len() > 4096
            || !supported_position(&key)
            || !position.fraction.is_finite()
            || !(0.0..=1.0).contains(&position.ratio)
        {
            return Err("阅读位置无效。".into());
        }
        let mut entries = self.entries.lock().map_err(|_| "无法保存阅读位置。")?;
        let mut updated = entries.clone();
        updated.retain(|(saved_key, _)| saved_key != &key);
        updated.push((
            key,
            serde_json::to_value(position).map_err(|_| "无法保存阅读位置。")?,
        ));
        let active = updated
            .iter()
            .filter(|(key, _)| supported_position(key))
            .count();
        let mut excess = active.saturating_sub(POSITION_LIMIT);
        updated.retain(|(key, _)| {
            if excess > 0 && supported_position(key) {
                excess -= 1;
                return false;
            }
            true
        });

        let directory = self.path.parent().ok_or("找不到阅读记录目录。")?;
        fs::create_dir_all(directory).map_err(|_| "无法创建阅读记录目录。")?;
        let mut temporary =
            tempfile::NamedTempFile::new_in(directory).map_err(|_| "无法写入阅读记录。")?;
        serde_json::to_writer(&mut temporary, &updated).map_err(|_| "无法写入阅读记录。")?;
        temporary.flush().map_err(|_| "无法写入阅读记录。")?;
        temporary
            .as_file()
            .sync_all()
            .map_err(|_| "无法同步阅读记录。")?;
        temporary
            .persist(&self.path)
            .map_err(|_| "无法更新阅读记录。")?;
        *entries = updated;
        Ok(())
    }
}

#[cfg(target_os = "android")]
#[tauri::command]
pub fn reading_positions(app: AppHandle) -> Result<Entries, String> {
    app.state::<ReadingMemory>().positions()
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn store_reading_position(
    app: AppHandle,
    key: String,
    position: ReadingPosition,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<ReadingMemory>().store(key, position))
        .await
        .map_err(|_| "无法保存阅读位置。")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn old_records_stay_on_disk_and_never_replace_active_positions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reading-positions.json");
        let legacy = json!(["a.HTML:hash", {"block": 4, "ratio": 0.6, "fraction": 0.1, "htmlMode": "mobile"}]);
        let mut rows = vec![legacy.clone()];
        for i in 0..POSITION_LIMIT {
            rows.push(
                json!([format!("draft:{i}.md:hash"), {"block": i, "ratio": 0.7, "fraction": 0.2}]),
            );
        }
        let original = serde_json::to_vec(&rows).unwrap();
        fs::write(&path, &original).unwrap();
        let memory = ReadingMemory::load(path.clone());
        assert_eq!(memory.positions().unwrap().len(), POSITION_LIMIT);
        let position = || ReadingPosition {
            block: 5,
            ratio: 0.25,
            fraction: 0.5,
        };
        assert!(memory.store("a.HTML:hash".into(), position()).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);

        memory.store("notes.txt:new".into(), position()).unwrap();
        let saved: Vec<serde_json::Value> =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved[0], legacy);
        let restored = ReadingMemory::load(path).positions().unwrap();
        assert_eq!(restored.len(), POSITION_LIMIT);
        assert_eq!(restored[0].0, "draft:1.md:hash");
        assert_eq!(restored[0].1.block, 1);
        assert_eq!(restored.last().unwrap().0, "notes.txt:new");
        assert_eq!(restored.last().unwrap().1.ratio, 0.25);
    }
}
