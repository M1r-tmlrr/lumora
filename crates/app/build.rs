fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon/lumora.ico");
        res.set("FileDescription", "Lumora");
        res.set("ProductName", "Lumora");
        res.compile().expect("icon resource compiles");
    }
    println!("cargo:rerun-if-changed=assets/icon/lumora.ico");
    println!("cargo:rerun-if-changed=build.rs");
}
