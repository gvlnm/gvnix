//! The run: digest each operand with the BSD or the System V algorithm and print one line
//! per operand, exactly as the core's `checksum` module does for `cksum -a bsd|sysv` (08 §2:
//! the input is read chunk by chunk, never whole, `bounded_memory: true`).
//!
//! The two algorithms are the core's (`gvnix_applet_api::checksum::Algo::Bsd`/`Algo::Sysv`);
//! what is `sum`'s own is the line: the sum printed `%05u` and the block count `%5u` for BSD
//! (`output_bsd`, sum.c), `%u %u` for System V (`output_sysv`), and the name only when the
//! command line named files (spec card §7). Each message cites the `src/sum.c` (9.4) line it
//! comes from.

use gvnix_applet_api::checksum::{Algo, Digest};
use gvnix_applet_api::prelude::*;

use crate::args::{Display, SumArgs, help_text, version_text};
use crate::schema::SUM;

pub fn run(a: &SumArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: glibc exits from inside its option loop, so nothing else is
    // looked at. The text is GNU's own for `--help` and gvnix's for `--version`.
    match a.display {
        Some(Display::Help) => {
            io.out().bytes(help_text().as_bytes());
            Ok(io.status())
        }
        Some(Display::Version) => {
            io.out().bytes(version_text().as_bytes());
            Ok(io.status())
        }
        None => compute(a, ctx, io),
    }
}

/// Which of the fields the output port still presents. A projection can drop any of them
/// (04 §2.2: `run()` reads the settled mask from `Output::schema()`), and `RowBuilder`
/// refuses a field that is not present.
struct Slots {
    file: bool,
    hash: bool,
    algo: bool,
    size: bool,
}

fn slots(io: &mut StageIo) -> Slots {
    let s = io.out().schema();
    Slots {
        file: s.is_present(SUM::FILE),
        hash: s.is_present(SUM::HASH),
        algo: s.is_present(SUM::ALGO),
        size: s.is_present(SUM::SIZE),
    }
}

/// The checksum as the row holds it: GNU's `output_bsd` prints the sum `%05u`, `output_sysv`
/// `%u`, so the BSD form is zero-padded to five and the System V one is plain.
fn hash_of(algo: Algo, sum: u32) -> String {
    match algo {
        Algo::Bsd => format!("{sum:05}"),
        _ => format!("{sum}"),
    }
}

/// The block count of the size column: `output_sysv` 512-byte and `output_bsd` 1024-byte
/// blocks, rounded up (sum.c).
fn blocks_of(algo: Algo, size: u64) -> u64 {
    match algo {
        Algo::Sysv => size.div_ceil(512),
        Algo::Bsd => size.div_ceil(1024),
        _ => size,
    }
}

/// `main` + the option loop's compute path (src/sum.c): one line per operand, in operand
/// order.
fn compute(a: &SumArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let algo = if a.sysv { Algo::Sysv } else { Algo::Bsd };
    let s = slots(io);
    let ops = io.open_operands(ctx, &a.operands);
    for op in ops {
        let (name, mut input) = match op {
            Ok(op) => (op.name, op.input),
            Err(e) => {
                // `sum: <name>: <strerror>`, then the next operand (a missing file does not
                // stop the run; spec card §7 pitfall 4).
                io.soft_error(e.path(), e.io());
                continue;
            }
        };
        // The digest, fed chunk by chunk: the input is never held whole (08 §2).
        let mut h = algo.hasher();
        let mut chunks = input.chunks();
        let mut failed = None;
        loop {
            match chunks.next_chunk() {
                None => break,
                Some(Err(e)) => {
                    // The read of a directory ends here, with `Is a directory` (spec card
                    // §7 pitfall 5).
                    failed = Some(e);
                    break;
                }
                Some(Ok(b)) => h.update(b),
            }
            // 04 §4: cancellation is checked as the work goes on, not only between operands.
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
        }
        if let Some(e) = failed {
            io.soft_error(Path::new(&name), &e);
            continue;
        }
        let Digest::Sum { sum, size } = h.finish() else {
            // `Algo::Bsd`/`Algo::Sysv` always finish as a sum; a `Bytes` digest here would
            // be a bug, not an input (the "internal:" pattern, applets/cut).
            return Err(RunError::Other(
                "internal: the BSD and System V algorithms finish as a sum".into(),
            ));
        };
        // One row, handed over as it is made: the line is flushed at itself, as the
        // checksum family does, so a reader sees each line as GNU's line-buffered stdout
        // writes it.
        let mut b = io.out().row();
        if s.file {
            b = b.set(SUM::FILE, Value::from(name.as_encoded_bytes()));
        }
        if s.hash {
            b = b.set(SUM::HASH, Value::from(hash_of(algo, sum)));
        }
        if s.algo {
            b = b.set(SUM::ALGO, Value::from(algo.name()));
        }
        if s.size {
            b = b.set(SUM::SIZE, Value::U64(blocks_of(algo, size)));
        }
        // `Flow::Stop` means the reader is gone (a `head` downstream, an `EPIPE` on the
        // process's own stdout): the run ends there and the core reports it — 141 for the
        // pipe, a write error otherwise (04 §4).
        if b.emit() == Flow::Stop || io.out().flush() == Flow::Stop {
            break;
        }
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::{Authz, Registration, RunCtx, StageIo};
    use std::io::Write;
    use std::path::{Path, PathBuf};

    /// A scratch directory, removed with the test that made it (`cksum`'s harness).
    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A fresh scratch directory for this test, under the temp directory.
    fn dir(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("gvnix-sum-unit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        Dir(d)
    }

    impl Dir {
        fn path(&self) -> &Path {
            &self.0
        }
        fn write(&self, name: &str, data: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::write(&p, data).expect("write");
            p
        }
        fn mkdir(&self, name: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(&p).expect("mkdir");
            p
        }
    }

    #[derive(Clone, Default)]
    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl Sink {
        fn take(&self) -> Vec<u8> {
            self.0.lock().expect("sink").clone()
        }
    }
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("sink").extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// What a run produced.
    struct Out {
        code: u8,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    }
    impl Out {
        fn err(&self) -> String {
            String::from_utf8_lossy(&self.stderr).into_owned()
        }
    }

    /// A run of `sum` in `cwd`, with `stdin` as its input (`cksum`'s harness, for this applet).
    fn run(args: &[&str], cwd: &Path, stdin: &[u8]) -> Out {
        let applet = Registration::new::<crate::Sum>().applet();
        let mut argv: Vec<OsString> = vec!["sum".into()];
        argv.extend(args.iter().map(|a| OsString::from(*a)));
        let out = Sink::default();
        let err = Sink::default();
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(stdin.to_vec())),
            Box::new(out.clone()),
            Box::new(err.clone()),
        );
        let mut ctx = RunCtx::new(
            cwd.to_path_buf(),
            Default::default(),
            1_767_225_600_000_000_000,
            Default::default(),
        )
        .with_authz(Arc::new(Authz::allow_all()));
        let code = applet.main(argv, &mut ctx, &mut io);
        drop(io);
        Out {
            code,
            stdout: out.take(),
            stderr: err.take(),
        }
    }

    /// Spec card §7 pitfall 1: `printf 'hello\n' | sum` is `36979     1`, `sum -s` is `542 1`.
    #[test]
    fn the_two_algorithms() {
        let d = dir("two");
        let out = run(&[], d.path(), b"hello\n");
        assert_eq!(out.code, 0, "stderr: {}", out.err());
        assert_eq!(out.stdout, b"36979     1\n", "BSD stdin");
        let out = run(&["-s"], d.path(), b"hello\n");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"542 1\n", "System V stdin");
    }

    /// A named file is summed and named; the sum matches the same bytes on the stage input.
    #[test]
    fn a_file_is_summed_and_named() {
        let d = dir("file");
        d.write("h.txt", "hello\n");
        let out = run(&["h.txt"], d.path(), b"");
        assert_eq!(out.code, 0, "stderr: {}", out.err());
        assert_eq!(out.stdout, b"36979     1 h.txt\n");
        let out = run(&["-s", "h.txt"], d.path(), b"");
        assert_eq!(out.stdout, b"542 1 h.txt\n");
    }

    /// Spec card §7 pitfall 2: an operand named `-` is named `-`; no operand is not named.
    #[test]
    fn the_name_follows_the_operands() {
        let d = dir("name");
        let out = run(&["-"], d.path(), b"hello\n");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"36979     1 -\n");
    }

    /// Two operands give two lines, in operand order; a repeated operand is summed twice.
    #[test]
    fn operands_in_order_and_repeated() {
        let d = dir("multi");
        d.write("a.txt", "hello\n");
        d.write("b.txt", "hello\n");
        let out = run(&["a.txt", "b.txt"], d.path(), b"");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"36979     1 a.txt\n36979     1 b.txt\n");
        let out = run(&["a.txt", "a.txt"], d.path(), b"");
        assert_eq!(out.stdout, b"36979     1 a.txt\n36979     1 a.txt\n");
    }

    /// Spec card §7 pitfall 3: the last of `-r`/`-s` wins.
    #[test]
    fn the_last_of_r_and_s_wins() {
        let d = dir("wins");
        let out = run(&["-sr"], d.path(), b"hello\n");
        assert_eq!(out.stdout, b"36979     1\n", "-sr is BSD");
        let out = run(&["-rs"], d.path(), b"hello\n");
        assert_eq!(out.stdout, b"542 1\n", "-rs is System V");
    }

    /// Spec card §7 pitfall 4: a missing file is reported, the other files are still summed.
    #[test]
    fn a_missing_file_does_not_stop_the_run() {
        let d = dir("missing");
        d.write("a.txt", "hello\n");
        let out = run(&["nonexist", "a.txt"], d.path(), b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stdout, b"36979     1 a.txt\n",
            "the other file is still summed"
        );
        assert!(
            out.err().contains("nonexist: No such file or directory"),
            "{}",
            out.err()
        );
    }

    /// Spec card §7 pitfall 5: a directory is `Is a directory`, exit 1.
    #[test]
    fn a_directory_is_an_error() {
        let d = dir("directory");
        let sub = d.mkdir("sub");
        let out = run(&[sub.to_str().unwrap()], d.path(), b"");
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty(), "{:?}", out.stdout);
        assert!(out.err().contains("Is a directory"), "{}", out.err());
    }

    /// An empty input is `00000     0` for BSD and `0 0` for System V.
    #[test]
    fn an_empty_input() {
        let d = dir("empty");
        let out = run(&[], d.path(), b"");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"00000     0\n");
        let out = run(&["-s"], d.path(), b"");
        assert_eq!(out.stdout, b"0 0\n");
        // an empty file, named
        d.write("e.txt", "");
        let out = run(&["e.txt"], d.path(), b"");
        assert_eq!(out.stdout, b"00000     0 e.txt\n");
        let out = run(&["-s", "e.txt"], d.path(), b"");
        assert_eq!(out.stdout, b"0 0 e.txt\n");
    }

    /// The block count rounds up: 1 KiB is one BSD block, 512 B is one System V block.
    #[test]
    fn the_block_counts() {
        let d = dir("blocks");
        let data = vec![b'a'; 1500];
        d.write("f.bin", std::str::from_utf8(&data).unwrap());
        // 1500 bytes: bsd div_ceil(1500,1024)=2, sysv div_ceil(1500,512)=3
        let out = run(&["f.bin"], d.path(), b"");
        assert!(out.stdout.ends_with(b"     2 f.bin\n"), "{:?}", out.stdout);
        let out = run(&["-s", "f.bin"], d.path(), b"");
        assert!(out.stdout.ends_with(b" 3 f.bin\n"), "{:?}", out.stdout);
    }

    /// `--help` and `--version` write their texts and exit 0.
    #[test]
    fn display_writes_bytes() {
        let d = dir("display");
        let out = run(&["--help"], d.path(), b"");
        assert_eq!(out.code, 0);
        assert!(
            out.stdout
                .starts_with(b"Usage: sum [OPTION]... [FILE]...\n")
        );
        let out = run(&["--version"], d.path(), b"");
        assert_eq!(out.code, 0);
        assert!(
            out.stdout
                .starts_with(b"sum (gvnix, GNU coreutils compatible) 9.4\n")
        );
    }

    /// The pure helpers: the sum as printed and the block count.
    #[test]
    fn the_helpers() {
        assert_eq!(hash_of(Algo::Bsd, 542), "00542");
        assert_eq!(hash_of(Algo::Bsd, 36979), "36979");
        assert_eq!(hash_of(Algo::Sysv, 542), "542");
        assert_eq!(blocks_of(Algo::Bsd, 1500), 2);
        assert_eq!(blocks_of(Algo::Bsd, 1024), 1);
        assert_eq!(blocks_of(Algo::Bsd, 0), 0);
        assert_eq!(blocks_of(Algo::Sysv, 1500), 3);
        assert_eq!(blocks_of(Algo::Sysv, 512), 1);
    }
}
