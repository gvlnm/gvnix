//! The fuzz targets' tame() filter (`../fuzz/tame.rs`) and its regression cases.
//!
//! The tests live next to the filter itself (inside `tame.rs`) so the fuzz targets and
//! this test compile the very same code; this file only pulls it into `cargo test`.
#[path = "../fuzz/tame.rs"]
mod tame;
