//! Snapshots and diffs of a stage's rows (01 M5.7, N4).
//!
//! `--snapshot NAME` runs the command as usual and also stores the rows its applet made
//! (before the stage's `--sql`) in `<place>/snapshots/<applet>/<NAME>.sqlite`. `--diff NAME`
//! runs the command and replaces its rows with their changes since that snapshot: rows of
//! `gvnix.diff@1 = { change, key, field, old, new, delta }`, which the stage's `--sql` then
//! sees; a query may name the row's own fields too (`Differ::carry`). Rows are matched by the schema's **key** ([`key_for`]).
//!
//! Two places (owner, 2026-11-30): the system's (`/var/lib/gvnix/snapshots`, written by
//! root; `GVNIX_SYSTEM_DIR` moves `/var/lib/gvnix`, for tests) and the user's
//! (`$GVNIX_HOME/snapshots`, `~/.gvnix/snapshots` by default). `s:NAME` and `u:NAME` pick
//! one; a bare name is written to the user's place and read from the system's first.
//!
//! The file is plain sqlite, so `sqlite3` reads it: `meta(k, v)`, `fields(i, name, type,
//! store)`, and the view `rows` with one column per stored field (the fields the applet
//! computed). Values are stored as [`Cell`]s: integers (times and durations in
//! nanoseconds), reals, text, blobs; lists and maps as their text.
//!
//! Under the view (format 2, owner 2026-11-30: a path per row made a `/usr` database 34 MB,
//! this 18 MB): a `path` field of type Path is stored split (`fields.store = 'split'`): its
//! directory once in `dirs(id, parent, name)` and, in the table `data`, the directory's id
//! (`path__dir`, NULL when the path has no `/` or ends with one) and the last component.
//! A `name` field of type Path next to it (`'base'`) is stored as NULL when it equals that
//! last component (a NULL name as the integer 0). `dirpath(id, path)` is the view of full
//! directory paths. Format 1 files (one `rows` table, every value as is) are still read.

use gvnix_core::{FieldCost, FieldDef, LogicalType, Schema, SchemaId, Value};
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// The stored format's version (`meta.format`).
pub const FORMAT: &str = "gvnix-snapshot-2";

/// Which of the two places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    System,
    User,
}

impl Place {
    pub fn label(self) -> &'static str {
        match self {
            Place::System => "system",
            Place::User => "user",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Place::System => "s:",
            Place::User => "u:",
        }
    }
}

/// `[s:|u:]NAME` as given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapRef {
    pub place: Option<Place>,
    pub name: String,
}

/// Parses `[s:|u:]NAME`. A name is letters, digits, `.`, `_`, `-`, not starting with `.`
/// (it becomes a file name).
pub fn parse_ref(s: &str) -> Result<SnapRef, String> {
    let (place, name) = if let Some(n) = s.strip_prefix("s:") {
        (Some(Place::System), n)
    } else if let Some(n) = s.strip_prefix("u:") {
        (Some(Place::User), n)
    } else {
        (None, s)
    };
    let ok = !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !ok {
        return Err(format!(
            "invalid snapshot name '{s}' (letters, digits, '.', '_' and '-', optionally after s: or u:)"
        ));
    }
    Ok(SnapRef {
        place,
        name: name.to_string(),
    })
}

/// The root of one place: `/var/lib/gvnix` (`GVNIX_SYSTEM_DIR`) or `$GVNIX_HOME` (`~/.gvnix`).
/// `None` for the user's when neither `GVNIX_HOME` nor `HOME` is set.
pub fn root(place: Place, env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    match place {
        Place::System => env("GVNIX_SYSTEM_DIR")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| gvnix_sys::system_data_dir().map(Path::to_path_buf)),
        Place::User => gvnix_sys::gvnix_home(env),
    }
}

/// The snapshots of one place: `<root>/snapshots`.
pub fn base(place: Place, env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    root(place, env).map(|r| r.join("snapshots"))
}

/// The weekly `locate` databases of one place: `<root>/locate` (`updatedb`, `locate`).
pub fn locate_dir(place: Place, env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    root(place, env).map(|r| r.join("locate"))
}

/// The ISO 8601 week of a time, `2026-W49`: a weekly database's name.
pub fn week_name(ns: i64) -> String {
    let days = ns.div_euclid(86_400_000_000_000);
    // 1970-01-01 was a Thursday: Monday is 1
    let weekday = (days + 3).rem_euclid(7) + 1;
    let thursday = days - (weekday - 1) + 3;
    let (year, ordinal) = year_and_ordinal(thursday);
    format!("{year}-W{:02}", (ordinal - 1) / 7 + 1)
}

/// The civil year of a day number (days since 1970-01-01) and the day's 1-based number in
/// it (H. Hinnant's `civil_from_days`).
fn year_and_ordinal(days: i64) -> (i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    // days before March 1 of year y
    let jan_feb = 31 + if leap { 29 } else { 28 };
    let ordinal = if m <= 2 {
        doy - 306 + 1
    } else {
        doy + jan_feb + 1
    };
    (y, ordinal)
}

/// The weekly databases in `dir` (`YYYY-Www.sqlite`, or `.sqlite.zst` once compressed),
/// oldest first.
pub fn weeks(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            let w = n
                .strip_suffix(".sqlite.zst")
                .or_else(|| n.strip_suffix(".sqlite"))?;
            let ok = w.len() == 8
                && w.as_bytes()[4..6] == *b"-W"
                && w[..4].bytes().all(|b| b.is_ascii_digit())
                && w[6..].bytes().all(|b| b.is_ascii_digit());
            ok.then(|| (w.to_string(), e.path()))
        })
        .collect();
    v.sort();
    v
}

/// The file of `applet`'s snapshot `name` in `place`.
pub fn file(
    place: Place,
    applet: &str,
    name: &str,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    base(place, env).map(|b| b.join(applet).join(format!("{name}.sqlite")))
}

/// Where `--snapshot` writes: the place asked for, the user's by default.
pub fn write_target(
    r: &SnapRef,
    applet: &str,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Result<PathBuf, String> {
    let place = r.place.unwrap_or(Place::User);
    file(place, applet, &r.name, env)
        .ok_or_else(|| "no home directory for snapshots (set GVNIX_HOME or HOME)".to_string())
}

/// Where `--diff` reads: the place asked for, or the system's when it has the name, else
/// the user's. The error names every file looked for.
pub fn read_source(
    r: &SnapRef,
    applet: &str,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Result<(Place, PathBuf), String> {
    let places: &[Place] = match r.place {
        Some(p) => &[p][..],
        None => &[Place::System, Place::User],
    };
    let mut looked = Vec::new();
    for &p in places {
        if let Some(f) = file(p, applet, &r.name, env) {
            if f.exists() {
                return Ok((p, f));
            }
            looked.push(f.display().to_string());
        }
    }
    Err(format!(
        "no snapshot '{}' of {applet} (looked for {})",
        r.name,
        looked.join(", ")
    ))
}

/// The key of a schema's rows: the fields that name a row across runs. Schemas without
/// one cannot be snapshotted or diffed. Keyed by `SchemaId::applet`.
/// The columns `Writer::finish` indexes for a schema (by its family, as [`key_for`]), and
/// the ones a pushed filter is worth sending (api-0.111; owner 2026-12-02: the attributes a
/// user filters a locate database on). Empty: no attribute index.
pub fn indexed_for(schema: &str) -> &'static [&'static str] {
    match schema.split('@').next().unwrap_or(schema) {
        "gvnix.locate" => &["size", "mtime", "ctime", "uid", "gid", "mode"],
        _ => &[],
    }
}

/// A filter pushed into a read (api-0.111): `sql`, with `?` for each of `params` in order,
/// over the `data` table's plain columns. It is never stricter than the query it came from
/// (`gvnix_plan::EarlyFilter::to_sql` keeps only what it translates exactly or loosens), so
/// a read with it returns every row the query keeps, and usually far fewer others.
#[derive(Clone, Debug, PartialEq)]
pub struct PushedWhere {
    pub sql: String,
    pub params: Vec<Value>,
}

pub fn key_for(schema: &str) -> Option<&'static [&'static str]> {
    Some(match schema {
        "gvnix.find" | "coreutils.ls" => &["path"],
        // updatedb's weekly databases (01 M5.7)
        "gvnix.locate" => &["path"],
        "coreutils.du" => &["path", "is_total"],
        "coreutils.df" => &["target"],
        "coreutils.stat" => &["path"],
        // the checksum applets (api-0.141): a file's digest, so `--diff` finds a changed
        // binary (owner 2026-12-09: set-uid/set-gid files that change)
        "coreutils.sha256sum"
        | "coreutils.sha1sum"
        | "coreutils.md5sum"
        | "coreutils.sha224sum"
        | "coreutils.sha384sum"
        | "coreutils.sha512sum"
        | "coreutils.b2sum"
        | "coreutils.cksum"
        | "coreutils.sum" => &["file"],
        // owner 2026-12-09 (01 F38)
        "proc.process" => &["pid", "ppid", "start"],
        "net.socket" => &[
            "netid",
            "local_addr",
            "local_port",
            "remote_addr",
            "remote_port",
        ],
        "net.link" => &["ifname"],
        "net.addr" => &["ifname", "family", "local", "prefixlen"],
        "net.route" => &["table", "family", "dst", "tos", "metric"],
        "net.neigh" => &["dev", "dst"],
        _ => return None,
    })
}

/// `gvnix.diff@1`: one change. `added`/`removed` rows have no field; a `changed` row is one
/// per field that differs. `delta` is `new - old` for integer fields, in seconds for
/// times and durations; NULL otherwise.
pub fn diff_schema() -> Arc<Schema> {
    static S: OnceLock<Arc<Schema>> = OnceLock::new();
    S.get_or_init(|| {
        Arc::new(Schema::new(
            SchemaId::new("gvnix.diff", "1"),
            diff_fields().to_vec(),
        ))
    })
    .clone()
}

/// The change's own six fields, the first of every diff row.
fn diff_fields() -> [FieldDef; 6] {
    use FieldCost::Free;
    use LogicalType as T;
    [
        FieldDef::new("change", T::Str, Free, "added, removed or changed"),
        FieldDef::new(
            "key",
            T::StrOrBytes,
            Free,
            "the row's key fields, space-separated",
        ),
        FieldDef::new(
            "field",
            T::Str,
            Free,
            "the field that changed (NULL for added and removed rows)",
        ),
        FieldDef::new("old", T::StrOrBytes, Free, "the snapshot's value, as text"),
        FieldDef::new("new", T::StrOrBytes, Free, "the live value, as text"),
        FieldDef::new(
            "delta",
            T::I64,
            Free,
            "new - old for integer fields (seconds for times and durations)",
        ),
    ]
}

/// A stored value: what one sqlite column holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Cell {
    /// The stored form of a value (the same on both sides of a diff).
    pub fn of(v: &Value) -> Cell {
        match v {
            Value::Absent | Value::Null => Cell::Null,
            Value::Bool(b) => Cell::Int(i64::from(*b)),
            Value::I64(n) | Value::Time(n) | Value::Dur(n) => Cell::Int(*n),
            Value::U64(n) => match i64::try_from(*n) {
                Ok(i) => Cell::Int(i),
                Err(_) => Cell::Text(n.to_string()),
            },
            Value::F64(x) => Cell::Real(*x),
            Value::Str(s) => Cell::Text(s.to_string()),
            Value::Bytes(b) => Cell::Blob(b.to_vec()),
            Value::List(_) | Value::Map(_) => {
                let t = gvnix_sql::value_ops::to_text(v).unwrap_or_default();
                match String::from_utf8(t) {
                    Ok(s) => Cell::Text(s),
                    Err(e) => Cell::Blob(e.into_bytes()),
                }
            }
        }
    }

    /// Its text for `old`/`new`, by the field's type (times as gvnix prints them, modes in
    /// octal).
    pub fn display(&self, ty: LogicalType) -> Value {
        match self {
            Cell::Null => Value::Null,
            Cell::Int(i) => Value::Str(
                match ty {
                    LogicalType::Time => gvnix_sql::timetext::format(*i),
                    LogicalType::Dur => gvnix_sql::literal::dur_sql(*i),
                    LogicalType::Bool => (*i != 0).to_string(),
                    LogicalType::Mode => format!("{i:o}"),
                    _ => i.to_string(),
                }
                .into(),
            ),
            Cell::Real(x) => Value::Str(gvnix_core::float_text(*x).into()),
            Cell::Text(s) => Value::Str(s.as_str().into()),
            Cell::Blob(b) => Value::from_bytes(b),
        }
    }
}

impl Cell {
    /// The value a cell was stored from (lists and maps come back as their text):
    /// `Cell::of(&c.value(ty)) == c`.
    pub fn value(&self, ty: LogicalType) -> Value {
        match (self, ty) {
            (Cell::Null, _) => Value::Null,
            (Cell::Int(i), LogicalType::Time) => Value::Time(*i),
            (Cell::Int(i), LogicalType::Dur) => Value::Dur(*i),
            (Cell::Int(i), LogicalType::Bool) => Value::Bool(*i != 0),
            (Cell::Int(i), LogicalType::U64 | LogicalType::Mode) if *i >= 0 => {
                Value::U64(*i as u64)
            }
            (Cell::Int(i), _) => Value::I64(*i),
            (Cell::Real(x), _) => Value::F64(*x),
            (Cell::Text(t), LogicalType::U64) => t
                .parse()
                .map_or_else(|_| Value::Str(t.as_str().into()), Value::U64),
            (Cell::Text(t), _) => Value::Str(t.as_str().into()),
            (Cell::Blob(b), _) => Value::Bytes(b.as_slice().into()),
        }
    }
}

impl Stored {
    /// The schema its rows were stored with (every stored field present).
    pub fn schema(&self) -> Schema {
        let (applet, version) = self
            .meta
            .schema
            .split_once('@')
            .unwrap_or((self.meta.schema.as_str(), "1"));
        let id = SchemaId {
            applet: applet.to_string().into(),
            version: version.to_string().into(),
            build_id: gvnix_core::build_id(),
        };
        Schema::new(
            id,
            self.fields
                .iter()
                .map(|(n, t)| FieldDef::new(n, *t, FieldCost::Free, ""))
                .collect(),
        )
    }
}

/// The changes from snapshot `old` to snapshot `new` (`gvnix snapshot diff`, two weekly
/// `locate` databases), as `gvnix.diff@1` rows.
pub fn diff_stored(
    old: Stored,
    new: &Stored,
    ignore: &[String],
    emit: &mut dyn FnMut(Vec<Value>) -> bool,
) -> Result<(), String> {
    let mut d = differ_of(old, new, ignore)?;
    if diff_with(&mut d, new, emit) {
        d.finish(emit);
    }
    Ok(())
}

/// The differ of two stored snapshots, for a caller that has it [`Differ::carry`] fields.
pub fn differ_of(old: Stored, new: &Stored, ignore: &[String]) -> Result<Differ, String> {
    if old.meta.schema_applet() != new.meta.schema_applet() {
        return Err(format!(
            "the snapshots hold different rows ({} and {})",
            old.meta.schema, new.meta.schema
        ));
    }
    Differ::new(old, &new.schema(), ignore)
}

/// Puts every row of `new` through `d`; false when `emit` had enough (then no `finish`).
pub fn diff_with(d: &mut Differ, new: &Stored, emit: &mut dyn FnMut(Vec<Value>) -> bool) -> bool {
    new.rows.iter().all(|row| {
        let values: Vec<Value> = row
            .iter()
            .zip(&new.fields)
            .map(|(c, (_, t))| c.value(*t))
            .collect();
        d.live(&values, emit)
    })
}

fn delta(old: &Cell, new: &Cell, ty: LogicalType) -> Value {
    match (old, new, ty) {
        (_, _, LogicalType::Bool | LogicalType::Mode) => Value::Null,
        (Cell::Int(a), Cell::Int(b), LogicalType::Time | LogicalType::Dur) => {
            Value::I64(((i128::from(*b) - i128::from(*a)) / 1_000_000_000) as i64)
        }
        (Cell::Int(a), Cell::Int(b), _) => {
            let d = i128::from(*b) - i128::from(*a);
            i64::try_from(d).map_or(Value::Null, Value::I64)
        }
        _ => Value::Null,
    }
}

/// The type names stored in `fields.type`.
pub fn type_name(t: LogicalType) -> &'static str {
    match t {
        LogicalType::Bool => "bool",
        LogicalType::I64 => "i64",
        LogicalType::U64 => "u64",
        LogicalType::F64 => "f64",
        LogicalType::Str => "str",
        LogicalType::Bytes => "bytes",
        LogicalType::StrOrBytes => "str_or_bytes",
        LogicalType::Path => "path",
        LogicalType::Mode => "mode",
        LogicalType::Time => "time",
        LogicalType::Dur => "dur",
        LogicalType::List => "list",
        LogicalType::Map => "map",
    }
}

pub fn type_of(name: &str) -> LogicalType {
    match name {
        "bool" => LogicalType::Bool,
        "i64" => LogicalType::I64,
        "u64" => LogicalType::U64,
        "f64" => LogicalType::F64,
        "bytes" => LogicalType::Bytes,
        "str_or_bytes" => LogicalType::StrOrBytes,
        "path" => LogicalType::Path,
        "mode" => LogicalType::Mode,
        "time" => LogicalType::Time,
        "dur" => LogicalType::Dur,
        "list" => LogicalType::List,
        "map" => LogicalType::Map,
        _ => LogicalType::Str,
    }
}

/// A snapshot's description (`meta`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub applet: String,
    /// `SchemaId::applet@version`.
    pub schema: String,
    pub command: String,
    /// Nanoseconds since the epoch.
    pub created: i64,
    pub key: Vec<String>,
    pub rows: u64,
    pub gvnix: String,
}

impl Meta {
    /// `(k, v)` pairs as stored.
    pub fn pairs(&self) -> Vec<(&'static str, String)> {
        vec![
            ("format", FORMAT.to_string()),
            ("applet", self.applet.clone()),
            ("schema", self.schema.clone()),
            ("command", self.command.clone()),
            ("created", self.created.to_string()),
            ("key", self.key.join(",")),
            ("rows", self.rows.to_string()),
            ("gvnix", self.gvnix.clone()),
        ]
    }

    pub fn from_pairs(p: &HashMap<String, String>) -> Result<Meta, String> {
        if !matches!(
            p.get("format").map(String::as_str),
            Some("gvnix-snapshot-1" | FORMAT)
        ) {
            return Err(format!(
                "not a gvnix snapshot (meta.format is not '{FORMAT}')"
            ));
        }
        let g = |k: &str| p.get(k).cloned().unwrap_or_default();
        Ok(Meta {
            applet: g("applet"),
            schema: g("schema"),
            command: g("command"),
            created: g("created").parse().unwrap_or(0),
            key: g("key")
                .split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect(),
            rows: g("rows").parse().unwrap_or(0),
            gvnix: g("gvnix"),
        })
    }

    /// `applet` of `schema` (`coreutils.du@1` → `coreutils.du`).
    pub fn schema_applet(&self) -> &str {
        self.schema.split('@').next().unwrap_or("")
    }
}

/// A snapshot file's meta and stored fields, without its rows ([`read_each`], api-0.116).
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub meta: Meta,
    pub fields: Vec<(String, LogicalType)>,
}

/// A snapshot read back.
#[derive(Clone, Debug, PartialEq)]
pub struct Stored {
    pub meta: Meta,
    pub fields: Vec<(String, LogicalType)>,
    pub rows: Vec<Vec<Cell>>,
}

/// What `--snapshot` stores: the present fields of `schema`, in field order.
pub fn stored_fields(schema: &Schema) -> Vec<(u32, String, LogicalType)> {
    schema
        .fields
        .iter()
        .enumerate()
        .filter(|(i, _)| schema.is_present(*i as u32))
        .map(|(i, f)| (i as u32, f.path.to_string(), f.ty))
        .collect()
}

/// The diff of live rows against a snapshot, streamed: each live row is matched (by key)
/// as it comes; what the snapshot has and the live rows lack is `removed`, at the end.
pub struct Differ {
    stored: Stored,
    /// The row's own fields a query names ([`Differ::carry`]): after the change's six, the
    /// live row's value, or the snapshot's for a removed row.
    carried: Vec<(u32, usize, LogicalType)>,
    schema: Arc<Schema>,
    /// Live field id per compared field, with its index in the stored row and its type.
    cmp: Vec<(u32, usize, String, LogicalType)>,
    /// Live field ids of the key, and their stored indexes.
    live_key: Vec<(u32, LogicalType)>,
    stored_key: Vec<usize>,
    by_key: HashMap<Vec<Cell2>, VecDeque<usize>>,
    matched: Vec<bool>,
}

/// A [`Cell`] usable as a hash key (reals by their bits).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Cell2 {
    Null,
    Int(i64),
    Real(u64),
    Text(String),
    Blob(Vec<u8>),
}

impl From<&Cell> for Cell2 {
    fn from(c: &Cell) -> Cell2 {
        match c {
            Cell::Null => Cell2::Null,
            Cell::Int(i) => Cell2::Int(*i),
            Cell::Real(x) => Cell2::Real(x.to_bits()),
            Cell::Text(s) => Cell2::Text(s.clone()),
            Cell::Blob(b) => Cell2::Blob(b.clone()),
        }
    }
}

impl Differ {
    /// Matches `stored`'s fields to `live`'s; `ignore` are left out. Errors: a key field
    /// missing on either side, an unknown ignored field, or a key field ignored.
    pub fn new(stored: Stored, live: &Schema, ignore: &[String]) -> Result<Differ, String> {
        let key = stored.meta.key.clone();
        for f in ignore {
            if !stored.fields.iter().any(|(n, _)| n == f) && live.field_id(f).is_none() {
                return Err(format!("--diff-ignore: no field '{f}' in {}", live.id));
            }
            if key.contains(f) {
                return Err(format!(
                    "--diff-ignore: '{f}' is part of the key ({}): rows are matched by it",
                    key.join(", ")
                ));
            }
        }
        let mut live_key = Vec::new();
        let mut stored_key = Vec::new();
        for k in &key {
            let si = stored.fields.iter().position(|(n, _)| n == k);
            let li = live.field_id(k).filter(|&i| live.is_present(i));
            match (si, li) {
                (Some(si), Some(li)) => {
                    stored_key.push(si);
                    live_key.push((li, stored.fields[si].1));
                }
                _ => return Err(format!("the key field '{k}' is missing")),
            }
        }
        let mut cmp = Vec::new();
        for (si, (name, ty)) in stored.fields.iter().enumerate() {
            if key.contains(name) || ignore.contains(name) {
                continue;
            }
            if let Some(li) = live.field_id(name).filter(|&i| live.is_present(i)) {
                cmp.push((li, si, name.clone(), *ty));
            }
        }
        let mut by_key: HashMap<Vec<Cell2>, VecDeque<usize>> = HashMap::new();
        for (ri, row) in stored.rows.iter().enumerate() {
            let k: Vec<Cell2> = stored_key.iter().map(|&i| Cell2::from(&row[i])).collect();
            by_key.entry(k).or_default().push_back(ri);
        }
        let matched = vec![false; stored.rows.len()];
        Ok(Differ {
            carried: Vec::new(),
            schema: diff_schema(),
            stored,
            cmp,
            live_key,
            stored_key,
            by_key,
            matched,
        })
    }

    /// The diff rows carry the row's own fields too (api-0.163, 01 F38): those of `wanted`
    /// that both the snapshot and the live rows have. Without a name they stay as they were,
    /// six columns. A row's field named like one of the six is not reachable.
    pub fn carry(&mut self, live: &Schema, wanted: &[String]) {
        let mut fields = diff_fields().to_vec();
        let mut present = vec![true; fields.len()];
        let six = fields.len();
        for (si, (name, ty)) in self.stored.fields.iter().enumerate() {
            let Some(li) = live.field_id(name).filter(|&i| live.is_present(i)) else {
                continue;
            };
            if fields[..six].iter().any(|f| *f.path == **name) {
                continue;
            }
            let ask = wanted.contains(name);
            // the others are listed for the message about a name that is not there
            let def = &live.fields[li as usize];
            fields.push(FieldDef {
                path: def.path.clone(),
                ty: *ty,
                doc: def.doc.clone(),
                platforms: def.platforms,
                cost: FieldCost::Free,
                keys: None,
            });
            present.push(ask);
            self.carried
                .push((li, if ask { si } else { usize::MAX }, *ty));
        }
        let mut s = Schema::new(SchemaId::new("gvnix.diff", "1"), fields);
        s.present = present;
        self.schema = Arc::new(s);
    }

    /// The schema of the rows this differ makes.
    pub fn schema(&self) -> Arc<Schema> {
        self.schema.clone()
    }

    fn with_live(&self, mut r: Vec<Value>, row: &[Value]) -> Vec<Value> {
        r.extend(self.carried.iter().map(|&(li, si, ty)| {
            if si == usize::MAX {
                return Value::Absent;
            }
            // as stored (a list is its text), so both sides of a diff read alike
            row.get(li as usize)
                .map_or(Value::Null, |v| Cell::of(v).value(ty))
        }));
        r
    }

    fn key_text(cells: &[(&Cell, LogicalType)]) -> Value {
        let mut out: Vec<u8> = Vec::new();
        for (i, (c, ty)) in cells.iter().enumerate() {
            if i > 0 {
                out.push(b' ');
            }
            match c.display(*ty) {
                Value::Null => out.extend_from_slice(b"NULL"),
                v => out.extend_from_slice(v.as_bytes().unwrap_or_default()),
            }
        }
        Value::from_bytes(&out)
    }

    /// One live row: its changes go to `emit` (false from `emit`: stop).
    pub fn live(&mut self, row: &[Value], emit: &mut dyn FnMut(Vec<Value>) -> bool) -> bool {
        let get = |i: u32| row.get(i as usize).map_or(Cell::Null, Cell::of);
        let kc: Vec<Cell> = self.live_key.iter().map(|(i, _)| get(*i)).collect();
        let k2: Vec<Cell2> = kc.iter().map(Cell2::from).collect();
        let key_cells: Vec<(&Cell, LogicalType)> = kc
            .iter()
            .zip(&self.live_key)
            .map(|(c, (_, t))| (c, *t))
            .collect();
        let key = Self::key_text(&key_cells);
        let Some(ri) = self.by_key.get_mut(&k2).and_then(VecDeque::pop_front) else {
            let r = vec![
                Value::Str("added".into()),
                key,
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null,
            ];
            return emit(self.with_live(r, row));
        };
        self.matched[ri] = true;
        let old_row = &self.stored.rows[ri];
        for (li, si, name, ty) in &self.cmp {
            let new = get(*li);
            let old = &old_row[*si];
            if *old != new {
                let r = vec![
                    Value::Str("changed".into()),
                    key.clone(),
                    Value::Str(name.as_str().into()),
                    old.display(*ty),
                    new.display(*ty),
                    delta(old, &new, *ty),
                ];
                if !emit(self.with_live(r, row)) {
                    return false;
                }
            }
        }
        true
    }

    /// The snapshot's rows no live row matched, in the snapshot's order.
    pub fn finish(self, emit: &mut dyn FnMut(Vec<Value>) -> bool) {
        for (ri, row) in self.stored.rows.iter().enumerate() {
            if self.matched[ri] {
                continue;
            }
            let cells: Vec<(&Cell, LogicalType)> = self
                .stored_key
                .iter()
                .map(|&i| (&row[i], self.stored.fields[i].1))
                .collect();
            let mut r = vec![
                Value::Str("removed".into()),
                Self::key_text(&cells),
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null,
            ];
            r.extend(
                self.carried
                    .iter()
                    .map(|&(_, si, ty)| row.get(si).map_or(Value::Absent, |c| c.value(ty))),
            );
            if !emit(r) {
                return;
            }
        }
    }
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod store {
    use super::*;
    use rusqlite::types::{Value as Sv, ValueRef};
    use rusqlite::{Connection, OpenFlags, params};

    fn sv(c: &Cell) -> Sv {
        match c {
            Cell::Null => Sv::Null,
            Cell::Int(i) => Sv::Integer(*i),
            Cell::Real(x) => Sv::Real(*x),
            Cell::Text(s) => Sv::Text(s.clone()),
            Cell::Blob(b) => Sv::Blob(b.clone()),
        }
    }

    /// A value as [`Cell::of`] stores it, borrowed where it can be.
    fn out(v: &Value) -> rusqlite::types::ToSqlOutput<'_> {
        use rusqlite::types::ToSqlOutput::{Borrowed, Owned};
        match v {
            Value::Absent | Value::Null => Borrowed(ValueRef::Null),
            Value::Str(s) => Borrowed(ValueRef::Text(s.as_bytes())),
            Value::Bytes(b) => Borrowed(ValueRef::Blob(b)),
            Value::Bool(b) => Owned(Sv::Integer(i64::from(*b))),
            Value::I64(n) | Value::Time(n) | Value::Dur(n) => Owned(Sv::Integer(*n)),
            Value::F64(x) => Owned(Sv::Real(*x)),
            _ => Owned(sv(&Cell::of(v))),
        }
    }

    fn ref_of<'a>(o: &'a rusqlite::types::ToSqlOutput<'_>) -> ValueRef<'a> {
        use rusqlite::types::ToSqlOutput::{Borrowed, Owned};
        match o {
            Borrowed(r) => *r,
            Owned(v) => ValueRef::from(v),
            _ => ValueRef::Null,
        }
    }

    /// [`bytes`] of a value: what a split field is cut from.
    fn value_bytes(v: &Value) -> Option<&[u8]> {
        match v {
            Value::Str(s) => Some(s.as_bytes()),
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    /// `b`, a part of `like`'s bytes, of `like`'s kind ([`same_kind`] by reference: a cut at
    /// a `/` of text is text).
    fn part_of<'a>(like: &Value, b: &'a [u8]) -> ValueRef<'a> {
        match like {
            Value::Str(_) => ValueRef::Text(b),
            _ => ValueRef::Blob(b),
        }
    }

    fn cell(v: ValueRef<'_>) -> Cell {
        match v {
            ValueRef::Null => Cell::Null,
            ValueRef::Integer(i) => Cell::Int(i),
            ValueRef::Real(x) => Cell::Real(x),
            ValueRef::Text(t) => match std::str::from_utf8(t) {
                Ok(s) => Cell::Text(s.to_string()),
                Err(_) => Cell::Blob(t.to_vec()),
            },
            ValueRef::Blob(b) => Cell::Blob(b.to_vec()),
        }
    }

    fn e(x: rusqlite::Error) -> String {
        x.to_string()
    }

    /// How a field is stored (`fields.store`; see the module's notes).
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Store {
        Plain,
        Split,
        Base,
    }

    impl Store {
        fn name(self) -> &'static str {
            match self {
                Store::Plain => "",
                Store::Split => "split",
                Store::Base => "base",
            }
        }

        fn of(s: &str) -> Store {
            match s {
                "split" => Store::Split,
                "base" => Store::Base,
                _ => Store::Plain,
            }
        }
    }

    fn stores(fields: &[(u32, String, LogicalType)]) -> Vec<Store> {
        let split = |f: &(u32, String, LogicalType)| f.1 == "path" && f.2 == LogicalType::Path;
        let has = fields.iter().any(split);
        fields
            .iter()
            .map(|f| {
                if split(f) {
                    Store::Split
                } else if has && f.1 == "name" && f.2 == LogicalType::Path {
                    Store::Base
                } else {
                    Store::Plain
                }
            })
            .collect()
    }

    /// A path's directory and last component; `None` without a `/` or with a trailing one.
    pub(super) fn split_path(p: &[u8]) -> Option<(&[u8], &[u8])> {
        let i = p.iter().rposition(|&b| b == b'/')?;
        (i + 1 < p.len()).then(|| (&p[..i], &p[i + 1..]))
    }

    fn bytes(c: &Cell) -> Option<&[u8]> {
        match c {
            Cell::Text(s) => Some(s.as_bytes()),
            Cell::Blob(b) => Some(b),
            _ => None,
        }
    }

    /// `b` as a cell of `like`'s kind (text stays text: it was cut at a `/`).
    fn same_kind(like: &Cell, b: &[u8]) -> Cell {
        match like {
            Cell::Text(_) => match std::str::from_utf8(b) {
                Ok(s) => Cell::Text(s.to_string()),
                Err(_) => Cell::Blob(b.to_vec()),
            },
            _ => Cell::Blob(b.to_vec()),
        }
    }

    /// The id of directory `d` in `dirs`, adding it (and its parents) when new.
    fn intern(
        conn: &Connection,
        map: &mut HashMap<Vec<u8>, i64>,
        d: &[u8],
    ) -> rusqlite::Result<i64> {
        if let Some(&id) = map.get(d) {
            return Ok(id);
        }
        let (parent, name) = match d.iter().rposition(|&b| b == b'/') {
            Some(i) => (Some(intern(conn, map, &d[..i])?), &d[i + 1..]),
            None => (None, d),
        };
        let id = map.len() as i64;
        conn.prepare_cached("INSERT INTO dirs VALUES (?1, ?2, ?3)")?
            .execute(params![id, parent, name])?;
        map.insert(d.to_vec(), id);
        Ok(id)
    }

    fn q(n: &str) -> String {
        format!("\"{n}\"")
    }

    /// What `Writer::finish` adds once every row is in, for a layout with a split path
    /// field `f`: `dirpaths`, the full path of every directory computed once (the `dirpath`
    /// view is redefined over it, so `rows` no longer walks `dirs` recursively on each
    /// query), unique by path. Nothing for a layout without a split field. (Owner,
    /// 2026-12-02: measured on /usr, 260k rows, it is all of the gain, +3.4 MB; an index on
    /// `data(f__dir, f)` was +6.9 MB that no query used, and attribute indexes wait for the
    /// filter pushdown that lets a query reach them.)
    fn index_sql(split: &Option<String>) -> Option<String> {
        split.as_ref()?;
        Some(
            "CREATE TABLE dirpaths(id INTEGER PRIMARY KEY, path BLOB);
             INSERT INTO dirpaths SELECT id, path FROM dirpath;
             CREATE UNIQUE INDEX dirpaths_path ON dirpaths(path);
             DROP VIEW dirpath;
             CREATE VIEW dirpath(id, path) AS SELECT id, path FROM dirpaths;"
                .to_string(),
        )
    }

    /// `GVNIX_SNAPSHOT_INDEXES`: unset or anything but `off`/`0`/`no`: the indexes are built
    /// (owner, 2026-12-02: a cron `updatedb` may turn them off to save the time and space).
    pub(super) fn indexes_wanted(v: Option<&std::ffi::OsStr>) -> bool {
        !matches!(v.and_then(|v| v.to_str()), Some("off" | "0" | "no"))
    }

    /// `CREATE TABLE data(..)` and the views `dirpath` and `rows`.
    fn layout_sql(fields: &[(u32, String, LogicalType)], st: &[Store]) -> String {
        let mut cols = Vec::new();
        let mut view = Vec::new();
        let mut joins = String::new();
        let split = fields.iter().zip(st).find(|(_, s)| **s == Store::Split);
        for (k, (f, s)) in fields.iter().zip(st).enumerate() {
            let n = &f.1;
            match s {
                Store::Plain => {
                    cols.push(q(n));
                    view.push(format!("data.{} AS {}", q(n), q(n)));
                }
                Store::Split => {
                    let d = q(&format!("{n}__dir"));
                    cols.push(format!("{d} INTEGER"));
                    cols.push(q(n));
                    view.push(format!(
                        "CASE WHEN data.{d} IS NULL THEN data.{0} ELSE d{k}.path || '/' || data.{0} END AS {0}",
                        q(n)
                    ));
                    joins.push_str(&format!(" LEFT JOIN dirpath d{k} ON d{k}.id = data.{d}"));
                }
                Store::Base => {
                    cols.push(q(n));
                    let p = q(&split.expect("base needs split").0.1);
                    view.push(format!(
                        "CASE typeof(data.{0}) WHEN 'null' THEN data.{p} WHEN 'integer' THEN NULL ELSE data.{0} END AS {0}",
                        q(n)
                    ));
                }
            }
        }
        let view = if view.is_empty() {
            "NULL AS none".to_string()
        } else {
            view.join(", ")
        };
        format!(
            "CREATE TABLE dirs(id INTEGER PRIMARY KEY, parent INTEGER, name BLOB);
             CREATE TABLE data({});
             CREATE VIEW dirpath(id, path) AS WITH RECURSIVE d(id, path) AS (
               SELECT id, name FROM dirs WHERE parent IS NULL
               UNION ALL SELECT c.id, d.path || '/' || c.name FROM dirs c JOIN d ON c.parent = d.id)
             SELECT id, path FROM d;
             CREATE VIEW rows AS SELECT {view} FROM data{joins} ORDER BY data.rowid;",
            if cols.is_empty() {
                "none".to_string()
            } else {
                cols.join(", ")
            }
        )
    }

    /// Streams rows into a temporary file next to the target; [`Writer::finish`] renames it
    /// into place (mode 0600), so a reader sees the old snapshot or the new one.
    pub struct Writer {
        conn: Option<Connection>,
        tmp: PathBuf,
        path: PathBuf,
        ids: Vec<u32>,
        stores: Vec<Store>,
        /// The split path field's name, when the layout has one (`index_sql`).
        split_field: Option<String>,
        /// The names of the plain columns (the ones an attribute index may cover).
        plain: Vec<String>,
        dirs: HashMap<Vec<u8>, i64>,
        insert: String,
        rows: u64,
        meta: Meta,
    }

    impl Writer {
        pub fn create(
            path: &Path,
            meta: Meta,
            fields: &[(u32, String, LogicalType)],
        ) -> Result<Writer, String> {
            let dir = path.parent().unwrap_or(Path::new("."));
            mkdirs(dir)
                .map_err(|e| format!("{}: {}", dir.display(), crate::snapshot::io_text(&e)))?;
            let fname = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let tmp = dir.join(format!(".{fname}.tmp-{}", std::process::id()));
            let _ = std::fs::remove_file(&tmp);
            let conn =
                Connection::open(&tmp).map_err(|x| format!("{}: {}", tmp.display(), e(x)))?;
            let stores = stores(fields);
            let ncols = fields.len() + stores.iter().filter(|s| **s == Store::Split).count();
            let mut w = Writer {
                conn: None,
                tmp: tmp.clone(),
                path: path.to_path_buf(),
                ids: fields.iter().map(|f| f.0).collect(),
                stores: stores.clone(),
                split_field: fields
                    .iter()
                    .zip(&stores)
                    .find(|(_, s)| **s == Store::Split)
                    .map(|(f, _)| f.1.clone()),
                plain: fields
                    .iter()
                    .zip(&stores)
                    .filter(|(_, s)| **s == Store::Plain)
                    .map(|(f, _)| f.1.clone())
                    .collect(),
                dirs: HashMap::new(),
                insert: format!(
                    "INSERT INTO data VALUES ({})",
                    vec!["?"; ncols.max(1)].join(",")
                ),
                rows: 0,
                meta,
            };
            let sql = format!(
                "PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;
                 CREATE TABLE meta(k TEXT PRIMARY KEY, v TEXT);
                 CREATE TABLE fields(i INTEGER PRIMARY KEY, name TEXT, type TEXT, store TEXT);
                 {}
                 BEGIN;",
                layout_sql(fields, &stores)
            );
            let setup = conn.execute_batch(&sql).and_then(|_| {
                let mut st = conn.prepare("INSERT INTO fields VALUES (?1, ?2, ?3, ?4)")?;
                for (i, (f, s)) in fields.iter().zip(&stores).enumerate() {
                    st.execute(params![i as i64, f.1, type_name(f.2), s.name()])?;
                }
                Ok(())
            });
            w.conn = Some(conn);
            if let Err(x) = setup {
                w.abandon();
                return Err(format!("{}: {}", path.display(), e(x)));
            }
            Ok(w)
        }

        pub fn add(&mut self, row: &[Value]) -> Result<(), String> {
            use rusqlite::types::ToSqlOutput;
            let Some(conn) = &self.conn else {
                return Ok(());
            };
            // Bound from the row by reference (api-0.106 follow-up, updatedb's G10): a `Cell`
            // per field and an owned copy of each for the statement cost ~1/3 of a 200k-path
            // updatedb. The stored values are `Cell::of`'s, as before.
            let (ids, stores, dirs, insert) =
                (&self.ids, &self.stores, &mut self.dirs, &self.insert);
            let null = Value::Null;
            let field = |k: usize| row.get(ids[k] as usize).unwrap_or(&null);
            let r = (|| -> rusqlite::Result<()> {
                // the split field first: a base field compares with its last component
                let mut split: Option<(Option<i64>, ToSqlOutput<'_>)> = None;
                if let Some(k) = stores.iter().position(|s| *s == Store::Split) {
                    let v = field(k);
                    split = Some(match value_bytes(v).and_then(split_path) {
                        Some((d, b)) => (
                            Some(intern(conn, dirs, d)?),
                            ToSqlOutput::Borrowed(part_of(v, b)),
                        ),
                        None => (None, out(v)),
                    });
                }
                let mut st = conn.prepare_cached(insert)?;
                let mut i = 1;
                for (k, s) in stores.iter().enumerate() {
                    let v = field(k);
                    match s {
                        Store::Plain => {
                            st.raw_bind_parameter(i, out(v))?;
                            i += 1;
                        }
                        Store::Split => {
                            let (d, b) = split.as_ref().expect("split");
                            st.raw_bind_parameter(i, *d)?;
                            st.raw_bind_parameter(i + 1, b)?;
                            i += 2;
                        }
                        Store::Base => {
                            let o = out(v);
                            let b = match (&split, ref_of(&o)) {
                                (_, ValueRef::Null) => ToSqlOutput::Owned(Sv::Integer(0)),
                                (Some((_, b)), r @ (ValueRef::Text(_) | ValueRef::Blob(_)))
                                    if matches!(
                                        ref_of(b),
                                        ValueRef::Text(_) | ValueRef::Blob(_)
                                    ) && ref_of(b) == r =>
                                {
                                    ToSqlOutput::Owned(Sv::Null)
                                }
                                _ => o,
                            };
                            st.raw_bind_parameter(i, b)?;
                            i += 1;
                        }
                    }
                }
                if i == 1 {
                    st.raw_bind_parameter(1, Sv::Null)?;
                }
                st.raw_execute()?;
                Ok(())
            })();
            match r {
                Ok(()) => {
                    self.rows += 1;
                    Ok(())
                }
                Err(x) => Err(format!("{}: {}", self.path.display(), e(x))),
            }
        }

        pub fn finish(mut self) -> Result<u64, String> {
            let conn = self.conn.take().expect("open");
            self.meta.rows = self.rows;
            let done = (|| {
                {
                    let mut st = conn.prepare("INSERT INTO meta VALUES (?1, ?2)")?;
                    for (k, v) in self.meta.pairs() {
                        st.execute(params![k, v])?;
                    }
                }
                // The indexes, once, after the last row (owner, 2026-12-02): a file is
                // written once and read many times, so the inserts run without them and
                // they are built in one pass here.
                if indexes_wanted(std::env::var_os("GVNIX_SNAPSHOT_INDEXES").as_deref()) {
                    if let Some(sql) = index_sql(&self.split_field) {
                        conn.execute_batch(&sql)?;
                    }
                    // the attribute indexes (api-0.111), on the plain columns this schema
                    // lists, for the filters a read pushes down
                    for c in indexed_for(&self.meta.schema) {
                        if self.plain.iter().any(|p| p == c) {
                            conn.execute_batch(&format!(
                                "CREATE INDEX {} ON data({});",
                                q(&format!("data_{c}")),
                                q(c)
                            ))?;
                        }
                    }
                }
                conn.execute_batch("COMMIT;")?;
                conn.close().map_err(|(_, x)| x)
            })();
            if let Err(x) = done {
                let _ = std::fs::remove_file(&self.tmp);
                return Err(format!("{}: {}", self.path.display(), e(x)));
            }
            let fin = (|| -> std::io::Result<()> {
                // for writing: Windows syncs no other file
                let f = std::fs::OpenOptions::new().write(true).open(&self.tmp)?;
                f.sync_all()?;
                drop(f);
                gvnix_sys::make_private(&self.tmp)?;
                std::fs::rename(&self.tmp, &self.path)
            })();
            if let Err(x) = fin {
                let _ = std::fs::remove_file(&self.tmp);
                return Err(format!(
                    "{}: {}",
                    self.path.display(),
                    crate::snapshot::io_text(&x)
                ));
            }
            Ok(self.rows)
        }

        fn abandon(&mut self) {
            drop(self.conn.take());
            let _ = std::fs::remove_file(&self.tmp);
        }
    }

    impl Drop for Writer {
        fn drop(&mut self) {
            if self.conn.is_some() {
                self.abandon();
            }
        }
    }

    fn mkdirs(dir: &Path) -> std::io::Result<()> {
        gvnix_sys::create_private_dirs(dir)
    }

    fn open_ro(path: &Path) -> Result<Connection, String> {
        Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|x| format!("{}: {}", path.display(), e(x)))
    }

    fn read_meta(conn: &Connection, path: &Path) -> Result<Meta, String> {
        let pairs: Result<HashMap<String, String>, rusqlite::Error> = (|| {
            let mut st = conn.prepare("SELECT k, v FROM meta")?;
            let it = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            it.collect()
        })();
        let pairs = pairs.map_err(|x| format!("{}: {}", path.display(), e(x)))?;
        Meta::from_pairs(&pairs).map_err(|m| format!("{}: {m}", path.display()))
    }

    /// A `.zst` file is decompressed to a temporary file first (kept while it is read).
    fn plain(path: &Path) -> Result<(PathBuf, Option<tempfile::TempPath>), String> {
        if path.extension().is_none_or(|e| e != "zst") {
            return Ok((path.to_path_buf(), None));
        }
        let io = |x: std::io::Error| format!("{}: {}", path.display(), io_text(&x));
        let src = std::fs::File::open(path).map_err(io)?;
        let mut tmp = tempfile::NamedTempFile::new().map_err(io)?;
        zstd::stream::copy_decode(src, tmp.as_file_mut()).map_err(io)?;
        let tp = tmp.into_temp_path();
        Ok((tp.to_path_buf(), Some(tp)))
    }

    /// Compresses a snapshot file to `<path>.zst` (zstd; written to a temporary file and
    /// renamed, 0600) and removes the original. Returns the new path.
    pub fn compress(path: &Path) -> Result<PathBuf, String> {
        let io = |x: std::io::Error| format!("{}: {}", path.display(), io_text(&x));
        let mut name = path.as_os_str().to_owned();
        name.push(".zst");
        let out = PathBuf::from(name);
        let mut tmp_name = out.as_os_str().to_owned();
        tmp_name.push(format!(".tmp-{}", std::process::id()));
        let tmp = PathBuf::from(tmp_name);
        let r = (|| -> std::io::Result<()> {
            let src = std::fs::File::open(path)?;
            let dst = std::fs::File::create(&tmp)?;
            gvnix_sys::make_private(&tmp)?;
            let mut enc = zstd::stream::Encoder::new(dst, 19)?;
            std::io::copy(&mut std::io::BufReader::new(src), &mut enc)?;
            enc.finish()?.sync_all()?;
            std::fs::rename(&tmp, &out)?;
            std::fs::remove_file(path)
        })();
        if let Err(x) = r {
            let _ = std::fs::remove_file(&tmp);
            return Err(io(x));
        }
        Ok(out)
    }

    /// Errors name the file asked for, not a temporary copy.
    fn open_named(p: &Path, path: &Path) -> Result<Connection, String> {
        open_ro(p).map_err(|m| m.replace(&p.display().to_string(), &path.display().to_string()))
    }

    pub fn read_meta_only(path: &Path) -> Result<Meta, String> {
        let (p, _keep) = plain(path)?;
        let conn = open_named(&p, path)?;
        read_meta(&conn, path)
    }

    /// Format 2's `data` back as rows of [`Cell`]s, paths rebuilt from `dirs`, each handed to
    /// `each` as it is read (only the directory table is held: api-0.116). `Break` stops.
    fn read_data(
        conn: &Connection,
        stores: &[Store],
        n: usize,
        pushed: Option<&PushedWhere>,
        each: &mut dyn FnMut(Vec<Cell>) -> ControlFlow<()>,
    ) -> rusqlite::Result<()> {
        let mut full: Vec<Vec<u8>> = Vec::new();
        {
            let mut st = conn.prepare("SELECT id, parent, name FROM dirs ORDER BY id")?;
            let mut it = st.query([])?;
            while let Some(r) = it.next()? {
                let id: i64 = r.get(0)?;
                let parent: Option<i64> = r.get(1)?;
                let name = match r.get_ref(2)? {
                    ValueRef::Text(t) | ValueRef::Blob(t) => t.to_vec(),
                    _ => Vec::new(),
                };
                let mut p = match parent {
                    Some(i) if (i as usize) < full.len() => {
                        let mut p = full[i as usize].clone();
                        p.push(b'/');
                        p
                    }
                    Some(_) => return Err(rusqlite::Error::InvalidQuery),
                    None => Vec::new(),
                };
                if id as usize != full.len() {
                    return Err(rusqlite::Error::InvalidQuery);
                }
                p.extend_from_slice(&name);
                full.push(p);
            }
        }
        let (sql, params): (String, Vec<rusqlite::types::Value>) = match pushed {
            Some(w) => (
                format!("SELECT * FROM data WHERE {} ORDER BY rowid", w.sql),
                w.params.iter().map(|v| sv(&Cell::of(v))).collect(),
            ),
            None => ("SELECT * FROM data ORDER BY rowid".to_string(), Vec::new()),
        };
        let mut st = conn.prepare(&sql)?;
        let mut it = st.query(rusqlite::params_from_iter(params.iter()))?;
        while let Some(r) = it.next()? {
            let mut row = Vec::with_capacity(n);
            let mut col = 0;
            let mut base: Option<Cell> = None;
            let mut pending: Vec<usize> = Vec::new();
            for s in stores {
                match s {
                    Store::Plain => {
                        row.push(cell(r.get_ref(col)?));
                        col += 1;
                    }
                    Store::Split => {
                        let d: Option<i64> = r.get(col)?;
                        let b = cell(r.get_ref(col + 1)?);
                        let v = match (d, bytes(&b)) {
                            (Some(i), Some(bb)) => {
                                let dir =
                                    full.get(i as usize).ok_or(rusqlite::Error::InvalidQuery)?;
                                let mut p = Vec::with_capacity(dir.len() + 1 + bb.len());
                                p.extend_from_slice(dir);
                                p.push(b'/');
                                p.extend_from_slice(bb);
                                same_kind(&b, &p)
                            }
                            _ => b.clone(),
                        };
                        base = Some(b);
                        row.push(v);
                        col += 2;
                    }
                    Store::Base => {
                        let c = match r.get_ref(col)? {
                            ValueRef::Null => {
                                pending.push(row.len());
                                Cell::Null
                            }
                            ValueRef::Integer(_) => Cell::Null,
                            v => cell(v),
                        };
                        row.push(c);
                        col += 1;
                    }
                }
            }
            for i in pending {
                row[i] = base.clone().unwrap_or(Cell::Null);
            }
            if each(row).is_break() {
                break;
            }
        }
        Ok(())
    }

    pub fn read(path: &Path) -> Result<Stored, String> {
        read_where(path, None)
    }

    /// [`read`] with a filter pushed into the file (api-0.111): only the rows `pushed` lets
    /// through (a superset of what the query keeps), through the attribute indexes when the
    /// file has them. A format-1 file, or no filter, is read whole. All rows are held: a
    /// reader of large files uses [`read_each`].
    pub fn read_where(path: &Path, pushed: Option<&PushedWhere>) -> Result<Stored, String> {
        let mut rows = Vec::new();
        let head = read_each(path, pushed, &mut |_| ControlFlow::Continue(()), &mut |r| {
            rows.push(r);
            ControlFlow::Continue(())
        })?;
        Ok(Stored {
            meta: head.meta,
            fields: head.fields,
            rows,
        })
    }

    /// [`read_where`], streamed (api-0.116): `start` gets the file's meta and fields before
    /// any row (`Break` there reads no row), then `each` gets the rows one by one in the
    /// file's order (`Break` stops the read). Memory is the directory table and one row, not
    /// the file's rows (`locate` over a 20.6 M-path database: ~13 GB held by `read_where`).
    pub fn read_each(
        path: &Path,
        pushed: Option<&PushedWhere>,
        start: &mut dyn FnMut(&Header) -> ControlFlow<()>,
        each: &mut dyn FnMut(Vec<Cell>) -> ControlFlow<()>,
    ) -> Result<Header, String> {
        let (p, _keep) = plain(path)?;
        let conn = open_named(&p, path)?;
        let meta = read_meta(&conn, path)?;
        let wrap = |x: rusqlite::Error| format!("{}: {}", path.display(), e(x));
        let v2: bool = conn
            .query_row(
                "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'data'",
                [],
                |r| r.get(0),
            )
            .map_err(wrap)?;
        let three: Vec<(String, LogicalType, Store)> = {
            let sql = if v2 {
                "SELECT name, type, store FROM fields ORDER BY i"
            } else {
                "SELECT name, type, '' FROM fields ORDER BY i"
            };
            let mut st = conn.prepare(sql).map_err(wrap)?;
            let it = st
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        type_of(&r.get::<_, String>(1)?),
                        Store::of(&r.get::<_, String>(2)?),
                    ))
                })
                .map_err(wrap)?;
            it.collect::<Result<_, _>>().map_err(wrap)?
        };
        let stores: Vec<Store> = three.iter().map(|f| f.2).collect();
        let fields: Vec<(String, LogicalType)> = three.into_iter().map(|f| (f.0, f.1)).collect();
        let head = Header { meta, fields };
        if start(&head).is_break() {
            return Ok(head);
        }
        let n = head.fields.len();
        if v2 {
            read_data(&conn, &stores, n, pushed, each).map_err(wrap)?;
        } else {
            let cols: Vec<String> = head.fields.iter().map(|f| q(&f.0)).collect();
            let sql = if cols.is_empty() {
                "SELECT NULL FROM rows WHERE 0".to_string()
            } else {
                format!("SELECT {} FROM rows ORDER BY rowid", cols.join(", "))
            };
            let mut st = conn.prepare(&sql).map_err(wrap)?;
            let mut it = st.query([]).map_err(wrap)?;
            while let Some(r) = it.next().map_err(wrap)? {
                let row = (0..n)
                    .map(|i| r.get_ref(i).map(cell))
                    .collect::<Result<Vec<Cell>, _>>()
                    .map_err(wrap)?;
                if each(row).is_break() {
                    break;
                }
            }
        }
        Ok(head)
    }
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
pub use store::{Writer, compress, read, read_each, read_meta_only, read_where};

/// Elsewhere: snapshots need the bundled sqlite, built on Linux only for now.
#[cfg(not(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
)))]
mod store_unsupported {
    use super::*;
    const WHY: &str = "snapshots are not supported on this platform yet";

    pub struct Writer;

    impl Writer {
        pub fn create(
            _path: &Path,
            _meta: Meta,
            _fields: &[(u32, String, LogicalType)],
        ) -> Result<Writer, String> {
            Err(WHY.into())
        }
        pub fn add(&mut self, _row: &[Value]) -> Result<(), String> {
            Err(WHY.into())
        }
        pub fn finish(self) -> Result<u64, String> {
            Err(WHY.into())
        }
    }

    pub fn read(_path: &Path) -> Result<Stored, String> {
        Err(WHY.into())
    }

    pub fn read_where(_path: &Path, _pushed: Option<&PushedWhere>) -> Result<Stored, String> {
        Err(WHY.into())
    }

    pub fn read_each(
        _path: &Path,
        _pushed: Option<&PushedWhere>,
        _start: &mut dyn FnMut(&Header) -> ControlFlow<()>,
        _each: &mut dyn FnMut(Vec<Cell>) -> ControlFlow<()>,
    ) -> Result<Header, String> {
        Err(WHY.into())
    }

    pub fn read_meta_only(_path: &Path) -> Result<Meta, String> {
        Err(WHY.into())
    }

    pub fn compress(_path: &Path) -> Result<PathBuf, String> {
        Err(WHY.into())
    }
}

#[cfg(not(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
)))]
pub use store_unsupported::{Writer, compress, read, read_each, read_meta_only, read_where};

/// One snapshot on disk, for `gvnix snapshot list`.
#[derive(Clone, Debug)]
pub struct Listed {
    pub place: Place,
    pub applet: String,
    pub name: String,
    pub path: PathBuf,
}

/// Every snapshot in both places (system first), sorted by applet and name; `applet`
/// narrows it.
pub fn list(env: &dyn Fn(&str) -> Option<OsString>, applet: Option<&str>) -> Vec<Listed> {
    let mut out = Vec::new();
    for place in [Place::System, Place::User] {
        let Some(b) = base(place, env) else { continue };
        let Ok(rd) = std::fs::read_dir(&b) else {
            continue;
        };
        let mut apps: Vec<String> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|a| applet.is_none_or(|x| x == a))
            .collect();
        apps.sort();
        for a in apps {
            let Ok(rd) = std::fs::read_dir(b.join(&a)) else {
                continue;
            };
            let mut names: Vec<String> = rd
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| !n.starts_with('.'))
                .filter_map(|n| n.strip_suffix(".sqlite").map(str::to_string))
                .collect();
            names.sort();
            for n in names {
                out.push(Listed {
                    place,
                    path: b.join(&a).join(format!("{n}.sqlite")),
                    applet: a.clone(),
                    name: n,
                });
            }
        }
    }
    out
}

impl Listed {
    /// `s:du/base`.
    pub fn label(&self) -> String {
        format!("{}{}/{}", self.place.prefix(), self.applet, self.name)
    }
}

/// `[s:|u:]APPLET/NAME` (`gvnix snapshot show|rm`).
pub fn parse_qualified(s: &str) -> Result<(String, SnapRef), String> {
    let (pre, rest) = match s.get(..2) {
        Some(p @ ("s:" | "u:")) => (p, &s[2..]),
        _ => ("", s),
    };
    let Some((applet, name)) = rest.split_once('/') else {
        return Err(format!("'{s}': expected [s:|u:]APPLET/NAME"));
    };
    if applet.is_empty()
        || !applet
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!("'{s}': invalid applet name '{applet}'"));
    }
    Ok((applet.to_string(), parse_ref(&format!("{pre}{name}"))?))
}

/// An I/O error's text without Rust's ` (os error N)` suffix (strerror's words).
pub fn io_text(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.rfind(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(
            parse_ref("s:golden").unwrap(),
            SnapRef {
                place: Some(Place::System),
                name: "golden".into()
            }
        );
        assert_eq!(parse_ref("base-1.x").unwrap().place, None);
        for bad in ["", "u:", ".x", "a/b", "../x", "a b", "s:.."] {
            assert!(parse_ref(bad).is_err(), "{bad}");
        }
        let (a, r) = parse_qualified("u:du/base").unwrap();
        assert_eq!(
            (a.as_str(), r.place, r.name.as_str()),
            ("du", Some(Place::User), "base")
        );
        assert!(parse_qualified("du").is_err());
        assert!(parse_qualified("../du/x").is_err());
    }

    #[test]
    fn places() {
        let env = |k: &str| match k {
            "HOME" => Some(OsString::from("/h")),
            "GVNIX_SYSTEM_DIR" => Some(OsString::from("/sys")),
            _ => None,
        };
        assert_eq!(
            file(Place::User, "du", "a", &env).unwrap(),
            PathBuf::from("/h/.gvnix/snapshots/du/a.sqlite")
        );
        assert_eq!(
            file(Place::System, "du", "a", &env).unwrap(),
            PathBuf::from("/sys/snapshots/du/a.sqlite")
        );
        let none = |_: &str| None;
        // on Windows any user could make that folder, so there is none
        assert_eq!(
            base(Place::System, &none),
            (!cfg!(windows)).then(|| PathBuf::from("/var/lib/gvnix/snapshots"))
        );
        assert!(base(Place::User, &none).is_none());
    }

    fn schema() -> Schema {
        use FieldCost::Free;
        use LogicalType as T;
        Schema::new(
            SchemaId::new("coreutils.du", "1"),
            vec![
                FieldDef::new("path", T::Path, Free, ""),
                FieldDef::new("size", T::U64, Free, ""),
                FieldDef::new("mtime", T::Time, Free, ""),
                FieldDef::new("is_total", T::Bool, Free, ""),
            ],
        )
    }

    fn row(p: &str, size: u64, mtime: i64) -> Vec<Value> {
        vec![
            Value::Str(p.into()),
            Value::U64(size),
            Value::Time(mtime),
            Value::Bool(false),
        ]
    }

    fn stored(rows: &[Vec<Value>]) -> Stored {
        let s = schema();
        let f = stored_fields(&s);
        Stored {
            meta: Meta {
                key: vec!["path".into(), "is_total".into()],
                schema: "coreutils.du@1".into(),
                ..Default::default()
            },
            fields: f.iter().map(|(_, n, t)| (n.clone(), *t)).collect(),
            rows: rows
                .iter()
                .map(|r| {
                    f.iter()
                        .map(|(i, _, _)| Cell::of(&r[*i as usize]))
                        .collect()
                })
                .collect(),
        }
    }

    fn run(d: &mut Differ, live: &[Vec<Value>]) -> Vec<Vec<Value>> {
        let mut out = Vec::new();
        for r in live {
            d.live(r, &mut |x| {
                out.push(x);
                true
            });
        }
        out
    }

    #[test]
    fn diff_rows() {
        let old = stored(&[row("a", 10, 0), row("b", 5, 0), row("gone", 1, 0)]);
        let mut d = Differ::new(old, &schema(), &[]).unwrap();
        let mut out = run(
            &mut d,
            &[
                row("a", 10, 0),
                row("b", 9, 3_500_000_000),
                row("new", 2, 0),
            ],
        );
        d.finish(&mut |x| {
            out.push(x);
            true
        });
        let s = |x: &str| Value::Str(x.into());
        assert_eq!(out.len(), 4, "{out:?}");
        assert_eq!(
            out[0],
            vec![
                s("changed"),
                s("b false"),
                s("size"),
                s("5"),
                s("9"),
                Value::I64(4)
            ]
        );
        assert_eq!(out[1][2], s("mtime"));
        assert_eq!(out[1][5], Value::I64(3));
        assert_eq!(out[2][..2], [s("added"), s("new false")]);
        assert_eq!(out[3][..2], [s("removed"), s("gone false")]);
    }

    #[test]
    fn diff_ignore_and_duplicates() {
        let old = stored(&[row("a", 1, 0), row("a", 2, 0)]);
        let mut d = Differ::new(old.clone(), &schema(), &["size".into()]).unwrap();
        assert!(run(&mut d, &[row("a", 7, 0), row("a", 8, 0)]).is_empty());
        assert!(Differ::new(old.clone(), &schema(), &["nope".into()]).is_err());
        assert!(Differ::new(old, &schema(), &["path".into()]).is_err());
    }

    #[test]
    fn weeks_by_iso_8601() {
        let day = |y: i64, m: i64, d: i64| {
            // days from civil (Hinnant), for the test only
            let y2 = if m <= 2 { y - 1 } else { y };
            let era = y2.div_euclid(400);
            let yoe = y2 - era * 400;
            let mp = if m > 2 { m - 3 } else { m + 9 };
            let doy = (153 * mp + 2) / 5 + d - 1;
            let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
            (era * 146_097 + doe - 719_468) * 86_400_000_000_000
        };
        assert_eq!(week_name(day(2026, 11, 30)), "2026-W49");
        assert_eq!(week_name(day(2026, 1, 1)), "2026-W01");
        assert_eq!(week_name(day(2027, 1, 1)), "2026-W53");
        assert_eq!(week_name(day(2024, 12, 30)), "2025-W01");
        assert_eq!(week_name(day(2021, 1, 3)), "2020-W53");
        assert_eq!(week_name(day(2024, 2, 29)), "2024-W09");
        assert_eq!(week_name(0), "1970-W01");
        let t = tempfile::tempdir().unwrap();
        for n in [
            "2026-W49.sqlite",
            "2026-W47.sqlite.zst",
            "junk.sqlite",
            "2026-W4.sqlite",
        ] {
            std::fs::write(t.path().join(n), "").unwrap();
        }
        let w: Vec<String> = weeks(t.path()).into_iter().map(|(w, _)| w).collect();
        assert_eq!(w, ["2026-W47", "2026-W49"]);
    }

    #[test]
    fn cells() {
        assert_eq!(
            Cell::of(&Value::U64(u64::MAX)),
            Cell::Text(u64::MAX.to_string())
        );
        assert_eq!(
            Cell::Int(0o644).display(LogicalType::Mode),
            Value::Str("644".into())
        );
        assert_eq!(
            delta(&Cell::Int(5), &Cell::Int(2), LogicalType::U64),
            Value::I64(-3)
        );
        assert_eq!(
            delta(&Cell::Real(1.0), &Cell::Real(2.0), LogicalType::F64),
            Value::Null
        );
    }

    #[cfg(any(
        target_os = "linux",
        all(any(target_os = "macos", windows), feature = "desktop")
    ))]
    #[test]
    fn write_then_read() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("du/a.sqlite");
        let s = schema();
        let f = stored_fields(&s);
        let meta = Meta {
            applet: "du".into(),
            schema: "coreutils.du@1".into(),
            key: vec!["path".into(), "is_total".into()],
            ..Default::default()
        };
        let mut w = Writer::create(&p, meta, &f).unwrap();
        w.add(&row("x", 3, 7)).unwrap();
        w.add(&[
            Value::Bytes(b"\xff".to_vec().into()),
            Value::U64(1),
            Value::Null,
            Value::Bool(true),
        ])
        .unwrap();
        assert!(!p.exists(), "renamed into place only at the end");
        assert_eq!(w.finish().unwrap(), 2);
        let back = read(&p).unwrap();
        assert_eq!(back.meta.rows, 2);
        assert_eq!(back.meta.key, vec!["path", "is_total"]);
        assert_eq!(
            back.rows[0],
            vec![
                Cell::Text("x".into()),
                Cell::Int(3),
                Cell::Int(7),
                Cell::Int(0)
            ]
        );
        assert_eq!(back.rows[1][0], Cell::Blob(vec![0xff]));
        #[cfg(unix)]
        let mode = |p: &Path| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(p).unwrap().permissions().mode() & 0o777
        };
        #[cfg(unix)] // on Windows an access list: gvnix-sys tests it
        assert_eq!(mode(&p), 0o600);
        assert_eq!(
            std::fs::read_dir(t.path().join("du")).unwrap().count(),
            1,
            "no temp left"
        );
        // compressed: read the same, original gone
        let z = compress(&p).unwrap();
        assert!(!p.exists());
        assert_eq!(z.file_name().unwrap(), "a.sqlite.zst");
        #[cfg(unix)] // on Windows an access list: gvnix-sys tests it
        assert_eq!(mode(&z), 0o600);
        assert_eq!(read(&z).unwrap(), back);
        assert_eq!(read_meta_only(&z).unwrap().rows, 2);
    }

    type PathName = (Option<Vec<u8>>, Option<Vec<u8>>);

    /// Format 2: paths split into `dirs` and a last component, `name` derived; read back
    /// exactly (text stays text, bytes stay bytes), and the `rows` view shows full paths.
    #[test]
    fn split_paths_round_trip() {
        use FieldCost::Free;
        use LogicalType as T;
        let s = Schema::new(
            SchemaId::new("gvnix.locate", "1"),
            vec![
                FieldDef::new("path", T::Path, Free, ""),
                FieldDef::new("name", T::Path, Free, ""),
                FieldDef::new("size", T::U64, Free, ""),
            ],
        );
        let f = stored_fields(&s);
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("updatedb/w.sqlite");
        let meta = Meta {
            applet: "updatedb".into(),
            schema: "gvnix.locate@1".into(),
            key: vec!["path".into()],
            ..Default::default()
        };
        let st = |x: &str| Value::Str(x.into());
        let by = |x: &[u8]| Value::Bytes(x.to_vec().into());
        let rows: Vec<Vec<Value>> = vec![
            vec![st("/usr/bin/ls"), st("ls"), Value::U64(1)],
            vec![st("/usr/bin/cat"), st("other"), Value::U64(2)],
            vec![st("/usr/bin"), Value::Null, Value::U64(3)],
            vec![st("/"), st("/"), Value::U64(4)],
            vec![st("a/"), st("a"), Value::U64(5)],
            vec![st("x"), st("x"), Value::U64(6)],
            vec![st("a//b"), st("b"), Value::U64(7)],
            vec![st("rel/c"), st(""), Value::U64(8)],
            vec![by(b"/usr/\xff/z"), by(b"z"), Value::U64(9)],
            vec![by(b"/usr/bin/ls"), st("ls"), Value::U64(10)],
            vec![Value::Null, Value::Null, Value::Null],
            vec![st("/usr"), st("usr"), Value::U64(12)],
        ];
        let mut w = Writer::create(&p, meta, &f).unwrap();
        for r in &rows {
            w.add(r).unwrap();
        }
        w.finish().unwrap();
        let back = read(&p).unwrap();
        let want: Vec<Vec<Cell>> = rows
            .iter()
            .map(|r| r.iter().map(Cell::of).collect())
            .collect();
        assert_eq!(back.rows, want);
        // streamed (api-0.116): the same rows in the same order, the header first; a Break in
        // `each` stops at once, a Break in `start` reads no row
        let (mut got, mut heads) = (Vec::new(), 0);
        let head = read_each(
            &p,
            None,
            &mut |h| {
                heads += 1;
                assert_eq!(h.fields, back.fields);
                ControlFlow::Continue(())
            },
            &mut |r| {
                got.push(r);
                ControlFlow::Continue(())
            },
        )
        .unwrap();
        assert_eq!((heads, &got, &head.meta), (1, &want, &back.meta));
        let mut n = 0;
        read_each(&p, None, &mut |_| ControlFlow::Continue(()), &mut |_| {
            n += 1;
            if n == 3 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap();
        assert_eq!(n, 3);
        let mut any = false;
        read_each(&p, None, &mut |_| ControlFlow::Break(()), &mut |_| {
            any = true;
            ControlFlow::Continue(())
        })
        .unwrap();
        assert!(!any);
        // the file is smaller for it: `name` equal to the last component is not stored
        let conn = rusqlite::Connection::open(&p).unwrap();
        let derived: i64 = conn
            .query_row("SELECT count(*) FROM data WHERE name IS NULL", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(derived, 6, "ls, a/, /, x, b, usr");
        let dirs: i64 = conn
            .query_row("SELECT count(*) FROM dirs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(dirs, 7, "'', /usr, /usr/bin, a, a/, rel, /usr/\\xff");
        // plain SQL sees full paths and names through the view
        let bytes = |v: rusqlite::types::ValueRef<'_>| match v {
            rusqlite::types::ValueRef::Text(t) | rusqlite::types::ValueRef::Blob(t) => {
                Some(t.to_vec())
            }
            _ => None,
        };
        let v: Vec<PathName> = conn
            .prepare("SELECT path, name FROM rows")
            .unwrap()
            .query_map([], |r| Ok((bytes(r.get_ref(0)?), bytes(r.get_ref(1)?))))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let want: Vec<PathName> = rows
            .iter()
            .map(|r| {
                let b = |x: &Value| match Cell::of(x) {
                    Cell::Text(s) => Some(s.into_bytes()),
                    Cell::Blob(b) => Some(b),
                    _ => None,
                };
                (b(&r[0]), b(&r[1]))
            })
            .collect();
        assert_eq!(v, want);
        // the indexes, built by `finish` after the last row (owner, 2026-12-02)
        let names: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type IN ('index', 'table') ORDER BY name",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for n in ["dirpaths", "dirpaths_path"] {
            assert!(names.iter().any(|x| x == n), "{n} in {names:?}");
        }
        let materialized: i64 = conn
            .query_row("SELECT count(*) FROM dirpaths", [], |r| r.get(0))
            .unwrap();
        assert_eq!(materialized, dirs, "every directory's path, once");
        let plan = |sql: &str| -> String {
            conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map([], |r| r.get::<_, String>(3))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
                .join(" | ")
        };
        assert!(
            !names.iter().any(|x| x == "data_dir_name"),
            "dropped: no query used it"
        );
        let p2 = plan("SELECT id FROM dirpaths WHERE path = '/usr/bin'");
        assert!(p2.contains("dirpaths_path"), "{p2}");
        let p3 = plan("SELECT path FROM rows");
        assert!(!p3.contains("RECURSIVE") && !p3.contains("dirs"), "{p3}");
    }

    /// `GVNIX_SNAPSHOT_INDEXES=off|0|no` turns the indexes off; anything else keeps them.
    #[cfg(any(
        target_os = "linux",
        all(any(target_os = "macos", windows), feature = "desktop")
    ))]
    #[test]
    fn the_index_switch() {
        use super::store::indexes_wanted;
        use std::ffi::OsStr;
        assert!(indexes_wanted(None));
        for on in ["", "on", "1", "yes", "OFF"] {
            assert!(indexes_wanted(Some(OsStr::new(on))), "{on:?}");
        }
        for off in ["off", "0", "no"] {
            assert!(!indexes_wanted(Some(OsStr::new(off))), "{off:?}");
        }
    }

    /// api-0.111: `gvnix.locate` gets an index on each attribute `indexed_for` lists, after
    /// the last row; a schema without a list gets none.
    #[test]
    fn attribute_indexes_for_a_locate_database() {
        use FieldCost::Free;
        use LogicalType as T;
        let s = Schema::new(
            SchemaId::new("gvnix.locate", "1"),
            vec![
                FieldDef::new("path", T::Path, Free, ""),
                FieldDef::new("size", T::U64, Free, ""),
                FieldDef::new("mtime", T::Time, Free, ""),
                FieldDef::new("uid", T::U64, Free, ""),
            ],
        );
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("u/w.sqlite");
        let meta = Meta {
            schema: "gvnix.locate@1".into(),
            ..Default::default()
        };
        let mut w = Writer::create(&p, meta, &stored_fields(&s)).unwrap();
        w.add(&[
            Value::Str("/a/b".into()),
            Value::U64(1),
            Value::Time(2),
            Value::U64(0),
        ])
        .unwrap();
        w.finish().unwrap();
        let conn = rusqlite::Connection::open(&p).unwrap();
        let names: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            names,
            ["data_mtime", "data_size", "data_uid", "dirpaths_path"]
        );
        let plan: String = conn
            .query_row(
                "EXPLAIN QUERY PLAN SELECT * FROM data WHERE size > 0",
                [],
                |r| r.get(3),
            )
            .unwrap();
        assert!(plan.contains("data_size"), "{plan}");
        assert_eq!(indexed_for("proc.process@1"), &[] as &[&str]);
    }

    /// A layout without a path field (`ps --snapshot`) gets no index and no `dirpaths`.
    #[test]
    fn no_indexes_without_a_split_path() {
        use FieldCost::Free;
        use LogicalType as T;
        let s = Schema::new(
            SchemaId::new("proc.process", "1"),
            vec![FieldDef::new("pid", T::U64, Free, "")],
        );
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("ps/w.sqlite");
        let mut w = Writer::create(&p, Meta::default(), &stored_fields(&s)).unwrap();
        w.add(&[Value::U64(1)]).unwrap();
        w.finish().unwrap();
        let conn = rusqlite::Connection::open(&p).unwrap();
        let n: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name IN ('dirpaths', 'dirpaths_path')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 0);
        assert_eq!(read(&p).unwrap().rows.len(), 1);
    }

    #[test]
    fn reads_format_1() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("old.sqlite");
        let conn = rusqlite::Connection::open(&p).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta(k TEXT PRIMARY KEY, v TEXT);
             CREATE TABLE fields(i INTEGER PRIMARY KEY, name TEXT, type TEXT);
             CREATE TABLE rows(\"path\", \"size\");
             INSERT INTO meta VALUES ('format', 'gvnix-snapshot-1'), ('applet', 'du'),
               ('schema', 'coreutils.du@1'), ('key', 'path'), ('rows', '1');
             INSERT INTO fields VALUES (0, 'path', 'path'), (1, 'size', 'u64');
             INSERT INTO rows VALUES ('/a/b', 3);",
        )
        .unwrap();
        drop(conn);
        let s = read(&p).unwrap();
        assert_eq!(s.rows, vec![vec![Cell::Text("/a/b".into()), Cell::Int(3)]]);
    }
}
