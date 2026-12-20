use gvnix_applet_api::prelude::*;

// Spec card §5: which actions this applet emits for which invocation. The mapping is
// *exactly* the card's §5 table; the tests below are the card's rows restated.
//
// The plan walks the operands the same way `run()` does (`plan::leading_dirs` is the same
// rule `run()` applies), so the manifest names the same paths the run will touch.

use crate::args::InstallArgs;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "install.read",
        class: ActionClass::Read,
        doc: "read each SOURCE",
    },
    ActionDef {
        name: "install.write",
        class: ActionClass::Write,
        doc: "write each destination; -m sets the mode",
    },
    ActionDef {
        name: "install.create_dir",
        class: ActionClass::Write,
        doc: "create each directory -d/-D creates",
    },
    ActionDef {
        name: "install.set_owner",
        class: ActionClass::Admin,
        doc: "set ownership of each destination (-o/-g, super-user only)",
    },
    ActionDef {
        name: "install.exec",
        class: ActionClass::Exec,
        doc: "run the strip program (-s)",
    },
];

/// The sources of the copy: every operand when `-d` is off and no `-t`, the `-t` directory
/// aside. Returns `None` for `-d` (no source is read then).
pub fn sources(a: &InstallArgs) -> Option<Vec<PathBuf>> {
    if a.directory || a.operands.is_empty() {
        return None;
    }
    if let Some(_t) = &a.target_directory {
        return Some(a.operands.iter().map(PathBuf::from).collect());
    }
    // without -t the last operand is the destination
    Some(
        a.operands[..a.operands.len() - 1]
            .iter()
            .map(PathBuf::from)
            .collect(),
    )
}

/// The destinations: for `-t`, the directory itself once; otherwise the last operand
/// (`-d`: every operand, `-D`/copy: the last one).
pub fn destinations(a: &InstallArgs) -> Vec<PathBuf> {
    if a.directory {
        return a.operands.iter().map(PathBuf::from).collect();
    }
    if let Some(t) = &a.target_directory {
        return vec![PathBuf::from(t)];
    }
    match a.operands.len() {
        0 => vec![],
        n => vec![PathBuf::from(&a.operands[n - 1])],
    }
}

/// The leading directories `-D` creates: the parent of each destination, except the
/// last path component (`install.c`'s `create_desired_directory` rule). For `-t` with
/// `-D` the target directory itself is created (`UPSTREAM.md`, `directory()`).
fn leading_dirs(a: &InstallArgs) -> Vec<PathBuf> {
    if a.directory || a.operands.is_empty() {
        return vec![];
    }
    if let Some(t) = &a.target_directory {
        let p = PathBuf::from(t);
        // -D -t DIR: DIR itself is created (upstream directory(): all components).
        return vec![p];
    }
    destinations(a)
        .iter()
        .filter_map(|d| {
            d.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
        })
        .collect()
}

/// Spec card §5, row by row:
///
/// * `install.read` Read — one source.
/// * `install.write` Write — every destination; attrs mode.
/// * `install.create_dir` Write — every directory `-d`/`-D` creates.
/// * `install.set_owner` Admin — every destination, attrs uid, gid, when `-o`/`-g`.
/// * `install.exec` Exec — the strip program, when `-s`.
///
/// The card's table has exactly these five rows, so a backup is **not** a declared action:
/// the `-b` rename happens inside the write flow (`NOTES.md`).
pub fn actions(a: &InstallArgs, _: &PlanCtx) -> Vec<Action> {
    let mut out = Vec::new();
    let mut push = |act: Action| out.push(act);

    if let Some(srcs) = sources(a) {
        let mut act = Action::new("install.read");
        for s in srcs {
            act = act.resource(Resource::Path(s));
        }
        push(act);
    }

    let dests = destinations(a);
    if !dests.is_empty() {
        let mut act = Action::new("install.write");
        if let Some(mode) = &a.mode {
            act = act.attr("mode", Value::from(mode.as_str()));
        }
        for d in &dests {
            act = act.resource(Resource::Path(d.clone()));
        }
        push(act);
    }

    let mut dirs: Vec<PathBuf> = vec![];
    if a.directory {
        dirs.extend(dests.iter().cloned());
    } else {
        dirs.extend(leading_dirs(a));
    }
    if !dirs.is_empty() {
        let mut act = Action::new("install.create_dir");
        for d in &dirs {
            act = act.resource(Resource::Path(d.clone()));
        }
        push(act);
    }

    if a.owner.is_some() || a.group.is_some() {
        let mut act = Action::new("install.set_owner");
        if let Some(o) = &a.owner {
            act = act.attr("uid", Value::from(o.as_os_str()));
        }
        if let Some(g) = &a.group {
            act = act.attr("gid", Value::from(g.as_os_str()));
        }
        for d in &dests {
            act = act.resource(Resource::Path(d.clone()));
        }
        push(act);
    }

    if a.strip {
        let prog = a
            .strip_program
            .clone()
            .unwrap_or_else(|| OsString::from("strip"));
        push(Action::new("install.exec").resource(Resource::Path(std::path::PathBuf::from(prog))));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::ctx_for;

    fn a(args: &[&str]) -> InstallArgs {
        let m = crate::args::matches_for(args);
        crate::args::parse(&m, &ctx_for(args)).expect("parse")
    }

    fn find(as_: &[Action], name: &str) -> Option<Action> {
        as_.iter().find(|i| i.name == name).cloned()
    }

    fn has(as_: &[Action], name: &str) -> bool {
        as_.iter().any(|i| i.name == name)
    }

    /// The card's first row: a source is read.
    #[test]
    fn one_source_is_read() {
        let x = a(&["a", "b"]);
        let act = actions(&x, &PlanCtx::default());
        let r = find(&act, "install.read").unwrap();
        assert_eq!(r.resources.len(), 1);
    }

    /// "every source" with several sources, and `-t`: all operands.
    #[test]
    fn many_sources_and_t() {
        let x = a(&["a", "b", "c", "d"]);
        assert_eq!(
            find(&actions(&x, &PlanCtx::default()), "install.read")
                .unwrap()
                .resources
                .len(),
            3
        );
        let x = a(&["-t", "dir", "a", "b"]);
        assert_eq!(
            find(&actions(&x, &PlanCtx::default()), "install.read")
                .unwrap()
                .resources
                .len(),
            2
        );
    }

    /// "-d: no source" — nothing is read.
    #[test]
    fn d_reads_nothing() {
        let x = a(&["-d", "a/b"]);
        assert!(!has(&actions(&x, &PlanCtx::default()), "install.read"));
    }

    /// The write action names every destination and carries the mode.
    #[test]
    fn write_names_destinations_and_mode() {
        let x = a(&["-m", "640", "-t", "dir", "a", "b"]);
        let w = find(&actions(&x, &PlanCtx::default()), "install.write").unwrap();
        assert_eq!(w.resources.len(), 1);
        assert_eq!(w.attrs, vec![("mode", Value::from("640"))]);
        let x = a(&["a", "b"]);
        let w = find(&actions(&x, &PlanCtx::default()), "install.write").unwrap();
        assert!(w.attrs.is_empty());
    }

    /// create_dir: `-d` names every operand, `-D` the leading directories.
    #[test]
    fn create_dir_set() {
        let x = a(&["-d", "a/b", "c"]);
        let d = find(&actions(&x, &PlanCtx::default()), "install.create_dir").unwrap();
        assert_eq!(d.resources.len(), 2);
        let x = a(&["-D", "s", "a/b/c/dst"]);
        let d = find(&actions(&x, &PlanCtx::default()), "install.create_dir").unwrap();
        assert_eq!(d.resources.len(), 1);
        assert_eq!(d.resources[0], Resource::Path("a/b/c".into()));
    }

    /// set_owner: `-o`/`-g` with the uid/gid attributes, on every destination.
    #[test]
    fn set_owner_set() {
        let x = a(&["-o", "usr", "-g", "grp", "a", "b"]);
        let s = find(&actions(&x, &PlanCtx::default()), "install.set_owner").unwrap();
        assert_eq!(s.resources.len(), 1);
        assert_eq!(
            s.attrs,
            vec![("uid", Value::from("usr")), ("gid", Value::from("grp"))]
        );
        let x = a(&["a", "b"]);
        assert!(!has(&actions(&x, &PlanCtx::default()), "install.set_owner"));
    }

    /// exec: `-s` names the strip program.
    #[test]
    fn exec_set() {
        let x = a(&["-s", "a", "b"]);
        let e = find(&actions(&x, &PlanCtx::default()), "install.exec").unwrap();
        assert_eq!(e.resources, vec![Resource::Path("strip".into())]);
        let x = a(&["-s", "--strip-program", "/usr/bin/true", "a", "b"]);
        let e = find(&actions(&x, &PlanCtx::default()), "install.exec").unwrap();
        assert_eq!(e.resources, vec![Resource::Path("/usr/bin/true".into())]);
        assert!(!has(
            &actions(&a(&["a", "b"]), &PlanCtx::default()),
            "install.exec"
        ));
    }

    /// The order of the list follows the operand roles (read, then write, then the rest).
    /// Card §5 has five rows and no backup action, so `-b` adds nothing here.
    #[test]
    fn order() {
        let x = a(&["-s", "-b", "a", "b"]);
        let names: Vec<&str> = actions(&x, &PlanCtx::default())
            .iter()
            .map(|i| i.name)
            .collect();
        assert_eq!(names, ["install.read", "install.write", "install.exec"]);
        assert!(!has(&actions(&x, &PlanCtx::default()), "install.backup"));
    }
}
