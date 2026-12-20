use gvnix_applet_api::prelude::*;

/// Card §5, the whole table: `always` → `locate.read` (Read), resources
/// `Path(each database file)`, attrs `&[]`. Card §1 keeps the system database out of this
/// applet until the core's root-run query service exists (01 M5.7 "System `locate`"), so the
/// only place a default run may read is the caller's, and that is the only place named here.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "locate.read",
    class: ActionClass::Read,
    doc: "read one locate database file",
}];

/// The actions of this invocation: one `locate.read` per database §1 says the run will open,
/// in that order.
///
/// With `-d` the names are the ones the caller typed. Without it the run reads the newest
/// week of the user's place, and `PlanCtx` can see neither the environment nor the euid, so
/// the place the core's `snapshot::locate_dir(Place::User, …)` answers for is declared by its
/// own name — the shape `updatedb`'s weekly rows use (`updatedb/src/actions.rs`).
pub fn actions(a: &crate::args::LocateArgs, ctx: &PlanCtx) -> Vec<Action> {
    let _ = ctx;
    if a.display.is_some() {
        return Vec::new(); // `-h`/`-V` print and leave without opening anything
    }
    let mut paths: Vec<OsString> = Vec::new();
    for raw in &a.dbpaths {
        paths.push(crate::platform::path_from_bytes(raw).into_os_string());
    }
    if paths.is_empty() {
        // §1: the caller's place, and nothing else until the core's query service exists.
        paths.push(OsString::from("$GVNIX_HOME/locate"));
    }
    vec![Action::new("locate.read").paths(&paths)]
}

/// The paths of the first action, for the tests below.
#[cfg(test)]
fn resources(argv: &[&str]) -> Vec<PathBuf> {
    let act = &actions(&args(argv), &PlanCtx::default())[0];
    act.resources
        .iter()
        .map(|r| match r {
            Resource::Path(p) => p.clone(),
            _ => panic!("a path resource"),
        })
        .collect()
}

#[cfg(test)]
fn args(argv: &[&str]) -> crate::args::LocateArgs {
    let c = ParseCtx {
        prog: "locate".into(),
        args: argv.iter().skip(1).map(OsString::from).collect(),
        ..ParseCtx::default()
    };
    let m = crate::args::command()
        .try_get_matches_from(c.args.clone())
        .expect("clap accepts every word here");
    crate::args::parse(&m, &c).expect("parse")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §5: `-d a:b` is two databases, so two paths, in the order the run opens them.
    #[test]
    fn one_path_per_database_in_order() {
        assert_eq!(
            resources(&["locate", "-d", "/a.db:/b.db", "x"]),
            vec![PathBuf::from("/a.db"), PathBuf::from("/b.db")]
        );
        assert_eq!(
            resources(&["locate", "-d", "/a.db", "-d", "/b.db", "x"]),
            vec![PathBuf::from("/a.db"), PathBuf::from("/b.db")]
        );
    }

    /// A `-d` name is bytes, so a path that is not valid UTF-8 still names a resource: the
    /// plan the policy sees is the file the run will open.
    #[test]
    fn a_non_utf8_database_path_is_still_a_resource() {
        let p = resources(&["locate", "-d", "café.db", "x"]);
        assert_eq!(
            p[0].as_os_str().as_encoded_bytes(),
            "café.db".as_bytes(),
            "the -d bytes reach the plan unchanged"
        );
    }

    /// Without `-d` the action names the one place §1's default reads from: the caller's. The
    /// system place is not in the list, because the run does not open it (§1, NOTES.md).
    #[test]
    fn the_default_names_the_callers_place_only() {
        let v = actions(&args(&["locate", "x"]), &PlanCtx::default());
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "locate.read");
        assert_eq!(
            v[0].resources,
            vec![Resource::Path(PathBuf::from("$GVNIX_HOME/locate"))]
        );
    }

    /// `-h` prints and leaves: it opens no database, so it asks for nothing.
    #[test]
    fn help_asks_for_nothing() {
        assert!(actions(&args(&["locate", "-h"]), &PlanCtx::default()).is_empty());
    }

    #[test]
    fn every_action_is_in_the_manifest() {
        for argv in [&["locate", "x"][..], &["locate", "-d", "/a.db", "x"][..]] {
            for act in actions(&args(argv), &PlanCtx::default()) {
                assert_eq!(act.class, None, "the dispatcher fills the class");
                assert!(MANIFEST.iter().any(|d| d.name == act.name), "{}", act.name);
            }
        }
    }
}
