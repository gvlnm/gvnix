// upstream: tests/by-util/test_stat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2): the same test names, bodies kept
//! as far as possible, with the `uutests` imports changed to `gvnix_test`. Run with
//! `cargo xtask uutils-tests stat`. The tests that are not ported are listed under
//! "Excluded upstream tests" in UPSTREAM.md, each with its reason.
//!
//! Changes that apply to every test (each other change is marked `// gvnix: …`):
//! - upstream compares against the GNU tool through `expected_result`, which runs the
//!   `stat` in `$PATH`. That is what these tests do too: both sides see the same files in
//!   the same directory, which is the only way to compare the values that belong to a
//!   file's creation (inode, access/change/birth time). The reference container is
//!   Ubuntu 24.04 with coreutils 9.4 (`tests/gnu-ref/VERSIONS.md`); the host's
//!   `stat --version` must be at least as new, and the test skips when it is not
//!   (`unwrap_or_return!`), as upstream's does.
//! - where upstream's own expectation differs from the pinned GNU, the test asserts
//!   GNU's and says so (see UPSTREAM.md "Upstream bugs found"): the `‘x’: invalid
//!   directive` message text, the warnings for escapes, the rounding of a `.PRECISION`
//!   on a time before the epoch, and an empty format.
//! - `#[cfg(target_os = "linux")]` on an individual test: kept as upstream spells it
//!   (a test file, not applet source, so 04 §6's platform rule does not apply).

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore crème brûlée

use gvnix_test::util::TestScenario;
use gvnix_test::{at_and_ucmd, new_ucmd, unwrap_or_return, util_name};
use std::fs::{File, metadata};
use std::os::unix::fs::MetadataExt;

#[test]
fn test_invalid_arg() {
    // gvnix: the core checks the option table the way glibc getopt_long does, so this is
    // GNU's message rather than clap's; the golden case `stat-err-usage-long` pins it.
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_invalid_option() {
    new_ucmd!().arg("-w").arg("-q").arg("/").fails();
}

#[test]
fn test_format_hyphen_leading_as_separate_arg() {
    // A hyphen-leading format string passed as its own argument (not attached with `=`)
    // must not be mistaken for a new, unrecognized flag.
    new_ucmd!()
        .args(&["--format", "-%n", "/"])
        .succeeds()
        .stdout_is("-/\n");
    new_ucmd!()
        .args(&["--printf", "-%n", "/"])
        .succeeds()
        .stdout_is("-/");
    new_ucmd!()
        .args(&["-c", "-%n", "/"])
        .succeeds()
        .stdout_is("-/\n");
}

#[cfg(unix)]
const NORMAL_FORMAT_STR: &str =
    "%a %A %b %B %d %D %f %F %g %G %h %i %m %n %o %s %u %U %x %X %y %Y %z %Z"; // avoid "%w %W" (birth/creation) due to `stat` limitations and linux kernel & rust version capability variations
#[cfg(any(target_os = "linux", target_os = "android"))]
const DEV_FORMAT_STR: &str =
    "%a %A %b %B %d %D %f %F %g %G %h %i %m %n %o %s (%t/%T) %u %U %w %W %x %X %y %Y %z %Z";
#[cfg(target_os = "linux")]
const FS_FORMAT_STR: &str = "%b %c %i %l %n %s %S %t %T"; // avoid "%a %d %f" which can cause test failure due to race conditions

#[test]
#[cfg(any(target_os = "linux", target_os = "android"))]
fn test_terse_fs_format() {
    // gvnix: `-f -t` is `"%n %i %l %t %s %S %b %f %a %c %d"` (stat.c:186). Every field
    // is compared with the pinned GNU on the same path: `fsid`, `name_max` and `fs_type`
    // are `FsStats`' since api-0.65 (CONTRACT_REQUEST.md §2, answered). /proc is used
    // because its counters do not move between the two runs.
    let ts = TestScenario::new(util_name!());
    let args = ["-f", "-t", "/proc"];
    let expected_stdout = unwrap_or_return!(gvnix_test::util::expected_result(&ts, &args));
    let actual = ts.ucmd().args(&args).succeeds().stdout_move_str();
    let fields = |s: &str| -> Vec<String> { s.trim_end().split(' ').map(str::to_string).collect() };
    let (want, got) = (fields(expected_stdout.stdout_str()), fields(&actual));
    assert_eq!(
        want.len(),
        got.len(),
        "field count: {:?}",
        expected_stdout.stdout_str()
    );
    for i in 0..want.len() {
        assert_eq!(got[i], want[i], "field {i} of {want:?}");
    }
}

#[test]
#[cfg(target_os = "linux")]
fn test_fs_format() {
    // gvnix: every field of `%b %c %i %l %n %s %S %t %T` is now compared with the pinned
    // GNU on the same path — `FS_FORMAT_STR` needs no exclusions any more. api-0.65
    // carries `fsid`/`name_max`/`fs_type` on `FsStats` and `fs_type_name` is GNU's
    // `human_fstype` table, so `%T` is the magic's name (ext4 → `ext2/ext3`) and not the
    // mount table's. The free block/inode counts stay out of the format: `%a %d %f` move
    // while the test runs.
    let ts = TestScenario::new(util_name!());
    let args = ["-f", "-c", FS_FORMAT_STR, "/dev/shm"];
    let expected = unwrap_or_return!(gvnix_test::util::expected_result(&ts, &args));
    let want: Vec<&str> = expected.stdout_str().trim_end().split(' ').collect();
    let got_s = ts.ucmd().args(&args).succeeds().stdout_move_str();
    let got: Vec<&str> = got_s.trim_end().split(' ').collect();
    assert_eq!(got, want, "`{:?}` on /dev/shm", FS_FORMAT_STR);
}

#[test]
#[cfg(any(target_os = "linux", target_os = "android"))]
fn test_fs_default_format_block_size_label() {
    // GNU prints "Block size:", not "Block Size:".
    new_ucmd!()
        .args(&["-f", "/"])
        .succeeds()
        .stdout_contains("Block size:");
}

#[cfg(unix)]
#[test]
fn test_terse_normal_format() {
    // note: contains birth/creation date which increases test fragility
    // * results may vary due to built-in `stat` limitations as well as linux kernel and rust version capability variations
    let args = ["-t", "/"];
    let ts = TestScenario::new(util_name!());
    let actual = ts.ucmd().args(&args).succeeds().stdout_move_str();
    let expect = match gvnix_test::util::expected_result(&ts, &args) {
        Ok(r) => r.stdout_move_str(),
        Err(why) => {
            println!("SKIP: {why}");
            return;
        }
    };
    println!("actual: {actual:?}");
    println!("expect: {expect:?}");
    let v_actual: Vec<&str> = actual.trim().split(' ').collect();
    let mut v_expect: Vec<&str> = expect.trim().split(' ').collect();
    assert!(!v_expect.is_empty());

    // uu_stat does not support selinux
    if v_actual.len() == v_expect.len() - 1 && v_expect[v_expect.len() - 1].contains(':') {
        // assume last element contains: `SELinux security context string`
        v_expect.pop();
    }

    // * allow for inequality if `stat` (aka, expect) returns "0" (unknown value)
    assert!(
        expect == "0"
            || expect == "0\n"
            || v_actual
                .iter()
                .zip(v_expect.iter())
                .all(|(a, e)| a == e || *e == "0" || *e == "0\n")
    );
}

#[cfg(unix)]
#[test]
fn test_format_created_time() {
    let args = ["-c", "%w", "/bin"];
    let ts = TestScenario::new(util_name!());
    let actual = ts.ucmd().args(&args).succeeds().stdout_move_str();
    let expect = match gvnix_test::util::expected_result(&ts, &args) {
        Ok(r) => r.stdout_move_str(),
        Err(why) => {
            println!("SKIP: {why}");
            return;
        }
    };
    println!("actual: {actual:?}");
    println!("expect: {expect:?}");
    // note: using a regex instead of `split_whitespace()` in order to detect whitespace differences
    let re = gvnix_applet_api::prelude::regex::Regex::new(r"\s").unwrap();
    let v_actual: Vec<&str> = re.split(&actual).collect();
    let v_expect: Vec<&str> = re.split(&expect).collect();
    assert!(!v_expect.is_empty());
    // * allow for inequality if `stat` (aka, expect) returns "-" (unknown value)
    assert!(
        expect == "-"
            || expect == "-\n"
            || v_actual
                .iter()
                .zip(v_expect.iter())
                .all(|(a, e)| a == e || *e == "-" || *e == "-\n")
    );
}

#[cfg(unix)]
#[test]
fn test_format_created_seconds() {
    let args = ["-c", "%W", "/bin"];
    let ts = TestScenario::new(util_name!());
    let actual = ts.ucmd().args(&args).succeeds().stdout_move_str();
    let expect = match gvnix_test::util::expected_result(&ts, &args) {
        Ok(r) => r.stdout_move_str(),
        Err(why) => {
            println!("SKIP: {why}");
            return;
        }
    };
    println!("actual: {actual:?}");
    println!("expect: {expect:?}");
    let re = gvnix_applet_api::prelude::regex::Regex::new(r"\s").unwrap();
    let v_actual: Vec<&str> = re.split(&actual).collect();
    let v_expect: Vec<&str> = re.split(&expect).collect();
    assert!(!v_expect.is_empty());
    // * allow for inequality if `stat` (aka, expect) returns "0" (unknown value)
    assert!(
        expect == "0"
            || expect == "0\n"
            || v_actual
                .iter()
                .zip(v_expect.iter())
                .all(|(a, e)| a == e || *e == "0" || *e == "0\n")
    );
}

#[cfg(unix)]
#[test]
fn test_normal_format() {
    let args = ["-c", NORMAL_FORMAT_STR, "/bin"];
    let ts = TestScenario::new(util_name!());
    let expected_stdout = unwrap_or_return!(gvnix_test::util::expected_result(&ts, &args));
    ts.ucmd()
        .args(&args)
        .succeeds()
        .stdout_only(expected_stdout.stdout_str());
}

#[cfg(unix)]
#[test]
fn test_symlinks() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    let mut tested: bool = false;
    // arbitrarily chosen symlinks with hope that the CI environment provides at least one of them
    for file in [
        "/bin/sh",
        "/data/data/com.termux/files/usr/bin/sh",
        "/bin/sudoedit",
        "/usr/bin/ex",
        "/etc/localtime",
        "/etc/aliases",
    ] {
        if at.file_exists(file) && at.is_symlink(file) {
            tested = true;
            let args = ["-c", NORMAL_FORMAT_STR, file];
            let expected_stdout = unwrap_or_return!(gvnix_test::util::expected_result(&ts, &args));
            ts.ucmd()
                .args(&args)
                .succeeds()
                .stdout_only(expected_stdout.stdout_str());
            // -L, --dereference    follow links
            let args = ["-L", "-c", NORMAL_FORMAT_STR, file];
            let expected_stdout = unwrap_or_return!(gvnix_test::util::expected_result(&ts, &args));
            ts.ucmd()
                .args(&args)
                .succeeds()
                .stdout_only(expected_stdout.stdout_str());
        }
    }
    assert!(tested, "No symlink found to test in this environment");
}

#[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
#[test]
fn test_char() {
    let fmt = [
        #[cfg(any(target_os = "linux", target_os = "android"))]
        DEV_FORMAT_STR,
        #[cfg(target_vendor = "apple")]
        "%a %A %b %B %d %D %f %F %g %G %h %i %m %n %o %s (/%T) %u %U %W %X %y %Y %z %Z",
    ][0];
    let file = [
        #[cfg(target_os = "linux")]
        "/dev/pts/ptmx",
        #[cfg(any(target_vendor = "apple", target_os = "android"))]
        "/dev/ptmx",
    ][0];
    let args = ["-c", fmt, file];
    let ts = TestScenario::new(util_name!());
    let expected_stdout = unwrap_or_return!(gvnix_test::util::expected_result(&ts, &args));
    eprintln!("{}", expected_stdout.stdout_str());
    // gvnix: upstream's comparison, every field of that device including `%o` — the file's
    // `st_blksize`, which is 1024 on /dev/pts/ptmx where its file system's block size
    // (`stat -f -c %S /dev/pts`) is 4096. It needs `FileMeta::blksize`, answered by
    // CONTRACT_REQUEST.md §1 (api-0.65); the whole format is now one comparison.
    ts.ucmd()
        .args(&args)
        .succeeds()
        .stdout_is(expected_stdout.stdout_str());
}

#[cfg(target_os = "linux")]
#[test]
fn test_printf_atime_ctime_mtime_precision() {
    let args = ["-c", "%.0Y %.1Y %.2X %.2Y %.2Z", "/dev/pts/ptmx"];
    let ts = TestScenario::new(util_name!());
    let expected_stdout = unwrap_or_return!(gvnix_test::util::expected_result(&ts, &args));
    eprintln!("{}", expected_stdout.stdout_str());
    ts.ucmd()
        .args(&args)
        .succeeds()
        .stdout_only(expected_stdout.stdout_str());
}

#[test]
fn test_timestamp_format() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    // gvnix: upstream creates the file with its own `touch` applet; `touch -d` with
    // nanoseconds is not something the port can depend on, so `File::set_times` (std) does
    // what the test needs: one file with a known, sub-second modification time.
    at.touch("k");
    {
        let f = File::options()
            .write(true)
            .open(at.plus("k"))
            .expect("open k");
        let t = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::new(67_413, 23_456_789);
        let times = std::fs::FileTimes::new().set_modified(t);
        f.set_times(times).expect("set_times");
    }

    let test_cases = vec![
        // Basic timestamp formats
        ("%Y", "67413"),
        ("%.Y", "67413.023456789"),
        ("%.1Y", "67413.0"),
        ("%.3Y", "67413.023"),
        ("%.6Y", "67413.023456"),
        ("%.9Y", "67413.023456789"),
        // Width and padding tests
        ("%13.6Y", " 67413.023456"),
        ("%013.6Y", "067413.023456"),
        ("%-13.6Y", "67413.023456 "),
        // Longer width/precision combinations
        ("%18.10Y", "  67413.0234567890"),
        ("%I18.10Y", "  67413.0234567890"),
        ("%018.10Y", "0067413.0234567890"),
        ("%-18.10Y", "67413.0234567890  "),
    ];

    for (format_str, expected) in test_cases {
        let result = ts
            .ucmd()
            .args(&["-c", format_str, "k"])
            .succeeds()
            .stdout_move_str();

        assert_eq!(
            result,
            format!("{expected}\n"),
            "Format '{format_str}' failed.\nExpected: '{expected}'\nGot: '{result}'",
        );
    }
}

#[test]
fn test_timestamp_format_preserves_nanoseconds() {
    let ts = TestScenario::new(util_name!());
    let path = ts.fixtures.plus("timestamp");
    let file = File::create(&path).unwrap();

    let timestamp = std::time::UNIX_EPOCH + std::time::Duration::new(1_755_300_000, 123_456_789);
    file.set_times(
        std::fs::FileTimes::new()
            .set_accessed(timestamp)
            .set_modified(timestamp),
    )
    .unwrap();

    let metadata = metadata(&path).unwrap();
    let expected = format!(
        "1755300000.123456789 1755300000.123456789 {}.{:09}\n",
        metadata.ctime(),
        metadata.ctime_nsec()
    );

    ts.ucmd()
        .args(&["-c", "%.9X %.9Y %.9Z", "timestamp"])
        .succeeds()
        .stdout_is(expected);
}

#[test]
fn test_timestamp_format_before_epoch() {
    let ts = TestScenario::new(util_name!());
    let path = ts.fixtures.plus("timestamp");
    let file = File::create(&path).unwrap();

    let timestamp = std::time::UNIX_EPOCH - std::time::Duration::new(0, 876_543_211);
    file.set_times(
        std::fs::FileTimes::new()
            .set_accessed(timestamp)
            .set_modified(timestamp),
    )
    .unwrap();

    // gvnix: upstream expects `-0.9 -0.877` here; the pinned GNU truncates the fraction
    // toward zero and prints `-0.8 -0.876` (`cargo xtask gnu-run stat -- -c '%.1X %.3X' n`
    // on a file with this timestamp — see UPSTREAM.md "Upstream bugs found"), so the port
    // asserts GNU.
    ts.ucmd()
        .args(&["-c", "%.1X %.3X %.9X %.1Y %.3Y %.9Y", "timestamp"])
        .succeeds()
        .stdout_is("-0.8 -0.876 -0.876543211 -0.8 -0.876 -0.876543211\n");
}

#[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
#[test]
fn test_date() {
    // Just test the date for the time 0.3 change
    let args = [
        "-c",
        #[cfg(any(target_os = "linux", target_os = "android"))]
        "%z",
        #[cfg(target_os = "linux")]
        "/bin/sh",
        #[cfg(target_vendor = "apple")]
        "%z",
        #[cfg(any(target_vendor = "apple", target_os = "android"))]
        "/bin/sh",
    ];
    let ts = TestScenario::new(util_name!());
    let expected_stdout = unwrap_or_return!(gvnix_test::util::expected_result(&ts, &args));
    ts.ucmd()
        .args(&args)
        .succeeds()
        .stdout_only(expected_stdout.stdout_str());
    // Just test the date for the time 0.3 change
    let args = [
        "-c",
        #[cfg(any(target_os = "linux", target_os = "android"))]
        "%z",
        #[cfg(target_os = "linux")]
        "/dev/ptmx",
        #[cfg(target_vendor = "apple")]
        "%z",
        #[cfg(any(target_vendor = "apple", target_os = "android"))]
        "/dev/ptmx",
    ];
    let ts = TestScenario::new(util_name!());
    let expected_stdout = unwrap_or_return!(gvnix_test::util::expected_result(&ts, &args));
    ts.ucmd()
        .args(&args)
        .succeeds()
        .stdout_only(expected_stdout.stdout_str());
}

#[cfg(unix)]
#[test]
fn test_multi_files() {
    let args = [
        "-c",
        NORMAL_FORMAT_STR,
        "/dev",
        "/usr/lib",
        #[cfg(target_os = "linux")]
        "/etc/fstab",
        "/var",
    ];
    let ts = TestScenario::new(util_name!());
    let expected_stdout = unwrap_or_return!(gvnix_test::util::expected_result(&ts, &args));
    ts.ucmd()
        .args(&args)
        .succeeds()
        .stdout_only(expected_stdout.stdout_str());
}

#[cfg(unix)]
#[test]
fn test_printf() {
    let args = [
        "--printf=123%-# 15q\\r\\\"\\\\\\a\\b\\x1B\\f\\x0B%+020.23m\\x12\\167\\132\\112\\n",
        "/",
    ];
    let ts = TestScenario::new(util_name!());
    let expected_stdout = unwrap_or_return!(gvnix_test::util::expected_result(&ts, &args));
    ts.ucmd()
        .args(&args)
        .succeeds()
        .stdout_only(expected_stdout.stdout_str());
}

#[test]
#[cfg(unix)]
fn test_pipe_fifo() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkfifo("FIFO");
    ucmd.arg("FIFO")
        .succeeds()
        .no_stderr()
        .stdout_contains("fifo")
        .stdout_contains("File: FIFO");
}

#[test]
#[cfg(unix)]
fn test_stdin_pipe_fifo1() {
    // $ echo | stat -
    // File: -
    // Size: 0               Blocks: 0          IO Block: 4096   fifo
    let ts = TestScenario::new(util_name!());
    // gvnix: `new_ucmd!().set_stdin(...)` — the port needs the scenario's builder to set
    // stdin before the arguments, as upstream's macro does.
    let mut ucmd = ts.ucmd();
    ucmd.arg("-").set_stdin(std::process::Stdio::piped());
    ucmd.succeeds()
        .no_stderr()
        .stdout_contains("fifo")
        .stdout_contains("File: -");
    let mut ucmd = ts.ucmd();
    ucmd.args(&["-L", "-"])
        .set_stdin(std::process::Stdio::piped());
    ucmd.succeeds()
        .no_stderr()
        .stdout_contains("fifo")
        .stdout_contains("File: -");
}

#[test]
#[cfg(unix)]
fn test_stdin_pipe_fifo2() {
    // $ stat -   with /dev/null on stdin
    let ts = TestScenario::new(util_name!());
    let mut ucmd = ts.ucmd();
    ucmd.arg("-").set_stdin(std::process::Stdio::null());
    ucmd.succeeds()
        .no_stderr()
        .stdout_contains("character special file")
        .stdout_contains("File: -");
}

#[test]
#[cfg(unix)]
fn test_stdin_with_fs_option() {
    // $ stat -f -
    new_ucmd!()
        .arg("-f")
        .arg("-")
        .set_stdin(std::process::Stdio::null())
        .fails_with_code(1)
        .stderr_contains("using '-' to denote standard input does not work in file system mode");
}

#[test]
#[cfg(unix)]
fn test_stdin_redirect() {
    // $ touch f && stat - < f
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("f");
    let mut ucmd = ts.ucmd();
    ucmd.arg("-").set_stdin(File::open(at.plus("f")).unwrap());
    ucmd.succeeds()
        .no_stderr()
        .stdout_contains("regular empty file")
        .stdout_contains("File: -");
}

#[test]
fn test_without_argument() {
    // gvnix: upstream accepts clap's "the following required arguments were not provided";
    // GNU says `missing operand` (stat.c:1953-1956) and so do we — the golden case
    // `stat-err-no-operand` pins the message and the exit code.
    new_ucmd!()
        .fails_with_code(1)
        .stderr_contains("missing operand");
}

#[test]
fn test_quoting_style_locale() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("'");
    ts.ucmd()
        .env("LC_ALL", "C") // upstream's default locale (gvnix-test: C.UTF-8, api-0.71)
        .env("QUOTING_STYLE", "locale")
        .args(&["-c", "%N", "'"])
        .succeeds()
        .stdout_only("'\\''\n");

    ts.ucmd()
        .env("LC_ALL", "C") // upstream's default locale (gvnix-test: C.UTF-8, api-0.71)
        .args(&["-c", "%N", "'"])
        .succeeds()
        .stdout_only("\"'\"\n");

    // testing file having "
    at.touch("\"");
    ts.ucmd()
        .env("LC_ALL", "C") // upstream's default locale (gvnix-test: C.UTF-8, api-0.71)
        .args(&["-c", "%N", "\""])
        .succeeds()
        .stdout_only("'\"'\n");
}

#[test]
fn test_quoting_newline_in_filename() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    // example from issue #9925
    at.touch("test\nnewline");
    ts.ucmd()
        .args(&["-c", r#"{"name":"%N"}"#, "test\nnewline"])
        .succeeds()
        .stdout_only("{\"name\":\"'test'$'\\n''newline'\"}\n");

    // with stat, contiguous escape characters are clumped into one escape sequence
    at.touch("contiguous\n\nescape_characters");
    ts.ucmd()
        .args(&["-c", "%N", "contiguous\n\nescape_characters"])
        .succeeds()
        .stdout_only("'contiguous'$'\\n\\n''escape_characters'\n");

    at.touch("multiple\nescape\ncharacters");
    ts.ucmd()
        .args(&["-c", "%N", "multiple\nescape\ncharacters"])
        .succeeds()
        .stdout_only("'multiple'$'\\n''escape'$'\\n''characters'\n");

    // testing other escape characters
    at.touch("\t \n \r \x01");
    ts.ucmd()
        .args(&["-c", "%N", "\t \n \r \x01"])
        .succeeds()
        .stdout_only("''$'\\t'' '$'\\n'' '$'\\r'' '$'\\001'\n");
}

#[test]
fn test_quoting_style_invalid_env() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("baguette");
    at.touch("Croissant");
    at.touch("Escargot");

    let needle = "ignoring invalid value of environment variable QUOTING_STYLE";

    // A bogus value triggers exactly one warning across multiple files and the
    // output falls back to the default (shell-escape) style.
    let res = ts
        .ucmd()
        .env("LC_ALL", "C") // upstream's default locale (gvnix-test: C.UTF-8, api-0.71)
        .env("QUOTING_STYLE", "fromage")
        .args(&["-c", "nom=[%N]", "baguette", "Croissant", "Escargot"])
        .succeeds();
    res.stdout_is("nom=['baguette']\nnom=['Croissant']\nnom=['Escargot']\n");
    assert_eq!(res.stderr_str().matches(needle).count(), 1);

    // An empty value is also invalid and must be reported with empty quotes.
    ts.ucmd()
        .env("LC_ALL", "C") // upstream's default locale (gvnix-test: C.UTF-8, api-0.71)
        .env("QUOTING_STYLE", "")
        .args(&["-c", "%N", "baguette"])
        .succeeds()
        .stdout_is("'baguette'\n")
        .stderr_is("stat: ignoring invalid value of environment variable QUOTING_STYLE: ''\n");

    // %%%N: a literal '%' followed by the quoted name, fallback style applies.
    ts.ucmd()
        .env("LC_ALL", "C") // upstream's default locale (gvnix-test: C.UTF-8, api-0.71)
        .env("QUOTING_STYLE", "soufflé")
        .args(&["-c", "%%%N", "baguette"])
        .succeeds()
        .stdout_is("%'baguette'\n")
        .stderr_is(
            "stat: ignoring invalid value of environment variable QUOTING_STYLE: 'soufflé'\n",
        );

    // When the format never consults %N, QUOTING_STYLE must not be parsed at all.
    ts.ucmd()
        .env("LC_ALL", "C") // upstream's default locale (gvnix-test: C.UTF-8, api-0.71)
        .env("QUOTING_STYLE", "crème-brûlée")
        .args(&["-c", "taille=%s genre:%F brut=%n", "baguette"])
        .succeeds()
        .no_stderr();
}

#[test]
fn test_printf_octal_1() {
    let ts = TestScenario::new(util_name!());
    let expected_stdout = vec![0x0A, 0xFF]; // Newline + byte 255
    ts.ucmd()
        .args(&["--printf=\\012\\377", "."])
        .succeeds()
        .stdout_is_bytes(expected_stdout);
}

#[test]
fn test_printf_octal_2() {
    let ts = TestScenario::new(util_name!());
    let expected_stdout = vec![b'.', 0x0A, b'a', 0xFF, b'b'];
    ts.ucmd()
        .args(&["--printf=.\\012a\\377b", "."])
        .succeeds()
        .stdout_is_bytes(expected_stdout);
}

#[test]
fn test_printf_octal_out_of_range() {
    // Octal escapes whose value exceeds 255 wrap around, as they do in GNU stat.
    let ts = TestScenario::new(util_name!());
    let expected_stdout = vec![0x00, 0xFF]; // \400 -> 256 & 0xFF, \777 -> 511 & 0xFF
    ts.ucmd()
        .args(&["--printf=\\400\\777", "."])
        .succeeds()
        .stdout_is_bytes(expected_stdout);
}

#[test]
fn test_printf_incomplete_hex() {
    let ts = TestScenario::new(util_name!());
    // gvnix: upstream warns "incomplete hex escape"; GNU's `print_esc_char` says
    // `warning: unrecognized escape '\x'` and prints the `x` itself (stat.c:1216-1241),
    // measured with `cargo xtask gnu-run stat -- --printf '\x' f`.
    ts.ucmd()
        .args(&["--printf=\\x", "."])
        .succeeds()
        .stdout_is_bytes(b"x")
        .stderr_contains("warning: unrecognized escape '\\x'");
}

#[test]
fn test_printf_bel_etc() {
    let ts = TestScenario::new(util_name!());
    let expected_stdout = vec![0x07, 0x08, 0x0C, 0x0A, 0x0D, 0x09]; // BEL, BS, FF, LF, CR, TAB
    ts.ucmd()
        .args(&["--printf=\\a\\b\\f\\n\\r\\t", "."])
        .succeeds()
        .stdout_is_bytes(expected_stdout);
}

#[test]
fn test_printf_invalid_directive() {
    let ts = TestScenario::new(util_name!());

    // gvnix: GNU quotes the directive with `quote ()` — ‘…’ in a UTF-8 locale
    // (`cargo xtask gnu-run stat -- --printf=%9 f`), which is what the port asserts.
    ts.ucmd()
        .args(&["--printf=%9", "."])
        .fails_with_code(1)
        .stderr_contains("\u{2018}%9\u{2019}: invalid directive");

    ts.ucmd()
        .args(&["--printf=%9%", "."])
        .fails_with_code(1)
        .stderr_contains("\u{2018}%9%\u{2019}: invalid directive");
}

#[test]
fn test_invalid_directive_after_multibyte_char() {
    let ts = TestScenario::new(util_name!());
    // The text before the directive is printed, as GNU does. What is checked
    // here is the directive named: a multibyte char must not shift its offset.
    for (fmt, before, directive) in [("€%-", "€", "%-"), ("ä%0", "ä", "%0"), ("€%.", "€", "%.")]
    {
        ts.ucmd()
            .args(&["-c", fmt, "."])
            .fails_with_code(1)
            .stdout_is(before)
            .stderr_is(format!(
                "stat: \u{2018}{directive}\u{2019}: invalid directive\n"
            ));
        // gvnix: GNU's message quotes the directive with `quote ()` (‘…’), which upstream
        // writes as '…'.
    }
}

#[test]
fn test_precision_splits_multibyte_char_in_value() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("é");
    ts.ucmd()
        .args(&["-c", "%.1n", "é"])
        .succeeds()
        .stdout_only_bytes([0xc3, b'\n']);
}

#[cfg(unix)]
#[test]
fn test_mount_point_basic() {
    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().args(&["-c", "%m", "/"]).succeeds();
    let output = result.stdout_str().trim();
    assert!(!output.is_empty(), "Mount point should not be empty");
    assert_eq!(output, "/");
}

#[cfg(unix)]
#[test]
fn test_mount_point_width_and_alignment() {
    let ts = TestScenario::new(util_name!());

    // Right-aligned, width 15
    let result = ts.ucmd().args(&["-c", "%15m", "/"]).succeeds();
    let output = result.stdout_str();
    assert!(
        output.trim().len() <= 15 && output.len() >= 15,
        "Output should be padded to width 15"
    );

    // Left-aligned, width 15
    let result = ts.ucmd().args(&["-c", "%-15m", "/"]).succeeds();
    let output = result.stdout_str();

    assert!(
        output.trim().len() <= 15 && output.len() >= 15,
        "Output should be padded to width 15 (left-aligned)"
    );
}

#[cfg(unix)]
#[test]
fn test_mount_point_combined_with_other_specifiers() {
    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().args(&["-c", "%m %n %s", "/bin/sh"]).succeeds();
    let output = result.stdout_str();
    let parts: Vec<&str> = output.split_whitespace().collect();
    assert!(
        parts.len() >= 3,
        "Should print mount point, file name, and size"
    );
}

#[cfg(unix)]
#[test]
fn test_percent_escaping() {
    let ts = TestScenario::new(util_name!());
    let result = ts
        .ucmd()
        .args(&["--printf", "%%%m%%m%m%%%", "/bin/sh"])
        .succeeds();
    assert_eq!(result.stdout_str(), "%/%m/%%");
}

#[cfg(unix)]
#[test]
fn test_correct_metadata() {
    let ts = TestScenario::new(util_name!());

    let parse = |(i, str): (usize, &str)| {
        // Some outputs (%[fDRtT]) are in hex; they're redundant, but we might
        // as well also test case conversion.
        let radix = if matches!(i, 2 | 10 | 14..) { 16 } else { 10 };
        i128::from_str_radix(str, radix)
    };
    for device in ["/", "/dev/null"] {
        let metadata = metadata(device).unwrap();
        // We avoid time vals because of fs race conditions, especially with
        // access time and status time (this previously killed an otherwise
        // perfect 11-hour-long CI run...). The large number of as-casts is
        // due to inconsistencies on some platforms (read: BSDs), and we use
        // i128 as a lowest-common denominator.
        let test_str = "%u %g %f %b %s %h %i %d %Hd %Ld %D %r %Hr %Lr %R %t %T";
        let expected = [
            i128::from(metadata.uid()),
            i128::from(metadata.gid()),
            i128::from(metadata.mode()),
            i128::from(metadata.blocks()),
            i128::from(metadata.size()),
            i128::from(metadata.nlink()),
            i128::from(metadata.ino()),
            i128::from(metadata.dev()),
            i128::from(major(metadata.dev())),
            i128::from(minor(metadata.dev())),
            i128::from(metadata.dev()),
            i128::from(metadata.rdev()),
            i128::from(major(metadata.rdev())),
            i128::from(minor(metadata.rdev())),
            i128::from(metadata.rdev()),
            i128::from(major(metadata.rdev())),
            i128::from(minor(metadata.rdev())),
        ];
        let result = ts.ucmd().args(&["--printf", test_str, device]).succeeds();
        let output = result
            .stdout_str()
            .split(' ')
            .enumerate()
            .map(parse)
            .collect::<Result<Vec<i128>, _>>()
            .unwrap();
        assert_eq!(output, expected);
    }
}

/// glibc's `gnu_dev_major`/`gnu_dev_minor`, which the C `major()`/`minor()` macros are
/// (the uutils test imports them from uucore, a dependency this applet may not take).
fn major(dev: u64) -> u32 {
    ((dev >> 32) & 0xffff_f000 | (dev >> 8) & 0x0fff) as u32
}

fn minor(dev: u64) -> u32 {
    ((dev >> 12) & 0xffff_ff00 | dev & 0xff) as u32
}

#[test]
fn test_no_such_directory_message() {
    let ts = TestScenario::new(util_name!());
    ts.ucmd()
        .arg("a")
        .fails_with_code(1)
        .stderr_is("stat: cannot statx 'a': No such file or directory\n");
}

#[test]
fn test_plain_message_when_stderr_is_a_pipe() {
    // upstream keeps this one in a `diagnostics` module gated on its
    // `feat_diagnostics` feature; the assertion itself is the plain GNU message, which is
    // what a terminal-less stderr always gets.
    new_ucmd!()
        .args(&["-c", "%d%.3", "/dev/null"])
        .fails_with_code(1)
        .stderr_is("stat: \u{2018}%.3\u{2019}: invalid directive\n");
}
