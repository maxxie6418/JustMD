use std::{io::Read, path::Path, sync::Mutex};

use jni::{
    JNIEnv, JavaVM,
    objects::{JObject, JString},
};
use justmd_core::mobile::{MAX_ATTACHMENT_BYTES, MobileDocument};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Url};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};

use crate::android_attachment::{Format, first_supported};
use crate::android_reading_memory::{self, ReadingMemory};

#[derive(Default)]
struct PendingAttachment(Mutex<Vec<Url>>);

#[derive(Default)]
struct Attachments(Mutex<crate::android_attachment::Sessions>);

#[derive(Serialize)]
struct Attachment {
    id: String,
    name: String,
    format: Format,
    content: String,
    session: u32,
    count: usize,
}

#[tauri::command]
async fn pick_attachment(app: AppHandle) -> Result<Option<Attachment>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("打开文件")
            .add_filter("Markdown、TXT", &["md", "markdown", "txt"])
            .blocking_pick_file()
            .map(|file| read_attachment(&app, [file]))
            .transpose()
    })
    .await
    .map_err(|_| "无法打开系统文件选择器。")?
}

#[tauri::command]
async fn receive_attachment(app: AppHandle) -> Result<Option<Attachment>, String> {
    let urls = {
        let state = app.state::<PendingAttachment>();
        let mut pending = state.0.lock().map_err(|_| "无法取得附件。")?;
        std::mem::take(&mut *pending)
    };
    if urls.is_empty() {
        return Ok(None);
    }
    tauri::async_runtime::spawn_blocking(move || {
        read_attachment(&app, urls.into_iter().map(FilePath::Url))
    })
    .await
    .map(Some)
    .map_err(|_| "无法打开附件。")?
    .transpose()
}

fn read_attachment(
    app: &AppHandle,
    files: impl IntoIterator<Item = FilePath>,
) -> Result<Attachment, String> {
    let candidates = files.into_iter().filter_map(|file| {
        let (name, mime) = match &file {
            FilePath::Path(path) => (file_name(path), None),
            FilePath::Url(uri) if uri.scheme() == "content" => {
                let (name, mime) = content_metadata(uri).unwrap_or_default();
                (name.or_else(|| file_name(Path::new(uri.path()))), mime)
            }
            FilePath::Url(_) => return None,
        };
        Some((file, name, mime))
    });
    let (file, name, format) =
        first_supported(candidates).ok_or("请选择本地 Markdown 或 TXT 附件。")?;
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
    let doc = MobileDocument::open(&name, bytes, format == Format::Markdown)?;
    let id = doc.id().to_owned();
    let count = doc.count();
    let content = doc.chunk(0).ok_or("无法读取附件首段。")?;
    let session = app
        .state::<Attachments>()
        .0
        .lock()
        .map_err(|_| "附件会话不可用。")?
        .open(doc);
    Ok(Attachment {
        id,
        name,
        format,
        content,
        session,
        count,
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

#[tauri::command]
async fn attachment_chunk(app: AppHandle, session: u32, index: usize) -> Result<String, String> {
    let doc = app
        .state::<Attachments>()
        .0
        .lock()
        .map_err(|_| "附件会话不可用。")?
        .get(session)
        .ok_or("附件已关闭，请重新打开。")?;
    tauri::async_runtime::spawn_blocking(move || doc.chunk(index))
        .await
        .map_err(|_| "无法读取附件。")?
        .ok_or_else(|| "无效的附件位置。".into())
}

#[tauri::command]
fn release_attachment(app: AppHandle, session: u32) {
    if let Ok(mut sessions) = app.state::<Attachments>().0.lock() {
        sessions.release(session);
    }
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
        .manage(Attachments::default())
        .setup(|app| {
            let path = app.path().app_data_dir()?.join("reading-positions.json");
            app.manage(ReadingMemory::load(path));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            pick_attachment,
            receive_attachment,
            attachment_chunk,
            release_attachment,
            android_reading_memory::reading_positions,
            android_reading_memory::store_reading_position,
        ])
        .build(tauri::generate_context!())
        .expect("failed to start JustMD")
        .run(|app, event| {
            if let tauri::RunEvent::Opened { urls } = event
                && !urls.is_empty()
                && let Ok(mut pending) = app.state::<PendingAttachment>().0.lock()
            {
                *pending = urls;
                drop(pending);
                let _ = app.emit("attachment-opened", ());
            }
        });
}
