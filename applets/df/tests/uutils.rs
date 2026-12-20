// upstream: tests/by-util/test_df.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), same test names, copied as far as
//! possible verbatim with only the `uutests` imports changed to `gvnix_test`. The places
//! where the pinned upstream differs from GNU 9.4, or where gvnix reports something through
//! the core, are marked `// gvnix:` and listed in UPSTREAM.md. Excluded tests are listed
//! there too.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore udev pcent iuse itotal ipcent binfmt
#![allow(
    clippy::similar_names,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]

use std::collections::HashSet;

use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;
use gvnix_test::util::TestScenario;

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_df_compatible_no_size_arg() {
    new_ucmd!().arg("-a").succeeds();
}

#[test]
fn test_df_shortened_long_argument() {
    new_ucmd!().arg("--a").succeeds();
}

#[test]
fn test_df_compatible() {
    new_ucmd!().arg("-ah").succeeds();
}

#[test]
fn test_df_compatible_type() {
    new_ucmd!().arg("-aT").succeeds();
}

#[test]
fn test_df_compatible_si() {
    new_ucmd!().arg("-aH").succeeds();
}

#[test]
fn test_df_arguments_override_themselves() {
    new_ucmd!().args(&["--help", "--help"]).succeeds();
    new_ucmd!().arg("-aa").succeeds();
    new_ucmd!()
        .args(&["--block-size=3000", "--block-size=1000"])
        .succeeds();
    new_ucmd!().args(&["--total", "--total"]).succeeds();
    new_ucmd!().arg("-hh").succeeds();
    new_ucmd!().arg("-HH").succeeds();
    new_ucmd!().arg("-ii").succeeds();
    new_ucmd!().arg("-kk").succeeds();
    new_ucmd!().arg("-ll").succeeds();
    // gvnix: `--sync`/`--no-sync` are out of scope on the spec card (§3) and refused; the
    // refusal is checked by `test_sync_and_no_sync_are_refused` below and by the
    // `df-edge-sync`/`df-edge-no-sync` golden cases, so those two lines are left out.
    new_ucmd!().arg("-PP").succeeds();
    new_ucmd!().arg("-TT").succeeds();
}

#[test]
fn test_df_conflicts_overriding() {
    new_ucmd!().arg("-hH").succeeds();
    new_ucmd!().arg("-Hh").succeeds();
    // gvnix: the two `--sync` lines are left out, as above.
    new_ucmd!().args(&["-k", "--block-size=3000"]).succeeds();
    new_ucmd!().args(&["--block-size=3000", "-k"]).succeeds();
}

#[test]
fn test_df_output_arg() {
    new_ucmd!().args(&["--output=source", "-iPT"]).fails();
    new_ucmd!().args(&["-iPT", "--output=source"]).fails();
    new_ucmd!()
        .args(&["--output=source", "--output=source"])
        .fails();
}

#[test]
fn test_df_output() {
    let expected = if cfg!(target_vendor = "apple") {
        vec![
            "Filesystem",
            "Size",
            "Used",
            "Avail",
            "Capacity",
            "Use%",
            "Mounted",
            "on",
        ]
    } else {
        vec![
            "Filesystem",
            "Size",
            "Used",
            "Avail",
            "Use%",
            "Mounted",
            "on",
        ]
    };
    let output = new_ucmd!()
        .arg("-H")
        .arg("--total")
        .succeeds()
        .stdout_str_lossy();
    let actual = output.lines().take(1).collect::<Vec<&str>>()[0];
    let actual = actual.split_whitespace().collect::<Vec<_>>();
    assert_eq!(actual, expected);
}

#[test]
fn test_df_follows_symlinks() {
    let output = new_ucmd!()
        .arg("-h")
        .arg("--output=source")
        .succeeds()
        .stdout_str_lossy();

    let filesystems = output.lines().skip(1).collect::<Vec<&str>>();
    assert!(
        filesystems
            .iter()
            .all(|&x| !std::path::Path::new(x).is_symlink())
    );
}

/// The two patterns upstream's `test_df_trailing_zeros` and `test_df_rounding` ask for.
/// `gvnix_test`'s `stdout_does_not_match` takes a `regex::Regex`, and `regex` is not one of
/// the crates an applet may depend on (04 §1, spec card §11), so the patterns —
/// `\s[1-9][A-Z]` and `\s\d{3}\.\d[A-Z]` — are spelled out here.
fn has_size_of_form(output: &str, one_digit_no_unit: bool) -> bool {
    let b = output.as_bytes();
    (0..b.len()).any(|i| {
        if !(b[i] as char).is_whitespace() {
            return false;
        }
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        let digits = j - (i + 1);
        let unit = |k: usize| k < b.len() && b[k].is_ascii_uppercase();
        if one_digit_no_unit {
            digits == 1 && b[i + 1] != b'0' && unit(j)
        } else {
            digits == 3
                && j < b.len()
                && b[j] == b'.'
                && j + 1 < b.len()
                && b[j + 1].is_ascii_digit()
                && unit(j + 2)
        }
    })
}

#[test]
fn test_df_trailing_zeros() {
    // `-h` never prints a single non-zero digit followed by a unit letter (`1G`), because
    // a value that small has no reason to be scaled at all.
    let output = new_ucmd!()
        .arg("-h")
        .arg("--output=size,used")
        .arg("--total")
        .succeeds()
        .stdout_str_lossy();
    assert!(!has_size_of_form(&output, true), "{output}");
}

#[test]
fn test_df_rounding() {
    // `-H` never prints three digits with one decimal (`100.0G`): a value that needs four
    // significant digits is printed as a whole number of the next unit up.
    let output = new_ucmd!()
        .arg("-H")
        .arg("--output=size,used")
        .arg("--total")
        .succeeds()
        .stdout_str_lossy();
    assert!(!has_size_of_form(&output, false), "{output}");
}

#[test]
fn test_df_output_overridden() {
    let expected = if cfg!(target_vendor = "apple") {
        vec![
            "Filesystem",
            "Size",
            "Used",
            "Avail",
            "Capacity",
            "Use%",
            "Mounted",
            "on",
        ]
    } else {
        vec![
            "Filesystem",
            "Size",
            "Used",
            "Avail",
            "Use%",
            "Mounted",
            "on",
        ]
    };
    let output = new_ucmd!()
        .arg("-hH")
        .arg("--total")
        .succeeds()
        .stdout_str_lossy();
    let actual = output.lines().take(1).collect::<Vec<&str>>()[0];
    let actual = actual.split_whitespace().collect::<Vec<_>>();
    assert_eq!(actual, expected);
}

#[test]
fn test_default_headers() {
    let expected = if cfg!(target_vendor = "apple") {
        vec![
            "Filesystem",
            "1K-blocks",
            "Used",
            "Available",
            "Capacity",
            "Use%",
            "Mounted",
            "on",
        ]
    } else {
        vec![
            "Filesystem",
            "1K-blocks",
            "Used",
            "Available",
            "Use%",
            "Mounted",
            "on",
        ]
    };
    let output = new_ucmd!().succeeds().stdout_str_lossy();
    let actual = output.lines().take(1).collect::<Vec<&str>>()[0];
    let actual = actual.split_whitespace().collect::<Vec<_>>();
    assert_eq!(actual, expected);
}

#[test]
fn test_precedence_of_human_readable_and_si_header_over_output_header() {
    let args = ["-h", "--human-readable", "-H", "--si"];

    for arg in args {
        let output = new_ucmd!()
            .args(&[arg, "--output=size"])
            .succeeds()
            .stdout_str_lossy();
        let header = output.lines().next().unwrap();
        assert_eq!(header, " Size");
    }
}

#[test]
fn test_used_header_starts_with_space() {
    let output = new_ucmd!()
        // using -h here to ensure the width of the column's content is <= 4
        .args(&["-h", "--output=used"])
        .succeeds()
        .stdout_str_lossy();
    let header = output.lines().next().unwrap();
    assert_eq!(header, " Used");
}

#[test]
fn test_total_option_with_single_dash() {
    // These should fail because `-total` should have two dashes,
    // not just one.
    new_ucmd!().arg("-total").fails();
}

#[test]
fn test_order_same() {
    let output1 = new_ucmd!()
        .arg("--output=source")
        .succeeds()
        .stdout_str_lossy();
    let output2 = new_ucmd!()
        .arg("--output=source")
        .succeeds()
        .stdout_str_lossy();
    assert_eq!(output1, output2);
}

#[test]
fn test_output_mp_repeat() {
    let output1 = new_ucmd!().arg("/").arg("/").succeeds().stdout_str_lossy();
    let output1: Vec<String> = output1
        .lines()
        .map(|l| String::from(l.split_once(' ').unwrap().0))
        .collect();
    assert_eq!(3, output1.len());
    assert_eq!(output1[1], output1[2]);
}

#[test]
fn test_output_conflict_options() {
    for option in ["-i", "-T", "-P"] {
        new_ucmd!().arg("--output=source").arg(option).fails();
    }
}

#[test]
fn test_output_option() {
    new_ucmd!().arg("--output").succeeds();
    new_ucmd!().arg("--output=source,target").succeeds();
    new_ucmd!().arg("--output=invalid_option").fails();
}

#[test]
fn test_output_option_without_equals_sign() {
    new_ucmd!().arg("--output").arg(".").succeeds();
}

#[test]
fn test_type_option() {
    let fs_types = new_ucmd!()
        .arg("--output=fstype")
        .succeeds()
        .stdout_str_lossy();
    let fs_type = fs_types.lines().nth(1).unwrap().trim();

    new_ucmd!().args(&["-t", fs_type]).succeeds();
    new_ucmd!()
        .args(&["-t", fs_type, "-t", "nonexisting"])
        .succeeds();
    new_ucmd!()
        .args(&["-t", "nonexisting"])
        .fails()
        .stderr_contains("no file systems processed");
}

#[test]
fn test_type_option_with_file() {
    let fs_type = new_ucmd!()
        .args(&["--output=fstype", "."])
        .succeeds()
        .stdout_str_lossy();
    let fs_type = fs_type.lines().nth(1).unwrap().trim();

    new_ucmd!().args(&["-t", fs_type, "."]).succeeds();
    new_ucmd!()
        .args(&["-t", "nonexisting", "."])
        .fails()
        .stderr_contains("no file systems processed");

    // Assume the mount point at /dev has a different filesystem type to the mount point at /
    new_ucmd!()
        .args(&["-t", fs_type, "/dev"])
        .fails()
        .stderr_contains("no file systems processed");

    let fs_types = new_ucmd!()
        .arg("--output=fstype")
        .succeeds()
        .stdout_str_lossy();
    let fs_types: Vec<_> = fs_types
        .lines()
        .skip(1)
        .filter(|t| t.trim() != fs_type && t.trim() != "")
        .collect();

    if !fs_types.is_empty() {
        new_ucmd!()
            .args(&["-t", fs_types[0], "."])
            .fails()
            .stderr_contains("no file systems processed");
    }
}

#[test]
fn test_exclude_type_option() {
    new_ucmd!().args(&["-x", "ext4", "-x", "ext3"]).succeeds();
}

#[test]
fn test_exclude_all_types() {
    let fs_types = new_ucmd!()
        .arg("--output=fstype")
        .succeeds()
        .stdout_str_lossy();
    let fs_types: HashSet<_> = fs_types.lines().skip(1).collect();

    let mut args = Vec::new();

    for fs_type in fs_types {
        args.push("-x");
        args.push(fs_type.trim_end());
    }

    new_ucmd!()
        .args(&args)
        .fails()
        .stderr_contains("no file systems processed");
}

#[test]
fn test_include_exclude_same_type() {
    new_ucmd!()
        .args(&["-t", "ext4", "-x", "ext4"])
        .fails()
        // gvnix: the same ‘…’ quoting as above (df.c:1761 `quote (…)`).
        .stderr_is("df: file system type \u{2018}ext4\u{2019} both selected and excluded\n");
    new_ucmd!()
        .args(&["-t", "ext4", "-x", "ext4", "-t", "ext3", "-x", "ext3"])
        .fails()
        // gvnix: `add_fs_type` prepends (df.c:1490-1497), so the reference reports the
        // *later* `-t` first: `cargo xtask gnu-run df -- -t ext4 -x ext4 -t ext3 -x ext3`
        // says ext3, then ext4.
        .stderr_is(
            "df: file system type \u{2018}ext3\u{2019} both selected and excluded\n\
             df: file system type \u{2018}ext4\u{2019} both selected and excluded\n",
        );
}

#[test]
fn test_total() {
    // Example output:
    //
    //     Filesystem            1K-blocks     Used Available Use% Mounted on
    //     udev                    3858016        0   3858016   0% /dev
    //     ...
    //     /dev/loop14               63488    63488         0 100% /snap/core20/1361
    //     total                 258775268 98099712 148220200  40% -
    // Use explicit numeric-only columns to avoid whitespace issues in Filesystem or Mounted on columns
    let output = new_ucmd!()
        .arg("--output=size,used,avail")
        .arg("--total")
        .succeeds()
        .stdout_str_lossy();

    // Skip the header line.
    let lines: Vec<&str> = output.lines().skip(1).collect();

    // Parse the values from the last row (report totals)
    let last_line = lines.last().unwrap();
    let mut iter = last_line.split_whitespace();
    let reported_total_size: u64 = iter.next().unwrap().parse().unwrap();
    let reported_total_used: u64 = iter.next().unwrap().parse().unwrap();
    let reported_total_avail: u64 = iter.next().unwrap().parse().unwrap();

    // Loop over each row except the last, computing the sum of each column.
    let mut computed_total_size: u64 = 0;
    let mut computed_total_used: u64 = 0;
    let mut computed_total_avail: u64 = 0;
    let n = lines.len();
    for line in &lines[..n - 1] {
        let mut iter = line.split_whitespace();
        computed_total_size += iter.next().unwrap().parse::<u64>().unwrap();
        computed_total_used += iter.next().unwrap().parse::<u64>().unwrap();
        computed_total_avail += iter.next().unwrap().parse::<u64>().unwrap();
    }

    // Check that the sum of each column matches the reported value in the last row.
    assert_eq!(computed_total_size, reported_total_size);
    assert_eq!(computed_total_used, reported_total_used);
    assert_eq!(computed_total_avail, reported_total_avail);
}

#[test]
fn test_total_label_in_correct_column() {
    let output = new_ucmd!()
        .args(&["--output=source", "--total", "."])
        .succeeds()
        .stdout_str_lossy();
    let last_line = output.lines().last().unwrap();
    assert_eq!(last_line.trim(), "total");

    let output = new_ucmd!()
        .args(&["--output=target", "--total", "."])
        .succeeds()
        .stdout_str_lossy();
    let last_line = output.lines().last().unwrap();
    assert_eq!(last_line.trim(), "total");

    let output = new_ucmd!()
        .args(&["--output=source,target", "--total", "."])
        .succeeds()
        .stdout_str_lossy();
    let last_line = output.lines().last().unwrap();
    assert_eq!(
        last_line.split_whitespace().collect::<Vec<&str>>(),
        vec!["total", "-"]
    );

    let output = new_ucmd!()
        .args(&["--output=target,source", "--total", "."])
        .succeeds()
        .stdout_str_lossy();
    let last_line = output.lines().last().unwrap();
    assert_eq!(
        last_line.split_whitespace().collect::<Vec<&str>>(),
        vec!["-", "total"]
    );
}

#[test]
fn test_use_percentage() {
    let output = new_ucmd!()
        // set block size = 1, otherwise the returned values for
        // "used" and "avail" will be rounded. And using them to calculate
        // the "percentage" values might lead to a mismatch with the returned
        // "percentage" values.
        .args(&["--total", "--output=used,avail,pcent", "--block-size=1"])
        .succeeds()
        .stdout_str_lossy();

    // Skip the header line.
    let lines: Vec<&str> = output.lines().skip(1).collect();

    for line in lines {
        let mut iter = line.split_whitespace();
        let reported_used = iter.next().unwrap().parse::<f64>().unwrap();
        let reported_avail = iter.next().unwrap().parse::<f64>().unwrap();
        let reported_percentage = iter.next().unwrap();
        let reported_percentage = reported_percentage[..reported_percentage.len() - 1]
            .parse::<u8>()
            .unwrap();
        let computed_percentage =
            (100.0 * (reported_used / (reported_used + reported_avail))).ceil() as u8;

        assert_eq!(computed_percentage, reported_percentage);
    }
}

#[test]
fn test_iuse_percentage() {
    let output = new_ucmd!()
        .args(&["--total", "--output=itotal,iused,ipcent"])
        .succeeds()
        .stdout_str_lossy();

    // Skip the header line.
    let lines: Vec<&str> = output.lines().skip(1).collect();

    for line in lines {
        let mut iter = line.split_whitespace();
        let reported_inodes = iter.next().unwrap().parse::<f64>().unwrap();
        let reported_iused = iter.next().unwrap().parse::<f64>().unwrap();
        let reported_percentage = iter.next().unwrap();

        if reported_percentage == "-" {
            assert_eq!(0.0, reported_inodes);
            assert_eq!(0.0, reported_iused);
        } else {
            let reported_percentage = reported_percentage[..reported_percentage.len() - 1]
                .parse::<u8>()
                .unwrap();
            let computed_percentage = (100.0 * (reported_iused / reported_inodes)).ceil() as u8;

            assert_eq!(computed_percentage, reported_percentage);
        }
    }
}

#[test]
fn test_default_block_size() {
    let output = new_ucmd!()
        .arg("--output=size")
        .succeeds()
        .stdout_str_lossy();
    let header = output.lines().next().unwrap().trim().to_string();

    assert_eq!(header, "1K-blocks");

    let output = new_ucmd!()
        .arg("--output=size")
        .env("POSIXLY_CORRECT", "1")
        .succeeds()
        .stdout_str_lossy();
    let header = output.lines().next().unwrap().trim().to_string();

    assert_eq!(header, "512B-blocks");
}

#[test]
fn test_default_block_size_in_posix_portability_mode() {
    fn get_header(s: &str) -> String {
        s.lines()
            .next()
            .unwrap()
            .to_string()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .trim()
            .to_string()
    }

    let output = new_ucmd!().arg("-P").succeeds().stdout_str_lossy();
    assert_eq!(get_header(&output), "1024-blocks");

    let output = new_ucmd!()
        .arg("-P")
        .env("POSIXLY_CORRECT", "1")
        .succeeds()
        .stdout_str_lossy();
    assert_eq!(get_header(&output), "512-blocks");
}

#[test]
fn test_block_size_1024() {
    fn get_header(block_size: u64) -> String {
        let output = new_ucmd!()
            .args(&["-B", &format!("{block_size}"), "--output=size"])
            .succeeds()
            .stdout_str_lossy();
        output.lines().next().unwrap().trim().to_string()
    }

    assert_eq!(get_header(1024), "1K-blocks");
    assert_eq!(get_header(2048), "2K-blocks");
    assert_eq!(get_header(4096), "4K-blocks");
    assert_eq!(get_header(1024 * 1024), "1M-blocks");
    assert_eq!(get_header(2 * 1024 * 1024), "2M-blocks");
    assert_eq!(get_header(1024 * 1024 * 1024), "1G-blocks");
    assert_eq!(get_header(34 * 1024 * 1024 * 1024), "34G-blocks");

    // multiples of both 1024 and 1000
    assert_eq!(get_header(128_000), "128kB-blocks");
    assert_eq!(get_header(1000 * 1024), "1.1MB-blocks");
    assert_eq!(get_header(1_000_000_000_000), "1TB-blocks");
}

#[test]
fn test_block_size_with_suffix() {
    fn get_header(block_size: &str) -> String {
        let output = new_ucmd!()
            .args(&["-B", block_size, "--output=size"])
            .succeeds()
            .stdout_str_lossy();
        output.lines().next().unwrap().trim().to_string()
    }

    assert_eq!(get_header("K"), "1K-blocks");
    assert_eq!(get_header("M"), "1M-blocks");
    assert_eq!(get_header("G"), "1G-blocks");
    assert_eq!(get_header("1K"), "1K-blocks");
    assert_eq!(get_header("1M"), "1M-blocks");
    assert_eq!(get_header("1G"), "1G-blocks");
    assert_eq!(get_header("1KiB"), "1K-blocks");
    assert_eq!(get_header("1MiB"), "1M-blocks");
    assert_eq!(get_header("1GiB"), "1G-blocks");
    assert_eq!(get_header("1KB"), "1kB-blocks");
    assert_eq!(get_header("1MB"), "1MB-blocks");
    assert_eq!(get_header("1GB"), "1GB-blocks");
}

#[test]
fn test_df_binary_block_size() {
    fn get_header(block_size: &str) -> String {
        let output = new_ucmd!()
            .args(&["-B", block_size, "--output=size"])
            .succeeds()
            .stdout_str_lossy();
        output.lines().next().unwrap().trim().to_string()
    }

    let test_cases = [
        ("0b1", "1"),
        ("0b10100", "20"),
        ("0b1000000000", "512"),
        ("0b10K", "2K"),
    ];

    for (binary, decimal) in test_cases {
        let binary_result = get_header(binary);
        let decimal_result = get_header(decimal);
        assert_eq!(
            binary_result, decimal_result,
            "Binary {binary} should equal decimal {decimal}"
        );
    }
}

#[test]
fn test_df_binary_env_block_size() {
    fn get_header(env_var: &str, env_value: &str) -> String {
        let output = new_ucmd!()
            .env(env_var, env_value)
            .args(&["--output=size"])
            .succeeds()
            .stdout_str_lossy();
        output.lines().next().unwrap().trim().to_string()
    }

    let binary_header = get_header("DF_BLOCK_SIZE", "0b10000000000");
    let decimal_header = get_header("DF_BLOCK_SIZE", "1024");
    assert_eq!(binary_header, decimal_header);

    let binary_header = get_header("BLOCK_SIZE", "0b10000000000");
    let decimal_header = get_header("BLOCK_SIZE", "1024");
    assert_eq!(binary_header, decimal_header);
}

#[test]
fn test_block_size_in_posix_portability_mode() {
    fn get_header(block_size: &str) -> String {
        let output = new_ucmd!()
            .args(&["-P", "-B", block_size])
            .succeeds()
            .stdout_str_lossy();
        output
            .lines()
            .next()
            .unwrap()
            .to_string()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .trim()
            .to_string()
    }

    assert_eq!(get_header("1024"), "1024-blocks");
    assert_eq!(get_header("1K"), "1024-blocks");
    assert_eq!(get_header("1KB"), "1000-blocks");
    assert_eq!(get_header("1M"), "1048576-blocks");
    assert_eq!(get_header("1MB"), "1000000-blocks");
}

#[test]
fn test_block_size_from_env() {
    fn get_header(env_var: &str, env_value: &str) -> String {
        let output = new_ucmd!()
            .arg("--output=size")
            .env(env_var, env_value)
            .succeeds()
            .stdout_str_lossy();
        output.lines().next().unwrap().trim().to_string()
    }

    assert_eq!(get_header("DF_BLOCK_SIZE", "111"), "111B-blocks");
    assert_eq!(get_header("BLOCK_SIZE", "222"), "222B-blocks");
    assert_eq!(get_header("BLOCKSIZE", "333"), "333B-blocks");
}

#[test]
fn test_block_size_from_env_zero() {
    fn get_header(env_var: &str, env_value: &str) -> String {
        let output = new_ucmd!()
            .arg("--output=size")
            .env(env_var, env_value)
            .succeeds()
            .stdout_str_lossy();
        output.lines().next().unwrap().trim().to_string()
    }

    let default_block_size_header = "1K-blocks";

    assert_eq!(get_header("DF_BLOCK_SIZE", "0"), default_block_size_header);
    assert_eq!(get_header("BLOCK_SIZE", "0"), default_block_size_header);
    assert_eq!(get_header("BLOCKSIZE", "0"), default_block_size_header);
}

#[test]
fn test_block_size_from_env_precedences() {
    fn get_header(one: (&str, &str), two: (&str, &str)) -> String {
        let (k1, v1) = one;
        let (k2, v2) = two;
        let output = new_ucmd!()
            .arg("--output=size")
            .env(k1, v1)
            .env(k2, v2)
            .succeeds()
            .stdout_str_lossy();
        output.lines().next().unwrap().trim().to_string()
    }

    let df_block_size = ("DF_BLOCK_SIZE", "111");
    let block_size = ("BLOCK_SIZE", "222");
    let blocksize = ("BLOCKSIZE", "333");

    assert_eq!(get_header(df_block_size, block_size), "111B-blocks");
    assert_eq!(get_header(df_block_size, blocksize), "111B-blocks");
    assert_eq!(get_header(block_size, blocksize), "222B-blocks");
}

#[test]
fn test_precedence_of_block_size_arg_over_env() {
    let output = new_ucmd!()
        .args(&["-B", "999", "--output=size"])
        .env("DF_BLOCK_SIZE", "111")
        .succeeds()
        .stdout_str_lossy();
    let header = output.lines().next().unwrap().trim().to_string();

    assert_eq!(header, "999B-blocks");
}

#[test]
fn test_invalid_block_size_from_env() {
    let default_block_size_header = "1K-blocks";

    let output = new_ucmd!()
        .arg("--output=size")
        .env("DF_BLOCK_SIZE", "invalid")
        .succeeds()
        .stdout_str_lossy();
    let header = output.lines().next().unwrap().trim().to_string();

    assert_eq!(header, default_block_size_header);

    let output = new_ucmd!()
        .arg("--output=size")
        .env("DF_BLOCK_SIZE", "invalid")
        .env("BLOCK_SIZE", "222")
        .succeeds()
        .stdout_str_lossy();
    let header = output.lines().next().unwrap().trim().to_string();

    assert_eq!(header, default_block_size_header);

    let output = new_ucmd!()
        .arg("--output=size")
        .env("DF_BLOCK_SIZE", "0")
        .env("BLOCK_SIZE", "222")
        .succeeds()
        .stdout_str_lossy();
    let header = output.lines().next().unwrap().trim().to_string();

    assert_eq!(header, default_block_size_header);
}

#[test]
fn test_ignore_block_size_from_env_in_posix_portability_mode() {
    let default_block_size_header = "1024-blocks";

    let output = new_ucmd!()
        .arg("-P")
        .env("DF_BLOCK_SIZE", "111")
        .env("BLOCK_SIZE", "222")
        .env("BLOCKSIZE", "333")
        .succeeds()
        .stdout_str_lossy();
    let header = output
        .lines()
        .next()
        .unwrap()
        .to_string()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .trim()
        .to_string();

    assert_eq!(header, default_block_size_header);
}

#[test]
fn test_too_large_block_size() {
    fn run_command(size: &str) {
        new_ucmd!()
            .arg(format!("--block-size={size}"))
            .fails()
            .stderr_contains(format!("--block-size argument '{size}' too large"));
    }

    let too_large_sizes = vec!["1Y", "1Z"];

    for size in too_large_sizes {
        run_command(size);
    }
}

#[test]
fn test_invalid_block_size() {
    new_ucmd!()
        .arg("--block-size=x")
        .fails()
        .stderr_contains("invalid --block-size argument 'x'");

    new_ucmd!()
        .arg("--block-size=0")
        .fails()
        .stderr_contains("invalid --block-size argument '0'");

    new_ucmd!()
        .arg("--block-size=0K")
        .fails()
        .stderr_contains("invalid --block-size argument '0K'");
}

#[test]
fn test_invalid_block_size_suffix() {
    new_ucmd!()
        .arg("--block-size=1H")
        .fails()
        .stderr_contains("invalid suffix in --block-size argument '1H'");

    new_ucmd!()
        .arg("--block-size=1.2")
        .fails()
        .stderr_contains("invalid suffix in --block-size argument '1.2'");
}

#[test]
fn test_df_invalid_binary_size() {
    new_ucmd!()
        .arg("--block-size=0b123")
        .fails()
        .stderr_contains("invalid suffix in --block-size argument '0b123'");
}

#[test]
fn test_df_binary_edge_cases() {
    // gvnix: `xstrtol_fatal` names the option as it was written (df.c:1628-1631 passes
    // `oi`/`c`), so `-B0b` says `-B` and `--block-size=0b` says `--block-size`; measured
    // with `cargo xtask gnu-run df -- -B0b`.
    new_ucmd!()
        .arg("-B0b")
        .fails()
        .stderr_contains("invalid -B argument '0b'");

    new_ucmd!()
        .arg("--block-size=0b")
        .fails()
        .stderr_contains("invalid --block-size argument '0b'");

    // gvnix: `0B` is refused as a whole, not as a bad suffix — `B` is not in the suffix set
    // human.c passes for these options ("eEgGkKmMpPtTyYzZ0"), so xstrtoumax reports
    // LONGINT_INVALID, not LONGINT_INVALID_SUFFIX_PTR. Measured with `cargo xtask gnu-run
    // df -- -B0B`.
    new_ucmd!()
        .arg("-B0B")
        .fails()
        .stderr_contains("invalid -B argument '0B'");

    new_ucmd!()
        .arg("--block-size=0b1111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111")
        .fails()
        .stderr_contains("too large");
}

#[test]
fn test_output_selects_columns() {
    let output = new_ucmd!()
        .args(&["--output=source"])
        .succeeds()
        .stdout_str_lossy();
    assert_eq!(output.lines().next().unwrap(), "Filesystem");

    let output = new_ucmd!()
        .args(&["--output=source,target"])
        .succeeds()
        .stdout_str_lossy();
    assert_eq!(
        output
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>(),
        vec!["Filesystem", "Mounted", "on"]
    );

    let output = new_ucmd!()
        .args(&["--output=source,target,used"])
        .succeeds()
        .stdout_str_lossy();
    assert_eq!(
        output
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>(),
        vec!["Filesystem", "Mounted", "on", "Used"]
    );
}

#[test]
fn test_output_multiple_occurrences() {
    let output = new_ucmd!()
        .args(&["--output=source", "--output=target"])
        .succeeds()
        .stdout_str_lossy();
    assert_eq!(
        output
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>(),
        vec!["Filesystem", "Mounted", "on"]
    );
}

#[test]
fn test_output_file_all_filesystems() {
    // When run with no positional arguments, `df` lets "-" represent
    // the "File" entry for each row.
    let output = new_ucmd!()
        .arg("--output=file")
        .succeeds()
        .stdout_str_lossy();
    let mut lines = output.lines();
    assert_eq!(lines.next().unwrap(), "File");
    for line in lines {
        assert_eq!(line, "-");
    }
}

#[test]
fn test_output_file_specific_files() {
    // Create three files.
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("a");
    at.touch("b");
    at.touch("c");

    // When run with positional arguments, the filesystems should
    // appear in the "File" column.
    let output = ucmd
        .args(&["--output=file", "a", "b", "c"])
        .succeeds()
        .stdout_str_lossy();
    let actual: Vec<&str> = output.lines().collect();
    assert_eq!(actual, vec!["File", "a", "b", "c"]);
}

#[test]
fn test_file_column_width_if_filename_contains_unicode_chars() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("äöü.txt");

    let output = ucmd
        .args(&["--output=file,target", "äöü.txt"])
        .succeeds()
        .stdout_str_lossy();
    let actual = output.lines().next().unwrap();
    // expected width: 7 chars (length of äöü.txt) + 1 char (column separator)
    assert_eq!(actual, "File    Mounted on");
}

#[test]
fn test_output_field_no_more_than_once() {
    new_ucmd!()
        .arg("--output=target,source,target")
        .fails()
        // gvnix: GNU 9.4 quotes the name with ‘…’ (df.c:463 `quote (s)`), which is what
        // `cargo xtask gnu-run df -- --output=target,source,target` prints and what the
        // recorded `df-err-usage-field-twice` case asserts.
        .usage_error("option --output: field \u{2018}target\u{2019} used more than once");
}

#[test]
fn test_nonexistent_file() {
    new_ucmd!()
        .arg("does-not-exist")
        .fails()
        .stderr_only("df: does-not-exist: No such file or directory\n");
    new_ucmd!()
        .args(&["--output=file", "does-not-exist", "."])
        .fails()
        .stderr_is("df: does-not-exist: No such file or directory\n")
        .stdout_is("File\n.\n");
}

#[test]
fn test_df_all_shows_binfmt_misc() {
    // Check if binfmt_misc is mounted
    let is_mounted = std::fs::read_to_string("/proc/self/mountinfo")
        .is_ok_and(|content| content.lines().any(|line| line.contains("binfmt_misc")));

    if is_mounted {
        let output = new_ucmd!()
            .args(&["--all", "--output=fstype,target"])
            .succeeds()
            .stdout_str_lossy();

        assert!(
            output.contains("binfmt_misc"),
            "Expected binfmt_misc filesystem to appear in df --all output when it's mounted"
        );
    }
    // If binfmt_misc is not mounted, skip the test silently
}

#[test]
fn test_df_hides_binfmt_misc_by_default() {
    // Check if binfmt_misc is mounted
    let is_mounted = std::fs::read_to_string("/proc/self/mountinfo")
        .is_ok_and(|content| content.lines().any(|line| line.contains("binfmt_misc")));

    if is_mounted {
        let output = new_ucmd!()
            .args(&["--output=fstype,target"])
            .succeeds()
            .stdout_str_lossy();

        // binfmt_misc should NOT appear in the output without --all
        assert!(
            !output.contains("binfmt_misc"),
            "Expected binfmt_misc filesystem to be hidden in df output without --all"
        );
    }
    // If binfmt_misc is not mounted, skip the test silently
}

#[test]
fn test_plain_message_when_stderr_is_a_pipe() {
    // gvnix: one plain line, as upstream's test says — but the reference names the option
    // *as it was written* (`xstrtol_fatal`, df.c:1628-1631), so `-B 1fb` says `-B`. The
    // long form is asserted too, which is the only case where upstream's text is right.
    // Measured with `cargo xtask gnu-run df -- -B 1fb` and `… -- --block-size=1fb`.
    new_ucmd!()
        .args(&["-B", "1fb"])
        .fails_with_code(1)
        .stderr_is("df: invalid suffix in -B argument '1fb'\n");
    new_ucmd!()
        .args(&["--block-size=1fb"])
        .fails_with_code(1)
        .stderr_is("df: invalid suffix in --block-size argument '1fb'\n");
}

#[test]
fn test_df_masked_proc_fallback() {
    if let Some((ok, stdout, stderr)) = run_df_with_masked_proc(".") {
        assert!(ok, "df . should succeed: {stderr}");
        assert!(stderr.contains("cannot read table of mounted file systems"));
        assert!(stdout.contains("Filesystem"));
    }

    if let Some((ok, _, _)) = run_df_with_masked_proc("") {
        assert!(!ok, "df without args should fail when /proc is masked");
    }

    for args in ["-a .", "-l .", "-t ext4 .", "-x tmpfs ."] {
        if let Some((ok, _, _)) = run_df_with_masked_proc(args) {
            assert!(!ok, "df {args} should fail when /proc is masked");
        }
    }

    for args in ["-i .", "-T .", "--total ."] {
        if let Some((ok, _, stderr)) = run_df_with_masked_proc(args) {
            assert!(ok, "df {args} should succeed: {stderr}");
        }
    }
}
fn run_df_with_masked_proc(args: &str) -> Option<(bool, String, String)> {
    use std::process::Command;

    // Check if user namespaces are available
    Command::new("unshare")
        .args(["-rm", "true"])
        .status()
        .ok()
        .filter(std::process::ExitStatus::success)?;

    let df_path = TestScenario::new("df").bin_path.clone();
    let output = Command::new("unshare")
        .args(["-rm", "sh", "-c"])
        .arg(format!(
            "mount -t tmpfs tmpfs /proc && {} df {args}",
            df_path.display()
        ))
        .output()
        .ok()?;

    Some((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    ))
}

// The tests below are not upstream's; they cover what this applet does with the options
// the spec card puts out of scope, which upstream's tests exercise as working options.

/// `--sync`/`--no-sync` (card §3, out of scope): refused with a message that says so, not
/// silently ignored, and not accepted-and-ignored. `// gvnix:` because upstream's
/// `test_df_compatible_sync` asserts the opposite and is excluded in UPSTREAM.md.
#[test]
fn test_sync_and_no_sync_are_refused() {
    for opt in ["--sync", "--no-sync"] {
        new_ucmd!()
            .arg(opt)
            .fails_with_code(1)
            .stderr_only(format!(
                "df: option '{opt}' is not supported by gvnix yet\nTry 'df --help' for more information.\n"
            ));
    }
}
