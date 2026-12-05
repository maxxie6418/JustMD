use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Component, Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use tauri::{Window, async_runtime};
use tauri_plugin_dialog::DialogExt;

use super::{DocumentSelection, open_path, window_session};

const IMAGE_LIMIT: u64 = 20 * 1024 * 1024;
const EMBED_LIMIT: u64 = 512 * 1024;
const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "avif"];

#[derive(serde::Serialize)]
pub struct ImageReference {
    path: String,
    alt: String,
}

#[derive(serde::Serialize)]
pub struct NoteReference {
    path: String,
    text: String,
}

fn document_path(window: &Window, id: u64) -> Result<PathBuf, String> {
    let session = window_session(window)?;
    let mut documents = session
        .documents
        .documents
        .lock()
        .map_err(|_| "文档会话暂不可用。")?;
    let active = documents.active(id)?;
    if active.draft {
        return Err("请先保存 Markdown 文档，再插入或读取本地附件。".into());
    }
    Ok(active.key.clone())
}

fn image_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "avif" => Some("image/avif"),
        _ => None,
    }
}

fn within(path: &Path, root: &Path) -> Option<PathBuf> {
    let path = path.canonicalize().ok()?;
    (path.starts_with(root) && path.is_file()).then_some(path)
}

fn relative_path(value: &str) -> Option<PathBuf> {
    let value = percent_decode_str(value).decode_utf8().ok()?;
    if value.contains([':', '\0']) {
        return None;
    }
    let path = PathBuf::from(value.as_ref());
    (!path.as_os_str().is_empty()
        && path.components().all(|part| {
            matches!(
                part,
                Component::Normal(_) | Component::CurDir | Component::ParentDir
            )
        }))
    .then_some(path)
}

fn reference_path(root: &Path, path: &Path) -> Result<String, String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| "图片路径不在文档目录下。")?;
    let components = relative
        .iter()
        .map(|name| {
            let text = name.to_string_lossy();
            utf8_percent_encode(&text, NON_ALPHANUMERIC)
                .to_string()
                .replace("%2D", "-")
                .replace("%2E", ".")
                .replace("%5F", "_")
        })
        .collect::<Vec<_>>();
    Ok(format!("./{}", components.join("/")))
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    if file.metadata().map_err(|error| error.to_string())?.len() > limit {
        return Err("所选文件超过大小限制。".into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("所选文件超过大小限制。".into());
    }
    Ok(bytes)
}

fn store_image(root: &Path, image: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let folder = root.join("assets");
    match fs::create_dir(&folder) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.to_string()),
    }
    let folder = folder.canonicalize().map_err(|error| error.to_string())?;
    if !folder.starts_with(root) || folder == root {
        return Err("图片附件目录指向文档目录之外。".into());
    }
    let stem = image
        .file_stem()
        .ok_or("图片文件名无效。")?
        .to_string_lossy();
    let extension = image
        .extension()
        .ok_or("图片文件名无效。")?
        .to_string_lossy();
    for index in 1..=1000 {
        let name = if index == 1 {
            format!("{stem}.{extension}")
        } else {
            format!("{stem}-{index}.{extension}")
        };
        let path = folder.join(name);
        let file = OpenOptions::new().write(true).create_new(true).open(&path);
        match file {
            Ok(mut file) => {
                use std::io::Write;
                if let Err(error) = file.write_all(bytes) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(error.to_string());
                }
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("同名图片过多，请重命名后再试。".into())
}

#[tauri::command]
pub async fn choose_document_image(
    window: Window,
    id: u64,
) -> Result<Option<ImageReference>, String> {
    async_runtime::spawn_blocking(move || {
        let document = document_path(&window, id)?;
        let root = document.parent().ok_or("文档目录无效。")?;
        let Some(selected) = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("插入图片")
            .add_filter("图片", EXTENSIONS)
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        if document_path(&window, id)? != document {
            return Err("当前文档已切换，请重新插入。".into());
        }
        let image = selected
            .into_path()
            .map_err(|_| "无法取得所选图片路径。")?
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if image_type(&image).is_none() || !image.is_file() {
            return Err("请选择 PNG、JPG、GIF、WebP、BMP 或 AVIF 图片。".into());
        }
        let data = read_bounded(&image, IMAGE_LIMIT)?;
        let path = if image.starts_with(root) {
            image.clone()
        } else {
            store_image(root, &image, &data)?
        };
        let alt = image
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Ok(Some(ImageReference {
            path: reference_path(root, &path)?,
            alt,
        }))
    })
    .await
    .map_err(|_| "图片选择已中断。")?
}

pub(super) fn resource_root(window: &Window, document: &Path) -> Result<PathBuf, String> {
    Ok(window_session(window)?
        .workspace
        .root_for(document)
        .or_else(|| document.parent().map(Path::to_path_buf))
        .ok_or("文档目录无效。")?)
}

fn source_folder(root: &Path, active: &Path, source: Option<String>) -> Option<PathBuf> {
    let path = source
        .map(PathBuf::from)
        .unwrap_or_else(|| active.to_path_buf());
    if path == active {
        return path.parent().map(Path::to_path_buf);
    }
    let path = within(&path, root)?;
    if !justmd_core::storage::supports_markdown_path(&path) {
        return None;
    }
    path.parent().map(Path::to_path_buf)
}

#[tauri::command]
pub async fn document_image(
    window: Window,
    id: u64,
    path: String,
    source: Option<String>,
) -> Result<Option<String>, String> {
    async_runtime::spawn_blocking(move || {
        let active = document_path(&window, id)?;
        let root = resource_root(&window, &active)?;
        let Some(folder) = source_folder(&root, &active, source) else {
            return Ok(None);
        };
        local_image_data(&root, &folder, &path)
    })
    .await
    .map_err(|_| "图片读取已中断。")?
}

pub(super) fn local_image_data(
    root: &Path,
    folder: &Path,
    path: &str,
) -> Result<Option<String>, String> {
    let Some(path) = relative_path(path) else {
        return Ok(None);
    };
    let Some(image) = within(&folder.join(&path), root).or_else(|| within(&root.join(&path), root))
    else {
        return Ok(None);
    };
    let Some(mime) = image_type(&image) else {
        return Ok(None);
    };
    let bytes = read_bounded(&image, IMAGE_LIMIT)?;
    Ok(Some(format!(
        "data:{mime};base64,{}",
        STANDARD.encode(bytes)
    )))
}

fn wiki_path(
    window: &Window,
    active: &Path,
    file: &str,
    source: Option<String>,
) -> Option<PathBuf> {
    let root = resource_root(window, active).ok()?;
    if file.is_empty() {
        return match source {
            None => Some(active.to_path_buf()),
            Some(source) => within(Path::new(&source), &root)
                .filter(|path| justmd_core::storage::supports_markdown_path(path)),
        };
    }
    let folder = source_folder(&root, active, source)?;
    let mut file = relative_path(file)?;
    if !justmd_core::storage::supports_markdown_path(&file) {
        let mut name = file.as_os_str().to_owned();
        name.push(".md");
        file = PathBuf::from(name);
    }
    within(&folder.join(&file), &root)
        .or_else(|| within(&root.join(&file), &root))
        .or_else(|| {
            if file.components().count() != 1 {
                return None;
            }
            let session = window_session(window).ok()?;
            let candidate = session
                .workspace
                .unique_document(&root, file.file_name()?)?;
            within(&candidate, &root)
        })
}

#[tauri::command]
pub async fn read_wiki_note(
    window: Window,
    id: u64,
    file: String,
    source: Option<String>,
) -> Result<Option<NoteReference>, String> {
    async_runtime::spawn_blocking(move || {
        let active = document_path(&window, id)?;
        let Some(path) = wiki_path(&window, &active, &file, source) else {
            return Ok(None);
        };
        let bytes = read_bounded(&path, EMBED_LIMIT)?;
        let text = String::from_utf8(bytes).map_err(|_| "嵌入文档使用了不受支持的编码。")?;
        Ok(Some(NoteReference {
            path: path.to_string_lossy().into_owned(),
            text,
        }))
    })
    .await
    .map_err(|_| "嵌入内容读取已中断。")?
}

#[tauri::command]
pub async fn open_wiki_note(
    window: Window,
    id: u64,
    file: String,
    source: Option<String>,
) -> Result<Option<DocumentSelection>, String> {
    async_runtime::spawn_blocking(move || {
        let active = document_path(&window, id)?;
        let Some(path) = wiki_path(&window, &active, &file, source) else {
            return Ok(None);
        };
        let root = resource_root(&window, &active)?;
        open_path(&window, path, Some(&root)).map(Some)
    })
    .await
    .map_err(|_| "维基链接打开已中断。")?
}
