//! Upstream tests ported from uutils (08 §4 step 9.2): all 12 of
//! `vendor/uutils-procps/tests/by-util/test_free.rs`, under their upstream names.
//!
//! Two of them asserted message texts that uutils invented; the reference (procps-ng
//! 4.0.4) says something else, and the port follows the reference (UPSTREAM.md records
//! all three). The `-L` patterns take procps's trailing space after the last value
//! (uutils prints none — UPSTREAM.md, deviation 3). The rest pass unchanged in shape — `test_no_args`'s 207-byte and `test_wide`'s
//! 231-byte totals are the reference's column widths at this machine's memory size.
//!
//! Run with `cargo xtask uutils-tests free`.

use gvnix_applet_api::prelude::regex::Regex;
use gvnix_test::new_ucmd;

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails().code_is(1);
}

#[test]
fn test_no_args() {
    let output = new_ucmd!().succeeds().stdout_move_str();

    assert_eq!(output.len(), 207);
    assert_default_format(&output);
}

#[test]
fn test_line() {
    let pattern =
        Regex::new(r"^SwapUse +\d+ CachUse +\d+ {2}MemUse +\d+ MemFree +\d+ ?\n$").unwrap();

    for arg in ["-L", "--line"] {
        new_ucmd!().arg(arg).succeeds().stdout_matches(&pattern);
    }

    // ensure --line "wins"
    for arg in ["--lohi", "--total", "--committed", "--wide"] {
        new_ucmd!()
            .arg(arg)
            .arg("--line")
            .arg(arg)
            .succeeds()
            .stdout_matches(&pattern);
    }
}

#[test]
fn test_wide() {
    let header_pattern = r"^ {15}total {8}used {8}free {6}shared {5}buffers {7}cache {3}available$";
    let mem_pattern = r"^Mem:( +\d+){7}$";
    let swap_pattern = r"^Swap: ( +\d+){3}$";

    let patterns = vec![
        Regex::new(header_pattern).unwrap(),
        Regex::new(mem_pattern).unwrap(),
        Regex::new(swap_pattern).unwrap(),
    ];

    for arg in ["-w", "--wide"] {
        let binding = new_ucmd!().arg(arg).succeeds();
        let output = binding.stdout_str();

        // The total number of character is always fixed
        assert_eq!(output.len(), 231);

        // Check the format for each line output
        let mut lines = output.lines();
        for pattern in &patterns {
            assert!(pattern.is_match(lines.next().unwrap()));
        }
    }
}

#[test]
fn test_total() {
    for arg in ["-t", "--total"] {
        let result = new_ucmd!().arg(arg).succeeds();
        assert_eq!(result.stdout_str().lines().count(), 4);
        assert!(
            result
                .stdout_str()
                .lines()
                .last()
                .unwrap()
                .starts_with("Total:")
        );
    }
}

#[test]
fn test_count() {
    for arg in ["-c", "--count"] {
        let output = new_ucmd!()
            // without -s, there would be a delay of 1s between the output of the
            // two blocks
            .args(&[arg, "2", "-s", "0.00001"])
            .succeeds()
            .stdout_move_str();

        let lines: Vec<&str> = output.lines().collect();

        assert_default_format(&lines[..3].join("\n"));
        assert!(lines[3].is_empty());
        assert_default_format(&lines[4..].join("\n"));
    }
}

#[test]
fn test_count_line() {
    let re = Regex::new(r"^SwapUse +\d+ CachUse +\d+ {2}MemUse +\d+ MemFree +\d+ ?$").unwrap();

    let output = new_ucmd!()
        .args(&["--count", "2", "--line", "-s", "0.00001"])
        .succeeds()
        .stdout_move_str();

    let lines: Vec<&str> = output.lines().collect();

    assert_eq!(2, lines.len());

    assert!(re.is_match(lines[0]));
    assert!(re.is_match(lines[1]));
}

#[test]
fn test_count_zero() {
    // Upstream expected "free: count argument must be greater than 0"; procps-ng 4.0.4
    // refuses `-c 0` in `strtol_or_err`'s wording instead (UPSTREAM.md, deviation 1).
    new_ucmd!()
        .arg("--count=0")
        .fails()
        .code_is(1)
        .stderr_is("free: failed to parse count argument: '0': Numerical result out of range\n");
}

#[test]
fn test_lohi() {
    for arg in ["-l", "--lohi"] {
        let result = new_ucmd!().arg(arg).succeeds();
        assert_eq!(result.stdout_str().lines().count(), 5);
        let lines = result.stdout_str().lines().collect::<Vec<&str>>();
        assert!(lines[2].starts_with("Low:"));
        assert!(lines[3].starts_with("High:"));
    }
}

#[test]
fn test_committed() {
    for arg in ["-v", "--committed"] {
        let result = new_ucmd!().arg(arg).succeeds();
        assert_eq!(result.stdout_str().lines().count(), 4);
        assert!(
            result
                .stdout_str()
                .lines()
                .last()
                .unwrap()
                .starts_with("Comm:")
        );
    }
}

#[test]
fn test_seconds_zero() {
    // Upstream expected "free: seconds argument must be greater than 0"; procps-ng 4.0.4
    // says its own sentence instead, backquote-then-quote and all (UPSTREAM.md,
    // deviation 2; card §7 pitfall 5).
    for arg in ["-s", "--seconds"] {
        new_ucmd!()
            .arg(arg)
            .arg("0")
            .fails()
            .code_is(1)
            .stderr_is("free: seconds argument `0' is not positive number\n");
    }
}

#[test]
fn test_unit() {
    fn extract_total(re: &Regex, output: &str) -> u64 {
        re.captures(output)
            .unwrap()
            .get(1)
            .unwrap()
            .as_str()
            .parse::<u64>()
            .unwrap()
    }

    let kibi_output = new_ucmd!().succeeds().stdout_move_str();
    let total_mem_re = Regex::new(r"Mem:\s+(\d{1,12})").unwrap();
    let total_swap_re = Regex::new(r"Swap:\s+(\d{1,12})").unwrap();
    let total_mem_bytes = extract_total(&total_mem_re, &kibi_output) * 1024;
    let total_swap_bytes = extract_total(&total_swap_re, &kibi_output) * 1024;

    let base: u64 = 1024;
    let base_si: u64 = 1000;
    for (args, divisor) in vec![
        (vec!["--kilo"], base_si),
        (vec!["--mega"], base_si.pow(2)),
        (vec!["--giga"], base_si.pow(3)),
        (vec!["--tera"], base_si.pow(4)),
        (vec!["--peta"], base_si.pow(5)),
        (vec!["--kilo", "--si"], base_si),
        (vec!["--mega", "--si"], base_si.pow(2)),
        (vec!["--giga", "--si"], base_si.pow(3)),
        (vec!["--tera", "--si"], base_si.pow(4)),
        (vec!["--peta", "--si"], base_si.pow(5)),
        (vec!["--kibi"], base),
        (vec!["--mebi"], base.pow(2)),
        (vec!["--gibi"], base.pow(3)),
        (vec!["--tebi"], base.pow(4)),
        (vec!["--pebi"], base.pow(5)),
        (vec!["--kibi", "--si"], base_si),
        (vec!["--mebi", "--si"], base_si.pow(2)),
        (vec!["--gibi", "--si"], base_si.pow(3)),
        (vec!["--tebi", "--si"], base_si.pow(4)),
        (vec!["--pebi", "--si"], base_si.pow(5)),
        (vec![], base),
        (vec!["--si"], base_si),
    ] {
        let output = new_ucmd!().args(&args).succeeds().stdout_move_str();
        let total_mem = extract_total(&total_mem_re, &output);
        let total_swap = extract_total(&total_swap_re, &output);
        assert_eq!(total_mem, total_mem_bytes / divisor);
        assert_eq!(total_swap, total_swap_bytes / divisor);
    }
}

fn assert_default_format(s: &str) {
    let header_pattern = r"^ {15}total {8}used {8}free {6}shared {2}buff/cache {3}available$";
    let mem_pattern = r"^Mem:( +\d+){6}$";
    let swap_pattern = r"^Swap: ( +\d+){3}$";

    let patterns = vec![
        Regex::new(header_pattern).unwrap(),
        Regex::new(mem_pattern).unwrap(),
        Regex::new(swap_pattern).unwrap(),
    ];

    // Check the format for each line output
    let mut lines = s.lines();
    for pattern in patterns {
        assert!(pattern.is_match(lines.next().unwrap()));
    }
}
