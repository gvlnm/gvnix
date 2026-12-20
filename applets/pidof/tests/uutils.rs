//! Upstream tests ported from uutils (08 §4 step 9.2): **there are none to port.**
//!
//! `pidof` has no uutils implementation (`docs/applets/pidof.md` §1.1): the uutils/procps-ng
//! tree has a `pidof` that follows procps' rules, not the sysvinit ones Ubuntu 24.04 runs, so
//! neither its code nor its tests apply. The reference here is sysvinit 3.08's
//! `src/killall5.c`, which ships no test suite for `pidof` at all. UPSTREAM.md carries that
//! record; the GNU comparison is the namespace differential instead —
//! `cargo xtask procdiff pidof` over `tests/procdiff.yaml` (card §9), which runs
//! `/usr/bin/pidof` and `gvnix pidof` on one set of processes in one container.
//!
//! What this file does hold is the checks that need a *real* `/proc`, which the fixture cases
//! (`tests/golden/*.yaml` over `tests/fixtures/proc`) cannot be: a fixture's
//! `/proc/<pid>/exe` is a link the host's file system answers, and the running search is
//! itself a process only a live table contains. Every process here is one the test started,
//! and the test stops it (08 §2: stop only what you started).
//!
//! Run with `cargo xtask uutils-tests pidof`.

use gvnix_test::new_ucmd;

/// A live `sleep` this test owns, started under a name of the test's choosing.
struct Sleeper {
    child: std::process::Child,
}

impl Sleeper {
    /// `exec -a <name> sleep 30`: the process is a `sleep` whose first word is `name`, which
    /// is how the reference container's harness renames one (`tests/procdiff.yaml`).
    fn start(name: &str) -> Sleeper {
        let child = std::process::Command::new("bash")
            // With `bash -c script word`, `word` is the script's `$0`.
            .args(["-c", "exec -a \"$0\" sleep 30"])
            .arg(name)
            .spawn()
            .expect("start a sleeper");
        // Give it the moment it needs to be in `/proc`; `sleep 30` keeps it there.
        std::thread::sleep(std::time::Duration::from_millis(300));
        Sleeper { child }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The words of a run's stdout: pidof's line is pids separated by the `-d` character.
    fn words(args: &[&str]) -> Vec<String> {
        let out = new_ucmd!().args(args).run();
        String::from_utf8_lossy(out.stdout()) // lint: allow(lossy) test output
            .split([' ', '\n'])
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// The pids of a run, and the status it ended with.
    fn run(args: &[&str]) -> (Vec<String>, i32) {
        let out = new_ucmd!().args(args).run();
        (
            String::from_utf8_lossy(out.stdout()) // lint: allow(lossy) test output
                .split_whitespace()
                .map(str::to_string)
                .collect(),
            out.code(),
        )
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
#[cfg(target_os = "linux")]
fn finds_a_process_by_the_name_it_was_started_with() {
    // One name per test: the tests of a file run in parallel, and a name two of them share
    // would answer for both.
    let name = "gvnix-pidof-probe-name";
    let s = Sleeper::start(name);
    let found = Sleeper::words(&[name]);
    assert!(
        found.contains(&s.pid().to_string()),
        "{} not in {found:?}",
        s.pid()
    );
    // Not under the program it really is: the command line carries a name of its own, so the
    // `/proc/<pid>/stat` name is never consulted (killall5.c:835-859).
    assert!(
        !Sleeper::words(&["sleep"]).contains(&s.pid().to_string()),
        "the renamed sleeper {} answered to `sleep`",
        s.pid()
    );
}

#[test]
#[cfg(target_os = "linux")]
fn a_path_operand_finds_the_executable_it_names() {
    let s = Sleeper::start("gvnix-pidof-probe-path");
    // `/usr/bin/sleep` is the file the sleeper's `/proc/<pid>/exe` points at. A live link,
    // which is the one thing a fixture tree cannot offer.
    let found = Sleeper::words(&["/usr/bin/sleep"]);
    assert!(
        found.contains(&s.pid().to_string()),
        "{} not in {found:?}",
        s.pid()
    );
}

#[test]
#[cfg(target_os = "linux")]
fn the_search_is_not_exempt_from_its_own_rules() {
    // docs/applets/pidof.md §7.3 says "pidof never lists itself". It does: killall5 has no
    // comparison against its own pid anywhere in `main_pidof`, and the reference answers
    // `/usr/bin/pidof pidof` with its own pid (measured; NOTES.md). So a process whose first
    // word is `pidof` is found by that name, whatever it is.
    let s = Sleeper::start("pidof");
    let found = Sleeper::words(&["pidof"]);
    assert!(
        found.contains(&s.pid().to_string()),
        "the process named pidof ({}) is not in {found:?}",
        s.pid()
    );
}

#[test]
#[cfg(target_os = "linux")]
fn single_quiet_and_the_separator_are_the_reference_s() {
    let name = "gvnix-pidof-probe-flags";
    let s = Sleeper::start(name);
    let one = s.pid().to_string();

    // `-s`: one pid, and it is a pid of that name.
    assert_eq!(Sleeper::words(&["-s", name]), vec![one.clone()]);
    // `-q`: nothing at all, and the status still says "found" (killall5.c:1060-1073).
    assert_eq!(Sleeper::run(&["-q", name]), (Vec::new(), 0));
    // `-d ,`: the same pids, separated by one byte.
    assert_eq!(Sleeper::words(&["-d", ",", name]), vec![one.clone()]);
    // `-o` on that one pid leaves nothing, and nothing is exit 1 (killall5.c:1063, 1085).
    assert_eq!(Sleeper::run(&["-o", one.as_str(), name]), (Vec::new(), 1));
}

#[test]
fn an_unknown_option_exits_one_silently() {
    // Measured against sysvinit-utils 3.08-6ubuntu3: nothing on stdout, nothing on stderr
    // without a terminal (the text went to the system log), status 1.
    new_ucmd!()
        .args(&["-Q", "sleep"])
        .fails()
        .code_is(1)
        .no_output();
}
