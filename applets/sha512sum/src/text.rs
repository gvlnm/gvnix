//! GNU's text for the rows of `coreutils.sha512sum@1` (04 §9): the core's
//! `gvnix_applet_api::checksum::ChecksumText` since api-0.110. What is here are
//! `sha512sum`'s own whole-run tests of that formatter, through `crate::harness`: the four
//! shapes of a line, the name escaping, the verdicts and the display texts.

#[cfg(test)]
mod tests {
    use crate::harness::{dir, run};
    use std::ffi::OsString;

    const H: &str = "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f";
    const E: &str = "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e";
    /// The digest of `x\ny\n`, for the two-operand case.
    const X: &str = "9b4064dcfb3b3c8f73d2634c676752b00b13f0347b304b1999bae4d6b96cb11c424adb3dc4bc3a2b19be4433e20c121f1118d872e09a66d8ecfb0def245cac92";

    /// The four shapes of a digest line, byte for byte.
    #[test]
    fn digest_lines() {
        let d = dir("text-digest");
        d.write("a.txt", "abc");
        d.write("b.txt", "x\ny\n");
        let r = run(&["a.txt"], d.path(), b"");
        assert_eq!(r.stdout, format!("{H}  a.txt\n").into_bytes());
        let r = run(&["-b", "a.txt"], d.path(), b"");
        assert_eq!(r.stdout, format!("{H} *a.txt\n").into_bytes());
        let r = run(&["--tag", "a.txt"], d.path(), b"");
        assert_eq!(r.stdout, format!("SHA512 (a.txt) = {H}\n").into_bytes());
        let r = run(&["-z", "a.txt", "b.txt"], d.path(), b"");
        assert_eq!(r.stdout, format!("{H}  a.txt\0{X}  b.txt\0").into_bytes());
        let r = run(&["-z", "--tag", "a.txt"], d.path(), b"");
        assert_eq!(r.stdout, format!("SHA512 (a.txt) = {H}\0").into_bytes());
        // The stage input is named `-`, as GNU names it.
        let r = run(&["-"], d.path(), b"abc");
        assert_eq!(r.stdout, format!("{H}  -\n").into_bytes());
        assert_eq!(r.code, 0);
    }

    /// A name with `\`, a newline or a carriage return is escaped and the line starts with
    /// `\` — except with `-z`, which disables the escaping so a NUL-terminated list can be
    /// read back.
    #[test]
    fn escaping() {
        let d = dir("text-escape");
        d.write_bytes(b"a\nb", b"");
        d.write_bytes(b"a\\b", b"");
        d.write_bytes(b"a\rb", b"");
        d.write_bytes(b"a b", b"");
        for (args, name, want) in [
            (
                &[][..],
                b"a\nb".to_vec(),
                format!("\\{E}  a\\nb\n").into_bytes(),
            ),
            (
                &[][..],
                b"a\\b".to_vec(),
                format!("\\{E}  a\\\\b\n").into_bytes(),
            ),
            (
                &[][..],
                b"a\rb".to_vec(),
                format!("\\{E}  a\\rb\n").into_bytes(),
            ),
            (&[][..], b"a b".to_vec(), format!("{E}  a b\n").into_bytes()),
            (
                &["--tag"][..],
                b"a\nb".to_vec(),
                format!("\\SHA512 (a\\nb) = {E}\n").into_bytes(),
            ),
            (
                &["-z"][..],
                b"a\nb".to_vec(),
                format!("{E}  a\nb\0").into_bytes(),
            ),
            (
                &["-z", "--tag"][..],
                b"a\\b".to_vec(),
                format!("SHA512 (a\\b) = {E}\0").into_bytes(),
            ),
        ] {
            let os = crate::platform::os_from_bytes(&name);
            let mut argv: Vec<std::ffi::OsString> =
                args.iter().map(|s| OsString::from(*s)).collect();
            argv.push(os.clone());
            let r = run(&argv, d.path(), b"");
            assert_eq!(r.stdout, want, "{args:?} {name:?}: {}", r.err());
        }
    }

    /// A name whose escaped form is longer than one piece must be printed once, not with
    /// its pieces repeated: `write_escaped` escapes a name into one buffer a piece at a
    /// time, and `escape_name` (`checksum/line.rs:148`) *appends*, so the buffer has to
    /// be empty when a piece starts — otherwise a later piece carries the earlier ones'
    /// bytes again and the name is printed more than once. Every length around
    /// `ESCAPE_PIECE` is compared
    /// with `escape_name` over the whole name, for names holding `\`, a newline and a
    /// carriage return — one of them placed exactly on the piece boundary, where an escape
    /// sequence is split between two pieces.
    ///
    /// The check path is the one that can name such a file: a digest operand that exists is
    /// a path the kernel accepts, at most `PATH_MAX` bytes, while a list line may name any
    /// length at all (and no such file can exist: a component over 255 bytes is
    /// `ENAMENGLONG`). Both paths reach this through `write_escaped`.
    #[test]
    fn long_escaped_names_print_once() {
        use gvnix_applet_api::checksum::{ESCAPE_PIECE, escape_name};

        let d = dir("text-long-escape");

        /// The escaping in one call: what the port must be handed, however long the name
        /// is (`print_filename`, digest.c:914-941).
        fn escaped(name: &[u8]) -> Vec<u8> {
            let mut out: Vec<u8> = Vec::new();
            escape_name(name, &mut out);
            out
        }

        /// A name of `n` bytes: `x` everywhere but at the listed indices, where the k-th
        /// one gets `\`, a newline or a carriage return (by `k % 3`).
        fn name_with(n: usize, at: &[usize]) -> Vec<u8> {
            let mut out: Vec<u8> = Vec::new();
            for i in 0..n {
                let c = match at.iter().position(|q| *q == i) {
                    None => b'x',
                    Some(k) => [b'\\', b'\n', b'\r'][k % 3],
                };
                out.push(c);
            }
            out
        }

        let p = ESCAPE_PIECE;
        for (n, at) in [
            // just under one piece: no second piece starts, so nothing is repeated
            (65_535, vec![0, 1, 2, p - 2]),
            // exactly one piece, with an escape on its last byte
            (65_536, vec![0, 1, 2, p - 1]),
            // one byte over: an escape ends the first piece and another starts the second
            (65_537, vec![0, 1, 2, p - 1, p]),
            // three pieces and a half, with escapes on both boundaries and at the end
            (200_000, vec![0, 1, 2, p - 1, p, p + 1, 3 * p, 199_999]),
        ] {
            let name = name_with(n, &at);
            let esc = escaped(&name);
            // The list line spells the name the same way, with the leading `\` of an
            // escaped line; the file cannot exist, so the verdict is `FAILED open or read`.
            let mut list: Vec<u8> = Vec::new();
            list.push(b'\\');
            list.extend_from_slice(H.as_bytes());
            list.extend_from_slice(b"  ");
            list.extend_from_slice(&esc);
            list.push(b'\n');
            d.write_bytes(b"list", &list);

            let r = run(&["-c", "list"], d.path(), b"");
            let mut want: Vec<u8> = Vec::new();
            want.push(b'\\');
            want.extend_from_slice(&esc);
            want.extend_from_slice(b": FAILED open or read\n");
            assert_eq!(
                r.stdout, want,
                "a list line naming a name of {} bytes, escapes at {:?}",
                n, at,
            );
        }
    }

    /// The three verdicts GNU prints, and the two reporting levels that hide some of them.
    #[test]
    fn check_lines() {
        let d = dir("text-check");
        d.write("a.txt", "abc");
        d.write("l", &format!("{H}  a.txt\n{H}  gone.txt\n"));
        let r = run(&["-c", "l"], d.path(), b"");
        assert_eq!(r.stdout, b"a.txt: OK\ngone.txt: FAILED open or read\n");
        assert_eq!(r.code, 1);
        d.write("l2", &format!("{H}  a.txt\n{E}  a.txt\n"));
        let r = run(&["-c", "l2"], d.path(), b"");
        assert_eq!(r.stdout, b"a.txt: OK\na.txt: FAILED\n");
        let r = run(&["-c", "--quiet", "l2"], d.path(), b"");
        assert_eq!(r.stdout, b"a.txt: FAILED\n");
        let r = run(&["-c", "--status", "l2"], d.path(), b"");
        assert_eq!(r.stdout, b"");
        let r = run(&["-c", "--status", "l"], d.path(), b"");
        assert_eq!(
            r.stdout, b"",
            "GNU prints no `FAILED open or read` with --status"
        );
        // `--ignore-missing` reports nothing about a missing file.
        let r = run(&["-c", "--ignore-missing", "l"], d.path(), b"");
        assert_eq!(r.stdout, b"a.txt: OK\n");
        // The name of a listed file is escaped the same way.
        // The line holds a literal backslash and `n`; without the leading `\` GNU takes
        // them as two bytes of the name, and printing the name escapes the backslash again.
        d.write("l3", &format!("{H}  a\\nb\n"));
        let r = run(&["-c", "l3"], d.path(), b"");
        assert_eq!(r.stdout, b"\\a\\\\nb: FAILED open or read\n", "{}", r.err());
    }

    /// `--help` writes GNU's text and exits 0; `--version` writes gvnix's.
    #[test]
    fn display_writes_bytes() {
        let d = dir("text-display");
        let r = run(&["--help"], d.path(), b"");
        assert_eq!(r.code, 0);
        assert!(
            r.out()
                .starts_with("Usage: sha512sum [OPTION]... [FILE]...\n")
        );
        assert!(
            r.out().contains(
                "  -w, --warn            warn about improperly formatted checksum lines\n"
            )
        );
        let r = run(&["--version"], d.path(), b"");
        assert_eq!(r.code, 0);
        assert!(
            r.out()
                .starts_with("sha512sum (gvnix, GNU coreutils compatible) 9.4\n")
        );
    }
}
