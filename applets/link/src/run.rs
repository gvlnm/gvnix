//! The run: one `link(2)` through the core's file system, and GNU's one message when it
//! fails.
//!
//! The whole reference is `main`'s last statements (`link.c`): with exactly two operands
//! it calls `link (file[0], file[1])` and on failure prints
//! `cannot create link %s to %s` — the new name first, then the target — with `errno`'s
//! text and exit 1. There is no loop, no per-operand continuation and no replacement:
//! an existing FILE2 is never removed (spec card §7 pitfall 4).
//!
//! The link goes through `AuthFs::hard_link` (`gvnix_applet_api::fs::hard_link`), so the
//! auth policy sees the new name as a Write (class from the manifest) before the call is
//! made. `link(2)` does not follow the source: when FILE1 is a symbolic link the new name
//! is a hard link to the link itself (spec card §7 pitfall 7) — the core's call is
//! `linkat` without `AT_SYMLINK_FOLLOW`, which is exactly that.

use std::path::Path;

use gvnix_applet_api::prelude::*;

use crate::args::{Display, LinkArgs};

/// `quoteaf` of an operand, the quoting GNU's `cannot create link` message uses:
/// `shell-escape-always`, so every name is quoted (measured: `link 't 2' to 's'`).
fn quoteaf(s: &OsStr) -> String {
    quote_name(s, QuoteStyle::ShellEscapeAlways)
}

pub fn run(a: &LinkArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: print and finish. GNU prints from inside the option loop, so
    // nothing else is looked at (measured: `link a b --help` creates no link). The text is
    // gvnix's — NOTES.md.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        if io.out().bytes(text.as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }

    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }

    // `parse()` has settled the counts: two operands, FILE1 then FILE2. `display` is
    // `None` here (the block above returned), and `parse()` guarantees two operands when
    // it is: a `--help`/`--version` argument can never reach this code even if the
    // command line it reads disagrees with the flags (args.rs falls back to the flags).
    debug_assert_eq!(a.operands.len(), 2, "parse() settled the counts");
    let src = &a.operands[0];
    let dst = &a.operands[1];

    // `link (file[0], file[1])`, through the core: the policy checks FILE1 as a read and
    // FILE2 as a write (the `link.create` resource) before the call.
    match ctx.fs().hard_link(Path::new(src), Path::new(dst)) {
        Ok(()) => {}
        Err(e) => {
            // `error (EXIT_FAILURE, errno, _("cannot create link %s to %s"), quoteaf (new),
            // quoteaf (old))`: the new name first, then the target; the run ends, status 1.
            // The record carries the new name as the path and the errno with it (04 §8).
            let message = format!(
                "cannot create link {} to {}: {}",
                quoteaf(dst),
                quoteaf(src),
                error_text(&e)
            );
            let r = ErrRecord::new(crate::Link::META.name, message)
                .path(Path::new(dst))
                .io(&e);
            let _ = io.err_record(r);
        }
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run};
    use std::path::PathBuf;

    /// One fixture tree per test (`cargo test` runs them in parallel), addressed by
    /// absolute paths: an in-process `testing::run` works in the process's own directory,
    /// so every path used here is absolute and the case does not depend on it.
    ///
    /// A guard, not just a path (08 §4 step 9.8): a test that makes files removes them
    /// when it ends, pass or fail, so `xtask` never has to clean up after the run.
    struct T {
        dir: PathBuf,
    }

    impl Drop for T {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn fixtures(tag: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("gvnix-link-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    impl T {
        fn new(tag: &str) -> T {
            T { dir: fixtures(tag) }
        }
        fn at(&self, p: &str) -> String {
            self.dir.join(p).to_string_lossy().into_owned() // lint: allow(lossy) a test path
        }
        fn write(&self, name: &str, body: &str) {
            std::fs::write(self.dir.join(name), body).expect("write {name}")
        }
        fn mkdir(&self, name: &str) {
            std::fs::create_dir_all(self.dir.join(name)).expect("mkdir {name}");
        }
        fn symlink(&self, target: &str, name: &str) {
            std::os::unix::fs::symlink(target, self.dir.join(name)).expect("symlink {name}");
        }

        fn r(&self, args: &[&str]) -> RunOutput {
            run::<crate::Link>(args, b"")
        }
        /// A run that must succeed and say nothing.
        fn ok(&self, args: &[&str]) {
            let o = self.r(args);
            assert_eq!(
                o.code,
                0,
                "{}: {}",
                args.join(" "),
                String::from_utf8_lossy(&o.stderr)
            );
            assert!(
                o.stderr.is_empty(),
                "{}: {}",
                args.join(" "),
                String::from_utf8_lossy(&o.stderr)
            );
            assert!(
                o.stdout.is_empty(),
                "{}: success prints nothing",
                args.join(" ")
            );
        }
        /// A run that must fail with this exact GNU message and status 1.
        fn err(&self, args: &[&str], message: &str) {
            let o = self.r(args);
            assert_eq!(
                String::from_utf8_lossy(&o.stderr),
                format!("link: {message}\n"),
                "{}",
                args.join(" ")
            );
            assert_eq!(o.code, 1, "{}", args.join(" "));
        }
        fn inode(&self, p: &str) -> (u64, u64) {
            use std::os::unix::fs::MetadataExt;
            let m = std::fs::symlink_metadata(self.dir.join(p)).expect("stat");
            (m.dev(), m.ino())
        }
        fn nlink(&self, p: &str) -> u64 {
            use std::os::unix::fs::MetadataExt;
            std::fs::symlink_metadata(self.dir.join(p))
                .expect("stat")
                .nlink()
        }
    }

    /// Spec card §7 pitfall 6: success makes the two names one file — same device and
    /// inode, link count 2, the bytes shared — and prints nothing.
    #[test]
    fn a_success_makes_one_file_of_two_names() {
        let t = T::new("basic");
        t.write("a", "x\n");
        t.ok(&[&t.at("a"), &t.at("b")]);
        assert_eq!(t.inode("a"), t.inode("b"));
        assert_eq!(t.nlink("a"), 2);
        assert_eq!(std::fs::read(t.dir.join("b")).unwrap(), b"x\n");
    }

    /// Spec card §7 pitfall 7: FILE1 a symbolic link — the new name is a hard link to
    /// the link itself, not to what it leads to (Linux `link(2)` does not follow).
    #[test]
    fn a_symlink_source_is_linked_as_itself() {
        let t = T::new("symlink");
        t.write("a", "x\n");
        t.symlink("a", "lk");
        t.ok(&[&t.at("lk"), &t.at("h")]);
        assert_eq!(t.inode("lk"), t.inode("h"));
        assert_eq!(t.nlink("lk"), 2, "the link itself, with its own count");
        assert!(
            std::fs::symlink_metadata(t.dir.join("h"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    /// Spec card §7 pitfall 3: a missing FILE1 — `cannot create link 'x' to 'nonexist'`,
    /// the new name first, status 1.
    #[test]
    fn a_missing_source_is_reported() {
        let t = T::new("missing");
        t.err(
            &[&t.at("nonexist"), &t.at("x")],
            &format!(
                "cannot create link '{}' to '{}': No such file or directory",
                t.at("x"),
                t.at("nonexist")
            ),
        );
        assert!(
            t.dir.join("x").symlink_metadata().is_err(),
            "nothing is created"
        );
    }

    /// Spec card §7 pitfall 4: an existing FILE2 is never replaced.
    #[test]
    fn an_existing_destination_is_never_replaced() {
        let t = T::new("exists");
        t.write("s", "s\n");
        t.write("t", "t\n");
        t.err(
            &[&t.at("s"), &t.at("t")],
            &format!(
                "cannot create link '{}' to '{}': File exists",
                t.at("t"),
                t.at("s")
            ),
        );
        assert_eq!(std::fs::read(t.dir.join("t")).unwrap(), b"t\n");
        // the same name twice: the second is an EEXIST of the first
        t.write("f", "f\n");
        t.err(
            &[&t.at("f"), &t.at("f")],
            &format!(
                "cannot create link '{}' to '{}': File exists",
                t.at("f"),
                t.at("f")
            ),
        );
    }

    /// Spec card §7 pitfall 5: a directory cannot be hard-linked — `EPERM` from the
    /// kernel, in GNU's words.
    #[test]
    fn a_directory_source_is_refused_by_the_kernel() {
        let t = T::new("dir");
        t.mkdir("d");
        t.err(
            &[&t.at("d"), &t.at("dd")],
            &format!(
                "cannot create link '{}' to '{}': Operation not permitted",
                t.at("dd"),
                t.at("d")
            ),
        );
    }

    /// An empty operand name is an empty pathname: `ENOENT`, as the core's `check`
    /// answers it (04 §8), in the same message shape.
    #[test]
    fn an_empty_operand_is_enoent() {
        let t = T::new("empty");
        t.write("a", "x\n");
        let a = t.at("a");
        t.err(
            &[&a, ""],
            &format!("cannot create link '' to '{a}': No such file or directory"),
        );
        t.err(
            &["", &t.at("x")],
            &format!(
                "cannot create link '{}' to '': No such file or directory",
                t.at("x")
            ),
        );
    }

    /// `--help`/`--version` print and create nothing (measured against GNU).
    #[test]
    fn help_and_version_print_and_stop() {
        let t = T::new("display");
        t.write("a", "x\n");
        let o = t.r(&["--help"]);
        assert_eq!(o.code, 0);
        let help = String::from_utf8_lossy(&o.stdout).into_owned();
        assert!(help.contains("Usage: link FILE1 FILE2"));
        let o = t.r(&["--version"]);
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout)
                .starts_with("link (gvnix, GNU coreutils compatible) 9.4\n")
        );
        // even with a pair that would link
        let o = t.r(&["--help", &t.at("a"), &t.at("nope")]);
        assert_eq!(o.code, 0);
        assert!(t.dir.join("nope").symlink_metadata().is_err());
    }
}
