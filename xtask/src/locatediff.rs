//! `cargo xtask locatediff <applet> [--self-check]` (01 M5.7): plocate and gvnix on the same
//! files. One container of the pinned image builds a fixed tree, then for every distinct
//! `updatedb:` argument list of `applets/<applet>/tests/locatediff.yaml` builds one
//! database with plocate's `updatedb` and one with gvnix's (`-U TREE -o DB ARGS…`, both
//! reading the image's `/etc/updatedb.conf`), and runs each case's `locate` arguments
//! against its pair: `locate -d g<N>.db ARGS` and `gvnix locate -d u<N>.db ARGS`. The
//! outputs, stderr and exit statuses must be equal; the updatedb runs themselves too.
//! Messages are compared with `plocate:` read as `locate:` (the reference prints its own
//! program name).
//!
//! The databases differ in format (plocate's own, gvnix's sqlite snapshot), so this is the
//! only way to run both on one tree. `--self-check` runs plocate on both sides.

use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::process::Command;

/// The tree every case sees: plain names, case variants, glob characters in names, spaces,
/// a newline, non-ASCII, hidden entries, prunable directories, deep paths, symlinks, an
/// unreadable directory, and byte-order neighbours (`B`, `Z`, `_u`, `a`).
pub const TREE: &str = r#"
set -e
t=/work/t
mkdir -p $t/Docs/sub $t/src $t/.git/objects $t/node_modules/x $t/deep/a/b/c/d $t/Ünï \
  "$t/sp ace" $t/B $t/a $t/locked
touch $t/Docs/Readme.md $t/Docs/sub/notes.txt $t/src/main.rs $t/src/lib.rs $t/src/Main.RS \
  $t/.git/objects/ab12 $t/.hidden $t/node_modules/x/index.js $t/deep/a/b/c/d/leaf \
  $t/Ünï/fïlé "$t/sp ace/a b" $t/B/z $t/_u $t/Z $t/a/1 "$t/star*name" "$t/q?mark" \
  "$t/br[ack]et" "$t/back\\slash" "$t/new
line" $t/locked/secret
ln -s src $t/link-to-src
ln -s /nonexistent $t/dangling
chmod 000 $t/locked
"#;

#[derive(serde::Deserialize)]
struct Cases {
    cases: Vec<Case>,
}

#[derive(serde::Deserialize)]
struct Case {
    id: String,
    /// `updatedb` arguments after `-U TREE -o DB` (both sides); none by default.
    #[serde(default)]
    updatedb: Vec<String>,
    /// `locate` arguments after `-d DB`; none: the case compares only the two updatedb
    /// runs (`updatedb`'s own matrix, before `locate` exists).
    args: Option<Vec<String>>,
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The comparison form of one side's block: the reference's program name read as
/// `locate`/`updatedb`.
pub fn normalize(out: &str) -> String {
    out.replace("plocate: ", "locate: ")
}

pub fn has_matrix(applet: &str) -> bool {
    crate::ws::root()
        .join(format!("applets/{applet}/tests/locatediff.yaml"))
        .exists()
}

pub fn run(applet: &str, self_check: bool) -> Result<bool> {
    // the applet's matrix, or the core's draft before the applet exists
    let mut file = crate::ws::root().join(format!("applets/{applet}/tests/locatediff.yaml"));
    if !file.exists() {
        file = crate::ws::root().join(format!("tests/locatediff/{applet}.yaml"));
    }
    let text =
        std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    let cases: Cases = serde_norway::from_str(&text)?;
    let tag = crate::exec::ensure_image()?;
    let gvnix = if self_check {
        None
    } else {
        Some(crate::ws::gvnix_bin()?)
    };
    // one database pair per distinct updatedb argument list
    let mut dbs: BTreeMap<Vec<String>, usize> = BTreeMap::new();
    for c in &cases.cases {
        let n = dbs.len();
        dbs.entry(c.updatedb.clone()).or_insert(n);
    }
    let frame = |script: &mut String, key: &str, cmd: &str| {
        script.push_str(&format!(
            "echo '<<<{key}'; ( {cmd} ) 2>&1; echo \"rc=$?\"; echo '>>>'\n"
        ));
    };
    let mut script = String::from(TREE);
    script.push_str("set +e\nulimit -f 200000\n");
    for (args, n) in &dbs {
        let a: Vec<String> = args.iter().map(|x| quote(x)).collect();
        let a = a.join(" ");
        let theirs = format!("updatedb -U /work/t -o /work/g{n}.db {a}");
        frame(&mut script, &format!("gnu updatedb {n}"), &theirs);
        let ours = match gvnix {
            Some(_) => format!("exec -a updatedb /gvnix -U /work/t -o /work/u{n}.db {a}"),
            None => format!("updatedb -U /work/t -o /work/u{n}.db {a}"),
        };
        frame(&mut script, &format!("gvnix updatedb {n}"), &ours);
    }
    for c in &cases.cases {
        let Some(args) = &c.args else { continue };
        let n = dbs[&c.updatedb];
        let a: Vec<String> = args.iter().map(|x| quote(x)).collect();
        let a = a.join(" ");
        let theirs = format!("timeout 20 locate -d /work/g{n}.db {a}");
        let ours = match gvnix {
            // `exec -a` names the program it runs: `timeout`'s name would be `locate` and gvnix's
            // its path, so gvnix would not run as locate (found by locate's job 164)
            Some(_) => {
                format!("timeout 20 bash -c 'exec -a locate \"$@\"' _ /gvnix -d /work/u{n}.db {a}")
            }
            None => format!("timeout 20 locate -d /work/u{n}.db {a}"),
        };
        frame(&mut script, &format!("gnu {}", c.id), &theirs);
        frame(&mut script, &format!("gvnix {}", c.id), &ours);
    }
    let mut d = Command::new("docker");
    d.args(["run", "--rm", "--network", "none"]);
    // never root (owner, 2026-12-02): the caller's uid, with a scratch /work it owns
    let ug = crate::platform::uid_gid();
    let (uid, gid) = ug.split_once(':').unwrap_or(("1000", "1000"));
    d.args(["--user", &ug]);
    // plocate's updatedb gives its database to group plocate (fchown): the caller is in it
    d.args(["--group-add", "plocate"]);
    d.args([
        "--tmpfs",
        &format!("/work:rw,exec,size=4g,uid={uid},gid={gid},mode=0755"),
    ]);
    if let Some(b) = &gvnix {
        d.args(["-v", &format!("{}:/gvnix:ro", b.display())]);
    }
    let out = d
        .args([&tag, "bash", "-c", &script])
        .output()
        .context("running docker")?;
    if !out.status.success() {
        bail!(
            "locatediff container failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let text = String::from_utf8_lossy(&out.stdout);
    if std::env::var_os("LOCATEDIFF_SHOW").is_some() {
        println!("{text}");
    }
    let blocks = blocks(&text);
    let mut differ = 0;
    let mut total = 0;
    let mut check = |key: &str, label: &str| -> Result<()> {
        total += 1;
        let g = blocks.get(&format!("gnu {key}")).map_or("", String::as_str);
        // plocate itself must have run: a harness mistake must not pass as "same"
        if g.is_empty() || g.contains("rc=126\n") || g.contains("rc=127\n") {
            bail!("locatediff {applet}: {key} did not run the reference:\n{g}");
        }
        let u = blocks
            .get(&format!("gvnix {key}"))
            .map_or("", String::as_str);
        let (g, u) = (normalize(g), normalize(u));
        if g == u {
            println!("  same {key}");
        } else {
            differ += 1;
            println!("  DIFF {key} ({label})");
            let gl: Vec<&str> = g.lines().collect();
            let ul: Vec<&str> = u.lines().collect();
            for i in 0..gl.len().max(ul.len()).min(40) {
                match (gl.get(i), ul.get(i)) {
                    (Some(x), Some(y)) if x == y => {}
                    (x, y) => {
                        if let Some(x) = x {
                            println!("    - {x}");
                        }
                        if let Some(y) = y {
                            println!("    + {y}");
                        }
                    }
                }
            }
        }
        Ok(())
    };
    for (args, n) in &dbs {
        check(
            &format!("updatedb {n}"),
            &format!("updatedb {}", args.join(" ")),
        )?;
    }
    for c in &cases.cases {
        if let Some(args) = &c.args {
            check(&c.id, &args.join(" "))?;
        }
    }
    println!(
        "locatediff {applet}{}: {total} cases, {differ} different",
        if self_check { " (self-check)" } else { "" },
    );
    Ok(differ == 0)
}

fn blocks(text: &str) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    let mut cur: Option<String> = None;
    let mut buf = String::new();
    for l in text.split_inclusive('\n') {
        let bare = l.trim_end_matches('\n');
        if let Some(h) = bare.strip_prefix("<<<") {
            cur = Some(h.to_string());
            buf.clear();
        } else if bare == ">>>" {
            if let Some(k) = cur.take() {
                m.insert(k, std::mem::take(&mut buf));
            }
        } else if cur.is_some() {
            buf.push_str(l);
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_keep_newlines_and_nuls() {
        let t = "<<<gnu a\nx\0y\nnew\nline\nrc=0\n>>>\n<<<gvnix a\nrc=1\n>>>\n";
        let b = blocks(t);
        assert_eq!(b["gnu a"], "x\0y\nnew\nline\nrc=0\n");
        assert_eq!(b["gvnix a"], "rc=1\n");
        assert_eq!(normalize("plocate: no pattern\n"), "locate: no pattern\n");
    }
}
