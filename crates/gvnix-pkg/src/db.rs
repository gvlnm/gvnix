//! The record of what was installed, `gvnix_pkg.db`: when, from where. It proves nothing: what
//! counts are the signed files, and `gvnix pkg verify --rebuild` makes it again from them.

/// A row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub version: String,
    /// The sum of the package's `SHA256SUMS`.
    pub sums: String,
    pub key: String,
    /// The address or file it came from; empty after a rebuild.
    pub source: String,
    /// Nanoseconds since 1970; 0: not known.
    pub installed: i64,
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod sql {
    use super::Row;
    use rusqlite::{Connection, OpenFlags, params};
    use std::path::Path;

    /// `user_version` of a file in the form below.
    const FORM: i64 = 1;
    const TABLES: &str = "CREATE TABLE packages(name TEXT PRIMARY KEY, version TEXT NOT NULL,
        sums TEXT NOT NULL, key TEXT NOT NULL, source TEXT NOT NULL, installed INTEGER NOT NULL);";

    #[derive(Debug)]
    pub struct Db(Connection);

    fn bad(e: rusqlite::Error) -> String {
        format!("the record of packages: {e}")
    }

    impl Db {
        /// Opens or makes it. A damaged file is an error that says how to go on.
        pub fn open(p: &Path) -> Result<Db, String> {
            Self::connect(p).map_err(|e| {
                format!(
                    "{}: {e} (delete it, then `gvnix pkg verify --rebuild` makes it again)",
                    p.display()
                )
            })
        }

        fn connect(p: &Path) -> Result<Db, String> {
            let c = Connection::open(p).map_err(bad)?;
            c.busy_timeout(std::time::Duration::from_secs(10))
                .map_err(bad)?;
            let form: i64 = c
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .map_err(bad)?;
            match form {
                0 => c
                    .execute_batch(&format!(
                        "BEGIN IMMEDIATE; {TABLES} PRAGMA user_version = {FORM}; COMMIT;"
                    ))
                    .map_err(bad)?,
                FORM => {}
                _ => return Err("made by a newer gvnix".into()),
            }
            Ok(Db(c))
        }

        /// What it says; nothing when there is none, or it cannot be read.
        pub fn read(p: &Path) -> Vec<Row> {
            let get = || -> rusqlite::Result<Vec<Row>> {
                let c = Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
                let mut s = c.prepare(
                    "SELECT name, version, sums, key, source, installed FROM packages ORDER BY name",
                )?;
                s.query_map([], |r| {
                    Ok(Row {
                        name: r.get(0)?,
                        version: r.get(1)?,
                        sums: r.get(2)?,
                        key: r.get(3)?,
                        source: r.get(4)?,
                        installed: r.get(5)?,
                    })
                })?
                .collect()
            };
            get().unwrap_or_default()
        }

        /// Changes the record and does `then` in one step: when `then` fails, or the record
        /// cannot be kept, nothing of both stays (`undo` takes `then` back).
        pub fn change(
            &mut self,
            remove: &[String],
            add: &[Row],
            then: impl FnOnce() -> Result<(), String>,
            undo: impl FnOnce(),
        ) -> Result<(), String> {
            let t = self.0.transaction().map_err(bad)?;
            for n in remove {
                t.execute("DELETE FROM packages WHERE name = ?1", [n])
                    .map_err(bad)?;
            }
            for r in add {
                t.execute(
                    "INSERT OR REPLACE INTO packages VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![r.name, r.version, r.sums, r.key, r.source, r.installed],
                )
                .map_err(bad)?;
            }
            then()?;
            t.commit().map_err(|e| {
                undo();
                bad(e)
            })
        }
    }
}

#[cfg(not(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
)))]
mod sql {
    use super::Row;
    use std::path::Path;

    #[derive(Debug)]
    pub struct Db;

    impl Db {
        pub fn open(_: &Path) -> Result<Db, String> {
            Err("packages are not built in on this platform (on macOS and Windows a build with `--features desktop` has them)".into())
        }

        pub fn read(_: &Path) -> Vec<Row> {
            Vec::new()
        }

        pub fn change(
            &mut self,
            _: &[String],
            _: &[Row],
            _: impl FnOnce() -> Result<(), String>,
            _: impl FnOnce(),
        ) -> Result<(), String> {
            Err("no record of packages on this platform".into())
        }
    }
}

pub use sql::Db;
