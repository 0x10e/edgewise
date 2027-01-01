//! Gives the program its icon, its manifest and what Explorer says about it.
fn main() {
    println!("cargo:rerun-if-changed=res");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/edgewise.ico")
        .set_manifest_file("res/edgewise.manifest")
        .set("ProductName", "Edgewise")
        .set("FileDescription", "Edgewise")
        .set("CompanyName", "Edgewise")
        .set("OriginalFilename", "edgewise.exe")
        .set("InternalName", "edgewise")
        .set("LegalCopyright", "Based on Smooth by its contributors, GPL-3.0");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
