use embed_manifest::manifest::{DpiAwareness, SupportedOS};
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest(
            new_manifest("Lumora.Player")
                .supported_os(SupportedOS::Windows10..)
                .dpi_awareness(DpiAwareness::PerMonitorV2),
        )
        .expect("manifest embeds");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../app/assets/icon/lumora.ico");
        res.set("FileDescription", "Lumora oynatıcı");
        res.set("ProductName", "Lumora");
        res.compile().expect("icon resource compiles");
    }
    println!("cargo:rerun-if-changed=../app/assets/icon/lumora.ico");
    println!("cargo:rerun-if-changed=build.rs");
}
