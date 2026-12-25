//! Incrusta el icono y los metadatos de versión en el ejecutable de Windows
//! (`assets/vortexsync.ico`). En otros sistemas no hace nada.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_resources();
    }
}

#[cfg(windows)]
fn embed_windows_resources() {
    use winres::VersionInfo;

    println!("cargo:rerun-if-changed=assets/vortexsync.ico");
    let mut res = winres::WindowsResource::new();
    res.set_icon("assets/vortexsync.ico");
    res.set_language(0x0c0a); // es-ES
    res.set("ProductName", "VortexSync");
    res.set(
        "FileDescription",
        "VortexSync - reproductor de video y musica 100% Rust",
    );
    res.set("OriginalFilename", "VortexSync.exe");
    res.set("LegalCopyright", "MIT");
    res.set("FileVersion", "0.1.0.0");
    res.set("ProductVersion", "0.1.0.0");
    res.set_version_info(VersionInfo::FILEVERSION, 0x0000_0001_0000_0000);
    res.set_version_info(VersionInfo::PRODUCTVERSION, 0x0000_0001_0000_0000);
    res.set_version_info(VersionInfo::FILEFLAGSMASK, 0x3f);
    res.set_version_info(VersionInfo::FILEOS, 0x0004_0004); // VOS_NT_WINDOWS32
    res.set_version_info(VersionInfo::FILETYPE, 0x0000_0001); // VFT_APP
    if let Err(e) = res.compile() {
        eprintln!("cargo:warning=No se pudieron incrustar los recursos de Windows: {e}");
    }
}
