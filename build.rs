fn main() {
    println!("cargo:rerun-if-changed=assets/komtr.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let gnu = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu");
    if !cfg!(windows) && !gnu {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    if gnu && !cfg!(windows) {
        res.set_toolkit_path("/usr/bin").set_windres_path("x86_64-w64-mingw32-windres").set_ar_path("x86_64-w64-mingw32-ar");
    }
    res.set_icon("assets/komtr.ico");
    res.set("FileDescription", "KomtrZ");
    res.set("ProductName", "KomtrZ");
    if let Err(e) = res.compile() {
        println!("cargo:warning=icon resource not embedded: {e}");
    }
}
