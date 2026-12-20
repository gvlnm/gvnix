use gvnix_applet_api::prelude::*;

/// Everything is the core's (api-0.110): `checksum::run` reads the stage input or the
/// operands and digests them, or reads a checksum list and checks the files it names — one
/// row at a time, the rows in operand order, the verdicts and warnings and the exit code
/// GNU's. `PROGRAM` says which member of the family this is: `cksum`'s default algorithm is
/// the CRC, and the three checksums print `SUM SIZE NAME`.
pub fn run(
    a: &crate::args::CksumArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    gvnix_applet_api::checksum::run(&crate::args::PROGRAM, a, ctx, io)
}

#[cfg(test)]
mod tests {
    use crate::harness::{
        B2_256_ABC, BSD_ABC, CRC_ABC, CRC_EMPTY, MD5_ABC, SHA256_ABC, SHA256_ABC_B64, SM3_ABC,
        SYSV_ABC, dir, run,
    };

    /// A directory of this test's own holding `abc` as `f` and as `g`. Each test names its
    /// own: the harness removes the directory when the test ends, and the tests run in
    /// parallel.
    fn abc(name: &str) -> crate::harness::Dir {
        let d = dir(name);
        d.write("f", "abc");
        d.write("g", "abc");
        d
    }

    /// Spec card §7 pitfall 1: `SUM SIZE FILE`, the size in bytes, and no name at all when
    /// the stage input was redirected rather than named.
    #[test]
    fn the_crc_line() {
        let d = abc("crc-line");
        assert_eq!(run(&["f"], d.path(), b"").out(), format!("{CRC_ABC} 3 f\n"));
        assert_eq!(
            run(&["-"], d.path(), b"abc").out(),
            format!("{CRC_ABC} 3 -\n")
        );
        assert_eq!(
            run::<&str>(&[], d.path(), b"abc").out(),
            format!("{CRC_ABC} 3\n")
        );
        assert_eq!(
            run::<&str>(&[], d.path(), b"").out(),
            format!("{CRC_EMPTY} 0\n")
        );
        // the operands in order, each on its own line, repeats included
        assert_eq!(
            run(&["g", "f", "f"], d.path(), b"").out(),
            format!("{CRC_ABC} 3 g\n{CRC_ABC} 3 f\n{CRC_ABC} 3 f\n")
        );
        // `-a crc` is the default and says so
        assert_eq!(
            run(&["-a", "crc", "f"], d.path(), b"").out(),
            format!("{CRC_ABC} 3 f\n")
        );
    }

    /// Spec card §7 pitfall 2: `sysv` sums 512-byte blocks, `bsd` 1024-byte ones, the `bsd`
    /// sum is `%05u` and its size `%5u`, and the size column counts *used* blocks — a
    /// 1500-byte file is 3 blocks for `sysv` and 2 for `bsd`.
    #[test]
    fn the_two_old_checksums() {
        let d = abc("old-checksums");
        assert_eq!(
            run(&["-a", "sysv", "f"], d.path(), b"").out(),
            format!("{SYSV_ABC} 1 f\n")
        );
        assert_eq!(
            run(&["-a", "bsd", "f"], d.path(), b"").out(),
            format!("{BSD_ABC}     1 f\n")
        );
        assert_eq!(
            run(&["-a", "sysv"], d.path(), b"abc").out(),
            format!("{SYSV_ABC} 1\n")
        );
        assert_eq!(
            run(&["-a", "bsd"], d.path(), b"abc").out(),
            format!("{BSD_ABC}     1\n")
        );
        let z = d.path().join("z1500");
        std::fs::write(&z, vec![0u8; 1500]).expect("z1500");
        assert_eq!(
            run(&["-a", "sysv", "z1500"], d.path(), b"").out(),
            "0 3 z1500\n"
        );
        assert_eq!(
            run(&["-a", "bsd", "z1500"], d.path(), b"").out(),
            "00000     2 z1500\n"
        );
        // a small file whose sum needs fewer than five digits still prints `%05u` (measured:
        // the BSD sum of a file holding `1` is 49)
        d.write("one", "1");
        assert_eq!(
            run(&["-a", "bsd", "one"], d.path(), b"").out(),
            "00049     1 one\n"
        );
        assert_eq!(
            run(&["-a", "sysv", "one"], d.path(), b"").out(),
            "49 1 one\n"
        );
    }

    /// Spec card §7 pitfall 3: with `-a <digest>` the output is tagged by default, and
    /// `--untagged` gives the standalone form.
    #[test]
    fn digests_are_tagged_by_default() {
        let d = abc("tagged");
        for (a, tag, hex) in [
            ("md5", "MD5", MD5_ABC),
            ("sha256", "SHA256", SHA256_ABC),
            ("sm3", "SM3", SM3_ABC),
        ] {
            assert_eq!(
                run(&["-a", a, "f"], d.path(), b"").out(),
                format!("{tag} (f) = {hex}\n"),
                "-a {a}"
            );
            assert_eq!(
                run(&["-a", a, "--untagged", "f"], d.path(), b"").out(),
                format!("{hex}  f\n"),
                "-a {a} --untagged"
            );
        }
        // `-l` is in the tag GNU prints
        assert_eq!(
            run(&["-a", "blake2b", "-l", "256", "f"], d.path(), b"").out(),
            format!("BLAKE2b-256 (f) = {B2_256_ABC}\n")
        );
        // `-b`/`-t` change the *marker* of the untagged line, not whether it is tagged
        assert_eq!(
            run(&["-a", "md5", "--untagged", "-b", "f"], d.path(), b"").out(),
            format!("{MD5_ABC} *f\n")
        );
        // for the three checksums `--tag` changes nothing (measured)
        assert_eq!(
            run(&["-a", "crc", "--tag", "f"], d.path(), b"").out(),
            format!("{CRC_ABC} 3 f\n")
        );
        assert_eq!(
            run(&["--untagged", "-a", "sysv", "f"], d.path(), b"").out(),
            format!("{SYSV_ABC} 1 f\n")
        );
    }

    /// `--base64` and `--raw`: the digest in base64, or the raw bytes (the CRC as four bytes
    /// big-endian, `sysv`/`bsd` as two).
    #[test]
    fn the_other_encodings() {
        let d = abc("encodings");
        assert_eq!(
            run(&["-a", "sha256", "--base64", "f"], d.path(), b"").out(),
            format!("SHA256 (f) = {SHA256_ABC_B64}\n")
        );
        let raw = run(&["-a", "md5", "--raw", "f"], d.path(), b"");
        assert_eq!(
            raw.stdout,
            [
                0x90, 0x01, 0x50, 0x98, 0x3c, 0xd2, 0x4f, 0xb0, 0xd6, 0x96, 0x3f, 0x7d, 0x28, 0xe1,
                0x7f, 0x72
            ]
        );
        // the CRC big-endian: 1219131554 = 0x48AA78A2
        assert_eq!(
            run(&["--raw", "f"], d.path(), b"").stdout,
            [0x48, 0xaa, 0x78, 0xa2]
        );
        // 294 = 0x0126, 16556 = 0x40AC
        assert_eq!(
            run(&["-a", "sysv", "--raw", "f"], d.path(), b"").stdout,
            [1, 0x26]
        );
        assert_eq!(
            run(&["-a", "bsd", "--raw", "f"], d.path(), b"").stdout,
            [0x40, 0xac]
        );
    }

    /// `-z` ends the line with NUL and disables the name escaping.
    #[test]
    fn zero_terminated() {
        let d = abc("zero");
        let out = run(&["-z", "f"], d.path(), b"");
        assert_eq!(out.stdout, format!("{CRC_ABC} 3 f\0").into_bytes());
        let out = run(&["-z", "-a", "md5", "f"], d.path(), b"");
        assert_eq!(out.stdout, format!("MD5 (f) = {MD5_ABC}\0").into_bytes());
    }

    /// Spec card §7 pitfall 6: `-c` takes the algorithm from each line's tag; an untagged
    /// list needs `-a`.
    #[test]
    fn checking_takes_the_algorithm_from_the_tag() {
        let d = abc("check-tags");
        d.write("tagged.md5", &format!("MD5 (f) = {MD5_ABC}\n"));
        d.write("untagged.md5", &format!("{MD5_ABC}  f\n"));
        d.write("tagged.b2", &format!("BLAKE2b-256 (f) = {B2_256_ABC}\n"));
        d.write("crc.list", &format!("{CRC_ABC} 3 f\n"));

        let out = run(&["-c", "tagged.md5"], d.path(), b"");
        assert_eq!((out.code, out.out()), (0, "f: OK\n".to_string()));
        assert_eq!(run(&["-c", "tagged.b2"], d.path(), b"").out(), "f: OK\n");
        // one list per `-c`, each in order
        let out = run(&["-c", "tagged.md5", "-c", "tagged.b2"], d.path(), b"");
        assert_eq!((out.code, out.out()), (0, "f: OK\nf: OK\n".to_string()));
        // an untagged list without `-a`: GNU cannot know the algorithm
        let out = run(&["-c", "untagged.md5"], d.path(), b"");
        assert_eq!(out.code, 1);
        assert!(
            out.err()
                .contains("untagged.md5: no properly formatted checksum lines found"),
            "stderr: {}",
            out.err()
        );
        // with `-a` it is a list, and `-c` ignores the stage input
        let out = run(&["-a", "md5", "-c", "untagged.md5"], d.path(), b"abc");
        assert_eq!((out.code, out.out()), (0, "f: OK\n".to_string()));
        // a CRC line is not a checksum list this program can check (`-a crc` with `-c` is
        // the refusal of pitfall 6, and without `-a` the line is simply malformed)
        let out = run(&["-c", "crc.list"], d.path(), b"");
        assert_eq!(out.code, 1);
        assert!(
            out.err()
                .contains("crc.list: no properly formatted checksum lines found"),
            "stderr: {}",
            out.err()
        );
    }

    /// The verdicts and the warning counts of `-c`, each of them measured with
    /// `cargo xtask gnu-run cksum` (three verdicts, three kinds of warning, and the four
    /// options that choose which of each appear).
    #[test]
    fn the_verdicts_of_a_check() {
        let d = abc("verdicts");
        d.write("bad.md5", "MD5 (f) = 00000000000000000000000000000000\n");
        d.write("gone.md5", &format!("MD5 (missing.md5) = {MD5_ABC}\n"));
        d.write("junk.md5", &format!("MD5 (f) = {MD5_ABC}\ngarbage\n"));
        d.write(
            "mixed.md5",
            &format!("MD5 (f) = {MD5_ABC}\nMD5 (gone) = {MD5_ABC}\ngarbage\n"),
        );

        // a mismatch: `FAILED` on stdout, GNU's count on stderr, exit 1
        let out = run(&["-c", "bad.md5"], d.path(), b"");
        assert_eq!((out.code, out.out()), (1, "f: FAILED\n".to_string()));
        assert!(
            out.err()
                .contains("WARNING: 1 computed checksum did NOT match"),
            "{}",
            out.err()
        );

        // a file the list names that cannot be opened: GNU's third verdict and its count
        let out = run(&["-c", "gone.md5"], d.path(), b"");
        assert_eq!(
            (out.code, out.out()),
            (1, "missing.md5: FAILED open or read\n".to_string())
        );
        assert!(
            out.err()
                .contains("WARNING: 1 listed file could not be read"),
            "{}",
            out.err()
        );
        assert!(
            out.err().contains("missing.md5: No such file or directory"),
            "{}",
            out.err()
        );

        // `--ignore-missing` gives the missing file no line at all; with nothing else
        // verified GNU says so and ends 1 (measured), with something verified it ends 0
        let out = run(&["-c", "--ignore-missing", "gone.md5"], d.path(), b"");
        assert_eq!((out.code, out.out()), (1, String::new()));
        assert!(
            out.err().contains("gone.md5: no file was verified"),
            "{}",
            out.err()
        );
        let out = run(&["-c", "--ignore-missing", "mixed.md5"], d.path(), b"");
        assert_eq!((out.code, out.out()), (0, "f: OK\n".to_string()));

        // a line this program cannot use: the count without `-w`, the line itself with it,
        // and exit 1 only with `--strict`
        let out = run(&["-c", "junk.md5"], d.path(), b"");
        assert_eq!((out.code, out.out()), (0, "f: OK\n".to_string()));
        assert!(
            out.err()
                .contains("WARNING: 1 line is improperly formatted"),
            "{}",
            out.err()
        );
        assert!(!out.err().contains("junk.md5: 2:"), "{}", out.err());
        let out = run(&["-c", "-w", "junk.md5"], d.path(), b"");
        assert_eq!(out.code, 0);
        assert!(
            out.err()
                .contains("junk.md5: 2: improperly formatted MD5 checksum line"),
            "{}",
            out.err()
        );
        for args in [
            vec!["-c", "-w", "--strict", "junk.md5"],
            vec!["-c", "--strict", "junk.md5"],
        ] {
            let out = run(&args, d.path(), b"");
            assert_eq!(
                (out.code, out.out()),
                (1, "f: OK\n".to_string()),
                "{args:?}"
            );
        }

        // `--status` is silent about the verdicts but still reports what it could not open;
        // `--quiet` drops the `OK` lines and keeps everything else
        let out = run(&["-c", "--status", "bad.md5"], d.path(), b"");
        assert_eq!((out.code, out.out()), (1, String::new()));
        assert!(out.err().is_empty(), "stderr: {}", out.err());
        let out = run(&["-c", "--status", "gone.md5"], d.path(), b"");
        assert_eq!((out.code, out.out()), (1, String::new()));
        assert!(
            out.err().contains("missing.md5: No such file or directory"),
            "{}",
            out.err()
        );
        let out = run(&["-c", "--quiet", "mixed.md5"], d.path(), b"");
        assert_eq!(
            (out.code, out.out()),
            (1, "gone: FAILED open or read\n".to_string())
        );
    }

    /// A file that cannot be opened, and a directory: reported, exit 1, the other operands
    /// still run.
    #[test]
    fn unreadable_operands() {
        let d = dir("unreadable");
        d.write("f", "abc");
        d.mkdir("adir");
        let out = run(&["f", "nofile", "adir"], d.path(), b"");
        assert_eq!(out.code, 1);
        assert_eq!(out.out(), format!("{CRC_ABC} 3 f\n"));
        assert!(
            out.err().contains("nofile: No such file or directory"),
            "{}",
            out.err()
        );
        assert!(out.err().contains("adir: Is a directory"), "{}", out.err());
    }

    /// Spec card §3: `--debug` is listed and refused, like the other pilot applets.
    #[test]
    fn debug_is_refused_at_run_time() {
        let d = abc("debug");
        let out = run(&["--debug", "f"], d.path(), b"");
        assert_eq!(out.code, 1);
        assert!(out.out().is_empty(), "stdout: {}", out.out());
        assert!(
            out.err().contains("--debug") && out.err().contains("not supported"),
            "stderr: {}",
            out.err()
        );
    }

    /// The usage errors of the family's checks after the option loop, each measured against
    /// GNU (spec card §7 pitfalls 4-5): exit 1, GNU's words on stderr, nothing on stdout.
    #[test]
    fn the_usage_errors() {
        let d = abc("usage");
        for (args, needle) in [
            (
                vec!["-l", "256", "f"],
                "--length is only supported with --algorithm=blake2b",
            ),
            // the quotes are GNU's `quote()`, whose shape the locale decides; the words are
            // what this test pins (`cksum-bad-algorithm` pins the whole text as a golden)
            (vec!["-a", "bogus", "f"], "invalid argument"),
            (
                vec!["--base64", "--raw", "-a", "md5", "f"],
                "--base64 and --raw are mutually exclusive",
            ),
            (
                vec!["--raw", "f", "g"],
                "the --raw option is not supported with multiple files",
            ),
            (
                vec!["-c", "-a", "crc", "f"],
                "--check is not supported with --algorithm={bsd,sysv,crc}",
            ),
            (
                vec!["-z", "-c", "f"],
                "the --zero option is not supported when verifying checksums",
            ),
            (
                vec!["--tag", "-t", "f"],
                "--text mode is only supported with --untagged",
            ),
        ] {
            let out = run(&args, d.path(), b"");
            assert_eq!(out.code, 1, "{args:?}");
            assert!(out.out().is_empty(), "{args:?} stdout: {}", out.out());
            assert!(out.err().contains(needle), "{args:?} stderr: {}", out.err());
        }
    }

    /// `--help` and `--version` print and exit 0 whatever else is on the line (spec card §2).
    #[test]
    fn help_and_version_short_circuit() {
        let d = abc("help");
        for (args, needle) in [
            (vec!["--help"], "Usage: cksum [OPTION]... [FILE]..."),
            (
                vec!["--version", "f"],
                "cksum (gvnix, GNU coreutils compatible) 9.4\n",
            ),
            (
                vec!["-a", "bogus", "--help"],
                "DIGEST determines the digest algorithm",
            ),
        ] {
            let out = run(&args, d.path(), b"");
            assert_eq!(out.code, 0, "{args:?}");
            assert!(
                out.out().starts_with(needle) || out.out().contains(needle),
                "{args:?}"
            );
            assert!(out.err().is_empty(), "{args:?} stderr: {}", out.err());
        }
    }

    /// A name that holds `\` or a newline is escaped and the line starts with `\` — for the
    /// checksums GNU does not escape at all (spec card §7 pitfall 8, `-z`'s rule).
    #[test]
    fn the_checksums_never_escape_a_name() {
        let d = dir("escape");
        d.write_bytes(b"we\\ird", b"abc");
        d.write_bytes(b"new\nline", b"abc");
        // a digest line: escaped, with the leading backslash
        let out = run(&["-a", "md5", "we\\ird"], d.path(), b"");
        assert_eq!(out.out(), format!("\\MD5 (we\\\\ird) = {MD5_ABC}\n"));
        // the CRC line: the name as it is, bytes and all
        let out = run(&["we\\ird"], d.path(), b"");
        assert_eq!(out.out(), format!("{CRC_ABC} 3 we\\ird\n"));
        let out = run(&["new\nline"], d.path(), b"");
        assert_eq!(out.out(), format!("{CRC_ABC} 3 new\nline\n"));
    }

    /// Every operand of a run that ends 1 still got its own row.
    #[test]
    fn rows_are_flushed_as_they_are_made() {
        let d = dir("flush");
        for i in 0..2000u32 {
            d.write(&format!("f{i}"), "abc");
        }
        let args: Vec<String> = (0..2000).map(|i| format!("f{i}")).collect();
        let out = run(&args, d.path(), b"");
        assert_eq!(out.code, 0);
        assert_eq!(
            out.out().lines().count(),
            2000,
            "one row per operand, in order"
        );
        assert!(out.out().starts_with(&format!("{CRC_ABC} 3 f0\n")));
    }
}
