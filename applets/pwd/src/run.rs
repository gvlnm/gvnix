use std::path::Path;

use gvnix_applet_api::prelude::*;

use crate::args::{Display, Mode};
use crate::upstream::paths::{logical_path, physical_path};

// upstream: src/uu/pwd/src/pwd.rs (`uumain`, lines 99-137): the mode selection is
// upstream's `if physical … else if logical || POSIXLY_CORRECT … else physical`, with
// the last-of-`-L`/`-P` decision already made in `args::parse` (pitfall 5), the
// ignoring-and-warning-about operands (pitfall 4) and `println_verbatim` of the path.
pub fn run(
    a: &crate::args::PwdArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // `--help`/`--version` print and exit from inside the option loop (pwd.c:200-215
    // through glibc); the texts are `args::help_text`/`args::version_text`.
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

    // The card's §5 row: `pwd.read` on the current directory. The core has already
    // put the stage's directory on the plan; naming it is the read this applet does,
    // so refuse when the policy says no (04 §5).
    ctx.authorize_path(Path::new("."), ActionClass::Read)?;

    // Without an explicit `-L`/`-P`, `POSIXLY_CORRECT` makes the default logical
    // (pitfall 3; upstream reads it with `env::var`, here it is the stage's).
    let mode = a.mode.unwrap_or_else(|| {
        if ctx.env("POSIXLY_CORRECT").is_some() {
            Mode::Logical
        } else {
            Mode::Physical
        }
    });
    let cwd = match mode {
        Mode::Physical => physical_path(ctx),
        Mode::Logical => logical_path(ctx, ctx.env("PWD")),
    };

    // `\\?\` is a prefix Windows gives to paths under certain circumstances,
    // including when canonicalizing them; with the right extension trait we could
    // remove it losslessly, but we print lossily anyway (upstream, pwd.rs:124-131 —
    // its `#[cfg(windows)]` let, which 04 §6 keeps in `src/platform/windows.rs`; the
    // other platforms return the path unchanged).
    let cwd = crate::platform::strip_device_prefix(cwd);

    // Operands are ignored, but not silently (pitfall 4: GNU's
    // `error (0, 0, "ignoring non-option arguments")` — upstream's `show_error!` —
    // one line however many there are, and the exit status is untouched).
    if !a.operands.is_empty() && io.err().line(b"pwd: ignoring non-option arguments") == Flow::Stop
    {
        return Ok(Status::OK);
    }

    // `println_verbatim` (uucore): the raw bytes of the path, then `\n`.
    if io.out().line(cwd.as_os_str().as_encoded_bytes()) == Flow::Stop {
        return Ok(Status::OK);
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing;

    fn out(args: &[&str], env: &[(&str, &str)]) -> testing::RunOutput {
        testing::run_env::<crate::Pwd>(args, b"", env)
    }

    /// What the stage's cwd prints as, in an in-process run: [`testing::run_env`]
    /// builds the context with cwd `.`, which the applet prints unchanged (the
    /// golden suite and `xtask` run the binary in a real directory, where the core
    /// hands it an absolute path).
    fn here() -> String {
        ".".into()
    }

    #[test]
    fn default_prints_the_physical_name() {
        let o = out(&[], &[]);
        assert_eq!(o.code, 0);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{}\n", here()));
        assert!(o.stderr.is_empty());
    }

    /// The stage's directory through a link, for the two tests below: `/proc/self/cwd`
    /// on a system that has `/proc`, nothing anywhere else. A `#[cfg]` for that is not
    /// allowed outside `src/platform/` (04 §6), so this is a runtime question, the way
    /// `chown`'s `/proc/self/fd` helper asks it (`applets/chown/src/run.rs`).
    fn proc_self_cwd() -> Option<&'static str> {
        std::path::Path::new("/proc/self/cwd")
            .is_symlink()
            .then_some("/proc/self/cwd")
    }

    /// Pitfall 1 on the only link the harness can name without leaving the
    /// filesystem: `/proc/self/cwd` is the working directory through a link, and
    /// `-L` keeps it while `-P` does not. (The case of a directory entered through
    /// a user-made link is upstream's `symlinked_env` family, ported in
    /// `tests/uutils.rs`, and `pwd-physical`/`pwd-logical` in the golden suite.)
    #[test]
    fn proc_self_cwd_is_the_logical_name_of_the_same_directory() {
        let Some(link) = proc_self_cwd() else {
            return; // no `/proc/self/cwd` here (spec card §6: platform notes)
        };
        let o = out(&["-L"], &[("PWD", link)]);
        assert_eq!(o.code, 0);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{link}\n"));
        // `-P` never looks at `$PWD` at all.
        let o = out(&["-P"], &[("PWD", link)]);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{}\n", here()));
    }

    #[test]
    fn a_good_pwd_is_the_logical_name() {
        // the absolute path of the stage's directory, read the way GNU's valid_cwd
        // would find it: the same directory `/proc/self/cwd` names.
        let abs = std::env::current_dir().expect("process cwd");
        let abs = abs.to_string_lossy().into_owned();
        let o = out(&["-L"], &[("PWD", &abs)]);
        assert_eq!(o.code, 0);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{abs}\n"));
    }

    /// Pitfall 2: a `$PWD` that is wrong, relative, or carries `.`/`..` falls back
    /// to the physical name, silently; unset is the same.
    #[test]
    fn a_bad_pwd_falls_back_to_the_physical_name() {
        let abs = std::env::current_dir()
            .expect("process cwd")
            .to_string_lossy()
            .into_owned();
        for bad in ["/bogus", "relative", ".", "", &format!("{abs}/..")] {
            let o = out(&["-L"], &[("PWD", bad)]);
            assert_eq!(o.code, 0, "$PWD={bad:?}");
            assert_eq!(
                String::from_utf8_lossy(&o.stdout),
                format!("{}\n", here()),
                "$PWD={bad:?}"
            );
            assert!(o.stderr.is_empty(), "$PWD={bad:?}");
        }
        let o = out(&["-L"], &[]);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{}\n", here()));
    }

    /// Pitfall 3: `POSIXLY_CORRECT` makes the bare form logical; an explicit `-P`
    /// overrides it (measured in the reference image 2026-12-02, jobs j4/j5).
    #[test]
    fn posixly_correct_defaults_to_logical() {
        let Some(link) = proc_self_cwd() else {
            return;
        };
        let env = [("PWD", link), ("POSIXLY_CORRECT", "1")];
        let o = out(&[], &env);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{link}\n"));
        let o = out(&["-P"], &env);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{}\n", here()));
    }

    /// Pitfall 4: operands warn on stderr, print the directory, exit 0.
    #[test]
    fn operands_warn_and_are_ignored() {
        let o = out(&["x", "y"], &[]);
        assert_eq!(o.code, 0);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{}\n", here()));
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "pwd: ignoring non-option arguments\n"
        );
        // one line however many operands, and `--` does not silence it.
        let o = out(&["--", "x"], &[]);
        assert_eq!(o.code, 0);
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "pwd: ignoring non-option arguments\n"
        );
    }

    /// Pitfall 5 through the whole front end: the last of `-L`/`-P` wins.
    #[test]
    fn the_last_option_wins_through_run() {
        let Some(link) = proc_self_cwd() else {
            return;
        };
        let env = [("PWD", link)];
        let o = out(&["-P", "-L"], &env);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{link}\n"));
        let o = out(&["-L", "-P"], &env);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{}\n", here()));
        // a cluster takes its last letter too: `-PL` ends on `L`, `-LP` on `P`
        let o = out(&["-PL"], &env);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{link}\n"));
        let o = out(&["-LP"], &env);
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{}\n", here()));
    }
}
