//! Gives the program its icon, its manifest and what Explorer says about it.
fn main() {
    println!("cargo:rerun-if-changed=res");
    // Writes the checksum of the file into its header, as Microsoft's own programs have it.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        println!("cargo:rustc-link-arg-bins=/RELEASE");
    }
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/sheen.ico")
        .set_icon_with_id("res/files.ico", "2")
        .set_icon_with_id("res/tasks.ico", "3")
        .set_manifest_file("res/sheen.manifest")
        .set("CompanyName", "Wan0play")
        .set("ProductName", "Sheen")
        .set("FileDescription", "Sheen - Windows 11 Desktop Shell")
        .set("InternalName", "sheen")
        .set("OriginalFilename", "sheen.exe")
        .set("LegalCopyright", "Copyright (C) 2026 Smooth and Sheen contributors (GPL-3.0)")
        .set("Comments", "https://github.com/Wan0play/sheen");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
