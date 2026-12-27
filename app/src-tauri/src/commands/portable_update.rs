use std::time::Duration;

use semver::Version;
use tauri::AppHandle;

const RELEASES_URL: &str = "https://github.com/maxxie6418/JustMD/releases";

#[derive(serde::Deserialize)]
struct ReleaseManifest {
    version: String,
    notes: Option<String>,
    portable_url: Option<String>,
}

#[derive(serde::Serialize)]
pub struct PortableUpdate {
    version: String,
    notes: Option<String>,
    download_url: String,
}

impl ReleaseManifest {
    fn portable_update(self, current: &Version) -> Result<Option<PortableUpdate>, String> {
        let version = Version::parse(&self.version).map_err(|_| "更新清单中的版本无效。")?;
        if !version.pre.is_empty() || !version.build.is_empty() {
            return Err("更新清单中的版本无效。".into());
        }
        if version <= *current {
            return Ok(None);
        }
        let url = format!("{RELEASES_URL}/download/v{version}/JustMD_{version}_x64-portable.exe");
        match self.portable_url.as_deref() {
            None => return Err(format!("新版本 {version} 暂未提供单文件版。")),
            Some(published_url) if published_url != url => {
                return Err("更新清单中的单文件版地址无效。".into());
            }
            Some(_) => {}
        }
        Ok(Some(PortableUpdate {
            version: self.version,
            notes: self.notes,
            download_url: url,
        }))
    }
}

#[tauri::command]
pub async fn check_portable_update(app: AppHandle) -> Result<Option<PortableUpdate>, String> {
    // Match the TLS provider used by the installer updater.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let manifest = async {
        reqwest::Client::builder()
            .https_only(true)
            .timeout(Duration::from_secs(30))
            .build()?
            .get(format!("{RELEASES_URL}/latest/download/latest.json"))
            .send()
            .await?
            .error_for_status()?
            .json::<ReleaseManifest>()
            .await
    }
    .await
    .map_err(|error| format!("检查更新失败（{error}）。"))?;
    manifest.portable_update(&app.package_info().version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_a_newer_windows_portable_asset_from_the_official_release() {
        let current = Version::new(0, 6, 53);
        let version = "0.6.54";
        let installer_url =
            format!("{RELEASES_URL}/download/v{version}/JustMD_{version}_x64-setup.exe");
        let url = format!("{RELEASES_URL}/download/v{version}/JustMD_{version}_x64-portable.exe");
        let manifest = |version: &str, portable_url: Option<String>| ReleaseManifest {
            version: version.into(),
            notes: Some("更新说明".into()),
            portable_url,
        };
        assert!(
            manifest("0.6.51", None)
                .portable_update(&current)
                .unwrap()
                .is_none()
        );
        assert!(
            manifest("0.6.53", None)
                .portable_update(&current)
                .unwrap()
                .is_none()
        );
        assert!(
            manifest("0.6.54-rc.1", None)
                .portable_update(&current)
                .is_err()
        );
        assert!(manifest(version, None).portable_update(&current).is_err());
        assert!(
            manifest(version, Some(installer_url))
                .portable_update(&current)
                .is_err()
        );
        assert!(
            manifest(version, Some(url.replace("github.com", "example.com")))
                .portable_update(&current)
                .is_err()
        );
        let update = manifest(version, Some(url.clone()))
            .portable_update(&current)
            .unwrap()
            .unwrap();
        assert_eq!(update.download_url, url);
        assert_eq!(update.notes.as_deref(), Some("更新说明"));
    }
}
