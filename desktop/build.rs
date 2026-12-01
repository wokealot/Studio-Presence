//! Embeds the icon, version information and application manifest on Windows.

fn main() {
    embed_plugin();
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/discord.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-env-changed=STUDIOPRESENCE_DISCORD_APP_ID");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("assets/app.ico");
    resource.set_icon_with_id("assets/discord.ico", "2");
    resource.set_manifest_file("assets/app.manifest");
    resource.set("ProductName", "Studio Presence");
    resource.set("FileDescription", "Studio Presence");
    resource.set("LegalCopyright", "MIT License");
    if let Err(error) = resource.compile() {
        // A missing resource compiler should not make the program unbuildable.
        println!("cargo:warning=resources were not embedded: {error}");
    }
}

/// Bundles the Roblox Studio plugin (built by Rojo) so the app can install it.
/// Without the file the build still succeeds and the install button explains why.
fn embed_plugin() {
    let source = std::path::Path::new("../plugin/build/StudioPresence.rbxmx");
    println!("cargo:rerun-if-changed=../plugin/build/StudioPresence.rbxmx");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set by cargo")).join("plugin.rbxmx");
    let bytes = std::fs::read(source).unwrap_or_default();
    std::fs::write(out, bytes).expect("OUT_DIR is writable");
}
