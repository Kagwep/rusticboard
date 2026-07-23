fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    // Embed the exe icon + version metadata on Windows.
    // Guarded on the file existing so `cargo run --bin make_icon` can
    // bootstrap the icon on a fresh checkout.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::path::Path::new("assets/icon.ico").exists()
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Rustic Whiteboard");
        res.set("FileDescription", "Rustic Whiteboard");
        res.set("LegalCopyright", "");
        res.compile().expect("failed to embed Windows resources");
    }
}
