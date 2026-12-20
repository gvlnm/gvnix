use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

/// Index of a field within its schema.
pub type FieldId = u32;

/// Logical type of a field (02 §2.2). Exotic types are `Str`/`Bytes` plus a logical type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum LogicalType {
    Bool,
    I64,
    U64,
    F64,
    Str,
    Bytes,
    /// `Str` when valid UTF-8, `Bytes` otherwise.
    StrOrBytes,
    Path,
    Mode,
    Time,
    Dur,
    List,
    Map,
}

/// How expensive a field is to compute; guides projection pushdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum FieldCost {
    Free,
    Stat,
    Lookup,
    Expensive,
}

/// Set of target platforms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PlatformSet(pub u8);

impl PlatformSet {
    pub const LINUX: PlatformSet = PlatformSet(1);
    pub const MACOS: PlatformSet = PlatformSet(2);
    pub const WINDOWS: PlatformSet = PlatformSet(4);
    pub const OTHER_UNIX: PlatformSet = PlatformSet(8);
    pub const UNIX: PlatformSet = PlatformSet(1 | 2 | 8);
    pub const ALL: PlatformSet = PlatformSet(1 | 2 | 4 | 8);

    /// The platform this build runs on.
    pub const fn current() -> PlatformSet {
        if cfg!(target_os = "linux") {
            PlatformSet::LINUX
        } else if cfg!(target_os = "macos") {
            PlatformSet::MACOS
        } else if cfg!(windows) {
            PlatformSet::WINDOWS
        } else {
            PlatformSet::OTHER_UNIX
        }
    }

    pub const fn contains(self, other: PlatformSet) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: PlatformSet) -> PlatformSet {
        PlatformSet(self.0 | other.0)
    }

    pub fn names(self) -> Vec<&'static str> {
        let mut v = Vec::new();
        for (bit, name) in [
            (1, "linux"),
            (2, "macos"),
            (4, "windows"),
            (8, "other-unix"),
        ] {
            if self.0 & bit != 0 {
                v.push(name);
            }
        }
        v
    }
}

/// One field of a schema.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FieldDef {
    /// `owner.name` (dotted for nested fields).
    pub path: Arc<str>,
    pub ty: LogicalType,
    pub doc: Cow<'static, str>,
    /// Where this field can ever be present.
    pub platforms: PlatformSet,
    pub cost: FieldCost,
    /// The field list a `Value::Map` inside this field is keyed by (api-0.60): for a
    /// `List`/`Map` field of a [`Schema::producer`] schema, that schema's own fields. A
    /// projection that copies the field copies this with it, so the keys keep naming the
    /// producer's fields under any renumbering. `None`: the keys name nothing known, and the
    /// text formats write them as numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<Arc<[FieldDef]>>,
}

impl FieldDef {
    pub fn new(path: &str, ty: LogicalType, cost: FieldCost, doc: &'static str) -> FieldDef {
        FieldDef {
            path: path.into(),
            ty,
            doc: Cow::Borrowed(doc),
            platforms: PlatformSet::ALL,
            cost,
            keys: None,
        }
    }

    pub fn platforms(mut self, p: PlatformSet) -> FieldDef {
        self.platforms = p;
        self
    }
}

/// The id of this build: a hash of the version, git commit, and compiler (`build.rs`).
pub fn build_id() -> [u8; 16] {
    static ID: OnceLock<[u8; 16]> = OnceLock::new();
    *ID.get_or_init(|| {
        let hex = env!("GVNIX_BUILD_ID").as_bytes();
        let mut id = [0u8; 16];
        for (i, b) in id.iter_mut().enumerate() {
            let pair = hex.get(i * 2..i * 2 + 2).unwrap_or(b"00");
            *b = std::str::from_utf8(pair)
                .ok()
                .and_then(|s| u8::from_str_radix(s, 16).ok())
                .unwrap_or(0);
        }
        id
    })
}

/// Identity of a schema: `applet@version` plus the build that produced it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SchemaId {
    pub applet: Cow<'static, str>,
    pub version: Cow<'static, str>,
    pub build_id: [u8; 16],
}

impl SchemaId {
    /// `applet@version` stamped with this build's id.
    pub fn new(applet: &'static str, version: &'static str) -> SchemaId {
        SchemaId {
            applet: Cow::Borrowed(applet),
            version: Cow::Borrowed(version),
            build_id: build_id(),
        }
    }

    /// The major version (the part before the first `.`). Field ids are append-only within it.
    pub fn major(&self) -> &str {
        self.version.split('.').next().unwrap_or("")
    }
}

impl std::fmt::Display for SchemaId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}@{}", self.applet, self.version)
    }
}

/// A schema-evolution violation found by [`Schema::check_append_only`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvolutionError(pub String);

impl std::fmt::Display for EvolutionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EvolutionError {}

/// A full schema for `applet@version` plus the presence mask of this invocation (02 §2.2).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Schema {
    pub id: SchemaId,
    /// The full field list: stable and append-only within a major version.
    pub fields: Vec<FieldDef>,
    /// `present[i]` is true when field `i` is computed for this invocation.
    pub present: Vec<bool>,
}

impl Schema {
    /// A schema with every field present.
    pub fn new(id: SchemaId, fields: Vec<FieldDef>) -> Schema {
        let present = vec![true; fields.len()];
        Schema {
            id,
            fields,
            present,
        }
    }

    /// A producer's schema (what `define_schema!` builds), every field present: a
    /// `Value::Map` inside one of its `List`/`Map` fields is keyed by this schema's own field
    /// ids, and each such field records them in [`FieldDef::keys`] (api-0.60).
    pub fn producer(id: SchemaId, mut fields: Vec<FieldDef>) -> Schema {
        let own: Arc<[FieldDef]> = fields
            .iter()
            .map(|f| FieldDef {
                keys: None,
                ..f.clone()
            })
            .collect();
        for f in &mut fields {
            if matches!(f.ty, LogicalType::List | LogicalType::Map) && f.keys.is_none() {
                f.keys = Some(own.clone());
            }
        }
        Schema::new(id, fields)
    }

    /// The text schema `gvnix.text@1 = { line, lineno }` with every field present.
    pub fn text() -> Arc<Schema> {
        static TEXT: OnceLock<Arc<Schema>> = OnceLock::new();
        TEXT.get_or_init(|| {
            Arc::new(Schema::new(
                SchemaId::new("gvnix.text", "1"),
                vec![
                    FieldDef::new(
                        "line",
                        LogicalType::StrOrBytes,
                        FieldCost::Free,
                        "one text line without the terminator",
                    ),
                    FieldDef::new(
                        "lineno",
                        LogicalType::U64,
                        FieldCost::Free,
                        "1-based number of the line in the stream the row was read from: a command's output (tail -n 2 gives 1 and 2)",
                    ),
                ],
            ))
        })
        .clone()
    }

    /// The error schema `gvnix.err@1 = { applet, path, errno, code, message, lineno }`.
    pub fn err() -> Arc<Schema> {
        static ERR: OnceLock<Arc<Schema>> = OnceLock::new();
        ERR.get_or_init(|| {
            use FieldCost::Free;
            use LogicalType as T;
            Arc::new(Schema::new(
                SchemaId::new("gvnix.err", "1"),
                vec![
                    FieldDef::new("applet", T::Str, Free, "applet that reported the error"),
                    FieldDef::new("path", T::Path, Free, "file the error is about, if any"),
                    FieldDef::new("errno", T::Str, Free, "symbolic errno, e.g. ENOENT"),
                    FieldDef::new("code", T::I64, Free, "numeric error code"),
                    FieldDef::new("message", T::Str, Free, "GNU-style message"),
                    FieldDef::new("lineno", T::U64, Free, "input line, if any"),
                ],
            ))
        })
        .clone()
    }

    pub fn field_id(&self, path: &str) -> Option<FieldId> {
        self.fields
            .iter()
            .position(|f| &*f.path == path)
            .map(|i| i as FieldId)
    }

    pub fn is_present(&self, id: FieldId) -> bool {
        self.present.get(id as usize).copied().unwrap_or(false)
    }

    pub fn present_names(&self) -> Vec<&str> {
        self.fields
            .iter()
            .zip(&self.present)
            .filter(|(_, p)| **p)
            .map(|(f, _)| &*f.path)
            .collect()
    }

    /// A copy whose presence mask is exactly `names`. Unknown names are an error.
    pub fn with_present(&self, names: &[&str]) -> Result<Schema, String> {
        let mut s = self.clone();
        s.present = vec![false; s.fields.len()];
        for n in names {
            let id = self
                .field_id(n)
                .ok_or_else(|| format!("unknown field '{n}' in {}", self.id))?;
            s.present[id as usize] = true;
        }
        Ok(s)
    }

    /// Checks that `new` is a legal evolution of `old` (02 §2.2): within one major version
    /// the field list is append-only (no reorder, rename, retype, or delete).
    pub fn check_append_only(old: &Schema, new: &Schema) -> Result<(), EvolutionError> {
        if old.id.applet != new.id.applet || old.id.major() != new.id.major() {
            return Ok(()); // a different schema or a major bump: anything goes
        }
        if new.fields.len() < old.fields.len() {
            return Err(EvolutionError(format!(
                "{}: {} field(s) removed within major version {}",
                new.id,
                old.fields.len() - new.fields.len(),
                old.id.major()
            )));
        }
        for (i, (o, n)) in old.fields.iter().zip(&new.fields).enumerate() {
            if o.path != n.path {
                return Err(EvolutionError(format!(
                    "{}: field {i} renamed or reordered ('{}' → '{}')",
                    new.id, o.path, n.path
                )));
            }
            if o.ty != n.ty {
                return Err(EvolutionError(format!(
                    "{}: field '{}' retyped ({:?} → {:?})",
                    new.id, o.path, o.ty, n.ty
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ls(fields: &[(&str, LogicalType)], version: &'static str) -> Schema {
        Schema::new(
            SchemaId::new("coreutils.ls", version),
            fields
                .iter()
                .map(|(n, t)| FieldDef::new(n, *t, FieldCost::Free, "doc"))
                .collect(),
        )
    }

    #[test]
    fn text_schema_has_line_and_lineno() {
        let s = Schema::text();
        assert_eq!(s.present_names(), vec!["line", "lineno"]);
        assert_eq!(s.field_id("lineno"), Some(1));
        assert_eq!(s.field_id("nope"), None);
        assert_eq!(s.id.to_string(), "gvnix.text@1");
    }

    #[test]
    fn err_schema_fields() {
        assert_eq!(
            Schema::err().present_names(),
            vec!["applet", "path", "errno", "code", "message", "lineno"]
        );
    }

    #[test]
    fn platform_sets() {
        assert!(PlatformSet::ALL.contains(PlatformSet::WINDOWS));
        assert!(!PlatformSet::UNIX.contains(PlatformSet::WINDOWS));
        assert_eq!(
            PlatformSet::UNIX.names(),
            vec!["linux", "macos", "other-unix"]
        );
        assert_eq!(
            PlatformSet::LINUX.union(PlatformSet::WINDOWS),
            PlatformSet(5)
        );
    }

    #[test]
    fn presence_mask() {
        let s = ls(
            &[("name", LogicalType::Path), ("size", LogicalType::U64)],
            "1",
        );
        let p = s.with_present(&["size"]).unwrap();
        assert_eq!(p.present_names(), vec!["size"]);
        assert!(p.is_present(1) && !p.is_present(0) && !p.is_present(9));
        assert!(s.with_present(&["nope"]).unwrap_err().contains("nope"));
        // The presence mask never changes the field list.
        assert_eq!(p.fields, s.fields);
    }

    #[test]
    fn append_only() {
        use LogicalType::*;
        let v1 = ls(&[("name", Path), ("size", U64)], "1.0");
        let added = ls(&[("name", Path), ("size", U64), ("mtime", Time)], "1.1");
        assert!(Schema::check_append_only(&v1, &added).is_ok());
        let removed = ls(&[("name", Path)], "1.2");
        assert!(Schema::check_append_only(&v1, &removed).is_err());
        let reordered = ls(&[("size", U64), ("name", Path)], "1.2");
        assert!(Schema::check_append_only(&v1, &reordered).is_err());
        let retyped = ls(&[("name", Path), ("size", I64)], "1.2");
        assert!(Schema::check_append_only(&v1, &retyped).is_err());
        // A major bump may break anything.
        let v2 = ls(&[("size", I64)], "2.0");
        assert!(Schema::check_append_only(&v1, &v2).is_ok());
    }

    #[test]
    fn build_id_is_stamped() {
        assert_eq!(SchemaId::new("a", "1").build_id, build_id());
        assert_ne!(build_id(), [0; 16]);
    }

    #[test]
    fn serde_round_trip() {
        let s = Schema::text();
        let j = serde_json::to_string(&*s).unwrap();
        assert_eq!(serde_json::from_str::<Schema>(&j).unwrap(), *s);
    }
}
