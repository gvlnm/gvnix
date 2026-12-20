// Linux platform policy for `uname`: how the pinned GNU coreutils 9.4 (as built in the
// reference container) derives three of its fields from the machine name. The `uname(2)`
// call itself is the core's — `ctx.uname()` (api-0.12, this applet's contract request) — so
// this file declares no FFI of its own and reads no system state.

/// `-p`: GNU 9.4 as pinned in the reference container (Ubuntu's coreutils carries Debian's
/// `80_fedora_sysinfo.patch`, whose Linux branch is `element = u.machine`). Unpatched GNU
/// 9.4 would print `unknown` here, and so would upstream uutils; the reference binary does
/// not, and it is what G4/G5 compare against. The patch's `i686` + AuthenticAMD → `athlon`
/// special case is not reproduced: it needs a `/proc/cpuinfo` read (this applet opens no
/// files, and its action has no resources), and it cannot happen on this x86_64 pilot. See
/// NOTES.md.
pub fn gnu_processor(machine: &[u8]) -> Vec<u8> {
    machine.to_vec()
}

/// `-i`: the same, plus the patch's rewrite of a 4-byte `i?86` machine to `i386`.
pub fn gnu_hardware_platform(machine: &[u8]) -> Vec<u8> {
    let mut v = machine.to_vec();
    if v.len() == 4 && v[0] == b'i' && v[2] == b'8' && v[3] == b'6' {
        v[1] = b'3';
    }
    v
}

/// `HOST_OPERATING_SYSTEM` of GNU 9.4's configure: `"GNU/"` and the kernel name on a glibc
/// system, the kernel name elsewhere. GNU fixes it when it is built, and so do we — that is
/// why it is a constant and not a lookup.
pub fn operating_system() -> &'static [u8] {
    if cfg!(target_env = "gnu") {
        b"GNU/Linux"
    } else {
        b"Linux"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wiring: `run()` takes the machine from `ctx.uname()` and passes it through the
    /// two derivations, so `-p`/`-i` are exactly what this platform's policy says they are —
    /// whatever machine this host happens to report.
    #[test]
    fn the_derived_fields_follow_this_systems_machine() {
        let r = |args: &[&str]| {
            let out = gvnix_applet_api::testing::run::<crate::Uname>(args, b"");
            assert_eq!(
                out.code,
                0,
                "stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            out.stdout
        };
        let m = r(&["-m"]);
        assert!(!m.is_empty() && m.ends_with(b"\n"), "-m printed nothing");
        let machine = m.trim_ascii_end();
        assert_eq!(r(&["-p"]), format_line(&gnu_processor(machine)), "-p");
        assert_eq!(
            r(&["-i"]),
            format_line(&gnu_hardware_platform(machine)),
            "-i"
        );
        assert_eq!(r(&["-o"]), format_line(operating_system()), "-o");
        // on the x86_64 pilot that means the machine itself, which is what the pinned GNU does
        assert_eq!(r(&["-p"]), m);
    }

    fn format_line(b: &[u8]) -> Vec<u8> {
        let mut v = b.to_vec();
        v.push(b'\n');
        v
    }

    #[test]
    fn the_derived_fields_follow_the_pinned_gnu() {
        assert_eq!(gnu_processor(b"x86_64"), b"x86_64");
        assert_eq!(gnu_processor(b"aarch64"), b"aarch64");
        assert_eq!(gnu_hardware_platform(b"x86_64"), b"x86_64");
        // the patch's rewrite, byte for byte
        for i in [b'3', b'4', b'5', b'6'] {
            assert_eq!(
                gnu_hardware_platform(&[b'i', i, b'8', b'6']),
                b"i386",
                "i{i}86 is reported as i386"
            );
        }
        assert_eq!(
            gnu_hardware_platform(b"i86"),
            b"i86",
            "not 4 bytes: unchanged"
        );
        assert_eq!(gnu_hardware_platform(b"x86_64x"), b"x86_64x");
        assert_eq!(gnu_hardware_platform(b"amdx"), b"amdx");
        assert_eq!(operating_system(), b"GNU/Linux", "this build links glibc");
    }
}
