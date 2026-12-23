fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-light".into());
    slint_build::compile_with_config("ui/main.slint", config).expect("the UI must compile");
    println!("cargo:rerun-if-changed=assets");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("ProductName", "Checalisto")
            .set("FileDescription", "Checalisto")
            .set_language(0x080A); // Spanish (Mexico)
        if cfg!(not(windows)) {
            res.set_toolkit_path("/usr/bin")
                .set_windres_path("x86_64-w64-mingw32-windres")
                .set_ar_path("x86_64-w64-mingw32-ar");
        }
        res.compile().expect("the Windows icon and version must embed");
    }
}
