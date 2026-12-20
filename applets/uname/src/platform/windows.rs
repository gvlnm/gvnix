// Not the pilot: `uname` is registered on Linux only (`AppletMeta::platforms =
// PlatformSet::LINUX`, spec card §6), so the core never runs it here and these functions
// are never called. They exist with the same names and signatures as `linux.rs` so the
// 04 §6 `pub use` re-export compiles on every target G1 checks.

pub fn gnu_processor(machine: &[u8]) -> Vec<u8> {
    machine.to_vec()
}

pub fn gnu_hardware_platform(machine: &[u8]) -> Vec<u8> {
    machine.to_vec()
}

pub fn operating_system() -> &'static [u8] {
    b"unknown"
}
