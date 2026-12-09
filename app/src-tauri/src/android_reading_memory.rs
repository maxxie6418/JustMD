use std::{fs, io::Write, path::PathBuf, sync::Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

const POSITION_LIMIT: usize = 250;
type Entries = Vec<(String, ReadingPosition)>;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum HtmlMode {
    Desktop,
    Mobile,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingPosition {
    block: usize,
    fraction: f64,
    ratio: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    html_mode: Option<HtmlMode>,
}

pub struct ReadingMemory {
    path: PathBuf,
    entries: Mutex<Entries>,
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

    fn store(&self, key: String, position: ReadingPosition) -> Result<(), String> {
        let mut entries = self.entries.lock().map_err(|_| "无法保存阅读位置。")?;
        let mut updated = entries.clone();
        updated.retain(|(saved_key, _)| saved_key != &key);
        updated.push((key, position));
        if updated.len() > POSITION_LIMIT {
            updated.drain(..updated.len() - POSITION_LIMIT);
        }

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

#[tauri::command]
pub fn reading_positions(app: AppHandle) -> Result<Entries, String> {
    app.state::<ReadingMemory>()
        .entries
        .lock()
        .map(|entries| entries.clone())
        .map_err(|_| "无法读取阅读位置。".into())
}

#[tauri::command]
pub async fn store_reading_position(
    app: AppHandle,
    key: String,
    position: ReadingPosition,
) -> Result<(), String> {
    if key.is_empty()
        || key.len() > 4096
        || !position.fraction.is_finite()
        || !(0.0..=1.0).contains(&position.ratio)
    {
        return Err("阅读位置无效。".into());
    }
    tauri::async_runtime::spawn_blocking(move || app.state::<ReadingMemory>().store(key, position))
        .await
        .map_err(|_| "无法保存阅读位置。")?
}
