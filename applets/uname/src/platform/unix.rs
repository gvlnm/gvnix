// The machine for all three, as GNU 9.4 answers on Linux.

pub fn gnu_processor(machine: &[u8]) -> Vec<u8> {
    machine.to_vec()
}

pub fn gnu_hardware_platform(machine: &[u8]) -> Vec<u8> {
    machine.to_vec()
}

pub fn operating_system() -> &'static [u8] {
    if cfg!(target_os = "macos") {
        b"Darwin"
    } else {
        b"unknown"
    }
}
