//! The G9 fuzz target's argument rewriting, as a test target of the *applet* crate, on
//! purpose: what it tests (`fuzz/fuzz_targets/args_clamp.rs`) is the rule that decides which
//! argument holds a chunk count, and a rule only a person can run is a rule that rots.
//! `applets/*/fuzz` is excluded from this workspace (root `Cargo.toml`), so nothing under it
//! is built by `cargo test -p applet-<name>` (G3) or by CI's `cargo test --workspace`;
//! including the module here is what puts its tests in a gate. The rule is plain Rust —
//! neither libFuzzer nor nightly is needed to check it — which is what makes this possible.
//! The target that uses it says the same from its side (`fuzz/fuzz_targets/fuzz_args.rs`).
//!
//! Run alone: `cargo test -p applet-split --test fuzz_clamp`.
#[path = "../fuzz/fuzz_targets/args_clamp.rs"]
mod args_clamp;
