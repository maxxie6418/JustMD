use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
};

use jni::{
    JNIEnv, JavaVM,
    objects::{JObject, JString},
};
use justmd_core::{document::DocumentSession, storage::decode_markdown};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Url};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};

use crate::android_reading_memory::{self, ReadingMemory};

const MAX_ATTACHMENT_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Default)]
struct PendingAttachment(Mutex<Option<Url>>);

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Format {
    Markdown,
    Text,
    Html,
}

#[derive(Serialize)]
struct Attachment {
    id: String,
    name: String,
    format: Format,
    content: String,
}

#[tauri::command]
async fn pick_attachment(app: AppHandle) -> Result<Option<Attachment>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("打开文件")
            .add_filter(
                "Markdown、TXT、HTML",
                &["md", "markdown", "txt", "html", "htm"],
            )
            .blocking_pick_file()
            .map(|file| read_attachment(&app, file))
            .transpose()
    })
    .await
    .map_err(|_| "无法打开系统文件选择器。")?
}

#[tauri::command]
async fn receive_attachment(app: AppHandle) -> Result<Option<Attachment>, String> {
    let uri = app
        .state::<PendingAttachment>()
        .0
        .lock()
        .map_err(|_| "无法取得附件。")?
        .take();
    let Some(uri) = uri else { return Ok(None) };
    tauri::async_runtime::spawn_blocking(move || read_attachment(&app, FilePath::Url(uri)))
        .await
        .map(Some)
        .map_err(|_| "无法打开附件。")?
        .transpose()
}

fn read_attachment(app: &AppHandle, file: FilePath) -> Result<Attachment, String> {
    let (name, mime) = match &file {
        FilePath::Path(path) => (file_name(path), None),
        FilePath::Url(uri) if uri.scheme() == "content" => {
            let (name, mime) = content_metadata(uri).unwrap_or_default();
            (name.or_else(|| file_name(Path::new(uri.path()))), mime)
        }
        FilePath::Url(_) => return Err("请选择本地附件。".into()),
    };
    let extension = name
        .as_deref()
        .and_then(|name| Path::new(name).extension())
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    let (format, fallback_name) = match (extension.as_deref(), mime.as_deref()) {
        (Some("md" | "markdown"), _) | (None, Some("text/markdown" | "text/x-markdown")) => {
            (Format::Markdown, "附件.md")
        }
        (Some("txt"), _) | (None, Some("text/plain")) => (Format::Text, "附件.txt"),
        (Some("html" | "htm"), _) | (None, Some("text/html")) => (Format::Html, "附件.html"),
        _ => return Err("请选择 Markdown、TXT 或 HTML 附件。".into()),
    };
    let name = name
        .filter(|_| extension.is_some())
        .unwrap_or_else(|| fallback_name.into());
    let mut options = OpenOptions::new();
    options.read(true);
    let mut bytes = Vec::new();
    app.fs()
        .open(file, options)
        .map_err(|_| "无法读取附件，请从来源应用重新打开。")?
        .take(MAX_ATTACHMENT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "读取附件失败，请确认文件已下载。")?;
    if bytes.len() as u64 > MAX_ATTACHMENT_BYTES {
        return Err("附件超过 32 MB。".into());
    }
    let id = blake3::hash(&bytes).to_hex().to_string();
    let content = match format {
        Format::Markdown => {
            DocumentSession::new(PathBuf::from(&name), decode_markdown(bytes)?).render_search_html()
        }
        Format::Text | Format::Html => decode_attachment_text(&bytes)?,
    };
    Ok(Attachment {
        id,
        name,
        format,
        content,
    })
}

fn file_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    Some(
        percent_encoding::percent_decode_str(name)
            .decode_utf8_lossy()
            .rsplit(['/', '\\'])
            .next()?
            .to_owned(),
    )
}

fn decode_attachment_text(bytes: &[u8]) -> Result<String, String> {
    let invalid = || "无法识别编码，请使用 UTF-8 或带 BOM 的 UTF-16 文本。".to_owned();
    if let [first, second, rest @ ..] = bytes
        && matches!((*first, *second), (0xfe, 0xff) | (0xff, 0xfe))
    {
        if rest.len() % 2 != 0 {
            return Err(invalid());
        }
        let big_endian = *first == 0xfe;
        return char::decode_utf16(rest.chunks_exact(2).map(|pair| {
            let pair = [pair[0], pair[1]];
            if big_endian {
                u16::from_be_bytes(pair)
            } else {
                u16::from_le_bytes(pair)
            }
        }))
        .collect::<Result<String, _>>()
        .map_err(|_| invalid());
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    if bytes.contains(&0) {
        return Err(invalid());
    }
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| invalid())
}

fn content_metadata(uri: &Url) -> jni::errors::Result<(Option<String>, Option<String>)> {
    let android = ndk_context::android_context();
    // Android owns the process JVM and the global application context reference.
    let vm = unsafe { JavaVM::from_raw(android.vm().cast()) }?;
    let context = unsafe { JObject::from_raw(android.context().cast()) };
    let mut env = vm.attach_current_thread()?;
    let result = env.with_local_frame(24, |env| {
        let uri_string = env.new_string(uri.as_str())?;
        let uri = env
            .call_static_method(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[(&uri_string).into()],
            )?
            .l()?;
        let resolver = env
            .call_method(
                &context,
                "getContentResolver",
                "()Landroid/content/ContentResolver;",
                &[],
            )?
            .l()?;
        let mime = env
            .call_method(
                &resolver,
                "getType",
                "(Landroid/net/Uri;)Ljava/lang/String;",
                &[(&uri).into()],
            )?
            .l()?;
        let mime = java_string(env, mime)?;
        let name = query_display_name(env, &resolver, &uri).unwrap_or_else(|_| {
            let _ = env.exception_clear();
            None
        });
        Ok((name, mime))
    });
    if result.is_err() && env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    result
}

fn query_display_name(
    env: &mut JNIEnv<'_>,
    resolver: &JObject<'_>,
    uri: &JObject<'_>,
) -> jni::errors::Result<Option<String>> {
    let column = env.new_string("_display_name")?;
    let projection = env.new_object_array(1, "java/lang/String", &column)?;
    let null = JObject::null();
    let cursor = env
        .call_method(
            resolver,
            "query",
            "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",
            &[uri.into(), (&projection).into(), (&null).into(), (&null).into(), (&null).into()],
        )?
        .l()?;
    if cursor.is_null() {
        return Ok(None);
    }
    let result = (|| {
        if !env.call_method(&cursor, "moveToFirst", "()Z", &[])?.z()? {
            return Ok(None);
        }
        let index = env
            .call_method(
                &cursor,
                "getColumnIndex",
                "(Ljava/lang/String;)I",
                &[(&column).into()],
            )?
            .i()?;
        if index < 0 {
            return Ok(None);
        }
        let name = env
            .call_method(
                &cursor,
                "getString",
                "(I)Ljava/lang/String;",
                &[index.into()],
            )?
            .l()?;
        java_string(env, name)
    })();
    if result.is_err() && env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    let _ = env.call_method(&cursor, "close", "()V", &[]);
    result
}

fn java_string(env: &mut JNIEnv<'_>, value: JObject<'_>) -> jni::errors::Result<Option<String>> {
    if value.is_null() {
        return Ok(None);
    }
    Ok(Some(env.get_string(&JString::from(value))?.into()))
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(PendingAttachment::default())
        .setup(|app| {
            let path = app.path().app_data_dir()?.join("reading-positions.json");
            app.manage(ReadingMemory::load(path));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            pick_attachment,
            receive_attachment,
            android_reading_memory::reading_positions,
            android_reading_memory::store_reading_position,
        ])
        .build(tauri::generate_context!())
        .expect("failed to start JustMD")
        .run(|app, event| {
            if let tauri::RunEvent::Opened { urls } = event
                && let Some(uri) = urls.into_iter().next()
                && let Ok(mut pending) = app.state::<PendingAttachment>().0.lock()
            {
                *pending = Some(uri);
                drop(pending);
                let _ = app.emit("attachment-opened", ());
            }
        });
}
