use gvnix_applet_api::AuthFs;
use gvnix_applet_api::prelude::*;
use std::io;

use crate::args::MktempArgs;

/// lib/tempname.c:198-213 (`try_tempname_len`): at least `TMP_MAX` attempts, and running
/// out of them is reported as `EEXIST` (lib/tempname.c:268-270).
const ATTEMPTS: usize = 238_328;

/// errno numbers as the pinned reference has them (asm-generic/errno.h on Linux), so that
/// `error_text` prints the system's message and `ErrRecordExt::io` carries the name
/// (04 §8) — as `applets/mkdir/src/run.rs:24` and `applets/find/src/run.rs:979` do.
const EEXIST: i32 = 17;
/// gnulib counts an `EOVERFLOW` from `lstat` as "the name exists" (lib/tempname.c:145).
const EOVERFLOW: i32 = 75;

fn errno(code: i32) -> io::Error {
    io::Error::from_raw_os_error(code)
}

/// GNU's `quote (template)` in the one diagnostic that names a path (mktemp.c:309-310, :320-321).
fn quote_bytes(b: &[u8]) -> String {
    quote_name(
        crate::platform::path_from_bytes(b).as_os_str(),
        QuoteStyle::Locale,
    )
}

/// Create one temporary file or directory and print its name (spec card §1).
///
/// The shape is GNU's: `mktemp.c:303-324` calls `mkdtemp_len`/`mkstemp_len`, which are
/// `gen_tempname_len` (lib/tempname.c:171-183) → `try_tempname_len` (lib/tempname.c:188-271):
/// build a candidate by replacing the X's with letters of the 62-character alphabet, try to
/// create it, and try again while the name exists. Upstream does the same through the
/// `tempfile` crate, which is not available here (04 §1) and which rebuilds the name from a
/// prefix/suffix split rather than editing the path bytes — see UPSTREAM.md.
pub fn run(a: &MktempArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // Production draws from the OS CSPRNG and from nothing else: no argument, option or
    // environment variable reaches the loop (`--seed`/`GVNIX_SEED` pin `RunCtx::rng`, which
    // is never used here — review round 1, Finding 1). The loop itself is `create_with`,
    // which takes the draw as a parameter so that its retry and end-of-attempts branches
    // can be run by tests (review round 2, Finding 4).
    create_with(a, ctx.fs(), io, &mut || ctx.secure_u64(), &mut || {
        ctx.cancelled()
    })
}

/// [`run`] with the source of names and the cancellation flag given as parameters.
///
/// `draw` is called once per attempt; `Err` means the entropy itself failed. `create_with`
/// is private and the only production caller is `run` above, which passes
/// `|| ctx.secure_u64()`; nothing in the argument parser, the environment or the plan can
/// supply a different one. A test may therefore script the sequence of names without the
/// applet ever having a non-secure or settable source of names.
fn create_with(
    a: &MktempArgs,
    fs: &AuthFs,
    io: &mut StageIo,
    draw: &mut dyn FnMut() -> io::Result<u64>,
    cancel: &mut dyn Fn() -> bool,
) -> Result<Status, RunError> {
    let mut name: Vec<u8> = Vec::with_capacity(a.path.len());
    let mut have_name = false;
    for _ in 0..ATTEMPTS {
        if cancel() {
            return Ok(Status::cancelled());
        }
        // No entropy: report it like a failed create (see `candidate`).
        if let Err(e) = candidate(a, draw, &mut name) {
            report_create_error(a, io, &e);
            return Ok(io.status());
        }
        match attempt(a, fs, &name) {
            Ok(()) => {
                have_name = true;
                break;
            }
            // the name is taken: another attempt (lib/tempname.c:258-265)
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                // mktemp.c:308-311 and 302-306: `failed to create … via template …`,
                // silent with `-q`, and the status is 1 either way.
                report_create_error(a, io, &e);
                return Ok(io.status());
            }
        }
    }
    if !have_name {
        // every candidate existed: GNU sets EEXIST and reports it the same way
        report_create_error(a, io, &errno(EEXIST));
        return Ok(io.status());
    }

    // mktemp.c:328: `puts (dest_name)`, and mktemp's own `close_stream (stdout)` right
    // after it (:315) — the write is buffered, so the failure of a full or closed stdout
    // only shows when the buffer goes out. Flushing here is what GNU does at that point,
    // and it is what lets us see the error before deciding what to do about the file.
    let mut flow = io.out().bytes(&name);
    if flow == Flow::Continue {
        flow = io.out().bytes(b"\n");
    }
    if flow == Flow::Continue {
        flow = io.out().flush();
    }
    if flow == Flow::Stop {
        // The name did not reach the output, so the file we made would be left behind with
        // nothing to clean it up: GNU removes it (`mktemp.c:331-338`, and upstream's
        // `test_write_error_removes_the_temporary_{file,directory}`). Taking the error
        // keeps the core from reporting it as well; `-q` reports it not at all, which is
        // GNU's `if (!suppress_file_err)` around the `error (0, saved_errno, "write error")`.
        if let Some(e) = io.out().take_error() {
            if !a.dry_run {
                let p = crate::platform::path_from_bytes(&name);
                let _ = if a.make_dir {
                    fs.remove_dir(&p)
                } else {
                    fs.remove_file(&p)
                };
            }
            if a.quiet {
                io.set_failed(1);
            } else {
                // `error (0, saved_errno, _("write error"))` (mktemp.c:335-336): the errno's
                // text is part of the message; the record carries it again as errno/code
                // (04 §8).
                let _ = io.err_record(
                    ErrRecord::new(
                        crate::Mktemp::META.name,
                        format!("write error: {}", error_text(&e)),
                    )
                    .io(&e),
                );
            }
        }
        return Ok(io.status());
    }
    Ok(io.status())
}

/// The candidate for one attempt: the TEMPLATE with its X's replaced, as
/// `try_tempname_len` rewrites `XXXXXX = &tmpl[len - x_len - suffixlen]` in place
/// (lib/tempname.c:237-256). `Err` means the entropy itself failed: no name was drawn and
/// nothing was created, and `create_with` answers it the way it answers a failed create.
fn candidate(
    a: &MktempArgs,
    draw: &mut dyn FnMut() -> io::Result<u64>,
    out: &mut Vec<u8>,
) -> Result<(), io::Error> {
    // The X's come from `RunCtx::secure_u64`, which is what `run` passes as `draw`: the
    // operating system's CSPRNG, which `--seed`/`GVNIX_SEED` never replaces (api-0.49).
    // Card §7 pitfall 2 asks for a secure
    // generator, and GNU draws from `getrandom` (lib/tempname.c:92-97, `random_bits`).
    // `RunCtx::rng` is SplitMix64, whose output function is invertible, so one 10-character
    // name reveals its state and a seed pins every name: a temporary name must not be
    // predictable that way. `mktemp_suffix` rejects draws above the last multiple of 62^10,
    // which is gnulib's `BIASED_MIN` (lib/tempname.c:225-226, :243-256).
    let mut err: Option<io::Error> = None;
    let letters = gnu::mktemp_suffix(a.x_len, &mut || match draw() {
        Ok(v) => v,
        Err(e) => {
            if err.is_none() {
                err = Some(e);
            }
            0
        }
    });
    if let Some(e) = err {
        return Err(e);
    }
    out.clear();
    out.extend_from_slice(&a.path[..a.x_start]);
    // `gnu::mktemp_suffix` is the core's generator over gnulib's `letters[]`
    // (lib/tempname.c:150-152).
    out.extend_from_slice(letters.as_bytes());
    out.extend_from_slice(&a.path[a.x_start + a.x_len..]);
    Ok(())
}

/// One attempt. `Err(AlreadyExists)` means "the name is taken, try another"; any other
/// error ends the run with GNU's diagnostic.
fn attempt(a: &MktempArgs, fs: &AuthFs, name: &[u8]) -> Result<(), io::Error> {
    let p = crate::platform::path_from_bytes(name);
    if a.dry_run {
        // `try_nocreate` (lib/tempname.c:140-148): an `lstat` that finds anything (or
        // fails with EOVERFLOW) is EEXIST; ENOENT means the name is free. A directory that
        // cannot be searched is an error — measured: `mktemp -u -p nw fXXX` answers
        // `failed to create file via template ‘nw/fXXX’: Permission denied`, while
        // `mktemp -u -p /nonexistent` succeeds with the name.
        match fs.metadata(&p, false) {
            Ok(_) => Err(errno(EEXIST)),
            Err(e) if e.raw_os_error() == Some(EOVERFLOW) => Err(errno(EEXIST)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    } else if a.make_dir {
        // `try_dir` (lib/tempname.c:134-138): `mkdir (tmpl, S_IRUSR|S_IWUSR|S_IXUSR)` — 0700,
        // from which the run's umask removes what it removes (measured: umask 077 keeps
        // 700, umask 777 gives 0). Card §7.1.
        fs.create_dir(&p, Some(0o700), false)
    } else {
        // `try_file` (lib/tempname.c:125-132): `open (O_RDWR|O_CREAT|O_EXCL, 0600)`, the
        // mode subject to the umask (measured: umask 077 keeps 600, umask 777 gives 0).
        // The handle goes out of scope here, which is `close (fd)`.
        fs.open_write(
            &p,
            WriteOpts {
                create: true,
                exclusive: true,
                mode: Some(0o600),
                ..Default::default()
            },
        )
        .map(|_h| ())
    }
}

/// mktemp.c:308-311 / 302-306: `error (0, errno, "failed to create file via template %s",
/// quote (template))`, with the TEMPLATE as it was before the X's — never a half-random
/// name. The record carries the errno and code (04 §8) and sets the status to 1; `-q`
/// says nothing and still fails (measured).
fn report_create_error(a: &MktempArgs, io: &mut StageIo, e: &io::Error) {
    if a.quiet {
        io.set_failed(1);
        return;
    }
    let what = if a.make_dir { "directory" } else { "file" };
    let _ = io.err_record(
        ErrRecord::new(
            crate::Mktemp::META.name,
            format!(
                "failed to create {what} via template {}: {}",
                quote_bytes(&a.path),
                error_text(e)
            ),
        )
        .path(&crate::platform::path_from_bytes(&a.path))
        .io(e),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A scratch directory of our own, named as `applets/mkdir/src/run.rs:597-601` names
    /// them (the process id is part of the name, so two runs cannot collide), plus a `Drop`
    /// that removes the whole directory when the test ends — also when it fails, because
    /// `Drop` runs while the panic unwinds. The gate must leave nothing in `/tmp` (review
    /// round 2, Finding 3): at `2b2e4c0` nine of these directories survived every run.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let d = std::env::temp_dir()
                .join(format!("gvnix-mktemp-run-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).expect("scratch dir");
            Scratch(d)
        }

        /// The directory as text, for a `-p` argument.
        fn arg(&self) -> String {
            self.0.display().to_string()
        }

        /// A path inside the scratch directory.
        fn child(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        /// What the directory holds (a run that must create nothing leaves it empty).
        fn entries(&self) -> Vec<PathBuf> {
            let mut v: Vec<PathBuf> = std::fs::read_dir(&self.0)
                .expect("read_dir")
                .map(|e| e.expect("entry").path())
                .collect();
            v.sort();
            v
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // Everything the runs created, including a `-p` tree and a probe directory. A
            // failure here is not the test's: the next run removes the same name first.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn env_run(args: &[&str], env: &[(&str, &str)]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run_env::<crate::Mktemp>(args, b"", env)
    }

    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        env_run(args, &[])
    }

    fn text(b: &[u8]) -> String {
        String::from_utf8_lossy(b).into_owned()
    }

    fn name_of(o: &gvnix_applet_api::testing::RunOutput) -> String {
        text(&o.stdout).trim_end().to_owned()
    }

    // ---- the scripted draw (review round 2, Finding 4) --------------------------------
    //
    // `create_with` takes its source of names as a parameter, so a test can say which names
    // the loop is offered. `run` always passes `|| ctx.secure_u64()`; the parameter is
    // private and is not reachable from an argument, an option or the environment, so these
    // tests do not give the shipped binary a second, weaker source of names.

    /// Two draws, hence two different names, for a template of any length. Both are below
    /// `gnu::mktemp_suffix`'s rejection limit, so one draw yields one candidate.
    const DRAW_A: u64 = 1;
    const DRAW_B: u64 = 2;

    /// The name a template `prefix` + `x_len` X's gets from `draw`: the test and the applet
    /// call the same core generator, so the candidates are known without pinning anything
    /// the applet can be given.
    fn name_for_draw(dp: &str, prefix: &str, x_len: usize, draw: u64) -> String {
        format!("{dp}/{prefix}{}", gnu::mktemp_suffix(x_len, &mut || draw))
    }

    /// A stage context for the scripted-draw runs: the scratch directory as cwd, no stage
    /// environment, and a cancellation flag that stays false.
    fn ctx_for_dir(s: &Scratch) -> RunCtx {
        RunCtx::new(s.0.clone(), Default::default(), 0, Default::default())
    }

    /// A byte sink the test can read back (the `testing` harness keeps its own private).
    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Sink {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("sink lock").extend_from_slice(b);
            Ok(b.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn taken(sink: &Sink) -> Vec<u8> {
        sink.0.lock().expect("sink lock").clone()
    }

    /// What a scripted-draw run produced — the same three things `env_run` reports.
    struct Drawn {
        code: u8,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    }

    /// Parse `args`, then run the create loop with `draw` as its only source of names.
    fn create_drawn(
        args: &[&str],
        ctx: &RunCtx,
        draw: &mut dyn FnMut() -> io::Result<u64>,
    ) -> Drawn {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        let (out, err) = (Sink::default(), Sink::default());
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(out.clone()),
            Box::new(err.clone()),
        );
        let status = create_with(&a, ctx.fs(), &mut io, draw, &mut || false).expect("create_with");
        Drawn {
            code: status.as_u8(),
            stdout: taken(&out),
            stderr: taken(&err),
        }
    }

    /// The name is random and stays random: a test learns it from the run's own output.
    /// api-0.49: names come from the OS CSPRNG, which no seed replaces.
    #[test]
    fn a_file_is_created_and_its_name_is_printed() {
        let s = Scratch::new("file");
        let dp = s.arg();
        let out = r(&["-p", &dp, "fXXX"]);
        assert_eq!(out.code, 0, "{}", text(&out.stderr));
        let name = name_of(&out);
        assert_eq!(name.len(), dp.len() + "/fXXX".len(), "{name}");
        assert!(name.starts_with(&format!("{dp}/f")), "{name}");
        let p = Path::new(&name);
        assert!(p.is_file(), "{name} was not created");
        assert_eq!(std::fs::read(p).expect("read"), b"", "the file is empty");
    }

    /// Names are never reproducible: `--seed`/`GVNIX_SEED` pin `RunCtx::rng` and do not
    /// touch `RunCtx::secure_u64` (api-0.49, review Finding 1). The generator behind `rng`
    /// is SplitMix64, whose output function is invertible, so a seeded run would know every
    /// temporary name in advance.
    #[test]
    fn a_seed_does_not_pin_a_name() {
        let s = Scratch::new("seed");
        let dp = s.arg();
        let names: Vec<String> = (0..2)
            .map(|_| {
                let out = env_run(&["-u", "-p", &dp, "sXXXXXXXXXX"], &[("GVNIX_SEED", "1")]);
                assert_eq!(out.code, 0, "{}", text(&out.stderr));
                name_of(&out)
            })
            .collect();
        assert_ne!(names[0], names[1], "GVNIX_SEED pinned the name");
        for n in &names {
            // of the right shape, and not the name a seed would have given
            assert!(n.starts_with(&format!("{dp}/s")), "{n}");
            assert_eq!(n.len(), dp.len() + "/s".len() + 10, "{n}");
            assert!(
                n[dp.len() + 2..].bytes().all(|c| c.is_ascii_alphanumeric()),
                "{n}"
            );
        }
    }

    /// Card §7.1: mode 0600 for a file, 0700 for a directory, minus the run's umask
    /// (measured in the reference: umask 077 keeps both, umask 777 makes both 0).
    #[test]
    fn the_mode_is_0600_or_0700_minus_the_umask() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let s = Scratch::new("modes");
            let dp = s.arg();
            let out = r(&["-p", &dp, "mXXXX"]);
            assert_eq!(out.code, 0, "{}", text(&out.stderr));
            let f = std::fs::metadata(name_of(&out))
                .expect("stat")
                .permissions()
                .mode()
                & 0o7777;
            let out = r(&["-d", "-p", &dp, "mdXXXX"]);
            assert_eq!(out.code, 0, "{}", text(&out.stderr));
            let dmode = std::fs::metadata(name_of(&out))
                .expect("stat")
                .permissions()
                .mode()
                & 0o7777;
            // the umask of this test process, taken the way `mkdir`'s test does (it may
            // not be changed from a test thread)
            let probe = s.child("probe");
            std::fs::create_dir(&probe).expect("probe dir");
            let pm = std::fs::metadata(&probe)
                .expect("stat")
                .permissions()
                .mode()
                & 0o777;
            let umask = 0o777 & !pm;
            assert_eq!(f & 0o7777, 0o600 & !umask, "u+rw minus the umask");
            assert_eq!(dmode & 0o7777, 0o700 & !umask, "u+rwx minus the umask");
        }
    }

    /// `-u` prints a name and creates nothing — including in a directory that does not
    /// exist, where GNU succeeds because `try_nocreate` only asks whether the name is
    /// free (measured: `mktemp -u -p /nonexistent` → the name, exit 0).
    #[test]
    fn dry_run_creates_nothing() {
        let s = Scratch::new("dry");
        let dp = s.arg();
        let out = r(&["-u", "-p", &dp, "uXXX"]);
        assert_eq!(out.code, 0, "{}", text(&out.stderr));
        assert!(!Path::new(&name_of(&out)).exists(), "a file was created");
        let missing = s.child("nope");
        let out = r(&["-u", "-p", &missing.display().to_string(), "uXXX"]);
        assert_eq!(out.code, 0, "{}", text(&out.stderr));
        assert!(name_of(&out).contains("/nope/u"), "{}", name_of(&out));

        // with `-u` a name that exists is a collision: another attempt (try_nocreate).
        // This run does not force the collision — with 4 X's the chance of drawing the
        // taken name again is 1 in 62⁴ — it only shows that the names differ. The loop
        // itself is driven by `the_second_candidate_is_used_when_the_first_is_taken`.
        let first = r(&["-u", "-p", &dp, "cXXXX"]);
        assert_eq!(first.code, 0, "{}", text(&first.stderr));
        std::fs::write(name_of(&first), b"x").expect("take the name");
        let again = r(&["-u", "-p", &dp, "cXXXX"]);
        assert_eq!(again.code, 0, "{}", text(&again.stderr));
        assert_ne!(again.stdout, first.stdout, "the taken name was reused");
        assert!(!Path::new(&name_of(&again)).exists(), "a file was created");
    }

    /// Two runs in a row do not reuse a name, and both create a real file. It does not
    /// force a collision: with 4 X's the second run draws the first one's name by chance
    /// once in 62⁴. The retry loop itself is `create_with`'s, and it is tested through the
    /// scripted draw below (review round 2, Finding 4 — the old name of this test,
    /// `a_taken_name_is_retried`, promised a retry this run does not arrange).
    #[test]
    fn a_second_run_does_not_reuse_the_first_name() {
        let s = Scratch::new("retry");
        let dp = s.arg();
        let first = r(&["-p", &dp, "rXXX"]);
        assert_eq!(first.code, 0, "{}", text(&first.stderr));
        let name = name_of(&first);
        assert!(Path::new(&name).is_file(), "{name} not created");
        let again = r(&["-p", &dp, "rXXX"]);
        assert_eq!(again.code, 0, "{}", text(&again.stderr));
        assert_ne!(again.stdout, first.stdout, "the same name twice");
        assert!(Path::new(&name_of(&again)).is_file());
        // both runs created a file, and nothing else
        assert_eq!(s.entries().len(), 2, "leftovers: {:?}", s.entries());
    }

    /// The loop's `AlreadyExists` → next-attempt branch (`lib/tempname.c:258-265`): the
    /// first candidate is taken, so the second one is created and printed. With `-u` the
    /// same sequence answers `try_nocreate`'s `lstat` instead, and creates nothing.
    #[test]
    fn the_second_candidate_is_used_when_the_first_is_taken() {
        for (extra, creates) in [
            (Vec::<String>::new(), true),
            (vec!["-u".to_string()], false),
        ] {
            let s = Scratch::new("retry-loop");
            let dp = s.arg();
            let mut args = extra.clone();
            args.extend(["-p".to_string(), dp.clone(), "rXXXX".to_string()]);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let first = name_for_draw(&dp, "r", 4, DRAW_A);
            let second = name_for_draw(&dp, "r", 4, DRAW_B);
            assert_ne!(first, second);
            std::fs::write(&first, b"taken").expect("take the first candidate");
            let ctx = ctx_for_dir(&s);
            let mut draws = 0usize;
            let out = create_drawn(&args, &ctx, &mut || {
                draws += 1;
                Ok(if draws == 1 { DRAW_A } else { DRAW_B })
            });
            assert_eq!(out.code, 0, "{args:?}: {}", text(&out.stderr));
            assert_eq!(draws, 2, "{args:?}: the taken name costs one more attempt");
            assert_eq!(
                text(&out.stdout).trim_end(),
                second,
                "{args:?}: the second candidate is the one printed"
            );
            assert!(
                Path::new(&first).is_file(),
                "{args:?}: the taken name was left alone"
            );
            assert_eq!(
                std::fs::metadata(&second).is_ok(),
                creates,
                "{args:?}: a real run creates the name, `-u` creates nothing"
            );
        }
    }

    /// Every attempt draws the same taken name, so the loop runs out `ATTEMPTS` and reports
    /// `EEXIST` as gnulib does: `errno = EEXIST` after the loop (`lib/tempname.c:268-270`),
    /// printed by `error (0, errno, "failed to create file via template %s", …)`
    /// (`src/mktemp.c:309-311`). Measured against the reference by filling all 62³ names of
    /// a 3-X template in a directory and running `/usr/bin/mktemp -p dir 'tXXX'`:
    /// `mktemp: failed to create file via template ‘<dir>/tXXX’: File exists`, exit 1
    /// (`-u` answers the same words).
    #[test]
    fn running_out_of_attempts_is_gnus_file_exists_error() {
        let s = Scratch::new("retry-exhaust");
        let dp = s.arg();
        let only = name_for_draw(&dp, "e", 4, DRAW_A);
        std::fs::write(&only, b"").expect("take the only candidate");
        let ctx = ctx_for_dir(&s);
        let mut draws = 0usize;
        let out = create_drawn(&["-p", &dp, "eXXXX"], &ctx, &mut || {
            draws += 1;
            Ok(DRAW_A)
        });
        assert_eq!(draws, ATTEMPTS, "one draw per attempt");
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"", "no name is printed");
        assert_eq!(
            text(&out.stderr),
            format!("mktemp: failed to create file via template ‘{dp}/eXXXX’: File exists\n")
        );
    }

    /// A draw that fails is a create failure, with the errno's own text (review round 1,
    /// Finding 1; round 2, Finding 4 makes it testable — no applet can arrange a failing
    /// `getrandom(2)`). `run` never falls back to `ctx.rng()`, and nothing is created.
    /// The reference's words for an errno at that point are `error (0, errno, "failed to
    /// create file via template %s", …)`, i.e. the errno's `strerror`; `-q` says nothing
    /// and still exits 1 (`mktemp.c:302-306`).
    #[test]
    fn a_failed_draw_is_reported_like_a_failed_create() {
        const EIO: i32 = 5; // asm-generic/errno.h, as the `EEXIST`/`EOVERFLOW` above
        let s = Scratch::new("draw-error");
        let dp = s.arg();
        let ctx = ctx_for_dir(&s);
        for (args, says) in [
            (
                vec!["-p", &dp, "dXXXX"],
                format!(
                    "mktemp: failed to create file via template ‘{dp}/dXXXX’: Input/output error\n"
                ),
            ),
            (vec!["-q", "-p", &dp, "dXXXX"], String::new()),
        ] {
            let mut draws = 0usize;
            let out = create_drawn(&args, &ctx, &mut || {
                draws += 1;
                Err(errno(EIO))
            });
            assert_eq!(out.code, 1, "{args:?}");
            assert_eq!(draws, 1, "{args:?}: the first failed draw ends the run");
            assert_eq!(out.stdout, b"", "{args:?}");
            assert_eq!(text(&out.stderr), says, "{args:?}");
            assert!(s.entries().is_empty(), "{args:?}: nothing was created");
        }
    }

    /// Every I/O error carries its errno and code (04 §8), so `--err_E='errno = "ENOENT"'`
    /// can route it; the text is GNU's and names the TEMPLATE, not a candidate name.
    #[test]
    fn errors_are_gnus_and_carry_the_errno() {
        let s = Scratch::new("errors");
        let missing = s.child("nope");
        let mp = missing.display().to_string();
        let mp = mp.as_str();
        for (args, what) in [
            (vec!["-p", mp], "file"),
            (vec!["-d", "-p", mp], "directory"),
        ] {
            let a: Vec<&str> = args;
            let out = r(&a);
            assert_eq!(out.code, 1, "{a:?}");
            let e = text(&out.stderr);
            let want = format!(
                "mktemp: failed to create {what} via template ‘{mp}/tmp.XXXXXXXXXX’: \
                 No such file or directory\n"
            );
            assert_eq!(e, want, "{a:?}");
            assert_eq!(out.stdout, b"", "{a:?}");
        }
        // `-q`: nothing at all, still exit 1 (measured)
        let out = r(&["-q", "-p", mp]);
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"");
        assert_eq!(out.stderr, b"", "quiet says nothing");
    }

    /// A directory that cannot be searched is EACCES for both the create and the `-u`
    /// check (measured against the reference: `-p nw fXXX`, `-u -p nw fXXX`).
    #[test]
    fn an_unsearchable_directory_is_permission_denied() {
        #[cfg(unix)]
        {
            let s = Scratch::new("eacces");
            let locked = s.child("nw");
            std::fs::create_dir(&locked).expect("mkdir");
            std::fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o000))
                .expect("chmod");
            let lp = locked.display().to_string();
            let lp = lp.as_str();
            for args in [vec!["-p", lp, "fXXX"], vec!["-u", "-p", lp, "fXXX"]] {
                let out = r(&args);
                assert_eq!(out.code, 1, "{args:?}");
                assert_eq!(
                    text(&out.stderr),
                    format!(
                        "mktemp: failed to create file via template ‘{lp}/fXXX’: \
                         Permission denied\n"
                    ),
                    "{args:?}"
                );
            }
            std::fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o700))
                .expect("chmod back");
        }
    }

    /// `--suffix` and a TEMPLATE that keeps literal X's: the replacement is found from the
    /// end of the path (measured: `mktemp --suffix=XX aXXX` keeps one X and adds `XX`).
    #[test]
    fn the_name_keeps_the_literal_x_of_the_template() {
        let s = Scratch::new("suffix");
        let dp = s.arg();
        let out = r(&["--suffix=XX", "-p", &dp, "aXXX"]);
        assert_eq!(out.code, 0, "{}", text(&out.stderr));
        let name = name_of(&out);
        assert!(name.starts_with(&format!("{dp}/a")), "{name}");
        assert!(name.ends_with("XX"), "{name}");
        assert_eq!(name.len(), dp.len() + "/aXXXXX".len(), "{name}");
        assert!(Path::new(&name).is_file());
    }

    /// A TEMPLATE whose suffix has a trailing separator reaches the file system, because
    /// GNU's `last_component("b/")` is `"b/"` (basename-lgpl.c:29-50): the error is the
    /// kernel's `EISDIR`, named with the TEMPLATE as typed (measured:
    /// `mktemp -p sdir aXXXb/` → `… ‘sdir/aXXXb/’: Is a directory`).
    #[test]
    fn a_trailing_slash_in_the_suffix_is_the_file_systems_answer() {
        let s = Scratch::new("slash");
        let dp = s.arg();
        let out = r(&["-p", &dp, "aXXXb/"]);
        assert_eq!(out.code, 1);
        assert_eq!(
            text(&out.stderr),
            format!(
                "mktemp: failed to create file via template ‘{dp}/aXXXb/’: \
                 Is a directory\n"
            )
        );
    }
}
