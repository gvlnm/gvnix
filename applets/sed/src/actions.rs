use crate::args::{SedArgs, Src};
use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5); `sed.read` covers rows 1 and 4.
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "sed.read",
        class: ActionClass::Read,
        doc: "the input files (stdin without any), -f script files, and r/R files",
    },
    ActionDef {
        name: "sed.write_inplace",
        class: ActionClass::Write,
        doc: "-i: each input file is replaced (a temporary file in its directory, renamed over it)",
    },
    ActionDef {
        name: "sed.write",
        class: ActionClass::Write,
        doc: "w/W FILE and s///w FILE (not /dev/stdout, /dev/stderr); a -f script's are checked when opened",
    },
];

fn special(f: &OsStr) -> bool {
    matches!(
        f.as_encoded_bytes(),
        b"/dev/stdout" | b"/dev/stderr" | b"/dev/stdin"
    )
}

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &SedArgs, _: &PlanCtx) -> Vec<Action> {
    let mut read: Vec<OsString> = a.files.clone();
    for s in &a.srcs {
        if let Src::File(f) = s
            && f != "-"
        {
            read.push(f.clone());
        }
    }
    if let Some(p) = &a.program {
        for f in p.read_files.iter().chain(&p.rfiles) {
            if !special(f) && !read.contains(f) {
                read.push(f.clone());
            }
        }
    }
    let mut v = vec![Action::new("sed.read").paths(&read)];
    if a.in_place.is_some() {
        v.push(Action::new("sed.write_inplace").paths(&a.files));
    }
    if let Some(p) = &a.program {
        let w: Vec<OsString> = p.wfiles.iter().filter(|f| !special(f)).cloned().collect();
        if !w.is_empty() {
            v.push(Action::new("sed.write").paths(&w));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(v: &[&str]) -> Vec<(String, usize)> {
        let mut argv = vec!["sed"];
        argv.extend_from_slice(v);
        let m = crate::args::command().try_get_matches_from(argv).unwrap();
        let a = crate::args::parse(&m, &ParseCtx::default()).unwrap();
        actions(&a, &PlanCtx::default())
            .into_iter()
            .map(|x| (x.name.to_string(), x.resources.len()))
            .collect()
    }

    #[test]
    fn the_actions_table() {
        assert_eq!(acts(&["p", "f"]), [("sed.read".to_string(), 1)]);
        assert_eq!(acts(&["p"]), [("sed.read".to_string(), 0)]);
        assert_eq!(
            acts(&["-i", "p", "a", "b"])[1],
            ("sed.write_inplace".to_string(), 2)
        );
        assert_eq!(
            acts(&["w out\ns/a/b/w out2", "f"])[1],
            ("sed.write".to_string(), 2)
        );
        assert_eq!(acts(&["w /dev/stdout", "f"]).len(), 1);
        assert_eq!(
            acts(&["r extra\nR more", "f"]),
            [("sed.read".to_string(), 3)]
        );
        for (n, _) in acts(&["-i", "w x", "f"]) {
            assert!(MANIFEST.iter().any(|d| d.name == n));
        }
    }
}
