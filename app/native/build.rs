// The two MiSans files are populated by the desktop build and are intentionally
// absent from a clean Git checkout. Include both or neither, without downloading
// anything or making the portable core depend on the Windows font sources.
fn main() {
    println!("cargo:rustc-check-cfg=cfg(justmd_misans)");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let fonts = std::path::Path::new("../public/fonts");
    println!("cargo:rerun-if-changed={}", fonts.display());
    if [
        "misans-sc.woff2",
        "misans-latin.woff2",
        "misans-license.pdf",
    ]
    .iter()
    .all(|file| fonts.join(file).is_file())
    {
        println!("cargo:rustc-cfg=justmd_misans");
    }
}
