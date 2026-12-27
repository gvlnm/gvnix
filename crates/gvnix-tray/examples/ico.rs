//! Writes the icon as a Windows `.ico` file: `cargo run -p gvnix-tray --example ico FILE [SIZE]..`
#[path = "../src/picture.rs"]
mod picture;

fn main() -> std::io::Result<()> {
    let Some(file) = std::env::args_os().nth(1) else {
        eprintln!("usage: ico FILE [SIZE].. (1 to 256 pixels)");
        std::process::exit(2);
    };
    let mut sizes: Vec<u32> = std::env::args()
        .skip(2)
        .filter_map(|s| s.parse().ok())
        .collect();
    if sizes.is_empty() {
        sizes = vec![16, 20, 24, 32, 40, 48, 64, 256];
    }
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| bitmap(s)).collect();
    let mut out = Vec::new();
    // the list: its kind (1, an icon) and length, then 16 bytes for each picture
    for n in [0u16, 1, sizes.len() as u16] {
        out.extend(n.to_le_bytes());
    }
    let mut at = 6 + 16 * sizes.len() as u32;
    for (s, i) in sizes.iter().zip(&images) {
        // 256 is written as 0
        out.extend([*s as u8, *s as u8, 0, 0]);
        out.extend([1u16, 32].map(u16::to_le_bytes).as_flattened());
        out.extend([i.len() as u32, at].map(u32::to_le_bytes).as_flattened());
        at += i.len() as u32;
    }
    out.extend(images.into_iter().flatten());
    std::fs::write(file, out)
}

/// A bitmap without a file header: colours from the bottom line up, then the mask (all 0, as
/// the pixels have their own transparency). The header counts both, so twice the height.
fn bitmap(size: u32) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend([40, size, size * 2].map(u32::to_le_bytes).as_flattened());
    b.extend([1u16, 32].map(u16::to_le_bytes).as_flattened());
    b.extend([0u8; 24]);
    for line in picture::draw(size as usize, true)
        .chunks(size as usize)
        .rev()
    {
        b.extend(line.iter().flat_map(|p| p.to_le_bytes()));
    }
    b.resize(b.len() + (size.div_ceil(32) * 4 * size) as usize, 0);
    b
}
