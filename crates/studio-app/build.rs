//! Gives the Windows program its icon. Other systems need nothing.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    // Both ends: the resource compiler only exists on Windows.
    if cfg!(windows) && std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico").set("ProductName", "Taffy").set("FileDescription", "Taffy");
        // A missing icon isn't worth failing the build.
        if let Err(e) = resource.compile() {
            println!("cargo:warning=The program will have no icon: {e}");
        }
    }
}
