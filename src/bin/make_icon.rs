//! Renders assets/logo.svg into assets/icon.ico (multi-size) and
//! assets/icon-256.png (window icon). Run: `cargo run --bin make_icon`

use std::fs;

fn main() {
    let svg = fs::read_to_string("assets/logo.svg").expect("read assets/logo.svg");
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_str(&svg, &opt).expect("parse logo.svg");
    let base = tree.size().width();

    let mut icon_dir = ico::IconDir::new(ico::ResourceType::Icon);
    for size in [16u32, 24, 32, 48, 64, 128, 256] {
        let mut pixmap =
            resvg::tiny_skia::Pixmap::new(size, size).expect("pixmap");
        let scale = size as f32 / base;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        let png = pixmap.encode_png().expect("encode png");
        if size == 256 {
            fs::write("assets/icon-256.png", &png).expect("write icon-256.png");
        }
        // Round-trip through the image crate to get straight (unpremultiplied) RGBA.
        let rgba = image::load_from_memory(&png).expect("decode").to_rgba8();
        let icon_img = ico::IconImage::from_rgba_data(size, size, rgba.into_raw());
        icon_dir.add_entry(ico::IconDirEntry::encode(&icon_img).expect("encode entry"));
    }
    let file = fs::File::create("assets/icon.ico").expect("create icon.ico");
    icon_dir.write(file).expect("write icon.ico");
    println!("wrote assets/icon.ico and assets/icon-256.png");
}
