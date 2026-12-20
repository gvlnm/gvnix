use gvnix_applet_api::prelude::*;

/// The single row of the spec card's Actions table (§5): `realpath.read`, class `Read`,
/// with `Path(each operand)`. Every mode of the tool reads the file system — even the
/// lexical `-s` and `-m` ones ask `stat` for the components that must exist
/// (`src/canonicalize.rs`), and `--relative-to`/`--relative-base` canonicalize their DIR
/// too — so no flag changes what the applet does, and the actions never change.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "realpath.read",
    class: ActionClass::Read,
    doc: "resolve each FILE operand and write it; read --relative-to/--relative-base too",
}];

/// The actions of this invocation, exactly as spec card §5 maps them: `always` →
/// `realpath.read` with every FILE operand as a `Path` resource. `-q` suppresses the
/// *messages* about a path (realpath.c:214), not the reading of it; `--relative-to` adds
/// a path the stage reads, which the operands of the invocation already are (realpath.c:245
/// canonicalizes the option value with the same code), so it appears here as a path
/// resource too.
pub fn actions(a: &crate::args::RealpathArgs, _: &PlanCtx) -> Vec<Action> {
    let mut paths: Vec<OsString> = a.files.clone();
    // The option values are read from the file system before any operand is printed
    // (realpath.c:243-270), so they belong to what this invocation touches. `-` is a file
    // name for `realpath`, so `files` (not `paths`, which skips `-`, 04 §5) keeps it.
    for rel in a.relative_to.iter().chain(a.relative_base.iter()) {
        paths.push(rel.clone());
    }
    vec![Action::new("realpath.read").files(&paths)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(a: &[&str]) -> crate::args::RealpathArgs {
        crate::args::parse(&crate::args::matches_for(a), &crate::args::ctx_for(a)).expect("parse")
    }

    fn resources(a: &[&str]) -> Vec<Resource> {
        actions(&args_of(a), &PlanCtx::default())
            .pop()
            .map(|x| x.resources)
            .unwrap_or_default()
    }

    /// G3 item 2, spec card §5 row 1: one `realpath.read`, with the operands as paths, in
    /// order — including a `-` operand, which is a file name here.
    #[test]
    fn always_one_read_action_with_the_operands_as_paths() {
        let r = resources(&["a"]);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0], Resource::Path(PathBuf::from("a")));
        assert_eq!(
            resources(&["a", "b", "-"]),
            vec![
                Resource::Path(PathBuf::from("a")),
                Resource::Path(PathBuf::from("b")),
                Resource::Path(PathBuf::from("-")),
            ]
        );
        // an empty operand is still a path the applet looks at (GNU: ENOENT)
        assert_eq!(resources(&[""]), vec![Resource::Path(PathBuf::new())]);
        // no flag changes the action's name or class
        for a in [
            &["-e", "x"][..],
            &["-m", "x"][..],
            &["-s", "x"][..],
            &["-L", "x"][..],
            &["-P", "x"][..],
            &["-q", "-z", "x"][..],
            &["--", "-z"][..],
        ] {
            let acts = actions(&args_of(a), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{a:?}");
            assert_eq!(acts[0].name, "realpath.read", "{a:?}");
            assert!(acts[0].attrs.is_empty(), "{a:?}");
            assert!(MANIFEST.iter().any(|d| d.name == acts[0].name));
        }
    }

    /// `--relative-to`/`--relative-base` name a path the stage reads before any operand.
    #[test]
    fn relative_options_add_their_directory_as_a_path() {
        let r = resources(&["--relative-to=d", "x"]);
        assert_eq!(
            r,
            vec![
                Resource::Path(PathBuf::from("x")),
                Resource::Path(PathBuf::from("d")),
            ]
        );
        let r = resources(&["--relative-base=b", "x"]);
        assert!(r.contains(&Resource::Path(PathBuf::from("b"))));
    }

    #[test]
    fn manifest_matches_the_spec_card_row() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "realpath.read");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.is_empty());
    }
}
