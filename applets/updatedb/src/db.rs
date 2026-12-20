//! Writing the database (§5's `updatedb.write`): a core snapshot file of `gvnix.locate@1`
//! rows — the core owns the format (`snapshot::FORMAT`, the table layout), never this
//! applet — named `<week>.sqlite` in the place's locate dir, plus the weekly housekeeping
//! of §2 (keep `--keep` weeks, the newest `--plain` plain, the rest compressed).
//!
//! plocate writes its own binary format to one temp file and renames it (`updatedb.cpp`);
//! `snapshot::Writer` is the gvnix equivalent: a temp file renamed into place at `finish()`,
//! so a reader sees the old week or the new one, and a failed run leaves no file.

use std::path::{Path, PathBuf};

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::snapshot;

use crate::args::UpdatedbArgs;
use crate::schema::UPDATEDB as U;
use crate::walk::Entry;

/// Where this run writes. `weeks` is `Some` only for the gvnix default output (§2), which
/// is the only place the weekly housekeeping has a list of weeks to act on.
pub struct Target {
    pub path: PathBuf,
    /// The place's locate dir, when the output is that place's weekly file.
    pub weeks: Option<PathBuf>,
}

impl Target {
    /// Either the `-o` argument as given, or `<place>/locate/<week>.sqlite` with `<place>`
    /// the invoking user's gvnix place, or the system's when the stage runs with euid 0
    /// (§2; the setuid-to-`locate` question plocate asks never comes up: no privilege is
    /// taken, and the file belongs to whoever wrote it). An empty `-o` is plocate's "not
    /// given": `conf.cpp:563-565` replaces an empty `conf_output` with its own default, so
    /// here it is §2's default too.
    ///
    /// The error text is what §6 says to print with `updatedb: ` before it.
    pub fn of(a: &UpdatedbArgs, ctx: &RunCtx) -> Result<Target, String> {
        match a.output.as_deref().filter(|p| !p.is_empty()) {
            Some(p) => Ok(Target {
                path: PathBuf::from(p),
                weeks: None,
            }),
            None => {
                let euid = ctx
                    .process_ids()
                    .map(|p| p.euid)
                    .map_err(|e| error_text(&e))?;
                let place = if euid == 0 {
                    snapshot::Place::System
                } else {
                    snapshot::Place::User
                };
                let env = |k: &str| ctx.env(k).map(|s| s.to_os_string());
                let dir = snapshot::locate_dir(place, &env)
                    .ok_or_else(|| "no home directory (set GVNIX_HOME or HOME)".to_string())?;
                let week = snapshot::week_name(now_ns(ctx));
                Ok(Target {
                    path: dir.join(format!("{week}.sqlite")),
                    weeks: Some(dir),
                })
            }
        }
    }
}

/// The stage's fixed clock, in nanoseconds (`GVNIX_TEST_NOW` decides it; §5's tests).
pub fn now_ns(ctx: &RunCtx) -> i64 {
    ctx.now()
}

/// One row: the 13 values of §4, in `gvnix.locate@1`'s field order, from what the walk
/// collected. The same `Vec` goes to `snapshot::Writer::add` (field-indexed) and to
/// `io.out().emit_values`, so the file and the row pipeline hold one value per field.
pub fn values(e: &Entry) -> Vec<Value> {
    let mut row: Vec<Value> = vec![Value::Absent; U.fields.len()];
    let m = e.meta.as_ref();
    let mut set = |i: FieldId, v: Value| row[i as usize] = v;
    set(U::PATH, Value::Bytes(e.path.clone().into()));
    set(U::NAME, Value::Bytes(e.name.clone().into()));
    set(U::DEPTH, Value::U64(e.depth));
    set(
        U::KIND,
        Value::Str(match e.kind {
            Some(k) => k.name().to_string().into(),
            None => "other".to_string().into(),
        }),
    );
    set(U::SIZE, m.map_or(Value::Null, |m| Value::U64(m.size)));
    set(
        U::MODE,
        match m.and_then(|m| m.mode) {
            Some(p) => Value::U64(u64::from(p & 0o7777)),
            None => Value::Null,
        },
    );
    set(
        U::UID,
        m.and_then(|m| m.uid)
            .map_or(Value::Null, |v| Value::U64(v as u64)),
    );
    set(
        U::GID,
        m.and_then(|m| m.gid)
            .map_or(Value::Null, |v| Value::U64(v as u64)),
    );
    set(
        U::MTIME,
        m.and_then(|m| m.mtime).map_or(Value::Null, Value::Time),
    );
    set(
        U::CTIME,
        m.and_then(|m| m.ctime).map_or(Value::Null, Value::Time),
    );
    set(
        U::INODE,
        m.and_then(|m| m.inode).map_or(Value::Null, Value::U64),
    );
    set(
        U::NLINK,
        m.and_then(|m| m.nlink).map_or(Value::Null, Value::U64),
    );
    set(
        U::TARGET,
        match &e.target {
            Some(t) => Value::Bytes(t.clone().into()),
            None => Value::Null,
        },
    );
    row
}

/// The directory and name prefix of the file the core's writer stages this run's database
/// under: `.<file name>.tmp-<pid>` beside the target, which is how `snapshot::Writer::create`
/// names its temp file (`crates/gvnix-store/src/snapshot.rs`). plocate's builder file is an
/// `O_TMPFILE` with no directory entry at all (`database-builder.cpp:482-497`), so `readdir`
/// never meets it; ours is a real name, so `run` hands the pair to the walk as what to leave
/// out — a run must not index, print or store the database it is writing, and matching the
/// prefix rather than one pid also passes over the litter a killed run left behind, which
/// plocate cannot. `the_run_does_not_store_the_database_it_is_writing` is the check on the
/// name; CONTRACT_REQUEST.md asks the core for `O_TMPFILE` so that the check is not needed.
pub fn staged(ctx: &RunCtx, target: &Path) -> Option<(Vec<u8>, Vec<u8>)> {
    let abs = if target.is_absolute() {
        target.to_path_buf()
    } else {
        ctx.cwd().join(target)
    };
    let dir = abs.parent()?;
    // The walk's paths hang off a canonicalised root, so the directory is canonicalised the
    // same way; a directory that cannot be answered is left alone, which costs a stray row at
    // worst, never a wrong one.
    let dir = ctx.fs().canonicalize(dir, CanonMode::Existing).ok()?;
    let mut prefix = b".".to_vec();
    prefix.extend_from_slice(
        abs.file_name()
            .unwrap_or(std::ffi::OsStr::new("out.db"))
            .as_encoded_bytes(),
    );
    prefix.extend_from_slice(b".tmp-");
    Some((dir.as_os_str().as_encoded_bytes().to_vec(), prefix))
}

/// The file, opened before the walk: a core snapshot of `gvnix.locate@1` that the walk adds
/// rows to as it meets them (`run`), in the order they are stored. `finish()` commits and
/// renames it into place; dropping it instead leaves no database at all, which is what a
/// stopped walk and a failed run want (§2: “a failed run leaves no file”).
pub fn start(a: &UpdatedbArgs, target: &Path, now: i64) -> Result<snapshot::Writer, String> {
    let schema = crate::schema::UPDATEDB.clone();
    let meta = snapshot::Meta {
        applet: crate::Updatedb::META.name.to_string(),
        schema: schema.id.to_string(),
        command: a.command.clone(),
        created: now,
        key: snapshot::key_for(&schema.id.applet)
            .unwrap_or_default()
            .iter()
            .map(|s| s.to_string())
            .collect(),
        rows: 0,
        gvnix: crate::Updatedb::META.version.to_string(),
    };
    let fields = snapshot::stored_fields(&schema);
    snapshot::Writer::create(target, meta, &fields)
}

/// §2's weekly housekeeping, run in the place's locate dir after a successful write, never
/// with `-o`. Counting from the newest week (`snapshot::weeks` is oldest first): the
/// newest `plain` stay `<week>.sqlite`; the rest up to `keep` are compressed if they are
/// not already (`<week>.sqlite.zst`, the plain file removed); anything past `keep` is
/// deleted, plain or `.zst`. `--plain` past `--keep` therefore keeps all `keep` plain.
///
/// A step that fails returns the message: §2 says a failure of the housekeeping is a
/// warning and does not change the exit status, and `run` is what turns it into one. The
/// deletions go through the stage's filesystem like every other write; `snapshot::compress`
/// is the core's own helper, the one `gvnix snapshot compress` uses.
pub fn housekeep(
    fs: &gvnix_applet_api::fs::AuthFs,
    dir: &Path,
    keep: usize,
    plain: usize,
) -> Result<(usize, usize), String> {
    // `weeks` answers (name, path) oldest first, each file as it stands: plain or `.zst`.
    let mut all = snapshot::weeks(dir);
    all.reverse(); // newest first: `keep` counts from the newest
    let mut deleted = 0;
    let mut compressed = 0;
    for (i, (_week, path)) in all.iter().enumerate() {
        if i >= keep {
            fs.remove_file(path)
                .map_err(|e| format!("{}: {}", path.display(), error_text(&e)))?;
            deleted += 1;
            continue;
        }
        let zst = path.extension().is_some_and(|e| e == "zst");
        if i >= plain && !zst {
            // an older plain week: compress it (§2), which leaves `<week>.sqlite.zst`
            // and takes the plain file away with it
            snapshot::compress(path)?;
            compressed += 1;
        }
    }
    Ok((deleted, compressed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walk::Entry;
    use gvnix_applet_api::snapshot;

    /// A fresh directory per call: the tests run in parallel, and one shared directory
    /// removed and made again by each of them raced (staging 93c3fbc5: `read_dir` of
    /// `dropped` found it gone).
    fn dir() -> PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("updatedb-db-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// One walked entry, in the shape `walk` leaves them, with the stat fields filled so
    /// `values` has something to place.
    fn entry(name: &str, kind: FileKind) -> Entry {
        let bytes = name.as_bytes().to_vec();
        Entry {
            name: bytes.split(|&c| c == b'/').next_back().unwrap().to_vec(),
            depth: 1,
            kind: Some(kind),
            meta: Some(FileMeta {
                kind,
                size: 3,
                mode: Some(0o644),
                uid: Some(0),
                gid: Some(0),
                nlink: Some(1),
                inode: Some(7),
                mtime: Some(1_000),
                ctime: Some(2_000),
                ..Default::default()
            }),
            target: None,
            path: bytes,
        }
    }

    /// §2: the database is written by `snapshot::Writer`, so a plain sqlite tool sees
    /// `fields` and `rows` with the §4 columns in `gvnix.locate@1` order.
    #[test]
    fn rows_are_written_through_the_core_writer() {
        let t = dir();
        let rows = [entry("/d", FileKind::Dir), entry("/d/file", FileKind::File)];
        let a = UpdatedbArgs::default();
        let db = t.join("out.db");
        let mut w = start(&a, &db, 0).expect("start");
        for e in &rows {
            w.add(&values(e)).expect("add");
        }
        let n = w.finish().expect("finish");
        assert_eq!(n, 2);
        let stored = snapshot::read(&db).expect("read");
        assert_eq!(stored.rows.len(), 2);
        assert_eq!(
            stored.meta.key,
            snapshot::key_for("gvnix.locate")
                .unwrap_or_default()
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<String>>()
        );
        let schema = crate::schema::UPDATEDB.clone();
        for f in schema.fields.iter() {
            assert!(
                stored.fields.iter().any(|(n, _)| n == &*f.path),
                "{} missing from the file",
                f.path
            );
        }
        // the row pipeline and the file hold one value per field (§4)
        assert_eq!(values(&rows[0]).len(), schema.fields.len());
        let _ = std::fs::remove_dir_all(&t);
    }

    /// The walk streams rows into the writer, so a run that ends before `finish()` — a
    /// consumer that stopped it, a walk that failed — must leave nothing behind, not even the
    /// writer's temp file next to the target.
    #[test]
    fn a_writer_dropped_midway_leaves_no_database() {
        // Its own directory: the core writer's temp file is named after the target and the
        // process, so two tests writing `out.db` in one directory would be the same file.
        let t = dir().join("dropped");
        std::fs::create_dir_all(&t).unwrap();
        let db = t.join("out.db");
        {
            let mut w = start(&UpdatedbArgs::default(), &db, 0).expect("start");
            w.add(&values(&entry("/d", FileKind::Dir))).expect("add");
        }
        assert!(!db.exists(), "an unfinished write left the file behind");
        assert_eq!(
            std::fs::read_dir(&t).expect("dir").count(),
            0,
            "an unfinished write left litter behind"
        );
        let _ = std::fs::remove_dir_all(&t);
    }

    /// §4: every field is filled, none left `Absent`.
    #[test]
    fn values_cover_every_schema_field() {
        let row = values(&entry("/d/file", FileKind::File));
        let schema = crate::schema::UPDATEDB.clone();
        assert_eq!(row.len(), schema.fields.len());
        for (i, v) in row.iter().enumerate() {
            assert!(
                !matches!(v, Value::Absent),
                "{} is missing",
                schema.fields[i].path
            );
        }
    }

    /// Every §4 field is stored, so `stored_fields` asks the file for all of them, in order.
    #[test]
    fn the_writer_takes_the_stored_fields_of_the_schema() {
        let schema = crate::schema::UPDATEDB.clone();
        let fields = snapshot::stored_fields(&schema);
        assert_eq!(fields.len(), schema.fields.len());
        for (i, (_, name, _)) in fields.iter().enumerate() {
            assert_eq!(name, &*schema.fields[i].path, "field {i} out of order");
        }
    }
}
