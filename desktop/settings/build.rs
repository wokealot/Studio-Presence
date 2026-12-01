fn main() {
    slint_build::compile_with_config("ui/app.slint", slint_build::CompilerConfiguration::new().with_style("fluent-dark".into()))
        .expect("the Slint UI compiles");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../assets/app.ico");
        resource.set("ProductName", "Studio Presence");
        resource.set("FileDescription", "Studio Presence settings");
        if let Err(error) = resource.compile() {
            println!("cargo:warning=resources were not embedded: {error}");
        }
    }
}
