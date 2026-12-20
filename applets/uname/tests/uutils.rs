// upstream: tests/by-util/test_uname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2): copied with the `uutests` imports
//! changed to `gvnix_test` and nothing else changed, except where a `// gvnix:` comment marks
//! an adaptation. Two upstream tests are not ported — `-A/--all-labeled` is not an option of
//! GNU coreutils 9.4, our `gnu_ref`; they are listed under "Excluded upstream tests" in
//! UPSTREAM.md, and the golden case `uname-err-all-labeled` pins what GNU answers for `-A`.
//!
//! Two ported tests had to change their expectation, because upstream answers `unknown` for
//! `-p`/`-i` while the pinned GNU answers the machine type (`cargo xtask gnu-run uname -- -p`
//! prints `x86_64`); see UPSTREAM.md "Upstream differences found". The ported form asserts
//! the rule instead of one host's value: `-p` and `-i` print what `-m` prints.
//!
//! Run with `cargo xtask uutils-tests uname`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_test::{at_and_ucmd, new_ucmd};
// gvnix: `regex` comes from the API's re-export (04 §1); upstream takes it as a dev-dependency.
use gvnix_applet_api::prelude::regex::Regex;

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_uname() {
    new_ucmd!().succeeds();
}

#[test]
fn test_uname_compatible() {
    new_ucmd!().arg("-a").succeeds();
}

#[test]
fn test_uname_name() {
    new_ucmd!().arg("-n").succeeds();
}

#[test]
fn test_uname_processor() {
    // gvnix: upstream asserts `unknown` ("we never determine either one"). GNU coreutils 9.4
    // as pinned in the reference container prints the machine type for `-p` — Ubuntu carries
    // Debian's `80_fedora_sysinfo.patch`, whose Linux branch is `element = u.machine`
    // (`cargo xtask gnu-run uname -- -p` → `x86_64`). The portable form of that assertion:
    // `-p` prints exactly what `-m` prints, and it is not `unknown` on this platform.
    let machine = new_ucmd!().arg("-m").succeeds().stdout_move_str();
    let result = new_ucmd!().arg("-p").succeeds();
    assert_ne!(
        result.stdout_str().trim_end(),
        "unknown",
        "the pinned GNU reports the machine, not unknown"
    );
    result.stdout_only(machine.as_str());
}

#[test]
fn test_uname_hardware_platform() {
    // gvnix: same reason as `test_uname_processor` — the pinned GNU prints the machine for
    // `-i` too (`cargo xtask gnu-run uname -- -i` → `x86_64`), so the port asserts the rule.
    let machine = new_ucmd!().arg("-m").succeeds().stdout_move_str();
    new_ucmd!()
        .arg("-i")
        .succeeds()
        .stdout_only(machine.as_str());
    new_ucmd!()
        .arg("--hardware-platform")
        .succeeds()
        .stdout_only(machine.as_str());
}

#[test]
fn test_uname_machine() {
    new_ucmd!().arg("-m").succeeds();
}

#[test]
fn test_uname_kernel_version() {
    new_ucmd!().arg("-v").succeeds();
}

#[test]
fn test_uname_kernel() {
    let (_at, mut ucmd) = at_and_ucmd!();

    #[cfg(target_os = "linux")]
    {
        let result = ucmd.arg("-o").succeeds();
        assert!(result.stdout_str().to_lowercase().contains("linux"));
    }

    #[cfg(not(target_os = "linux"))]
    ucmd.arg("-o").succeeds();
}

#[test]
fn test_uname_operating_system() {
    #[cfg(target_os = "android")]
    new_ucmd!()
        .arg("--operating-system")
        .succeeds()
        .stdout_is("Android\n");
    #[cfg(target_vendor = "apple")]
    new_ucmd!()
        .arg("--operating-system")
        .succeeds()
        .stdout_is("Darwin\n");
    #[cfg(target_os = "freebsd")]
    new_ucmd!()
        .arg("--operating-system")
        .succeeds()
        .stdout_is("FreeBSD\n");
    #[cfg(target_os = "fuchsia")]
    new_ucmd!()
        .arg("--operating-system")
        .succeeds()
        .stdout_is("Fuchsia\n");
    #[cfg(all(target_os = "linux", any(target_env = "gnu", target_env = "")))]
    new_ucmd!()
        .arg("--operating-system")
        .succeeds()
        .stdout_is("GNU/Linux\n");
    #[cfg(all(target_os = "linux", not(any(target_env = "gnu", target_env = ""))))]
    new_ucmd!()
        .arg("--operating-system")
        .succeeds()
        .stdout_is("Linux\n");
    #[cfg(target_os = "netbsd")]
    new_ucmd!()
        .arg("--operating-system")
        .succeeds()
        .stdout_is("NetBSD\n");
    #[cfg(target_os = "openbsd")]
    new_ucmd!()
        .arg("--operating-system")
        .succeeds()
        .stdout_is("OpenBSD\n");
    #[cfg(target_os = "redox")]
    new_ucmd!()
        .arg("--operating-system")
        .succeeds()
        .stdout_is("Redox\n");
    #[cfg(windows)]
    {
        let result = new_ucmd!().arg("--operating-system").succeeds();
        println!("{:?}", result.stdout_str());
        assert!(result.stdout_str().starts_with("MS/Windows"));
    }
}

#[test]
fn test_uname_help() {
    new_ucmd!()
        .arg("--help")
        .succeeds()
        .stdout_contains("system information");
}

#[test]
fn test_uname_output_for_invisible_chars() {
    // let re = regex::Regex::new("[^[[:print:]]]").unwrap(); // matches invisible (and emojis)
    let re = Regex::new("[^[[:print:]]\\p{Other_Symbol}]").unwrap(); // matches invisible (not emojis)
    let result = new_ucmd!().arg("--all").succeeds();
    assert_eq!(re.find(result.stdout_str().trim_end()), None);
}
