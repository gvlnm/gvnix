// upstream: tests/by-util/test_du.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), same test names, copied verbatim
//! except where the pinned upstream differs from GNU coreutils 9.4 or where gvnix reports
//! something through the core; each such place is marked `// gvnix:` and the tests that are
//! not ported are listed under "Excluded upstream tests" in UPSTREAM.md.
//! `cargo xtask uutils-tests du` checks that every upstream test is ported or listed.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore (paths) atim sublink subwords azerty azeaze xcwww azeaz amaz azea qzerty tazerty tsublink testfile1 testfile2 filelist fpath testdir testfile
// spell-checker:ignore selfref ELOOP smallfile bigfile somefile

// gvnix: the port keeps upstream's Linux branch. The gates run on Linux (G1 checks that the
// Windows/macOS/freebsd code compiles, not that it agrees with those systems' `du`), and
// upstream's other branches are literals for those file systems, not for GNU. Where upstream
// compares with the host GNU (`expected_result`), the port does too.
use gvnix_test::util::{TestScenario, expected_result};
use gvnix_test::{at_and_ucmd, new_ucmd, unwrap_or_return, util_name};
use std::fs::File;
use std::path::Path;

/// gvnix: upstream sets times with the `filetime` crate or `ts.ccmd("touch") -t`; one
/// `utimensat` through the nix gvnix-test re-exports does the same, and works on a directory
/// too (applets/ls/tests/listing.rs:12-22).
fn set_mtime(path: &Path, secs: i64) {
    use gvnix_test::nix::fcntl::AT_FDCWD;
    use gvnix_test::nix::sys::stat::{UtimensatFlags, utimensat};
    use gvnix_test::nix::sys::time::TimeSpec;
    let t = TimeSpec::new(secs, 0);
    utimensat(AT_FDCWD, path, &t, &t, UtimensatFlags::NoFollowSymlink).expect("utimensat");
}

const SUB_DIR: &str = "subdir/deeper";
const SUB_DEEPER_DIR: &str = "subdir/deeper/deeper_dir";
const SUB_DIR_LINKS: &str = "subdir/links";
const SUB_DIR_LINKS_DEEPER_SYM_DIR: &str = "subdir/links/deeper_dir";
const SUB_FILE: &str = "subdir/links/subwords.txt";
const SUB_LINK: &str = "subdir/links/sublink.txt";

/// gvnix: `set_len` of a sparse file, as upstream's `File::create(..).set_len(..)`.
fn sparse(at: &gvnix_test::util::AtPath, name: &str, len: u64) {
    let f = at.plus(name);
    let fh = File::create(&f).expect("cannot create test file");
    fh.set_len(len).expect("cannot set file size");
    let _ = fh.sync_all();
}

#[test]
fn test_du_basics() {
    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().succeeds();
    let result_reference = unwrap_or_return!(expected_result(&ts, &[]));
    assert!(result_reference.succeeded());
    assert_eq!(result.stdout_str(), result_reference.stdout_str());
}

#[test]
fn test_all_summarize() {
    // gvnix: upstream's message is clap's own ("the argument '-a' cannot be used with
    // '--summarize'"). GNU refuses the pair too, with its words and its `Try` line
    // (`du.c:918-920`), which is what `tests/gnu-diff.yaml` rows ["-a","-s"] and
    // ["-s","-a"] compare.
    let ts = TestScenario::new(util_name!());
    for args in [&["-a", "-s", "d"][..], &["-s", "-a", "d"][..]] {
        ts.ucmd()
            .args(args)
            .fails_with_code(1)
            .stderr_contains("du: cannot both summarize and show all entries");
    }
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_du_basics_subdir() {
    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().arg(SUB_DIR).succeeds();
    let result_reference = unwrap_or_return!(expected_result(&ts, &[SUB_DIR]));
    assert!(result_reference.succeeded());
    assert_eq!(result.stdout_str(), result_reference.stdout_str());
}

#[test]
fn test_du_invalid_size() {
    let args = &["block-size", "threshold"];
    let ts = TestScenario::new(util_name!());
    for s in args {
        // gvnix: GNU names the option as it was written (`--block-size` here) and quotes the
        // value plainly (xstrtol-error.c:62-73)
        ts.ucmd()
            .arg(format!("--{s}=1fb4t"))
            .arg("/tmp")
            .fails_with_code(1)
            .stderr_only(format!("du: invalid suffix in --{s} argument '1fb4t'\n"));
        ts.ucmd()
            .arg(format!("--{s}=x"))
            .arg("/tmp")
            .fails_with_code(1)
            .stderr_only(format!("du: invalid --{s} argument 'x'\n"));
        ts.ucmd()
            .arg(format!("--{s}=1Y"))
            .arg("/tmp")
            .fails_with_code(1)
            .stderr_only(format!("du: --{s} argument '1Y' too large\n"));
    }
}

#[test]
fn test_du_with_posixly_correct() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = "a";

    at.mkdir(dir);
    at.write(&format!("{dir}/file"), "some content");

    let expected = ts
        .ucmd()
        .arg(dir)
        .arg("--block-size=512")
        .succeeds()
        .stdout_move_str();

    let result = ts
        .ucmd()
        .arg(dir)
        .env("POSIXLY_CORRECT", "1")
        .succeeds()
        .stdout_move_str();

    assert_eq!(expected, result);
}

#[test]
fn test_du_time_style_empty() {
    let ts = TestScenario::new(util_name!());
    ts.fixtures.mkdir("a");
    // gvnix: an empty style is *ambiguous*, not invalid, in GNU 9.4 (`argmatch` with no
    // prefix left); both halves of this test print GNU's wording.
    ts.ucmd()
        .args(&["--time", "--time-style=", "a"])
        .fails_with_code(1)
        .stderr_contains("du: ambiguous argument ‘’ for ‘time style’");
    ts.ucmd()
        .args(&["--time", "a"])
        .env("TIME_STYLE", "posix-")
        .fails_with_code(1)
        .stderr_contains("du: ambiguous argument ‘’ for ‘time style’");
}

#[test]
fn test_du_zero_env_block_size() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = "a";

    at.mkdir(dir);
    at.write(&format!("{dir}/file"), "some content");

    let expected = ts
        .ucmd()
        .arg(dir)
        .arg("--block-size=1024")
        .succeeds()
        .stdout_move_str();

    let result = ts
        .ucmd()
        .arg(dir)
        .env("DU_BLOCK_SIZE", "0")
        .succeeds()
        .stdout_move_str();

    assert_eq!(expected, result);
}

#[test]
fn test_du_zero_env_block_size_hierarchy() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = "a";

    at.mkdir(dir);
    at.write(&format!("{dir}/file"), "some content");

    let expected = ts
        .ucmd()
        .arg(dir)
        .arg("--block-size=1024")
        .succeeds()
        .stdout_move_str();

    let result1 = ts
        .ucmd()
        .arg(dir)
        .env("BLOCK_SIZE", "1")
        .env("DU_BLOCK_SIZE", "0")
        .succeeds()
        .stdout_move_str();

    let result2 = ts
        .ucmd()
        .arg(dir)
        .env("BLOCK_SIZE", "1")
        .env("BLOCKSIZE", "1")
        .env("DU_BLOCK_SIZE", "0")
        .succeeds()
        .stdout_move_str();

    assert_eq!(expected, result1);
    assert_eq!(expected, result2);
}

#[test]
fn test_du_env_block_size_hierarchy() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = "a";

    at.mkdir(dir);
    at.write(&format!("{dir}/file"), "some content");

    let expected = ts
        .ucmd()
        .arg(dir)
        .arg("--block-size=1")
        .succeeds()
        .stdout_move_str();

    let result1 = ts
        .ucmd()
        .arg(dir)
        .env("BLOCK_SIZE", "0")
        .env("DU_BLOCK_SIZE", "1")
        .succeeds()
        .stdout_move_str();

    let result2 = ts
        .ucmd()
        .arg(dir)
        .env("BLOCK_SIZE", "1")
        .env("BLOCKSIZE", "0")
        .succeeds()
        .stdout_move_str();

    assert_eq!(expected, result1);
    assert_eq!(expected, result2);
}

#[test]
fn test_du_binary_block_size() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = "a";

    at.mkdir(dir);
    sparse(at, &format!("{dir}/file"), 100_000);

    let test_cases = [
        ("0b1", "1"),
        ("0b10100", "20"),
        ("0b1000000000", "512"),
        ("0b10K", "2K"),
    ];

    for (binary, decimal) in test_cases {
        let decimal = ts
            .ucmd()
            .arg(dir)
            .arg(format!("--block-size={decimal}"))
            .succeeds()
            .stdout_move_str();

        let binary = ts
            .ucmd()
            .arg(dir)
            .arg(format!("--block-size={binary}"))
            .succeeds()
            .stdout_move_str();

        assert_eq!(
            decimal, binary,
            "Binary {binary} should equal decimal {decimal}"
        );
    }
}

#[test]
fn test_du_binary_env_block_size() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = "a";

    at.mkdir(dir);
    sparse(at, &format!("{dir}/file"), 100_000);

    let expected = ts
        .ucmd()
        .arg(dir)
        .arg("--block-size=1024")
        .succeeds()
        .stdout_move_str();

    let result = ts
        .ucmd()
        .arg(dir)
        .env("DU_BLOCK_SIZE", "0b10000000000")
        .succeeds()
        .stdout_move_str();

    assert_eq!(expected, result);
}

#[test]
fn test_du_invalid_binary_size() {
    let ts = TestScenario::new(util_name!());

    ts.ucmd()
        .arg("--block-size=0b123")
        .arg("/tmp")
        .fails_with_code(1)
        .stderr_only("du: invalid suffix in --block-size argument '0b123'\n");

    ts.ucmd()
        .arg("--threshold=0b123")
        .arg("/tmp")
        .fails_with_code(1)
        .stderr_only("du: invalid suffix in --threshold argument '0b123'\n");
}

#[test]
fn test_du_invalid_env_block_size_stops_lookup() {
    // When DU_BLOCK_SIZE is set but invalid, it should stop the lookup
    // and use the default block size — not fall through to BLOCK_SIZE.
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = "a";

    at.mkdir(dir);
    at.write(&format!("{dir}/file"), "some content");

    let default_output = ts
        .ucmd()
        .arg(dir)
        .arg("--block-size=1024")
        .succeeds()
        .stdout_move_str();

    // Invalid DU_BLOCK_SIZE should use default (1024), not BLOCK_SIZE=1
    let result = ts
        .ucmd()
        .arg(dir)
        .env("DU_BLOCK_SIZE", "invalid")
        .env("BLOCK_SIZE", "1")
        .succeeds()
        .stdout_move_str();

    assert_eq!(default_output, result);

    // Empty DU_BLOCK_SIZE should also use default
    let result = ts
        .ucmd()
        .arg(dir)
        .env("DU_BLOCK_SIZE", "")
        .env("BLOCK_SIZE", "1")
        .succeeds()
        .stdout_move_str();

    assert_eq!(default_output, result);
}

#[test]
fn test_du_posixly_correct_default() {
    // With POSIXLY_CORRECT and no block size env vars, default is 512
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = "a";

    at.mkdir(dir);
    at.write(&format!("{dir}/file"), "some content");

    let expected = ts
        .ucmd()
        .arg(dir)
        .arg("--block-size=512")
        .succeeds()
        .stdout_move_str();

    let result = ts
        .ucmd()
        .arg(dir)
        .env("POSIXLY_CORRECT", "1")
        .succeeds()
        .stdout_move_str();

    assert_eq!(expected, result);
}

#[test]
fn test_du_binary_edge_cases() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.write("foo", "test");

    // gvnix: GNU's message for `-B<value>` names the option `-B` (xstrtol-error.c), not
    // `--block-size`; upstream wrote the long name.
    ts.ucmd()
        .arg("-B0b")
        .arg("foo")
        .fails_with_code(1)
        .stderr_only("du: invalid -B argument '0b'\n");

    ts.ucmd()
        .arg("-B0B")
        .arg("foo")
        .fails_with_code(1)
        .stderr_only("du: invalid -B argument '0B'\n");

    ts.ucmd()
        .arg("--block-size=0b1111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111")
        .arg("foo")
        .fails_with_code(1)
        .stderr_contains("too large");
}

#[test]
fn test_du_non_existing_files() {
    new_ucmd!()
        .arg("non_existing_a")
        .arg("non_existing_b")
        .fails_with_code(1)
        .stderr_only(concat!(
            "du: cannot access 'non_existing_a': No such file or directory\n",
            "du: cannot access 'non_existing_b': No such file or directory\n"
        ));
}

#[test]
fn test_du_soft_link() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("subdir/links");
    at.write("subdir/links/subwords.txt", &"hello world\n".repeat(100));
    at.symlink_file("subdir/links/subwords.txt", "subdir/links/sublink.txt");

    let result = ts.ucmd().arg("subdir/links").succeeds();
    let result_reference = unwrap_or_return!(expected_result(&ts, &["subdir/links"]));
    assert!(result_reference.succeeded());
    assert_eq!(result.stdout_str(), result_reference.stdout_str());
}

#[test]
fn test_du_hard_link() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.hard_link(SUB_FILE, SUB_LINK);

    let result = ts.ucmd().arg(SUB_DIR_LINKS).succeeds();
    let result_reference = unwrap_or_return!(expected_result(&ts, &[SUB_DIR_LINKS]));
    assert!(result_reference.succeeded());
    assert_eq!(result.stdout_str(), result_reference.stdout_str());
}

#[test]
fn test_du_d_flag() {
    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().arg("-d1").succeeds();
    let result_reference = unwrap_or_return!(expected_result(&ts, &["-d1"]));
    assert!(result_reference.succeeded());
    assert_eq!(result.stdout_str(), result_reference.stdout_str());
}

#[test]
fn test_du_dereference() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.symlink_dir(SUB_DEEPER_DIR, SUB_DIR_LINKS_DEEPER_SYM_DIR);

    let result = ts.ucmd().arg("-L").arg(SUB_DIR_LINKS).succeeds();
    let result_reference = unwrap_or_return!(expected_result(&ts, &["-L", SUB_DIR_LINKS]));
    assert!(result_reference.succeeded());
    assert_eq!(result.stdout_str(), result_reference.stdout_str());
}

#[test]
fn test_du_dereference_args() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("dir");
    at.write("dir/file-ignore1", "azeaze");
    at.write("dir/file-ignore2", "amaz?ng");
    // gvnix: a relative link. Upstream's absolute one stores the fixture path, and under a
    // long TMPDIR (as CI's is, 2026-12-05) that reaches ext4's 60-byte limit
    // for an inline symlink: the link then has a block of its own and `du -s` says 4, not 0.
    at.relative_symlink_dir("dir", "sublink");

    for arg in ["-D", "-H", "--dereference-args"] {
        let result = ts.ucmd().arg(arg).arg("-s").arg("sublink").succeeds();
        let stdout = result.stdout_str();

        assert!(!stdout.starts_with('0'));
        assert!(stdout.contains("sublink"));
    }

    // Without the option
    let result = ts.ucmd().arg("-s").arg("sublink").succeeds();
    result.stdout_contains("0\tsublink\n");
}

#[test]
fn test_du_no_dereference() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = "a_dir";
    let symlink = "symlink";

    at.mkdir(dir);
    at.symlink_dir(dir, symlink);

    for arg in ["-P", "--no-dereference"] {
        ts.ucmd()
            .arg(arg)
            .succeeds()
            .stdout_contains(dir)
            .stdout_does_not_contain(symlink);

        // ensure no-dereference "wins"
        ts.ucmd()
            .arg("--dereference")
            .arg(arg)
            .succeeds()
            .stdout_contains(dir)
            .stdout_does_not_contain(symlink);

        // ensure dereference "wins"
        let result = ts.ucmd().arg(arg).arg("--dereference").succeeds();
        let result_reference = unwrap_or_return!(expected_result(&ts, &[arg, "--dereference"]));
        assert_eq!(result.stdout_str(), result_reference.stdout_str());
    }
}

#[test]
fn test_du_inodes_basic() {
    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().arg("--inodes").succeeds();
    let result_reference = unwrap_or_return!(expected_result(&ts, &["--inodes"]));
    assert_eq!(result.stdout_str(), result_reference.stdout_str());
}

#[test]
fn test_du_inodes() {
    let ts = TestScenario::new(util_name!());

    ts.ucmd()
        .arg("--summarize")
        .arg("--inodes")
        .succeeds()
        .stdout_only("11\t.\n");

    let result = ts.ucmd().arg("--separate-dirs").arg("--inodes").succeeds();

    result.stdout_contains("3\t./subdir/links\n");
    result.stdout_contains("3\t.\n");

    let result_reference =
        unwrap_or_return!(expected_result(&ts, &["--separate-dirs", "--inodes"]));
    assert_eq!(result.stdout_str(), result_reference.stdout_str());
}

#[test]
fn test_du_inodes_with_count_links() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("dir");
    at.touch("dir/file");
    at.hard_link("dir/file", "dir/hard_link_a");
    at.hard_link("dir/file", "dir/hard_link_b");

    // ensure the hard links are not counted without --count-links
    ts.ucmd()
        .arg("--inodes")
        .arg("dir")
        .succeeds()
        .stdout_is("2\tdir\n");

    for arg in ["-l", "--count-links"] {
        ts.ucmd()
            .arg("--inodes")
            .arg(arg)
            .arg("dir")
            .succeeds()
            .stdout_is("4\tdir\n");
    }
}

#[test]
fn test_du_inodes_with_count_links_all() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("d");
    at.mkdir("d/d");
    at.touch("d/f");
    at.hard_link("d/f", "d/h");

    let result = ts.ucmd().arg("--inodes").arg("-al").arg("d").succeeds();
    result.no_stderr();

    let mut result_seq: Vec<String> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    result_seq.sort_unstable();
    assert_eq!(result_seq, ["1\td/d", "1\td/f", "1\td/h", "4\td"]);
}

#[test]
fn test_du_count_links_hardlinks_separately() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("dir");
    at.touch("dir/file");
    at.hard_link("dir/file", "dir/hard_link");

    let result_without_l = ts.ucmd().arg("-b").arg("dir").succeeds();
    let size_without_l: u64 = result_without_l
        .stdout_str()
        .split('\t')
        .next()
        .unwrap()
        .trim()
        .parse()
        .unwrap();

    for arg in ["-l", "--count-links"] {
        let result_with_l = ts.ucmd().arg("-b").arg(arg).arg("dir").succeeds();
        let size_with_l: u64 = result_with_l
            .stdout_str()
            .split('\t')
            .next()
            .unwrap()
            .trim()
            .parse()
            .unwrap();

        assert!(
            size_with_l >= size_without_l,
            "With {arg}, size ({size_with_l}) should be >= size without -l ({size_without_l})"
        );
    }
}

#[test]
fn test_du_h_flag_empty_file() {
    new_ucmd!()
        .arg("-h")
        .arg("empty.txt")
        .succeeds()
        .stdout_only("0\tempty.txt\n");
}

#[test]
fn test_du_h_precision() {
    let test_cases = [
        (133_456_345, "128M"),
        (12 * 1024 * 1024, "12M"),
        (8500, "8.4K"),
    ];

    for &(test_len, expected_output) in &test_cases {
        let (at, mut ucmd) = at_and_ucmd!();

        sparse(&at, "test.txt", test_len);
        ucmd.arg("-h")
            .arg("--apparent-size")
            .arg("test.txt")
            .succeeds()
            .stdout_only(format!("{expected_output}\ttest.txt\n"));
    }
}

#[test]
fn test_du_time() {
    // gvnix: upstream's `--time=birth` block is left out: GNU 9.4's list is
    // atime/access/use/ctime/status (`du.c:348-352`), and `du --time=birth` is
    // `invalid argument ‘birth’ for ‘--time’` there and here (measured).
    use gvnix_applet_api::prelude::regex::Regex;

    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.touch("date_test");
    set_mtime(&at.plus("date_test"), 1_466_035_200); // 2016-06-16 00:00 UTC
    // upstream sets atime to 2015-05-15 00:00 with `touch -a`; std cannot, so the atime
    // half of the test compares against the host GNU instead of a literal.
    let at_atime = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time=atime")
        .arg("date_test")
        .succeeds();
    let at_ref = unwrap_or_return!(expected_result(&ts, &["--time=atime", "date_test"]));
    assert_eq!(at_atime.stdout_str(), at_ref.stdout_str());

    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016-06-16 00:00\tdate_test\n");

    // long-iso (same as default)
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("--time-style=long-iso")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016-06-16 00:00\tdate_test\n");

    // full-iso
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("--time-style=full-iso")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016-06-16 00:00:00.000000000 +0000\tdate_test\n");

    // iso
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("--time-style=iso")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016-06-16\tdate_test\n");

    // custom +FORMAT
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("--time-style=+%Y__%H")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016__00\tdate_test\n");

    // ls has special handling for new line in format, du doesn't.
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("--time-style=+%Y_\n_%H")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016_\n_00\tdate_test\n");

    // Time style can also be setup from environment
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .env("TIME_STYLE", "full-iso")
        .arg("--time")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016-06-16 00:00:00.000000000 +0000\tdate_test\n");

    // For compatibility reason, we also allow posix- prefix.
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .env("TIME_STYLE", "posix-full-iso")
        .arg("--time")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016-06-16 00:00:00.000000000 +0000\tdate_test\n");

    // ... and we strip content after a new line
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .env("TIME_STYLE", "+XXX\nYYY")
        .arg("--time")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\tXXX\tdate_test\n");

    // ... and we ignore "locale", fall back to long-iso.
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .env("TIME_STYLE", "locale")
        .arg("--time")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016-06-16 00:00\tdate_test\n");

    // Command line option takes precedence
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .env("TIME_STYLE", "full-iso")
        .arg("--time")
        .arg("--time-style=iso")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016-06-16\tdate_test\n");

    for argument in ["--time=atime", "--time=atim", "--time=a"] {
        let result = ts
            .ucmd()
            .env("TZ", "UTC")
            .arg(argument)
            .arg("date_test")
            .succeeds();
        let reference = unwrap_or_return!(expected_result(&ts, &[argument, "date_test"]));
        assert_eq!(result.stdout_str(), reference.stdout_str());
    }

    // Change (and birth) times can't be set, so compare with the reference
    let re_change_birth =
        Regex::new(r"0\t[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}\tdate_test").unwrap();
    let result = ts.ucmd().arg("--time=ctime").arg("date_test").succeeds();
    result.stdout_matches(&re_change_birth);
}

#[test]
fn test_du_time_directory() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("d");
    at.touch("d/old");
    set_mtime(&at.plus("d/old"), 1_577_836_800); // 2020-01-01 00:00 UTC
    at.touch("d/new");
    set_mtime(&at.plus("d/new"), 1_672_531_200); // 2023-01-01 00:00 UTC
    // Backdate the directory so the aggregated max comes from a child
    set_mtime(&at.plus("d"), 1_546_300_800); // 2019-01-01 00:00 UTC

    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("d/old")
        .succeeds();

    result.stdout_only("0\t2020-01-01 00:00\td/old\n");

    let result = ts.ucmd().env("TZ", "UTC").arg("--time").arg("d").succeeds();
    let stdout = result.stdout_str();

    assert!(
        stdout.contains("2023-01-01 00:00"),
        "wrong time in: {stdout}"
    );
    assert!(stdout.contains("\td\n"), "missing dir entry: {stdout}");

    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("-a")
        .arg("d")
        .succeeds();
    let stdout = result.stdout_str();

    assert!(stdout.contains("2020-01-01 00:00\td/old\n"), "{stdout}");
    assert!(stdout.contains("2023-01-01 00:00\td/new\n"), "{stdout}");
    assert!(stdout.contains("2023-01-01 00:00\td\n"), "{stdout}");
}

#[test]
fn test_du_time_directory_nested() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("d/sub");
    at.touch("d/old");
    set_mtime(&at.plus("d/old"), 1_577_836_800);
    at.touch("d/sub/new");
    set_mtime(&at.plus("d/sub/new"), 1_672_531_200);
    set_mtime(&at.plus("d/sub"), 1_546_300_800);
    set_mtime(&at.plus("d"), 1_546_300_800);

    // The root directory should show the max time from its subtree
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("-a")
        .arg("d")
        .succeeds();
    let stdout = result.stdout_str();

    assert!(stdout.contains("2020-01-01 00:00\td/old\n"), "{stdout}");
    assert!(stdout.contains("2023-01-01 00:00\td/sub/new\n"), "{stdout}");
    assert!(stdout.contains("2023-01-01 00:00\td/sub\n"), "{stdout}");
    assert!(stdout.contains("2023-01-01 00:00\td\n"), "{stdout}");
}

#[test]
fn test_du_time_atime() {
    // gvnix: std cannot set atime; compare with the host reference, which sees the same
    // file and the same atime.
    let ts = TestScenario::new(util_name!());
    ts.fixtures.touch("f");

    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time=atime")
        .arg("f")
        .succeeds();
    let reference = unwrap_or_return!(expected_result(&ts, &["--time=atime", "f"]));
    assert_eq!(result.stdout_str(), reference.stdout_str());
}

#[test]
fn test_du_time_unaffected_by_exclude() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("d");
    at.touch("d/keep");
    at.touch("d/ignore");
    set_mtime(&at.plus("d/keep"), 1_577_836_800);
    set_mtime(&at.plus("d/ignore"), 1_672_531_200);
    set_mtime(&at.plus("d"), 1_546_300_800);

    // Exclude "ignore" so the reported time for "d" should reflect only "keep"'s mtime
    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("--exclude=ignore")
        .arg("d")
        .succeeds();
    let stdout = result.stdout_str();

    assert!(
        stdout.contains("2020-01-01 00:00"),
        "wrong time in: {stdout}"
    );
    assert!(stdout.contains("\td\n"), "missing dir entry: {stdout}");
}

#[test]
fn test_du_no_permission() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all(SUB_DIR_LINKS);
    at.set_mode(SUB_DIR_LINKS, 0o000); // gvnix: was `ts.ccmd("chmod").arg("-r")`

    let result = ts.ucmd().arg(SUB_DIR_LINKS).fails();
    result.stderr_contains("du: cannot read directory 'subdir/links': Permission denied");

    let result_reference = unwrap_or_return!(expected_result(&ts, &[SUB_DIR_LINKS]));
    if result_reference
        .stderr_str()
        .contains("du: cannot read directory 'subdir/links': Permission denied")
    {
        assert_eq!(result.stdout_str(), result_reference.stdout_str());
        return;
    }
    panic!("the reference du did not report the unreadable directory");
}

#[test]
fn test_du_no_exec_permission() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("d/no-x/y");
    at.set_mode("d/no-x", 0o600); // gvnix: was `ts.ccmd("chmod").arg("u=rw")`

    let result = ts.ucmd().arg("d/no-x").fails();
    result.stderr_contains("du: cannot access 'd/no-x/y': Permission denied");
}

#[test]
fn test_du_one_file_system() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("subdir/deeper/deeper_dir");
    at.write("subdir/deeper/deeper_dir/deeper_words.txt", "hello world");
    at.write("subdir/deeper/words.txt", "world");

    let result = ts.ucmd().arg("-x").arg("subdir/deeper").succeeds();
    let result_reference = unwrap_or_return!(expected_result(&ts, &["-x", "subdir/deeper"]));
    assert!(result_reference.succeeded());
    assert_eq!(result.stdout_str(), result_reference.stdout_str());
}

#[test]
fn test_du_threshold() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("subdir/links");
    at.mkdir_all("subdir/deeper/deeper_dir");
    at.write("subdir/links/bigfile.txt", &"x".repeat(10000));
    at.write("subdir/deeper/deeper_dir/smallfile.txt", "small");

    let threshold = "10K";

    ts.ucmd()
        .arg("--apparent-size")
        .arg(format!("--threshold={threshold}"))
        .succeeds()
        .stdout_contains("links")
        .stdout_does_not_contain("deeper_dir");

    ts.ucmd()
        .arg("--apparent-size")
        .arg(format!("--threshold=-{threshold}"))
        .succeeds()
        .stdout_does_not_contain("links")
        .stdout_contains("deeper_dir");
}

#[test]
fn test_du_binary_threshold() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("subdir/links");
    at.mkdir_all("subdir/deeper/deeper_dir");
    at.write("subdir/links/bigfile.txt", &"x".repeat(10000));
    at.write("subdir/deeper/deeper_dir/smallfile.txt", "small");

    let threshold_bin = "0b10011100010000";

    ts.ucmd()
        .arg("--apparent-size")
        .arg(format!("--threshold={threshold_bin}"))
        .succeeds()
        .stdout_contains("links")
        .stdout_does_not_contain("deeper_dir");
}

#[test]
fn test_du_invalid_threshold() {
    let ts = TestScenario::new(util_name!());

    ts.ucmd().arg("--threshold=-0").fails_with_code(1);
}

#[test]
fn test_du_threshold_with_leading_whitespace() {
    // gvnix: upstream rejects a padded value ("GNU hands --threshold to xstrtoumax without
    // trimming"); GNU 9.4 goes through `strtoumax`, which skips leading whitespace, so
    // `-t '  -1K'` is a valid negative threshold (measured in the reference container, and
    // this port compares both sides).
    let ts = TestScenario::new(util_name!());
    let args = ["--threshold=  -1K", "--apparent-size", "-a"];
    let result = ts.ucmd().args(&args).succeeds();
    let reference = unwrap_or_return!(expected_result(&ts, &args));
    assert_eq!(result.stdout_str(), reference.stdout_str());
}

#[test]
fn test_du_apparent_size() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir_all("a/b");

    at.write("a/b/file1", "foo");
    at.write("a/b/file2", "foobar");

    let result = ucmd.args(&["--apparent-size", "--all", "a"]).succeeds();

    result.stdout_contains_line("1\ta/b/file2");
    result.stdout_contains_line("1\ta/b/file1");
    result.stdout_contains_line("1\ta/b");
    result.stdout_contains_line("1\ta");
}

#[test]
fn test_du_bytes() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir_all("a/b");

    at.write("a/b/file1", "foo");
    at.write("a/b/file2", "foobar");

    let result = ucmd.args(&["--bytes", "--all", "a"]).succeeds();

    result.stdout_contains_line("6\ta/b/file2");
    result.stdout_contains_line("3\ta/b/file1");
    result.stdout_contains_line("9\ta/b");
    result.stdout_contains_line("9\ta");
}

#[test]
fn test_du_exclude() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.symlink_dir(SUB_DEEPER_DIR, SUB_DIR_LINKS_DEEPER_SYM_DIR);
    at.mkdir_all(SUB_DIR_LINKS);

    ts.ucmd()
        .arg("--exclude=subdir")
        .arg(SUB_DEEPER_DIR)
        .succeeds()
        .stdout_contains("subdir/deeper/deeper_dir");
    ts.ucmd()
        .arg("--exclude=subdir")
        .arg("subdir")
        .succeeds()
        .no_output();
    // gvnix: the third part of upstream's test adds `--verbose` and expects
    // `'subdir' ignored`. GNU 9.4 has no `-v`/`--verbose` for du
    // (`du -v` is `invalid option -- 'v'`), so there is nothing to port.
}

#[test]
#[cfg(not(windows))] // upstream: "we are looking for /"
fn test_du_exclude_2() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("azerty/xcwww/azeaze");

    let result = ts.ucmd().arg("azerty").succeeds();

    let path_regexp = r"(.*)azerty/xcwww/azeaze(.*)azerty/xcwww(.*)azerty";
    let re = gvnix_applet_api::prelude::regex::Regex::new(path_regexp).unwrap();
    assert!(re.is_match(result.stdout_str().replace('\n', "").trim()));

    // Exact match
    ts.ucmd()
        .arg("--exclude=azeaze")
        .arg("azerty")
        .succeeds()
        .stdout_does_not_contain("azerty/xcwww/azeaze");
    // Partial match and NOT a glob
    ts.ucmd()
        .arg("--exclude=azeaz")
        .arg("azerty")
        .succeeds()
        .stdout_contains("azerty/xcwww/azeaze");
    // Partial match and a various glob
    ts.ucmd()
        .arg("--exclude=azea?")
        .arg("azerty")
        .succeeds()
        .stdout_contains("azerty/xcwww/azeaze");
    ts.ucmd()
        .arg("--exclude=azea{z,b}")
        .arg("azerty")
        .succeeds()
        .stdout_contains("azerty/xcwww/azeaze");
    ts.ucmd()
        .arg("--exclude=azea*")
        .arg("azerty")
        .succeeds()
        .stdout_does_not_contain("azerty/xcwww/azeaze");
    ts.ucmd()
        .arg("--exclude=azeaz?")
        .arg("azerty")
        .succeeds()
        .stdout_does_not_contain("azerty/xcwww/azeaze");
}

#[test]
#[cfg(not(windows))] // upstream: "we are looking for /"
fn test_du_exclude_mix() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.write("file-ignore1", "azeaze");
    at.write("file-ignore2", "amaz?ng");

    at.mkdir_all("azerty/xcwww/azeaze");
    at.mkdir_all("azerty/xcwww/qzerty");
    at.mkdir_all("azerty/xcwww/amazing");

    ts.ucmd()
        .arg("azerty")
        .succeeds()
        .stdout_contains("azerty/xcwww/azeaze");
    ts.ucmd()
        .arg("--exclude=azeaze")
        .arg("azerty")
        .succeeds()
        .stdout_does_not_contain("azerty/xcwww/azeaze");

    // Just exclude one file name
    let result = ts.ucmd().arg("--exclude=qzerty").arg("azerty").succeeds();
    assert!(!result.stdout_str().contains("qzerty"));
    assert!(result.stdout_str().contains("azerty"));
    assert!(result.stdout_str().contains("xcwww"));

    // Exclude from file
    let result = ts
        .ucmd()
        .arg("--exclude-from=file-ignore1")
        .arg("azerty")
        .succeeds();
    assert!(!result.stdout_str().contains("azeaze"));
    assert!(result.stdout_str().contains("qzerty"));
    assert!(result.stdout_str().contains("xcwww"));

    // Mix two files and string
    let result = ts
        .ucmd()
        .arg("--exclude=qzerty")
        .arg("--exclude-from=file-ignore1")
        .arg("--exclude-from=file-ignore2")
        .arg("azerty")
        .succeeds();
    assert!(!result.stdout_str().contains("amazing"));
    assert!(!result.stdout_str().contains("qzerty"));
    assert!(!result.stdout_str().contains("azeaze"));
    assert!(result.stdout_str().contains("xcwww"));
}

#[test]
#[cfg(not(windows))] // upstream: "we are looking for /"
fn test_du_complex_exclude_patterns() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("azerty/xcwww/azeaze");
    at.mkdir_all("azerty/xcwww/qzerty");
    at.mkdir_all("azerty/xcwww/amazing");

    // Negation in a bracket expression works with both ^ and !
    for pat in ["azerty/*/[^q]*", "azerty/*/[!q]*"] {
        let result = ts
            .ucmd()
            .arg(format!("--exclude={pat}"))
            .arg("azerty")
            .succeeds();
        assert!(!result.stdout_str().contains("amazing"), "{pat}");
        assert!(result.stdout_str().contains("qzerty"), "{pat}");
        assert!(!result.stdout_str().contains("azeaze"), "{pat}");
        assert!(result.stdout_str().contains("xcwww"), "{pat}");
    }
}

#[test]
fn test_du_exclude_several_components() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("a/b/c");
    at.mkdir_all("a/x/y");
    at.mkdir_all("a/u/y");

    // Exact match
    let result = ts
        .ucmd()
        .arg("--exclude=a/u")
        .arg("--exclude=a/b")
        .arg("a")
        .succeeds();
    assert!(!result.stdout_str().contains("a/u"));
    assert!(!result.stdout_str().contains("a/b"));
}

#[test]
fn test_du_files0_from() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.write("testfile1", "content1");
    at.write("testfile2", "content2");

    at.mkdir("testdir");
    at.write("testdir/testfile3", "content3");

    at.write("filelist", "testfile1\0testfile2\0testdir\0");

    ts.ucmd()
        .arg("--files0-from=filelist")
        .succeeds()
        .stdout_contains("testfile1")
        .stdout_contains("testfile2")
        .stdout_contains("testdir");
}

#[test]
fn test_du_files0_from_ignore_duplicate_file_names() {
    // The same file listed twice is counted once via inode tracking.
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let file = "testfile";

    at.touch(file);
    at.write("filelist", &format!("{file}\0{file}\0"));

    ts.ucmd()
        .arg("--files0-from=filelist")
        .succeeds()
        .stdout_is(format!("0\t{file}\n"));
}

#[test]
fn test_du_files0_from_duplicate_file_names_with_count_links() {
    // With -l the inode dedup is disabled, so a repeated name is listed each time.
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let file = "testfile";

    at.touch(file);
    at.write("filelist", &format!("{file}\0{file}\0"));

    ts.ucmd()
        .arg("-l")
        .arg("--files0-from=filelist")
        .succeeds()
        .stdout_is(format!("0\t{file}\n0\t{file}\n"));
}

#[test]
fn test_du_files0_from_missing_file_listed_twice() {
    // A missing file listed twice must be reported each time, not deduplicated.
    let ts = TestScenario::new(util_name!());

    ts.fixtures.write("filelist", "missing\0missing\0");

    ts.ucmd()
        .arg("--files0-from=filelist")
        .fails_with_code(1)
        .stderr_only(
            "du: cannot access 'missing': No such file or directory\n\
             du: cannot access 'missing': No such file or directory\n",
        );
}

#[test]
fn test_du_files0_from_with_invalid_zero_length_file_names() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.touch("testfile");

    at.write("filelist", "\0testfile\0\0");

    ts.ucmd()
        .arg("--files0-from=filelist")
        .fails_with_code(1)
        .stdout_contains("testfile")
        .stderr_contains("filelist:1: invalid zero-length file name")
        .stderr_contains("filelist:3: invalid zero-length file name");
}

#[test]
fn test_du_files0_from_stdin() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.write("testfile1", "content1");
    at.write("testfile2", "content2");

    let input = "testfile1\0testfile2\0";

    ts.ucmd()
        .arg("--files0-from=-")
        .pipe_in(input)
        .succeeds()
        .stdout_contains("testfile1")
        .stdout_contains("testfile2");
}

#[test]
fn test_du_files0_from_stdin_ignore_duplicate_file_names() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let file = "testfile";

    at.touch(file);

    let input = format!("{file}\0{file}");

    ts.ucmd()
        .arg("--files0-from=-")
        .pipe_in(input)
        .succeeds()
        .stdout_is(format!("0\t{file}\n"));
}

#[test]
fn test_du_files0_from_stdin_with_invalid_zero_length_file_names() {
    new_ucmd!()
        .arg("--files0-from=-")
        .pipe_in("\0\0")
        .fails_with_code(1)
        .stderr_contains("-:1: invalid zero-length file name")
        .stderr_contains("-:2: invalid zero-length file name");
}

#[test]
fn test_du_files0_from_stdin_with_stdin_as_input() {
    // gvnix: GNU's wording is "from stdin", not "from standard input" (`du.c:1000-1002`);
    // `du-err-files0-dash` in tests/golden/errors.yaml holds the recorded line.
    new_ucmd!()
        .arg("--files0-from=-")
        .pipe_in("-")
        .fails_with_code(1)
        .stderr_is("du: when reading file names from stdin, no file name of '-' allowed\n");
}

#[test]
fn test_du_files0_from_dir() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("dir");

    let result = ts.ucmd().arg("--files0-from=dir").fails();
    assert_eq!(result.stderr_str(), "du: dir: read error: Is a directory\n");
}

#[test]
fn test_du_files0_from_combined() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("dir");

    let result = ts.ucmd().arg("--files0-from=-").arg("foo").fails();
    let stderr = result.stderr_str();

    assert!(stderr.contains("file operands cannot be combined with --files0-from"));
}

#[test]
fn test_invalid_time_style() {
    let ts = TestScenario::new(util_name!());
    // gvnix: GNU 9.4 checks the style only when `--time` asks for a time: `-s
    // --time-style=banana` succeeds (measured, and `du-err-time-style` records it).
    ts.ucmd()
        .arg("-s")
        .arg("--time-style=banana")
        .succeeds()
        .stdout_does_not_contain("du: invalid argument 'banana' for 'time style'");
}

#[test]
fn test_human_size() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = at.plus_as_string("d");
    at.mkdir(&dir);

    for i in 1..=1023 {
        let file_path = format!("{dir}/file{i}");
        File::create(&file_path).expect("Failed to create file");
    }

    ts.ucmd()
        .arg("--inodes")
        .arg("-h")
        .arg(&dir)
        .succeeds()
        .stdout_contains(format!("1.0K\t{dir}"));
}

#[test]
fn test_du_deduplicated_input_args() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("d");
    at.mkdir("d/d");
    at.touch("d/f");
    at.hard_link("d/f", "d/h");

    let result = ts
        .ucmd()
        .arg("--inodes")
        .arg("d")
        .arg("d")
        .arg("d")
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<String> = result
        .stdout_str()
        .lines()
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(result_seq, ["1\td/d", "3\td"]);
}

#[test]
fn test_du_no_deduplicated_input_args() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("d");
    at.touch("d/d");

    let result = ts
        .ucmd()
        .arg("--inodes")
        .arg("-l")
        .arg("d")
        .arg("d")
        .arg("d")
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<String> = result
        .stdout_str()
        .lines()
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(result_seq, ["2\td", "2\td", "2\td"]);
}

#[test]
fn test_du_blocksize_zero_do_not_panic() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.write("foo", "some content");
    for block_size in ["0", "00", "000", "0x0", "0b0"] {
        // gvnix: GNU's message names the option as it was written: `-B0` is `-B`.
        ts.ucmd()
            .arg(format!("-B{block_size}"))
            .arg("foo")
            .fails_with_code(1)
            .stderr_only(format!("du: invalid -B argument '{block_size}'\n"));
    }
}

#[test]
fn test_du_inodes_blocksize_ineffective() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("test.txt");
    for method in ["-B3", "--block-size=3"] {
        // No warning
        ts.ucmd()
            .arg(method)
            .arg("--inodes")
            .arg("test.txt")
            .succeeds()
            .stdout_only("1\ttest.txt\n");
    }
    for method in ["--apparent-size", "-b"] {
        // A warning appears! (`du.c:953`; `du-warn-inodes-apparent` records the same line)
        ts.ucmd()
            .arg(method)
            .arg("--inodes")
            .arg("test.txt")
            .succeeds()
            .stdout_is("1\ttest.txt\n")
            .stderr_is(
                "du: warning: options --apparent-size and -b are ineffective with --inodes\n",
            );
    }
}

#[test]
fn test_du_inodes_total_text() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("d/d");

    let result = ts.ucmd().arg("--inodes").arg("-c").arg("d").succeeds();

    let lines: Vec<&str> = result.stdout_str().lines().collect();

    assert_eq!(lines.len(), 3);

    let total_line = lines.last().unwrap();
    assert!(total_line.contains("total"));

    let parts: Vec<&str> = total_line.split('\t').collect();
    assert_eq!(parts.len(), 2);

    assert!(parts[0].parse::<u64>().is_ok());
}

#[test]
fn test_du_long_path_safe_traversal() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    let mut deep_path = String::from("long_path_test");
    at.mkdir(&deep_path);

    for i in 0..15 {
        let long_dir_name = format!("{}{i}", "a".repeat(100));
        deep_path = format!("{deep_path}/{long_dir_name}");
        at.mkdir_all(&deep_path);
    }

    let test_file = format!("{deep_path}/test.txt");
    at.write(&test_file, "test content");

    ts.ucmd().arg("-s").arg("long_path_test").succeeds();

    let result = ts.ucmd().arg("long_path_test").succeeds();
    let lines: Vec<&str> = result.stdout_str().trim().lines().collect();
    assert!(lines.len() >= 15);
}

#[test]
fn test_du_very_deep_directory() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    let mut current_path = String::from("x");
    at.mkdir(&current_path);

    for _ in 0..10 {
        current_path = format!("{current_path}/x");
        at.mkdir_all(&current_path);
    }

    at.write(&format!("{current_path}/file.txt"), "deep file");

    let result = ts.ucmd().arg("-s").arg("x").succeeds();
    assert!(result.stdout_str().contains('x'));

    let result = ts.ucmd().arg("-a").arg("x").succeeds();
    assert!(result.stdout_str().contains("file.txt"));
}

#[test]
fn test_du_safe_traversal_with_symlinks() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    let mut deep_path = String::from("symlink_test");
    at.mkdir(&deep_path);

    for i in 0..8 {
        let dir_name = format!("{}{i}", "b".repeat(50));
        deep_path = format!("{deep_path}/{dir_name}");
        at.mkdir_all(&deep_path);
    }

    at.write(&format!("{deep_path}/target.txt"), "target content");
    at.symlink_file(&format!("{deep_path}/target.txt"), "shallow_link.txt");

    ts.ucmd().arg("-L").arg("shallow_link.txt").succeeds();
    ts.ucmd().arg("shallow_link.txt").succeeds();
}

#[test]
fn test_du_inaccessible_directory() {
    // tested by tests/du/no-x
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("d");
    at.mkdir("d/no-x");
    at.mkdir("d/no-x/y");
    at.set_mode("d/no-x", 0o600);

    let result = ts.ucmd().arg("d").fails();
    result.stderr_contains("du: cannot access 'd/no-x/y': Permission denied");
}

#[test]
fn test_du_symlink_self_reference() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("selfref");
    at.symlink_dir("selfref", "selfref/self");

    let result = ts.ucmd().arg("-L").arg("selfref").succeeds();

    result.stdout_contains("selfref");
    // the cycle is stopped, so the self-referencing link is not walked again
    result.stdout_does_not_contain("selfref/self");
}

#[test]
fn test_du_long_symlink_chain() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("deep/level1/level2/level3/level4/level5");
    at.write(
        "deep/level1/level2/level3/level4/level5/file.txt",
        "content",
    );

    at.symlink_dir("deep/level1", "link1");
    at.symlink_dir("link1/level2", "link2");
    at.symlink_dir("link2/level3", "link3");

    let result = ts.ucmd().arg("-L").arg("link3").succeeds();
    result.stdout_contains("link3");
}

#[test]
fn test_du_bind_mount_simulation() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("mount_test/subdir");
    at.write("mount_test/file1.txt", "content1");
    at.write("mount_test/subdir/file2.txt", "content2");

    // the same directory, reached again through a link: `FTS_TIGHT_CYCLE_CHECK`
    at.symlink_dir("../mount_test", "mount_test/subdir/cycle_link");

    let result = ts.ucmd().arg("mount_test").succeeds();

    result.stdout_contains("mount_test/subdir");
    result.stdout_contains("mount_test");
    result.stdout_does_not_contain("mount_test/subdir/cycle_link");
}

#[test]
fn test_du_symlink_depth_tracking() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir_all("chain/dir1/dir2/dir3");
    at.write("chain/dir1/dir2/dir3/file.txt", "content");

    at.symlink_dir("chain/dir1/dir2", "shortcut");

    let result = ts.ucmd().arg("-L").arg("shortcut").succeeds();
    result.stdout_contains("shortcut/dir3");
    result.stdout_contains("shortcut");
}

#[test]
fn test_du_long_path_from_unreadable() {
    // gvnix: upstream changes the *process* working directory, which in a Rust test binary
    // is shared by every test thread — and `TestScenario` locates `tests/fixtures` from it
    // (util.rs:1426), so a parallel test that runs `du` with no operand then sees an empty
    // directory. `UCommand::current_dir` puts the bad directory in front of *this* command
    // only, which is what the case is about. It has to be mode 111 rather than upstream's
    // 000: `spawn` must be able to enter it (upstream chdir's before chmoding).
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    let dir_name = "x".repeat(200);
    // gvnix: the 20 levels are made one at a time from a directory descriptor (mkdirat,
    // openat), not by absolute path: the tree's own 4020 bytes plus a long TMPDIR (as CI's
    // is, 2026-12-05) pass PATH_MAX, which upstream's /tmp never did.
    {
        use gvnix_test::nix::fcntl::{OFlag, openat};
        use gvnix_test::nix::sys::stat::{Mode, mkdirat};
        let mut fd = std::fs::File::open(at.plus(".")).unwrap();
        for _ in 0..20 {
            mkdirat(&fd, dir_name.as_str(), Mode::from_bits_truncate(0o755)).unwrap();
            let next = openat(
                &fd,
                dir_name.as_str(),
                OFlag::O_RDONLY | OFlag::O_DIRECTORY,
                Mode::empty(),
            )
            .unwrap();
            fd = std::fs::File::from(next);
        }
        let f = openat(
            &fd,
            "test.txt",
            OFlag::O_WRONLY | OFlag::O_CREAT,
            Mode::from_bits_truncate(0o644),
        )
        .unwrap();
        std::io::Write::write_all(&mut std::fs::File::from(f), b"test content").unwrap();
    }
    at.mkdir("inaccessible");
    at.set_mode("inaccessible", 0o111);

    // the walk must not need the (unreadable) working directory
    let target_path = at.plus(&dir_name);
    let result = ts
        .ucmd()
        .current_dir(at.plus("inaccessible"))
        .arg("-s")
        .arg(&target_path)
        .succeeds();

    let output = result.stdout_str().trim();
    let parts: Vec<&str> = output.split_whitespace().collect();
    assert_eq!(parts.len(), 2);
    assert!(parts[0].parse::<u64>().is_ok());
    assert!(parts[1].contains(&dir_name[..50]));

    // restore the permissions so the temporary directory can be removed
    at.set_mode("inaccessible", 0o755);
}

#[test]
fn test_du_hard_links_multiple_dirs_in_args() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("dir1");
    at.mkdir("dir2");
    at.write("dir1/file", "hello world");
    at.hard_link("dir1/file", "dir2/link");

    let result = ts.ucmd().args(&["dir1", "dir2"]).succeeds();
    let lines: Vec<&str> = result.stdout_str().lines().collect();
    let size = |i: usize| lines[i].split_once('\t').unwrap().0.parse::<u64>().unwrap();
    assert!(size(0) > size(1));
}

#[test]
fn test_du_hard_links_multiple_links_in_args() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("dir1");
    at.write("dir1/file", "hello world");
    at.hard_link("dir1/file", "dir1/link");

    let result = ts.ucmd().args(&["dir1/file", "dir1/link"]).succeeds();
    result.stdout_contains("dir1/file");
    result.stdout_does_not_contain("dir1/link");

    let result = ts.ucmd().args(&["-L", "dir1/file", "dir1/link"]).succeeds();
    result.stdout_contains("dir1/file");
    result.stdout_does_not_contain("dir1/link");
}

#[test]
fn test_du_symlinks_multiple_links_in_args() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("dir1");
    at.write("dir1/file", "hello world");
    at.symlink_file("dir1/file", "dir1/link");

    let result = ts.ucmd().args(&["dir1/file", "dir1/link"]).succeeds();
    result.stdout_contains("dir1/file");
    result.stdout_contains("dir1/link");

    let result = ts.ucmd().args(&["-L", "dir1/file", "dir1/link"]).succeeds();
    result.stdout_contains("dir1/file");
    result.stdout_does_not_contain("dir1/link");
}

#[test]
fn test_block_size_args_override() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = "override_args_dir";

    at.mkdir_all("override_args_dir/nested_dir");
    at.mkdir_all("override_args_dir/nested_dir_2");
    sparse(at, "override_args_dir/nested_dir/file", 100_000_000);
    sparse(at, "override_args_dir/nested_dir/file_2", 100_000_000);
    sparse(at, "override_args_dir/nested_dir_2/file_3", 100_000);
    sparse(at, "override_args_dir/nested_dir_2/file_4", 100);

    let test_cases = [
        (["-sk", "-m"], vec!["-sm"]),
        (["-sk", "-b"], vec!["-sb"]),
        (["-sm", "-k"], vec!["-sk"]),
        (["-sk", "--si"], vec!["-s", "--si"]),
        (["-sk", "-h"], vec!["-s", "-h"]),
        (["-sm", "--block-size=128"], vec!["-s", "--block-size=128"]),
        (["--block-size=128", "-b"], vec!["-b"]),
        (["--si", "-b"], vec!["-b"]),
        (["-h", "-b"], vec!["-b"]),
    ];

    for (idx, (overwriting_args, expected)) in test_cases.into_iter().enumerate() {
        let overridden_args = ts
            .ucmd()
            .arg(dir)
            .args(&overwriting_args)
            .succeeds()
            .stdout_move_str();

        let single_args = ts
            .ucmd()
            .arg(dir)
            .args(&expected)
            .succeeds()
            .stdout_move_str();

        assert_eq!(
            overridden_args, single_args,
            "The last argument of m, k and b should overwrite. Run: {idx}"
        );
    }
}

#[test]
fn test_block_override_b_still_has_apparent_size() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    let dir = "override_args_dir";

    at.mkdir_all("override_args_dir/nested_dir");
    sparse(at, "override_args_dir/nested_dir/file", 100_000_000);
    sparse(at, "override_args_dir/nested_dir/file_2", 100_000_000);

    let test_cases = [
        (["-b", "-m"], ["-m", "--apparent-size"]),
        (["-b", "-k"], ["-k", "--apparent-size"]),
        (["-b", "--si"], ["--si", "--apparent-size"]),
        (["-b", "-h"], ["-h", "--apparent-size"]),
        (
            ["-b", "--block-size=128"],
            ["--block-size=128", "--apparent-size"],
        ),
    ];

    for (idx, (overwriting_args, expected)) in test_cases.into_iter().enumerate() {
        let overridden_args = ts
            .ucmd()
            .arg(dir)
            .args(&overwriting_args)
            .succeeds()
            .stdout_move_str();

        let single_args = ts
            .ucmd()
            .arg(dir)
            .args(&expected)
            .succeeds()
            .stdout_move_str();

        assert_eq!(
            overridden_args, single_args,
            "Overwriting the b flag should still leave --apparent-size active. Run: {idx}"
        );
    }
}

#[test]
fn test_overriding_block_size_arg_with_invalid_value_still_errors() {
    // gvnix: GNU's message for `--block-size=abc` is the long name, as written.
    for rest in ["-m", "-k", "-b", "-h", "--si"] {
        new_ucmd!()
            .args(&["--block-size=abc", rest])
            .fails_with_code(1)
            .stderr_contains("invalid --block-size argument 'abc'");
    }
}

#[test]
fn test_du_repeated_h() {
    new_ucmd!().args(&["-s", "-h", "-h"]).succeeds();
}

#[test]
fn test_du_repeated_a() {
    new_ucmd!().args(&["-a", "-a"]).succeeds();
}

#[test]
fn test_du_repeated_block_size() {
    new_ucmd!()
        .args(&["-s", "-B", "100", "-B", "100"])
        .succeeds();
}

#[test]
fn test_du_repeated_b() {
    new_ucmd!()
        .args(&["-s", "-b", "-b"])
        .succeeds()
        .stdout_only("5148\t.\n");
}

#[test]
fn test_du_repeated_c() {
    new_ucmd!().args(&["-s", "-c", "-c"]).succeeds();
}

#[test]
fn test_du_repeated_d() {
    new_ucmd!().args(&["-d", "2", "-d", "2"]).succeeds();
}

#[test]
fn test_du_repeated_inodes() {
    new_ucmd!()
        .args(&["-s", "--inodes", "--inodes"])
        .succeeds()
        .stdout_only("11\t.\n");
}

#[test]
fn test_du_repeated_k() {
    new_ucmd!().args(&["-s", "-k", "-k"]).succeeds();
}

#[test]
fn test_du_repeated_l() {
    new_ucmd!().args(&["-s", "-l", "-l"]).succeeds();
}

#[test]
fn test_du_repeated_dereference() {
    new_ucmd!().args(&["-s", "-L", "-L"]).succeeds();
}

#[test]
fn test_du_repeated_dereference_args() {
    new_ucmd!().args(&["-s", "-D", "-D"]).succeeds();
}

#[test]
fn test_du_repeated_no_dereference() {
    new_ucmd!().args(&["-s", "-P", "-P"]).succeeds();
}

#[test]
fn test_du_repeated_m() {
    // gvnix: upstream's literal is 1 MiB units; the fixture tree's device usage is a file
    // system's, so the port compares with the host reference.
    let ts = TestScenario::new(util_name!());
    let args = ["-s", "-m", "-m"];
    let result = ts.ucmd().args(&args).succeeds();
    let reference = unwrap_or_return!(expected_result(&ts, &args));
    assert_eq!(result.stdout_str(), reference.stdout_str());
}

#[test]
fn test_du_repeated_0() {
    new_ucmd!().args(&["-s", "-0", "-0"]).succeeds();
}

#[test]
fn test_du_repeated_separate_dirs() {
    new_ucmd!().args(&["-s", "-S", "-S"]).succeeds();
}

#[test]
fn test_du_repeated_s() {
    new_ucmd!().args(&["-s", "-s"]).succeeds();
}

#[test]
fn test_du_repeated_si() {
    new_ucmd!().args(&["-s", "--si", "--si"]).succeeds();
}

#[test]
fn test_du_repeated_x() {
    new_ucmd!().args(&["-s", "-x", "-x"]).succeeds();
}

#[test]
fn test_du_repeated_t() {
    new_ucmd!()
        .args(&["-s", "-t", "100", "-t", "100"])
        .succeeds();
}

#[test]
fn test_du_repeated_files0_from() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("dir");
    at.write("dir/file2", "xyz");
    at.write("./somefile", "dir\0");

    ts.ucmd()
        .args(&[
            "-s",
            "--files0-from",
            "somefile",
            "--files0-from",
            "somefile",
        ])
        .succeeds();
}

#[test]
fn test_du_repeated_time() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.touch("date_test");
    set_mtime(&at.plus("date_test"), 1_466_035_200); // 2016-06-16 00:00 UTC

    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("date_test")
        .arg("--time")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016-06-16 00:00\tdate_test\n");
}

#[test]
fn test_du_repeated_time_style() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.touch("date_test");
    set_mtime(&at.plus("date_test"), 1_466_035_200);

    let result = ts
        .ucmd()
        .env("TZ", "UTC")
        .arg("--time")
        .arg("--time-style=full-iso")
        .arg("--time-style=full-iso")
        .arg("date_test")
        .succeeds();
    result.stdout_only("0\t2016-06-16 00:00:00.000000000 +0000\tdate_test\n");
}

#[test]
fn test_plain_message_when_stderr_is_a_pipe() {
    // gvnix: gvnix has no diagnostic snippets to turn off: the message is GNU's everywhere.
    new_ucmd!()
        .args(&["-B", "1fb"])
        .fails_with_code(1)
        .stderr_only("du: invalid suffix in -B argument '1fb'\n");
}

#[test]
fn test_du_symlink_fail() {
    let ts = TestScenario::new(util_name!());
    ts.fixtures.symlink_file("non-existing.txt", "target.txt");
    ts.ucmd().arg("-L").arg("target.txt").fails_with_code(1);
}

#[test]
fn test_du_symlink_multiple_fail() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.symlink_file("non-existing.txt", "target.txt");
    at.write("file1", "azeaze");

    let result = ts
        .ucmd()
        .arg("-L")
        .arg("target.txt")
        .arg("file1")
        .fails_with_code(1);
    assert_eq!(result.code(), 1);
    result.stdout_contains("\tfile1\n");
}

#[test]
fn test_du_exclude_from_nonexistent_file() {
    // gvnix: upstream prints only the strerror; GNU prints the file name and then the `Try`
    // line (`du.c:870`, xargs' `add_exclude_file`), which `du-err-x-missing-file` records.
    new_ucmd!()
        .arg("--exclude-from=nonexistent-file")
        .fails_with_code(1)
        .stderr_contains("du: nonexistent-file: No such file or directory");
}

#[test]
#[cfg(target_os = "linux")]
fn test_du_exclude_from_read_error() {
    // GNU reports the name and the strerror (`du.c:870`); reading /proc/self/mem at offset
    // 0 is EIO.
    new_ucmd!()
        .arg("--exclude-from=/proc/self/mem")
        .fails_with_code(1)
        .stderr_contains("du: /proc/self/mem: Input/output error");
}
