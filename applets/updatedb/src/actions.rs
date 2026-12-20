use gvnix_applet_api::prelude::*;

/// §5, row 1 ("always"): one `updatedb.read` on the database root — the whole subtree, by
/// its root, because the walk's shape is not something the policy can enumerate here, and
/// one `updatedb.write` on the database file. §5 says explicitly that no `setuid` and no
/// `elevate` appear in this table, and neither does `Resource::Proc`: the run keeps the
/// caller's identity, reads what the caller can read and leaves the files it made owned by
/// the caller.
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "updatedb.read",
        class: ActionClass::Read,
        doc: "walk the database root, reading the directories the caller may read",
    },
    ActionDef {
        name: "updatedb.read_conf",
        class: ActionClass::Read,
        doc: "read /etc/updatedb.conf, whose defaults the run starts from",
    },
    ActionDef {
        name: "updatedb.read_proc",
        class: ActionClass::Read,
        doc: "read the mount table, for --prune-bind-mounts and the pruned filesystem types",
    },
    ActionDef {
        name: "updatedb.write",
        class: ActionClass::Write,
        doc: "write the database file, temp file renamed into place",
    },
    ActionDef {
        name: "updatedb.prune",
        class: ActionClass::Delete,
        doc: "the weekly housekeeping: compress the older weeks past --plain, delete past --keep",
    },
];

/// The actions of this invocation, as §5's table maps them.
pub fn actions(a: &crate::args::UpdatedbArgs, ctx: &PlanCtx) -> Vec<Action> {
    let root = PathBuf::from(&a.root);
    // §5: `-U PATH` adds the root, in place of `/`; the default is the whole tree, which is
    // what the card's `/` row says the pattern is.
    let mut out = vec![Action::new("updatedb.read").paths(&slice1(root))];
    // plocate reads the config file before it looks at the command line
    // (`conf.cpp:624`), so a run that is not `-h`/`-V` reads it.
    if a.display.is_none() {
        out.push(
            Action::new("updatedb.read_conf").paths(&slice1(PathBuf::from(crate::conf::PATH))),
        );
    }
    // The mount table only when a prune asks which filesystem a directory is on.
    if a.prune_bind_mounts.unwrap_or(true) || !a.prune_fs.is_empty() {
        out.push(Action::new("updatedb.read_proc").paths(&slice1(PathBuf::from("/proc/mounts"))));
    }
    // The database, wherever §2 says it goes: the file `-o` named, or this week's file in
    // the place the caller's identity owns. `PlanCtx` has no view of the environment the
    // run will have, so the weekly case declares the directory the list lives in by the
    // only name the applet knows for it.
    // §5's write row: the file `-o` named, or the weekly file. The weekly file's
    // directory depends on the environment (`$GVNIX_HOME`) and the euid, which a plan-time
    // context cannot see, so the two places the core's `snapshot::locate_dir` answers for
    // are declared by their own names.
    match &a.output {
        Some(p) => out.push(Action::new("updatedb.write").paths(std::slice::from_ref(p))),
        None => out.push(
            Action::new("updatedb.write")
                .paths(&[
                    OsString::from("/var/lib/gvnix/locate"),
                    OsString::from("$GVNIX_HOME/locate"),
                ])
                .attr("weekly", Value::Bool(true)),
        ),
    }
    // §5's third row: only the default output has a week list to trim.
    if a.weekly_output() {
        out.push(
            Action::new("updatedb.prune")
                .paths(&[
                    OsString::from("/var/lib/gvnix/locate"),
                    OsString::from("$GVNIX_HOME/locate"),
                ])
                .attr("keep", a.keep as u64)
                .attr("plain", a.plain as u64),
        );
    }
    let _ = ctx;
    out
}

fn slice1(p: PathBuf) -> Vec<OsString> {
    vec![p.into_os_string()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(argv: &[&str]) -> crate::args::UpdatedbArgs {
        let c = ParseCtx {
            prog: "updatedb".into(),
            args: argv.iter().skip(1).map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        let m = crate::args::command()
            .try_get_matches_from(c.args.clone())
            .unwrap();
        crate::args::parse(&m, &c).expect("parse")
    }

    /// §5's first row: the default run reads `/` and writes a database.
    #[test]
    fn the_default_run_reads_the_whole_tree() {
        let a = args(&["updatedb"]);
        let act = actions(&a, &PlanCtx::default());
        let read = act
            .iter()
            .find(|x| x.name == "updatedb.read")
            .expect("read");
        assert_eq!(read.resources, vec![Resource::Path(PathBuf::from("/"))]);
        assert!(act.iter().any(|x| x.name == "updatedb.read_conf"));
        assert!(act.iter().any(|x| x.name == "updatedb.write"));
        // §5's third row: the default output carries the weekly housekeeping.
        assert!(act.iter().any(|x| x.name == "updatedb.prune"));
    }

    /// §5's `-U PATH` row: the root replaces `/`.
    #[test]
    fn a_root_replaces_the_pattern() {
        let a = args(&["updatedb", "-U", "/work/t"]);
        let act = actions(&a, &PlanCtx::default());
        let read = act
            .iter()
            .find(|x| x.name == "updatedb.read")
            .expect("read");
        assert_eq!(
            read.resources,
            vec![Resource::Path(PathBuf::from("/work/t"))]
        );
    }

    /// §5's `-o FILE` row: the write names the file.
    #[test]
    fn the_output_file_is_the_write_pattern() {
        let a = args(&["updatedb", "-o", "out.db"]);
        let act = actions(&a, &PlanCtx::default());
        let w = act
            .iter()
            .find(|x| x.name == "updatedb.write")
            .expect("write");
        assert_eq!(w.resources, vec![Resource::Path(PathBuf::from("out.db"))]);
        assert!(
            !act.iter().any(|x| x.name == "updatedb.prune"),
            "-o turns the weekly list off (§2)"
        );
    }

    /// §5's row for the mount table: only a run that prunes by filesystem asks for it.
    #[test]
    fn the_mount_table_is_read_only_when_a_prune_needs_it() {
        let a = args(&["updatedb", "--prune-bind-mounts", "no"]);
        assert!(
            !actions(&a, &PlanCtx::default())
                .iter()
                .any(|x| x.name == "updatedb.read_proc")
        );
        let a = args(&["updatedb", "-f", "tmpfs"]);
        assert!(
            actions(&a, &PlanCtx::default())
                .iter()
                .any(|x| x.name == "updatedb.read_proc")
        );
    }

    /// §5: no `setuid`, no `elevate`, no privilege-taking class in this table.
    #[test]
    fn the_table_claims_no_privilege() {
        assert!(
            crate::Updatedb::manifest().iter().all(|d| matches!(
                d.class,
                ActionClass::Read | ActionClass::Write | ActionClass::Delete
            )),
            "§2: per-user, no privilege"
        );
    }

    /// `-h` prints and leaves; it does not read the config file.
    #[test]
    fn help_reads_nothing() {
        let a = args(&["updatedb", "-h"]);
        assert!(
            !actions(&a, &PlanCtx::default())
                .iter()
                .any(|x| x.name == "updatedb.read_conf")
        );
    }
}
