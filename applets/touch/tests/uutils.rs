// upstream: tests/by-util/test_touch.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), same names. Run with
//! `cargo xtask uutils-tests touch`.
//!
// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore (formats) cymdhm cymdhms datetime filestat mdhm mdhms mktime preopen
// strtime tzdb ymdhm ymdhms filestat path_filestat pathfilestat utimensat lstat fstatat
// spell-checker:ignore (words) fakeroot filestat nowin preopen strtime

// gvnix: the reference's `unreadable_clause_chains` allow is not known to the pinned clippy
#![allow(clippy::too_many_lines)]

use gvnix_applet_api::prelude::time;
use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;
use gvnix_test::util::{TestScenario, run_ucmd_as_root};
use gvnix_test::util_name;
use std::fs::{File, remove_file};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// `filetime::FileTime` carries the two fields of a file's timestamp: seconds since the
/// Unix epoch and a nanosecond part (04 §1: `filetime` is not a dependency of this applet —
/// the spec card's §11 entry is replaced by `AuthFs::set_times`), so the same two fields
/// are a local type with the constructor and accessors the tests use. `Copy`, as
/// upstream's `FileTime` is (two integers).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct FileTime(i64, u32);

impl FileTime {
    pub fn from_unix_time(secs: i64, nanos: u32) -> FileTime {
        FileTime(secs, nanos)
    }

    pub fn from_last_access_time(m: &std::fs::Metadata) -> FileTime {
        FileTime(m.atime(), m.atime_nsec() as u32)
    }

    pub fn from_last_modification_time(m: &std::fs::Metadata) -> FileTime {
        FileTime(m.mtime(), m.mtime_nsec() as u32)
    }

    pub fn unix_seconds(&self) -> i64 {
        self.0
    }
}

fn get_file_times(at: &gvnix_test::util::AtPath, path: &str) -> (FileTime, FileTime) {
    let m = at.metadata(path);
    (
        FileTime::from_last_access_time(&m),
        FileTime::from_last_modification_time(&m),
    )
}

fn get_symlink_times(at: &gvnix_test::util::AtPath, path: &str) -> (FileTime, FileTime) {
    let m = at.symlink_metadata(path);
    (
        FileTime::from_last_access_time(&m),
        FileTime::from_last_modification_time(&m),
    )
}

/// `filetime::set_file_times` through `std::fs::File::set_times` (`std::io::Times`), which
/// is `futimens` of the open file — the same call the reference makes (`touch.c:157`).
fn set_file_times(at: &gvnix_test::util::AtPath, path: &str, atime: FileTime, mtime: FileTime) {
    let f = File::options()
        .write(true)
        .open(at.plus_as_string(path))
        .unwrap();
    let times = std::fs::FileTimes::new()
        .set_accessed(instant(&atime))
        .set_modified(instant(&mtime));
    f.set_times(times).unwrap();
}

fn instant(t: &FileTime) -> SystemTime {
    // gvnix: the reference's `FileTime::to_system_time` step, with its pre-epoch
    // branch — `Duration::from_secs` takes no negative, and none of this file's pins
    // is, but the tests' 1969 stamps compare through it
    let ns = t.0.saturating_mul(1_000_000_000) + i64::from(t.1);
    if ns >= 0 {
        SystemTime::UNIX_EPOCH + Duration::from_nanos(ns as u64)
    } else {
        SystemTime::UNIX_EPOCH - Duration::from_nanos(ns.unsigned_abs())
    }
}

/// `jiff::fmt::strtime::parse` + `FileTime::from_unix_time` (`jiff` is not a dependency
/// either): the seconds and nanoseconds of a timestamp written in `format`, read as UTC —
/// which is what the harness pins (`gvnix-test`'s default `TZ=UTC`). Only the shapes this
/// file spells are read: `%`-tokens of a fixed digit width, punctuation skipped. The day
/// number is the same civil-days algorithm the core's date parser uses
/// (`crates/gvnix-applet-api/src/gnu/calendar.rs`).
fn str_to_filetime(format: &str, s: &str) -> FileTime {
    // The numeric tokens this file spells, with the digit width of each.
    let widths: &[(char, u8)] = &[('Y', 4), ('m', 2), ('d', 2), ('H', 2), ('M', 2), ('S', 2)];
    // The token widths, in format order; the other characters are punctuation.
    let mut tokens = vec![];
    let fb = format.as_bytes();
    let mut i = 0;
    while i < fb.len() {
        if fb[i] == b'%' {
            let w = widths
                .iter()
                .find(|(k, _)| *k as u8 == fb[i + 1])
                .map(|(_, w)| *w)
                .expect("str_to_filetime: an unsupported % token");
            tokens.push(w);
            i += 2;
        } else {
            i += 1;
        }
    }
    // The string's digits, in order, are the fields; its non-digits are the punctuation
    // between them (the `01011234` spellings have none), so the fields are read by
    // width, in the order the format spells.
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    let want: usize = tokens.iter().copied().map(usize::from).sum();
    assert_eq!(
        digits.len(),
        want,
        "{format} / {s}: the digit count does not line up"
    );
    let mut vals = vec![];
    let mut off = 0;
    for w in &tokens {
        vals.push(digits[off..off + *w as usize].parse().expect("a field"));
        off += *w as usize;
    }
    // A two-digit year field takes the rule the ported `-t` tests spell (20xx): none of
    // this file's formats uses one, but the parser would be wrong to drop the shape.
    let y0 = vals[0];
    let y = if tokens[0] == 4 { y0 } else { 2000 + y0 };
    let (mo, d, h, mi, sec) = if vals.len() == 5 {
        (vals[1], vals[2], vals[3], vals[4], 0)
    } else {
        (vals[1], vals[2], vals[3], vals[4], vals[5])
    };
    // The civil-days count since 1970-01-01, the algorithm the core's date parser uses
    // (`crates/gvnix-applet-api/src/gnu/calendar.rs`'s `days_from_civil`).
    let days = |y: i64, m: i64, d: i64| -> i64 {
        let yy = if m <= 2 { y - 1 } else { y };
        let era = (if yy >= 0 { yy } else { yy - 399 }) / 400;
        let yoe = yy - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        yoe * 365 + yoe / 4 - yoe / 100 + doy + era * 146097 - 719468
    };
    FileTime::from_unix_time(days(y, mo, d) * 86_400 + h * 3_600 + mi * 60 + sec, 0)
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_touch_default() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_default_file";

    ucmd.arg(file).succeeds().no_stderr();

    assert!(at.file_exists(file));
}

#[test]
fn test_touch_no_create_file_absent() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_no_create_file_absent";

    ucmd.arg("-c").arg(file).succeeds().no_stderr();

    assert!(!at.file_exists(file));
}

#[test]
fn test_touch_no_create_file_exists() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_no_create_file_exists";

    at.touch(file);
    assert!(at.file_exists(file));

    ucmd.arg("-c").arg(file).succeeds().no_stderr();

    assert!(at.file_exists(file));
}

#[test]
fn test_touch_set_mdhm_time() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_mdhm_time";

    ucmd.args(&["-t", "01011234", file]).succeeds().no_stderr();

    assert!(at.file_exists(file));

    let start_of_year = str_to_filetime(
        "%Y%m%d%H%M",
        &format!("{y}01010000", y = time::OffsetDateTime::now_utc().year()),
    );
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(
        atime.unix_seconds() - start_of_year.unix_seconds(),
        45240i64
    );
    assert_eq!(
        mtime.unix_seconds() - start_of_year.unix_seconds(),
        45240i64
    );
}

#[test]
fn test_touch_set_mdhms_time() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_mdhms_time";

    ucmd.args(&["-t", "01011234.56", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let start_of_year = str_to_filetime(
        "%Y%m%d%H%M.%S",
        &format!("{y}01010000.00", y = time::OffsetDateTime::now_utc().year()),
    );
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(
        atime.unix_seconds() - start_of_year.unix_seconds(),
        45296i64
    );
    assert_eq!(
        mtime.unix_seconds() - start_of_year.unix_seconds(),
        45296i64
    );
}

#[test]
#[cfg(target_pointer_width = "64")]
fn test_touch_2_digit_years_68() {
    // 68 and before are 20xx (spec card §7 pitfall 2).
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_two_digit_68_time";

    ucmd.args(&["-t", "6801010000", file])
        .succeeds()
        .no_output();

    assert!(at.file_exists(file));

    //  January 1, 2068, 00:00:00
    let expected = FileTime::from_unix_time(3_092_601_600, 0);
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(atime, expected);
    assert_eq!(mtime, expected);
}

#[test]
fn test_touch_2_digit_years_2038() {
    // Same as test_touch_2_digit_years_68 but for 32 bits systems
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_two_digit_68_time";

    ucmd.args(&["-t", "3801010000", file])
        .succeeds()
        .no_output();

    assert!(at.file_exists(file));

    // January 1, 2038, 00:00:00
    let expected = FileTime::from_unix_time(2_145_916_800, 0);
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(atime, expected);
    assert_eq!(mtime, expected);
}

#[test]
fn test_touch_2_digit_years_69() {
    // 69 and after are 19xx
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_two_digit_69_time";

    ucmd.args(&["-t", "6901010000", file])
        .succeeds()
        .no_output();

    assert!(at.file_exists(file));
    // January 1, 1969, 00:00:00
    let expected = FileTime::from_unix_time(-31_536_000, 0);
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(atime, expected);
    assert_eq!(mtime, expected);
}

#[test]
fn test_touch_set_ymdhm_time() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_ymdhm_time";

    ucmd.args(&["-t", "1501011234", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let start_of_year = str_to_filetime("%Y%m%d%H%M", "201501010000");
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(
        atime.unix_seconds() - start_of_year.unix_seconds(),
        45240i64
    );
    assert_eq!(
        mtime.unix_seconds() - start_of_year.unix_seconds(),
        45240i64
    );
}

#[test]
fn test_touch_set_ymdhms_time() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_ymdhms_time";

    ucmd.args(&["-t", "1501011234.56", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let start_of_year = str_to_filetime("%Y%m%d%H%M.%S", "201501010000.00");
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(
        atime.unix_seconds() - start_of_year.unix_seconds(),
        45296i64
    );
    assert_eq!(
        mtime.unix_seconds() - start_of_year.unix_seconds(),
        45296i64
    );
}

#[test]
fn test_touch_set_cymdhm_time() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_cymdhm_time";

    ucmd.args(&["-t", "201501011234", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let start_of_year = str_to_filetime("%Y%m%d%H%M", "201501010000");
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(
        atime.unix_seconds() - start_of_year.unix_seconds(),
        45240i64
    );
    assert_eq!(
        mtime.unix_seconds() - start_of_year.unix_seconds(),
        45240i64
    );
}

#[test]
fn test_touch_set_cymdhms_time() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_cymdhms_time";

    ucmd.args(&["-t", "201501011234.56", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let start_of_year = str_to_filetime("%Y%m%d%H%M.%S", "201501010000.00");
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(
        atime.unix_seconds() - start_of_year.unix_seconds(),
        45296i64
    );
    assert_eq!(
        mtime.unix_seconds() - start_of_year.unix_seconds(),
        45296i64
    );
}

#[test]
fn test_touch_set_only_atime() {
    let atime_args = [
        "-a",
        "--time=access",
        "--time=atime",
        "--time=atim", // spell-checker:disable-line
        "--time=a",
        "--time=use",
    ];
    let file = "test_touch_set_only_atime";

    for atime_arg in atime_args {
        let (at, mut ucmd) = at_and_ucmd!();

        ucmd.args(&["-t", "201501011234", atime_arg, file])
            .succeeds()
            .no_stderr();

        assert!(at.file_exists(file));

        let start_of_year = str_to_filetime("%Y%m%d%H%M", "201501010000");
        let (atime, mtime) = get_file_times(&at, file);
        assert_ne!(atime, mtime);
        assert_eq!(
            atime.unix_seconds() - start_of_year.unix_seconds(),
            45240i64
        );
    }
}

#[test]
fn test_touch_set_only_mtime_failed() {
    let file = "test_touch_set_only_mtime";

    // gvnix: the reference says which half of the argument it refuses
    // (`touch.c:312-314`, no "Try" line, status 1); upstream only says "fails".
    new_ucmd!()
        .args(&["-t", "2015010112342", "-m", file])
        .fails_with_code(1)
        .stderr_only("touch: invalid date format ‘2015010112342’\n");
}

#[test]
fn test_touch_set_both_time_and_reference() {
    let (at, mut ucmd) = at_and_ucmd!();
    let ref_file = "test_touch_reference";
    let file = "test_touch_set_both_time_and_reference";

    let start_of_year = str_to_filetime("%Y%m%d%H%M", "201501010000");

    at.touch(ref_file);
    set_file_times(&at, ref_file, start_of_year, start_of_year);
    assert!(at.file_exists(ref_file));

    // gvnix: `-t` with `-r` is the reference's "two sources of time" (`touch.c:445-449`).
    ucmd.args(&["-t", "2015010112342", "-r", ref_file, file])
        .fails_with_code(1)
        .stderr_only("touch: invalid date format ‘2015010112342’\n");
}

#[test]
fn test_touch_set_both_time_and_date() {
    let file = "test_touch_set_both_time_and_date";

    // gvnix: the month-name spelling of the upstream date is out of the pilot subset
    // (spec card §3), and the bad `-t` is refused inside the option loop before the
    // conflict check (`OPTIONS_IN_ORDER`, api-0.80), so the message is the value's.
    new_ucmd!()
        .args(&[
            "-t",
            "2015010112342",
            "-d",
            "Thu Jan 01 12:34:00 2015",
            file,
        ])
        .fails_with_code(1)
        .stderr_only("touch: invalid date format ‘2015010112342’\n");
    // The conflict itself, with two in-pilot sources (golden `touch-err-two-sources-date`).
    new_ucmd!()
        .args(&["-t", "201501011234", "-d", "@0", file])
        .fails_with_code(1)
        .stderr_only(
            "touch: cannot specify times from more than one source\nTry 'touch --help' for more information.\n"
        );
}

#[test]
fn test_touch_set_both_date_and_reference() {
    // gvnix: the case runs the applet twice against the same tree; `UCommand` has no
    // `reset`, so the `TestScenario` is held and `ccmd` gives a fresh command for each
    // run, as in `test_touch_reference`.
    let scenario = TestScenario::new(util_name!());
    let at = &scenario.fixtures;
    let ref_file = "test_touch_reference";
    let file = "test_touch_set_both_date_and_reference";

    // gvnix: upstream spells this instant "Thu Jan 01 12:34:00 2015", a month-name date
    // the pilot refuses (spec card §3); the same instant in the ISO form the pilot parses.
    let start_of_year = str_to_filetime("%Y%m%d%H%M", "201501011234");

    at.touch(ref_file);
    set_file_times(at, ref_file, start_of_year, start_of_year);
    assert!(at.file_exists(ref_file));

    scenario
        .ccmd("touch")
        .args(&["-d", "2015-01-01 12:34:00", "-r", ref_file, file])
        .succeeds()
        .no_stderr();
    let (atime, mtime) = get_file_times(at, file);
    assert_eq!(atime, start_of_year);
    assert_eq!(mtime, start_of_year);

    // The month-name spelling is refused as out of scope, with the core's wording.
    scenario
        .ccmd("touch")
        .args(&["-d", "Thu Jan 01 12:34:00 2015", "-r", ref_file, file])
        .fails_with_code(1)
        .stderr_only(
            "touch: option '-d Thu Jan 01 12:34:00 2015' is not supported by gvnix yet\nTry 'touch --help' for more information.\n"
        );
}

#[test]
fn test_touch_set_both_offset_date_and_reference() {
    let (at, mut ucmd) = at_and_ucmd!();
    let ref_file = "test_touch_reference";
    let file = "test_touch_set_both_date_and_reference";

    let start_of_year = str_to_filetime("%Y%m%d%H%M", "201501011234");
    let five_days_later = str_to_filetime("%Y%m%d%H%M", "201501061234");

    at.touch(ref_file);
    set_file_times(&at, ref_file, start_of_year, start_of_year);
    assert!(at.file_exists(ref_file));

    ucmd.args(&["-d", "+5 days", "-r", ref_file, file])
        .succeeds()
        .no_stderr();
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, five_days_later);
    assert_eq!(mtime, five_days_later);
}

#[test]
fn test_touch_set_only_mtime() {
    let mtime_args = ["-m", "--time=modify", "--time=mtime", "--time=m"];
    let file = "test_touch_set_only_mtime";

    for mtime_arg in mtime_args {
        let (at, mut ucmd) = at_and_ucmd!();

        ucmd.args(&["-t", "201501011234", mtime_arg, file])
            .succeeds()
            .no_stderr();

        assert!(at.file_exists(file));

        let start_of_year = str_to_filetime("%Y%m%d%H%M", "201501010000");
        let (atime, mtime) = get_file_times(&at, file);
        assert_ne!(atime, mtime);
        assert_eq!(
            mtime.unix_seconds() - start_of_year.unix_seconds(),
            45240i64
        );
    }
}

#[test]
fn test_touch_set_both() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_both";

    ucmd.args(&["-t", "201501011234", "-a", "-m", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let start_of_year = str_to_filetime("%Y%m%d%H%M", "201501010000");
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(
        atime.unix_seconds() - start_of_year.unix_seconds(),
        45240i64
    );
    assert_eq!(
        mtime.unix_seconds() - start_of_year.unix_seconds(),
        45240i64
    );
}

#[test]
fn test_touch_no_dereference() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file_a = "test_touch_no_dereference_a";
    let file_b = "test_touch_no_dereference_b";
    let start_of_year = str_to_filetime("%Y%m%d%H%M", "201501010000");
    let end_of_year = str_to_filetime("%Y%m%d%H%M", "201512312359");

    at.touch(file_a);
    set_file_times(&at, file_a, start_of_year, start_of_year);
    at.symlink_file(file_a, file_b);
    assert!(at.file_exists(file_a));
    assert!(at.is_symlink(file_b));

    ucmd.args(&["-t", "201512312359", "-h", file_b])
        .succeeds()
        .no_stderr();

    // gvnix: the link's own times are compared with the stamp, not with a pinned
    // starting pair: `set_symlink_file_times` needs `filetime`'s `lutimes`, which
    // is not a dependency here (04 §1); what the test asks — the link moved and the
    // target did not — is unchanged.
    let (atime, mtime) = get_symlink_times(&at, file_b);
    assert_eq!(atime, mtime);
    assert_eq!(atime, end_of_year);
    assert_eq!(mtime, end_of_year);

    let (atime, mtime) = get_file_times(&at, file_a);
    assert_eq!(atime, mtime);
    assert_eq!(atime, start_of_year);
    assert_eq!(mtime, start_of_year);
}

#[test]
fn test_touch_reference() {
    let scenario = TestScenario::new(util_name!());
    let (at, mut _ucmd) = (scenario.fixtures.clone(), scenario.ucmd());
    let file_a = "test_touch_reference_a";
    let file_b = "test_touch_reference_b";
    let start_of_year = str_to_filetime("%Y%m%d%H%M", "201501010000");

    at.touch(file_a);
    set_file_times(&at, file_a, start_of_year, start_of_year);
    assert!(at.file_exists(file_a));
    for opt in ["-r", "--reference"] {
        scenario
            .ccmd("touch")
            .args(&[opt, file_a, file_b])
            .succeeds()
            .no_stderr();

        assert!(at.file_exists(file_b));

        let (atime, mtime) = get_file_times(&at, file_b);
        assert_eq!(atime, mtime);
        assert_eq!(atime, start_of_year);
        assert_eq!(mtime, start_of_year);
        let _ = remove_file(file_b);
    }
    // gvnix: `--ref` is not GNU's spelling (`touch.c:82-92` lists only
    // `--reference`), so the upstream third row is not part of the option set.
}

#[test]
fn test_touch_reference_dangling() {
    let (at, mut ucmd) = at_and_ucmd!();
    let nonexistent_target = "nonexistent_target";
    let dangling_symlink = "test_touch_reference_dangling";

    symlink(at.plus(nonexistent_target), at.plus(dangling_symlink)).unwrap();

    // A dangling symlink with `--reference` and no `-h` is followed: the target is
    // not there, so the reference's stat fails and the run stops before creating
    // anything (`touch.c:445-452`).
    ucmd
        .args(&["--reference", dangling_symlink, "some_file"])
        .fails_with_code(1)
        .stderr_only(
            "touch: failed to get attributes of 'test_touch_reference_dangling': No such file or directory\n"
        );
    assert!(!at.file_exists("some_file"));
}

#[test]
fn test_touch_set_date() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_date";

    // gvnix: the same instant as upstream's month-name spelling, in the pilot subset.
    ucmd.args(&["-d", "2015-01-01 12:34:00", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let start_of_year = str_to_filetime("%Y%m%d%H%M", "201501011234");
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(atime, start_of_year);
    assert_eq!(mtime, start_of_year);
}

#[test]
fn test_touch_set_date2() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_date";

    ucmd.args(&["-d", "2000-01-23", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let start_of_year = str_to_filetime("%Y%m%d%H%M", "200001230000");
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(atime, start_of_year);
    assert_eq!(mtime, start_of_year);
}

#[test]
fn test_touch_set_date3() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_date";

    ucmd.args(&["-d", "@1623786360", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let expected = FileTime::from_unix_time(1_623_786_360, 0);
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(atime, expected);
    assert_eq!(mtime, expected);
}

#[test]
fn test_touch_set_date4() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_date";

    ucmd.args(&["-d", "1970-01-01 18:43:33", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let expected = FileTime::from_unix_time(67_413, 0);
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(atime, expected);
    assert_eq!(mtime, expected);
}

#[test]
fn test_touch_set_date5() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_date";

    ucmd.args(&["-d", "1970-01-01 18:43:33.023456789", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let expected = FileTime::from_unix_time(67_413, 23_456_789);
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(atime, expected);
    assert_eq!(mtime, expected);
}

#[test]
fn test_touch_set_date6() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_date";

    ucmd.args(&["-d", "2000-01-01 00:00", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let expected = FileTime::from_unix_time(946_684_800, 0);
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(atime, expected);
    assert_eq!(mtime, expected);
}

#[test]
fn test_touch_set_date7() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_date";

    ucmd.args(&["-d", "2004-01-16 12:00 +0000", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let expected = FileTime::from_unix_time(1_074_254_400, 0);
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(atime, expected);
    assert_eq!(mtime, expected);
}

#[test]
#[cfg_attr(
    true,
    ignore = "the core models fixed-offset zones only (04: zoneinfo names are F-later)"
)]
fn test_touch_set_date_without_leading_zeroes() {
    // gvnix: the upstream case asks for `2026-6-27` — a `M/D/Y`-style date without
    // leading zeroes, which the pilot's parser reports as `Unsupported` (spec card §3).
    // The leading-zero spelling with the same `TZ=UTC-8` is the fixed-offset path, which
    // the core does model, so that part is kept in `test_touch_zone_offset`.
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_date_without_leading_zeroes";

    ucmd.env("TZ", "UTC-8")
        .args(&["-d", "2026-6-27 13:12", file])
        .succeeds()
        .no_stderr();

    let expected = FileTime::from_unix_time(1_782_537_120, 0);
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, expected);
    assert_eq!(mtime, expected);
}

#[test]
fn test_touch_zone_offset() {
    // The fixed-offset half of the case above: POSIX's sign is inverted, so `TZ=UTC-8`
    // is a zone eight hours *east* of UTC (`crates/gvnix-applet-api/src/gnu/tz.rs:90-95`).
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_zone_offset";

    ucmd.env("TZ", "UTC-8")
        .args(&["-d", "2026-06-27 13:12", file])
        .succeeds()
        .no_stderr();

    let expected = FileTime::from_unix_time(1_782_537_120, 0);
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, expected);
    assert_eq!(mtime, expected);
}

#[test]
#[cfg(unix)]
fn test_touch_set_date_year_zero() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_year_zero";

    // gvnix: upstream added this as a regression for pre-epoch dates overflowing
    // 32-bit `tv_sec` (upstream #11804) and asserts the year-0 mtime its `jiff`-based
    // `-d` keeps. What the reference keeps is the *file system's* answer, not the
    // date's: measured, GNU 9.4 on ext4 stores the 32-bit inode limit (mtime
    // -2147483648 = 1901-12-13 20:45:52 UTC) while the same GNU on tmpfs stores the
    // true -62167219200 (NOTES.md, "dates the file system clamps"). The applet hands
    // the instant to the file system as seconds and nanoseconds, so it does the same in
    // both — measured here with this binary: -2147483648 on ext4, -62167219200 on
    // /dev/shm. The fixture lives on whatever file system the test runs on, so what is
    // pinned here is what no 32-bit overflow can break: the run succeeds, the file is
    // there, and both its times are far before the epoch. The two exact values are
    // pinned by `run::tests::a_date_the_file_system_clamps_is_written_as_the_clamp`.
    ucmd.args(&["-d", "0000-01-01", file])
        .succeeds()
        .no_stderr();
    assert!(at.file_exists(file));
    let (atime, mtime) = get_file_times(&at, file);
    // 1938 and before: the clamp of a 32-bit file system is -2147483648, and a 64-bit
    // one stores the year-0 value. Neither is anything near the epoch.
    assert!(mtime.unix_seconds() < -1_000_000_000, "mtime: {mtime:?}");
    assert_eq!(atime, mtime);
}

#[test]
fn test_touch_set_date_relative_smoke() {
    // From the GNU documentation:
    //
    // > The unit of time displacement may be selected by the string
    // > ‘year’ or ‘month’ for moving by whole years or months.  These
    // > are fuzzy units, as years and months are not all of equal
    // > duration.  More precise units are ‘fortnight’ which is worth
    // > 14 days, ‘week’ worth 7 days, ‘day’ worth 24 hours, ‘hour’ worth
    // > 60 minutes, ‘minute’ or ‘min’ worth 60 seconds, and ‘second’ or
    // > ‘sec’ worth one second.  An ‘s’ suffix on these units is
    // > accepted and ignored.
    //
    let times = [
        // "-1 year", "+1 year", "-1 years", "+1 years",
        // "-1 month", "+1 month", "-1 months", "+1 months",
        "-1 fortnight",
        "+1 fortnight",
        "-1 fortnights",
        "+1 fortnights",
        "fortnight",
        "fortnights",
        "-1 week",
        "+1 week",
        "-1 weeks",
        "+1 weeks",
        "week",
        "weeks",
        "-1 day",
        "+1 day",
        "-1 days",
        "+1 days",
        "day",
        "days",
        "-1 hour",
        "+1 hour",
        "-1 hours",
        "+1 hours",
        "hour",
        "hours",
        "-1 minute",
        "+1 minute",
        "-1 minutes",
        "+1 minutes",
        "minute",
        "minutes",
        "-1 min",
        "+1 min",
        "-1 mins",
        "+1 mins",
        "min",
        "mins",
        "-1 second",
        "+1 second",
        "-1 seconds",
        "+1 seconds",
        "second",
        "seconds",
        "-1 sec",
        "+1 sec",
        "-1 secs",
        "+1 secs",
        "sec",
        "secs",
    ];
    for time in times {
        let (at, mut ucmd) = at_and_ucmd!();
        at.touch("f");
        ucmd.args(&["-d", time, "f"]).succeeds().no_output();
    }

    // From the GNU documentation:
    //
    // > The string ‘tomorrow’ is worth one day in the future
    // > (equivalent to ‘day’), the string ‘yesterday’ is worth one day
    // > in the past (equivalent to ‘day ago’).
    //
    let times = [
        "yesterday",
        "tomorrow",
        "now",
        "2 seconds",
        "2 years 1 week",
        "2 days ago",
        "2 months 1 second",
        "a",
    ];
    for time in times {
        let (at, mut ucmd) = at_and_ucmd!();
        at.touch("f");
        ucmd.args(&["-d", time, "f"]).succeeds().no_output();
    }
}

#[test]
fn test_touch_set_date_wrong_format() {
    let file = "test_touch_set_date_wrong_format";

    // gvnix: upstream expects its own `Unable to parse date:` wording with the
    // ASCII single quote; the reference (and the port — golden `touch-bad-date`)
    // report the `invalid date format` line with the locale-quoted value, and the
    // value here is plain ASCII — measured: `touch -d 2005-43-21 f` → `touch:
    // invalid date format ‘2005-43-21’` (exit 1).
    new_ucmd!()
        .args(&["-d", "2005-43-21", file])
        .fails()
        .stderr_only("touch: invalid date format ‘2005-43-21’\n");
}

#[test]
fn test_touch_mtime_dst_succeeds() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_set_mtime_dst_succeeds";

    ucmd.args(&["-m", "-t", "202103140300", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let target_time = str_to_filetime("%Y%m%d%H%M", "202103140300");
    let (_, mtime) = get_file_times(&at, file);
    assert_eq!(target_time, mtime);
}

#[test]
#[cfg(unix)]
fn test_touch_system_fails() {
    let file = "/";
    new_ucmd!()
        .args(&[file])
        .fails()
        .stderr_contains("setting times of '/'");
}

#[test]
#[cfg(unix)]
fn test_touch_fifo() {
    // touch must not hang on a reader-less FIFO and must update its times.
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkfifo("fifo");
    ucmd.args(&["-d", "2020-01-01 00:00:00", "fifo"])
        .succeeds()
        .no_output();
    assert!(at.is_fifo("fifo"));
}

#[test]
#[cfg(unix)]
fn test_touch_dash_updates_stdout_file() {
    // `touch -` must update the times of the file open as stdout (fd 1), even
    // when it is read-only, and set them to "now" rather than a 1970 sentinel.
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("c");
    // Age the file so the update to "now" is detectable.
    let old = FileTime::from_unix_time(1_000_000, 0);
    // gvnix: the reference ages the file through the `filetime` crate; the local
    // `set_file_times` (std::fs::File::set_times on the open file — the same
    // `futimens` the reference's touch makes) is the harness's own way.
    set_file_times(&at, "c", old, old);

    let file = File::open(at.plus("c")).unwrap();
    ucmd.set_stdout(file).arg("-").succeeds();

    let mtime = at.metadata("c").modified().unwrap();
    let age = SystemTime::now().duration_since(mtime).unwrap();
    assert!(age.as_secs() < 60, "touch - left mtime stale: {age:?}");
}

#[test]
#[cfg(not(windows))]
fn test_touch_trailing_slash() {
    let file = "no-file/";
    // gvnix: upstream expects its own `cannot touch` wording; the reference
    // reports the failed create through the same diagnostic a failed update
    // gets — measured: `touch no-file/` → `touch: setting times of
    // 'no-file/': No such file or directory` (exit 1) — so the port asserts
    // the reference's line.
    new_ucmd!().args(&[file]).fails().stderr_only(format!(
        "touch: setting times of '{file}': No such file or directory\n"
    ));
}

#[test]
fn test_touch_no_such_file_error_msg() {
    let dirname = "nonexistent";
    let filename = "file";
    let path = PathBuf::from(dirname).join(filename);
    let path_str = path.to_str().unwrap();

    new_ucmd!().arg(&path).fails().stderr_only(format!(
        "touch: cannot touch '{path_str}': No such file or directory\n"
    ));
}

#[test]
#[cfg(not(any(target_os = "freebsd", target_os = "openbsd")))]
fn test_touch_changes_time_of_file_in_stdout() {
    // command like: `touch - 1< ./c`
    // should change the timestamp of c

    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_changes_time_of_file_in_stdout";

    at.touch(file);
    assert!(at.file_exists(file));
    let (_, mtime) = get_file_times(&at, file);

    ucmd.args(&["-"])
        .set_stdout(at.make_file(file))
        .succeeds()
        .no_stderr();

    let (_, mtime_after) = get_file_times(&at, file);
    assert_ne!(mtime_after, mtime);
}

#[test]
#[cfg(unix)]
fn test_touch_permission_denied_error_msg() {
    let (at, mut ucmd) = at_and_ucmd!();

    let dirname = "dir_with_read_only_access";
    let filename = "file";
    let path = PathBuf::from(dirname).join(filename);
    let path_str = path.to_str().unwrap();

    // create dest without write permissions
    at.mkdir(dirname);
    at.set_readonly(dirname);

    let full_path = at.plus_as_string(path_str);
    ucmd.arg(&full_path).fails().stderr_only(format!(
        "touch: cannot touch '{full_path}': Permission denied\n",
    ));
}

#[test]
fn test_touch_no_args() {
    let mut ucmd = new_ucmd!();
    ucmd.fails().no_stdout().usage_error("missing file operand");
}

#[test]
fn test_no_dereference_no_file() {
    new_ucmd!()
        .args(&["-h", "not-a-file"])
        .fails()
        .stderr_contains("setting times of 'not-a-file': No such file or directory");
    new_ucmd!()
        .args(&["-h", "not-a-file-1", "not-a-file-2"])
        .fails()
        .stderr_contains("setting times of 'not-a-file-1': No such file or directory")
        .stderr_contains("setting times of 'not-a-file-2': No such file or directory");
}

#[test]
fn test_touch_leap_second() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_touch_leap_sec";

    ucmd.args(&["-t", "197001010000.60", file])
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file));

    let epoch = str_to_filetime("%Y%m%d%H%M", "197001010000");
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, mtime);
    assert_eq!(atime.unix_seconds() - epoch.unix_seconds(), 60);
    assert_eq!(mtime.unix_seconds() - epoch.unix_seconds(), 60);
}

#[test]
#[cfg(not(windows))]
// File::create doesn't support trailing separator in Windows
fn test_touch_trailing_slash_no_create() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file");
    ucmd.args(&["-c", "file/"]).fails_with_code(1);

    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.args(&["-c", "no-file/"]).succeeds();
    assert!(
        !at.file_exists("no-file") && !at.dir_exists("no-file") && !at.symlink_exists("no-file")
    );

    let (at, mut ucmd) = at_and_ucmd!();
    at.relative_symlink_file("nowhere", "dangling");
    ucmd.args(&["-c", "dangling/"]).succeeds();
    assert!(!at.file_exists("nowhere"));
    assert!(at.symlink_exists("dangling"));

    let (at, mut ucmd) = at_and_ucmd!();
    at.relative_symlink_file("loop", "loop");
    ucmd.args(&["-c", "loop/"]).fails_with_code(1);
    assert!(!at.file_exists("loop"));

    #[cfg(not(target_vendor = "apple"))]
    // MacOS supports trailing slash for symlinks to files
    {
        let (at, mut ucmd) = at_and_ucmd!();
        at.touch("file2");
        at.relative_symlink_file("file2", "link1");
        ucmd.args(&["-c", "link1/"]).fails_with_code(1);
        assert!(at.file_exists("file2"));
        assert!(at.symlink_exists("link1"));
    }

    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("dir");
    ucmd.args(&["-c", "dir/"]).succeeds();

    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("dir2");
    at.relative_symlink_dir("dir2", "link2");
    ucmd.args(&["-c", "link2/"]).succeeds();
}

#[test]
fn test_touch_no_dereference_ref_dangling() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file");
    at.relative_symlink_file("nowhere", "dangling");

    ucmd.args(&["-h", "-r", "dangling", "file"]).succeeds();
}

#[test]
fn test_touch_no_dereference_dangling() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.relative_symlink_file("nowhere", "dangling");

    ucmd.args(&["-h", "dangling"]).succeeds();
}

#[test]
#[cfg(not(target_os = "openbsd"))]
fn test_touch_dash() {
    new_ucmd!().args(&["-h", "-"]).succeeds().no_output();
}

#[test]
fn test_touch_invalid_date_format() {
    let file = "test_touch_invalid_date_format";

    // gvnix: the reference quotes the value in the locale style (U+2018/U+2019),
    // where upstream quotes with the ASCII single quote.
    new_ucmd!()
        .args(&["-m", "-t", "+1000000000000 years", file])
        .fails()
        .stderr_contains("touch: invalid date format ‘+1000000000000 years’");
}

#[test]
fn test_touch_invalid_timestamp_leading_multibyte_char() {
    // gvnix: the locale-style quote of the value is asserted, not upstream's ASCII one.
    for ts in ["€123456789", "€23456789012"] {
        new_ucmd!()
            .args(&["-t", ts, "f"])
            .fails_with_code(1)
            .stderr_only(format!("touch: invalid date format ‘{ts}’\n"));
    }
}

#[test]
fn test_touch_invalid_timestamp_reports_original_input() {
    for ts in ["2026-04-10", "26-04-10", "00000000"] {
        new_ucmd!()
            .args(&["-t", ts, "f"])
            .fails_with_code(1)
            .stderr_only(format!("touch: invalid date format ‘{ts}’\n"));
    }
}

#[test]
#[cfg(not(target_os = "freebsd"))]
fn test_touch_symlink_with_no_deref() {
    let (at, mut ucmd) = at_and_ucmd!();
    let target = "foo.txt";
    let symlink = "bar.txt";
    let updated_atime = FileTime::from_unix_time(456, 0);

    at.touch(target);
    let target_times = get_file_times(&at, target);
    at.relative_symlink_file(target, symlink);
    // gvnix: the reference pins the link's own times to 123 through the
    // `filetime` crate (a lstat set-times the harness has no helper for). The
    // port asserts the same claim against the link's own creation times:
    // after the run the link's atime is exactly 456, its mtime is the
    // recorded baseline, and the target is untouched.
    let (_, baseline_mtime) = get_symlink_times(&at, symlink);

    ucmd.args(&["-a", "--no-dereference", "-d", "@456", symlink])
        .succeeds();

    assert_eq!(
        (updated_atime, baseline_mtime),
        get_symlink_times(&at, symlink)
    );
    assert_eq!(target_times, get_file_times(&at, target));
}

#[test]
#[cfg(not(target_os = "freebsd"))]
fn test_touch_reference_symlink_with_no_deref() {
    let (at, mut ucmd) = at_and_ucmd!();
    let target = "foo.txt";
    let symlink = "bar.txt";
    let arg = "baz.txt";

    at.touch(target);
    at.relative_symlink_file(target, symlink);
    // gvnix: the reference pins the link's own times to 123 through the
    // `filetime` crate; the port takes the link's own creation times as the
    // reference time and asserts `arg` received exactly them.
    let time = get_symlink_times(&at, symlink);
    at.touch(arg);

    ucmd.args(&["--reference", symlink, "--no-dereference", arg])
        .succeeds();
    // Times should be taken from the symlink, not the destination
    assert_eq!(time, get_symlink_times(&at, arg));
}

#[test]
fn test_obsolete_posix_format() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.env("_POSIX2_VERSION", "199209")
        .env("POSIXLY_CORRECT", "1")
        .args(&["01010000", "11111111"])
        .succeeds()
        .no_output();
    assert!(at.file_exists("11111111"));
    assert!(!at.file_exists("01010000"));
}

#[test]
fn test_obsolete_posix_format_with_year() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.env("_POSIX2_VERSION", "199209")
        .env("POSIXLY_CORRECT", "1")
        .args(&["0101000090", "11111111"])
        .succeeds()
        .no_output();
    assert!(at.file_exists("11111111"));
    assert!(!at.file_exists("0101000090"));
}

#[test]
fn test_touch_f_option() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_f_option.txt";

    ucmd.args(&["-f", file]).succeeds().no_output();

    assert!(at.file_exists(file));
    at.remove(file);
}

#[test]
#[cfg(target_os = "linux")]
fn test_touch_non_utf8_paths() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let non_utf8_bytes = b"test_\xFF\xFE.txt";
    let non_utf8_name = OsStr::from_bytes(non_utf8_bytes);

    scene.ucmd().arg(non_utf8_name).succeeds().no_output();
    assert!(std::fs::metadata(at.plus(non_utf8_name)).is_ok());
}

#[test]
#[cfg(target_os = "linux")]
fn test_touch_device_files() {
    // gvnix: the system device nodes are root's, and setting their times needs
    // ownership or CAP_FOWNER. This project's gate runs the tests
    // unprivileged, where the reference itself refuses (measured:
    // `touch /dev/null` → `touch: setting times of '/dev/null': Operation not
    // permitted`), so the test runs the command as root where that is
    // possible and skips it under CI, as `applets/chown/tests/uutils.rs` does.
    let scene = TestScenario::new(util_name!());
    if let Ok(result) = run_ucmd_as_root(
        &scene,
        &["/dev/null", "/dev/zero", "/dev/full", "/dev/random"],
    ) {
        result.success().no_output();
    } else {
        println!("Test skipped: requires root user");
    }
}

// Touching a symlink to an existing file must not truncate the target, like
// GNU touch. The target exists, so this exercises the update_times path, not
// the create path changed for #10019 — it guards the general "touch never
// truncates" contract. The create-path fix itself is covered by the
// create_without_truncate unit tests in src/touch.rs and the syscall-flag
// check in util/check-safe-traversal.sh.
#[test]
#[cfg(unix)]
fn test_touch_does_not_truncate_symlink_target() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("victim", "do not truncate me");
    symlink(at.plus("victim"), at.plus("link")).unwrap();

    ucmd.arg("link").succeeds();

    assert_eq!(at.read("victim"), "do not truncate me");
}

// Touching a dangling symlink creates its target as an empty file, like GNU.
#[test]
#[cfg(unix)]
fn test_touch_through_dangling_symlink_creates_target() {
    let (at, mut ucmd) = at_and_ucmd!();
    symlink(at.plus("missing"), at.plus("link")).unwrap();

    ucmd.arg("link").succeeds();

    assert!(at.file_exists("missing"));
    assert_eq!(at.read("missing"), "");
}

// touch must be able to update the times of an owned file that is neither
// readable nor writable (mode 0). Setting explicit times via utimensat-by-path
// only requires ownership, so this succeeds even though the file cannot be
// opened. Regression test: touch should fail gracefully on unwritable directory.
#[test]
#[cfg(unix)]
fn test_touch_set_time_on_unreadable_unwritable_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "no_rights";
    at.touch(file);
    std::fs::set_permissions(at.plus(file), std::fs::Permissions::from_mode(0o000)).unwrap();

    ucmd.args(&["-d", "2000-01-03 00:00", "-c", file])
        .succeeds()
        .no_output();

    // Restore permissions so the test harness can read back the metadata.
    std::fs::set_permissions(at.plus(file), std::fs::Permissions::from_mode(0o644)).unwrap();
    let expected = str_to_filetime("%Y-%m-%d %H:%M", "2000-01-03 00:00");
    let (atime, mtime) = get_file_times(&at, file);
    assert_eq!(atime, expected);
    assert_eq!(mtime, expected);
}
