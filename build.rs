//! Puts the icon, name and version into the Windows program.
fn main() {
    println!("cargo:rerun-if-changed=assets/lifscope.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/lifscope.ico")
        .set("ProductName", "LifScope")
        .set("FileDescription", "LifScope, viewer for microscope files")
        .set("CompanyName", "Hashir Gauri")
        .set("LegalCopyright", "Copyright (c) 2026 Hashir Gauri, MIT License")
        .set("OriginalFilename", "LifScope.exe");
    // without a resource compiler (windres or rc.exe) the program is the same, but shows no icon and version in Explorer
    if let Err(e) = r.compile() {
        println!("cargo:warning=no icon and version in the program: {e}");
    }
}
