#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
mod android_attachment;
#[cfg(any(target_os = "android", test))]
mod android_reading_memory;

#[cfg(target_os = "android")]
#[tauri::mobile_entry_point]
pub fn run() {
    android::run();
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    #[test]
    fn packaged_file_associations_match_each_reader() {
        for (platform, config) in [
            ("desktop", include_str!("../tauri.conf.json")),
            ("macos", include_str!("../tauri.macos.conf.json")),
            ("android", include_str!("../tauri.android.conf.json")),
        ] {
            let config: serde_json::Value = serde_json::from_str(config).unwrap();
            let associations = config["bundle"]["fileAssociations"].as_array().unwrap();
            let mut extensions = BTreeSet::new();
            for association in associations {
                for ext in association["ext"].as_array().unwrap() {
                    let ext = ext.as_str().unwrap();
                    extensions.insert(ext);
                    if platform == "android" {
                        let mime = association["mimeType"].as_str().unwrap();
                        assert!(matches!(
                            (ext, mime),
                            ("md" | "markdown", "text/markdown" | "text/x-markdown")
                                | ("txt", "text/plain")
                        ));
                    }
                }
            }
            let mut expected = BTreeSet::from(["md", "markdown"]);
            if platform == "android" {
                expected.insert("txt");
            }
            assert_eq!(extensions, expected, "{platform}");
        }
    }
}
