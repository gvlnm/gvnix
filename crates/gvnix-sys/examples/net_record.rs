//! Writes this network namespace's netlink recording to stdout (`gvnix_sys::net::record`):
//! `cargo xtask net-record` runs it in the fixture namespace (docs/03 C56.5).
fn main() -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    gvnix_sys::net::record(&mut out)
}
