//! `--snapshot NAME` / `--diff NAME` (01 M5.7, N4) at plan and run time: the options
//! checked, the file found, and what the query stage does with its applet's rows. The
//! storage, keys and differ are `gvnix_store::snapshot` (re-exported here and as
//! `gvnix_applet_api::snapshot`, so `updatedb`/`locate` write and read the same files).

pub use gvnix_applet_api::snapshot::*;
use gvnix_core::LogicalType;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Whether a file index's name is a week's (`2026-W52`), which `updatedb` gives.
pub fn is_week(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 8 && b[4..6] == *b"-W" && b[..4].iter().chain(&b[6..]).all(u8::is_ascii_digit)
}

/// The file indexes of one place: the weeks, and those with a name of their own
/// (`updatedb -o <place>/locate/NAME.sqlite`, as the page of `gvnix serve` makes them).
pub fn indexes(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut v = weeks(dir);
    let named = std::fs::read_dir(dir).into_iter().flatten().flatten();
    v.extend(named.filter_map(|e| {
        let n = e.file_name().into_string().ok()?;
        let n = n.strip_suffix(".sqlite")?;
        let ok = !is_week(n) && parse_ref(n).is_ok_and(|r| r.place.is_none());
        ok.then(|| (n.to_string(), e.path()))
    }));
    v
}

/// What a query stage does with its applet's rows besides the query.
pub enum SnapJob {
    /// Store them (`--snapshot`).
    Write {
        path: PathBuf,
        label: String,
        meta: Box<Meta>,
        fields: Vec<(u32, String, LogicalType)>,
        /// Say where it went, on stderr (api-0.143, owner 2026-12-09): `Some("u:du/pip1")`
        /// when stderr is a terminal (`GVNIX_TEST_STDERR_TTY=1` in tests).
        notice: Option<String>,
        /// `--snapshot-force` over an existing snapshot.
        replaces: bool,
    },
    /// Replace them with their changes (`--diff`).
    Diff {
        differ: Box<Differ>,
        fail_on_change: bool,
    },
}

impl std::fmt::Debug for SnapJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SnapJob::Write { path, .. } => write!(f, "SnapJob::Write({})", path.display()),
            SnapJob::Diff { .. } => f.write_str("SnapJob::Diff"),
        }
    }
}

/// A stage's `--snapshot`/`--diff`, resolved at plan time.
pub enum Plan {
    Write {
        r: SnapRef,
        path: PathBuf,
    },
    Diff {
        r: SnapRef,
        path: PathBuf,
        stored: Box<Stored>,
    },
}

impl Plan {
    pub fn is_diff(&self) -> bool {
        matches!(self, Plan::Diff { .. })
    }

    pub fn path(&self) -> &Path {
        match self {
            Plan::Write { path, .. } | Plan::Diff { path, .. } => path,
        }
    }
}

/// Checks the options' combination and finds the file (`--diff`: reads it, since its
/// fields decide what the applet computes). Errors are usage errors (exit 2).
pub fn plan(
    applet: &str,
    o: &crate::split::GvnixOpts,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Result<Option<Plan>, String> {
    match (&o.snapshot, &o.diff) {
        (Some(_), Some(_)) => Err("--snapshot and --diff cannot be used together".into()),
        (None, None) => {
            if o.fail_on_change {
                Err("--fail-on-change needs --diff NAME".into())
            } else if !o.diff_ignore.is_empty() {
                Err("--diff-ignore needs --diff NAME".into())
            } else {
                Ok(None)
            }
        }
        (Some(s), None) => {
            if o.fail_on_change || !o.diff_ignore.is_empty() {
                return Err(format!(
                    "--{} needs --diff NAME, not --snapshot",
                    if o.fail_on_change {
                        "fail-on-change"
                    } else {
                        "diff-ignore"
                    }
                ));
            }
            let r = parse_ref(s)?;
            let path = write_target(&r, applet, env)?;
            Ok(Some(Plan::Write { r, path }))
        }
        (None, Some(d)) => {
            let r = parse_ref(d)?;
            let (_, path) = read_source(&r, applet, env)?;
            let stored = read(&path)?;
            Ok(Some(Plan::Diff {
                r,
                path,
                stored: Box::new(stored),
            }))
        }
    }
}

/// `--snapshot NAME` when NAME exists (api-0.143, owner 2026-12-09: "--snapshot will bail
/// out if the old one exists"): what it is, and how to replace it. `opt` is the value as
/// written (`s:suid`).
pub fn exists_message(opt: &str, path: &Path) -> String {
    let what = match read_meta_only(path) {
        Ok(m) => format!(
            ", taken {} by '{}'",
            gvnix_sql::timetext::format(m.created),
            m.command
        ),
        Err(_) => String::new(),
    };
    format!(
        "--snapshot {opt}: the snapshot exists: {}{what}; --snapshot-force {opt} replaces it, or use another name",
        path.display()
    )
}

/// `u:du/pip1`: a snapshot as `gvnix snapshot show` names it.
pub fn shown(r: &SnapRef, applet: &str) -> String {
    let p = match r.place.unwrap_or(Place::User) {
        Place::System => "s",
        Place::User => "u",
    };
    format!("{p}:{applet}/{}", r.name)
}

/// A command line as one string, each word quoted for a POSIX shell when it needs it.
pub fn command_text(argv: &[OsString]) -> String {
    argv.iter()
        .map(|a| {
            let s = a.to_string_lossy(); // lint: allow(lossy) a label
            let plain = !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./=:,@%+".contains(c));
            if plain {
                s.into_owned()
            } else {
                format!("'{}'", s.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
