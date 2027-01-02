//! `gvnix-file-rules OUT`: writes `data/magic.db` of the package (`cargo xtask packages make`).

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::env::args_os().nth(1).ok_or("gvnix-file-rules OUT")?;
    Ok(std::fs::write(out, gvnix_file_rules::make()?)?)
}

#[cfg(not(target_os = "linux"))]
fn main() {
    panic!("the rules are made on Linux");
}
