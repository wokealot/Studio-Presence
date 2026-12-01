//! Regenerates `assets/app-original.ico`, the built-in fallback mark, from the mark drawn in `canvas.rs`.
//! Run with `cargo run --example make_icon` after changing the mark or accent.

use studio_presence::canvas::{encode_ico, mark_image};

fn main() -> std::io::Result<()> {
    let images: Vec<(i32, Vec<u32>)> =
        [16, 20, 24, 32, 40, 48, 64, 128, 256].into_iter().map(|size| (size, mark_image(size, 0x3B82F6, None))).collect();
    std::fs::write("assets/app-original.ico", encode_ico(&images))?;
    println!("wrote assets/app-original.ico");
    Ok(())
}
