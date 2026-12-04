use std::{
    io::Write,
    os::windows::ffi::OsStrExt,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

use tauri::{AppHandle, Url, WebviewUrl, WebviewWindowBuilder, webview::PageLoadEvent};
use webview2_com::{Microsoft::Web::WebView2::Win32::ICoreWebView2_7, PrintToPdfCompletedHandler};
use windows::core::{Interface, PCWSTR};

static NEXT: AtomicU64 = AtomicU64::new(1);

pub(super) fn print(app: &AppHandle, html: &str, output: &Path) -> Result<(), String> {
    let mut source = tempfile::Builder::new()
        .suffix(".html")
        .tempfile()
        .map_err(|error| error.to_string())?;
    source
        .write_all(html.as_bytes())
        .map_err(|error| error.to_string())?;
    let source = source.into_temp_path();
    let url = Url::from_file_path(&source).map_err(|_| "无法打开暂存的打印页面。")?;
    let path: Vec<u16> = output.as_os_str().encode_wide().chain([0]).collect();
    let (loaded, page) = mpsc::channel();
    let label = format!("justmd-print-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let webview = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        .visible(false)
        .focused(false)
        .on_page_load(move |_, payload| {
            if payload.event() == PageLoadEvent::Finished {
                let _ = loaded.send(());
            }
        })
        .build()
        .map_err(|error| format!("无法启动打印视图（{error}）。"))?;
    let result = (|| {
        page.recv_timeout(Duration::from_secs(30))
            .map_err(|_| "打印页面未能载入。")?;
        let (done, result) = mpsc::channel();
        webview
            .with_webview(move |webview| {
                let started = unsafe {
                    (|| {
                        let core = webview
                            .controller()
                            .CoreWebView2()?
                            .cast::<ICoreWebView2_7>()?;
                        let completion = done.clone();
                        let handler =
                            PrintToPdfCompletedHandler::create(Box::new(move |status, printed| {
                                let outcome =
                                    status.map_err(|error| error.to_string()).and_then(|_| {
                                        if printed {
                                            Ok(())
                                        } else {
                                            Err("WebView2 未生成 PDF。".into())
                                        }
                                    });
                                let _ = completion.send(outcome);
                                Ok(())
                            }));
                        core.PrintToPdf(PCWSTR(path.as_ptr()), None, &handler)
                    })()
                };
                if let Err(error) = started {
                    let _ = done.send(Err(error.to_string()));
                }
            })
            .map_err(|error| error.to_string())?;
        result
            .recv_timeout(Duration::from_secs(90))
            .map_err(|_| "PDF 打印任务未完成。")?
    })();
    let _ = webview.close();
    result
}
