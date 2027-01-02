//! What a package is made of: `package.yml`, `SHA256SUMS`, and the list of a release.
//!
//! ```text
//! gvnix-pkg-file-0.1.9/
//!   package.yml  SHA256SUMS  SHA256SUMS.sig  LICENSE  README
//!   bin/gvnix-file       (a command)
//!   data/…               (data)
//! ```

use gvnix_core::{FieldCost, FieldDef, LogicalType, Schema, SchemaId};
use gvnix_sign::{PublicKey, Purpose};
use sha2::{Digest as _, Sha256};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

/// The release whose packages this gvnix runs: its own.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const YML: &str = "package.yml";
pub const SUMS: &str = "SHA256SUMS";
pub const SIG: &str = "SHA256SUMS.sig";
/// What may be at the top of a package.
const TOP: &[&str] = &[YML, SUMS, SIG, "LICENSE", "README", "bin", "data"];

/// How big the parts may be.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub files: usize,
    /// One file, unpacked.
    pub file: u64,
    /// All files together, unpacked.
    pub total: u64,
    /// `package.yml`, `SHA256SUMS`, a signature.
    pub text: u64,
    /// The list of a release.
    pub list: u64,
    /// A packed package.
    pub packed: u64,
}

impl Limits {
    pub const DEFAULT: Limits = Limits {
        files: 10_000,
        file: 512 << 20,
        total: 1 << 30,
        text: 2 << 20,
        list: 4 << 20,
        packed: 512 << 20,
    };
}

/// The name of this system in package files, `linux-x86_64`.
pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// A package's name: small letters, digits, `-`.
pub fn good_name(n: &str) -> bool {
    n.len() <= 40
        && n.starts_with(|c: char| c.is_ascii_lowercase())
        && !n.ends_with('-')
        && n.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// A release, `0.1.9` or `0.2.0-rc.1`.
pub fn good_version(v: &str) -> bool {
    v.len() <= 40
        && v.starts_with(|c: char| c.is_ascii_digit())
        && v.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+'))
}

/// A path in a package: `/` between plain parts, never up, never hidden.
fn good_path(p: &str) -> bool {
    p.len() <= 400
        && p.split('/').count() <= 16
        && p.split('/').all(|c| {
            !c.is_empty()
                && !c.starts_with('.')
                && !c.ends_with('.')
                && c.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
        })
        && TOP.contains(&p.split('/').next().unwrap_or(""))
}

/// The folder that everything in the package is in.
pub fn folder(name: &str, version: &str) -> String {
    format!("gvnix-pkg-{name}-{version}")
}

pub fn file_name(name: &str, version: &str, platform: &str) -> String {
    format!("{}-{platform}.tgz", folder(name, version))
}

pub fn list_name(version: &str) -> String {
    format!("gvnix-packages-{version}.json")
}

/// The path in the package of `member`, a name of the archive; `top` is the folder of all.
/// `None`: the folder itself.
pub fn inside<'a>(member: &'a str, top: &str) -> Result<Option<&'a str>, String> {
    if member == top {
        return Ok(None);
    }
    let rest = member
        .strip_prefix(top)
        .and_then(|r| r.strip_prefix('/'))
        .ok_or_else(|| format!("{member:?} is outside the folder {top}"))?;
    if !good_path(rest) {
        return Err(format!("{member:?} is no name for a file of a package"));
    }
    Ok(Some(rest))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Command,
    Data,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Command => "command",
            Kind::Data => "data",
        }
    }
}

/// `package.yml`.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    /// The form of this file: 1.
    pub form: u32,
    pub name: String,
    pub version: String,
    pub kind: Kind,
    /// `linux-x86_64`, …; `any` for data.
    pub platform: String,
    pub license: String,
    /// One line for `gvnix pkg list` and `--help`.
    pub about: String,
    /// Packages of the same release that this one needs.
    #[serde(default)]
    pub needs: Vec<String>,
    pub command: Option<CommandDef>,
}

/// How a command is used. With it `--help`, `--schema`, the completion and the page know the
/// command without starting it.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandDef {
    /// The command changes nothing. Only then the page of `gvnix serve` runs it.
    #[serde(default)]
    pub read_only: bool,
    /// Whether the bytes of the input follow the request.
    #[serde(default)]
    pub input: InputUse,
    #[serde(default)]
    pub options: Vec<OptionDef>,
    pub operands: Option<OperandsDef>,
    pub fields: Vec<FieldYml>,
    /// Fields that the program knows early: a `WHERE` on them goes to the program too.
    #[serde(default)]
    pub filters: Vec<String>,
    /// The text of a row, as `--emit 'fmt:…'` has it. Without it: the fields, tabs between them.
    pub text: Option<String>,
}

/// `input:`, one of `false`, `true` and `on-request`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(try_from = "InputYml")]
pub enum InputUse {
    #[default]
    Never,
    Always,
    /// Only when `-` is one of the operands, or the value of an option with `file: true`:
    /// otherwise the command takes nothing from a loop that reads the same input.
    OnRequest,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum InputYml {
    Flag(bool),
    Word(String),
}

impl TryFrom<InputYml> for InputUse {
    type Error = String;

    fn try_from(v: InputYml) -> Result<InputUse, String> {
        match v {
            InputYml::Flag(false) => Ok(InputUse::Never),
            InputYml::Flag(true) => Ok(InputUse::Always),
            InputYml::Word(w) if w == "on-request" => Ok(InputUse::OnRequest),
            InputYml::Word(w) => Err(format!("input: {w:?}: want true, false or on-request")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionDef {
    /// `brief` for `--brief`.
    pub name: String,
    pub short: Option<char>,
    pub about: String,
    /// The word for the value in `--help`; without it the option takes none.
    pub value: Option<String>,
    /// The values there are.
    #[serde(default)]
    pub values: Vec<String>,
    /// The value is a whole number.
    #[serde(default)]
    pub number: bool,
    /// May be given more than once.
    #[serde(default)]
    pub repeat: bool,
    /// The value is a file that the command reads: the policy is asked about it.
    #[serde(default)]
    pub file: bool,
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperandsDef {
    /// The word in `--help`, `FILE`.
    pub name: String,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub min: usize,
    pub max: Option<usize>,
    /// They are files that the command reads: the policy is asked about each.
    #[serde(default)]
    pub files: bool,
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldYml {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: FieldType,
    pub about: String,
    /// Only there when it is asked for.
    #[serde(default)]
    pub extra: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Bool,
    Int,
    Number,
    Text,
    Bytes,
    Path,
    Time,
    Duration,
    List,
}

impl FieldType {
    fn logical(self) -> LogicalType {
        match self {
            FieldType::Bool => LogicalType::Bool,
            FieldType::Int => LogicalType::I64,
            FieldType::Number => LogicalType::F64,
            FieldType::Text => LogicalType::Str,
            FieldType::Bytes => LogicalType::Bytes,
            FieldType::Path => LogicalType::Path,
            FieldType::Time => LogicalType::Time,
            FieldType::Duration => LogicalType::Dur,
            FieldType::List => LogicalType::List,
        }
    }
}

/// Option names that are gvnix's own on every command.
fn is_common(n: &str) -> bool {
    const NAMES: &[&str] = &[
        "help",
        "version",
        "sql",
        "select",
        "port",
        "emit",
        "in",
        "profile",
        "routes",
        "crlf",
        "seed",
        "schema",
        "schema-required",
        "store",
        "snapshot",
        "snapshot-force",
        "diff",
        "diff-ignore",
        "dry-run",
        "stats",
        "explain",
        "fail-on-change",
        "allow-inline-secrets",
        "examples",
        "gvnix",
    ];
    NAMES.contains(&n) || ["out-", "err-", "gvnix-"].iter().any(|p| n.starts_with(p))
}

fn good_field(n: &str) -> bool {
    n.len() <= 60
        && n.starts_with(|c: char| c.is_ascii_lowercase())
        && n.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

/// Text that is shown: no control characters, which could change a terminal.
fn plain(what: &str, t: &str) -> Result<(), String> {
    if t.chars().any(char::is_control) {
        return Err(format!("{what}: a control character in it"));
    }
    Ok(())
}

impl Package {
    pub fn parse(text: &str) -> Result<Package, String> {
        let p: Package = serde_norway::from_str(text).map_err(|e| format!("{YML}: {e}"))?;
        p.check().map_err(|e| format!("{YML}: {e}"))?;
        Ok(p)
    }

    fn check(&self) -> Result<(), String> {
        if self.form != 1 {
            return Err(format!("form {} is not known to this gvnix", self.form));
        }
        if !good_name(&self.name) {
            return Err(format!("{:?} is no name for a package", self.name));
        }
        if !good_version(&self.version) {
            return Err(format!("{:?} is no version", self.version));
        }
        plain("about", &self.about)?;
        plain("license", &self.license)?;
        if self.license.trim().is_empty() || self.about.trim().is_empty() {
            return Err("license and about must say something".into());
        }
        let mut seen = BTreeSet::new();
        for n in &self.needs {
            if !good_name(n) || *n == self.name || !seen.insert(n) {
                return Err(format!("needs: {n:?}"));
            }
        }
        let (os_arch, any) = (good_platform(&self.platform), self.platform == "any");
        match (self.kind, &self.command) {
            (Kind::Command, Some(c)) if os_arch => c.check(),
            (Kind::Command, None) => Err("a command needs the part `command`".into()),
            (Kind::Data, Some(_)) => Err("data has no part `command`".into()),
            (Kind::Data, None) if os_arch || any => Ok(()),
            _ => Err(format!("platform {:?}", self.platform)),
        }
    }

    /// Whether it is for this system.
    pub fn fits(&self) -> bool {
        self.platform == "any" || self.platform == platform()
    }

    /// The program, as a path in the package.
    pub fn program(&self) -> Option<String> {
        (self.kind == Kind::Command).then(|| {
            let exe = if self.platform.starts_with("windows-") {
                ".exe"
            } else {
                ""
            };
            format!("bin/gvnix-{}{exe}", self.name)
        })
    }
}

fn good_platform(p: &str) -> bool {
    matches!(
        p.split_once('-'),
        Some(("linux" | "macos" | "windows", "x86_64" | "aarch64"))
    )
}

impl CommandDef {
    fn check(&self) -> Result<(), String> {
        let mut names = BTreeSet::new();
        for o in &self.options {
            let good = good_name(&o.name) && !is_common(&o.name) && names.insert(o.name.clone());
            let short = o
                .short
                .is_none_or(|c| c.is_ascii_alphanumeric() && names.insert(c.to_string()));
            if !good || !short {
                return Err(format!(
                    "option {:?}: a name that cannot be used, or twice",
                    o.name
                ));
            }
            if o.value.is_none() && (o.number || o.file || !o.values.is_empty()) {
                return Err(format!("option {:?}: `value` is missing", o.name));
            }
            plain(&o.name, &o.about)?;
            for v in o.value.iter().chain(&o.values) {
                plain(&o.name, v)?;
            }
        }
        if let Some(o) = &self.operands {
            plain("operands", &o.name)?;
            plain("operands", &o.about)?;
            if o.name.is_empty() || o.max.is_some_and(|m| m == 0 || m < o.min) {
                return Err("operands: no name, or max is less than min".into());
            }
        }
        if self.fields.iter().all(|f| f.extra) {
            return Err("fields: none that is always there".into());
        }
        let mut names = BTreeSet::new();
        for f in &self.fields {
            if !good_field(&f.name) || !names.insert(f.name.as_str()) {
                return Err(format!("field {:?}: no name for a field, or twice", f.name));
            }
            plain(&f.name, &f.about)?;
        }
        for f in &self.filters {
            if !names.contains(f.as_str()) {
                return Err(format!("filters: {f:?} is no field"));
            }
        }
        if let Some(t) = &self.text {
            let s = self.schema("text", "1");
            gvnix_formats::TemplateEncoder::new(t, &s).map_err(|e| format!("text: {e}"))?;
        }
        Ok(())
    }

    /// The fields of its rows, all of them present.
    pub fn schema(&self, name: &str, version: &str) -> Schema {
        let id = SchemaId {
            applet: Cow::Owned(format!("pkg.{name}")),
            version: Cow::Owned(version.to_string()),
            build_id: gvnix_core::build_id(),
        };
        let fields = self
            .fields
            .iter()
            .map(|f| {
                let cost = if f.extra {
                    FieldCost::Expensive
                } else {
                    FieldCost::Free
                };
                let mut d = FieldDef::new(&f.name, f.ty.logical(), cost, "");
                d.doc = Cow::Owned(f.about.clone());
                d
            })
            .collect();
        Schema::new(id, fields)
    }
}

/// `SHA256SUMS`: the sum of each file, as `sha256sum -c` reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sums(pub BTreeMap<String, String>);

impl Sums {
    pub fn parse(text: &str) -> Result<Sums, String> {
        let mut m = BTreeMap::new();
        for l in text.lines() {
            let bad = || format!("{SUMS}: not `SHA256  NAME`: {l:?}");
            let (sum, name) = l.split_once("  ").ok_or_else(bad)?;
            if !good_sum(sum)
                || !good_path(name)
                || [SUMS, SIG].contains(&name)
                || m.insert(name.to_string(), sum.to_string()).is_some()
            {
                return Err(bad());
            }
        }
        if !m.contains_key(YML) {
            return Err(format!("{SUMS} does not name {YML}"));
        }
        Ok(Sums(m))
    }

    pub fn text(&self) -> String {
        self.0.iter().map(|(n, s)| format!("{s}  {n}\n")).collect()
    }
}

fn good_sum(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn sha256(b: &[u8]) -> String {
    gvnix_sign::hex(&Sha256::digest(b))
}

/// The sum and the length of what `r` gives.
pub fn sha256_of(r: &mut dyn Read) -> std::io::Result<(String, u64)> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    let mut n = 0;
    loop {
        match r.read(&mut buf) {
            Ok(0) => return Ok((gvnix_sign::hex(&h.finalize()), n)),
            Ok(k) => {
                h.update(&buf[..k]);
                n += k as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// The list of a release, `gvnix-packages-VERSION.json`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct List {
    pub form: u32,
    pub version: String,
    pub packages: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub name: String,
    pub platform: String,
    pub kind: Kind,
    /// Of the packed file.
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub needs: Vec<String>,
    /// For `gvnix pkg list --available`, as in its `package.yml`.
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub license: String,
}

impl List {
    /// The list of this gvnix's release, when a trusted key signed it.
    pub fn open(text: &[u8], sig: &str, keys: &[PublicKey]) -> Result<List, String> {
        gvnix_sign::verify(Purpose::PACKAGES, text, sig, keys)?;
        let l: List = serde_json::from_slice(text).map_err(|e| e.to_string())?;
        if l.form != 1 {
            return Err(format!("form {} is not known to this gvnix", l.form));
        }
        if l.version != VERSION {
            return Err(format!(
                "it is the list of gvnix {}, not of {VERSION}",
                l.version
            ));
        }
        for e in &l.packages {
            let ok = good_name(&e.name)
                && (e.platform == "any" || good_platform(&e.platform))
                && good_sum(&e.sha256)
                && e.needs.iter().all(|n| good_name(n));
            if !ok {
                return Err(format!("a bad entry: {:?}", e.name));
            }
            plain(&e.name, &e.about)?;
            plain(&e.name, &e.license)?;
        }
        Ok(l)
    }

    /// The packages for this system.
    pub fn here(&self) -> impl Iterator<Item = &Entry> {
        let here = platform();
        self.packages
            .iter()
            .filter(move |e| e.platform == here || e.platform == "any")
    }

    /// The package `name` for this system.
    pub fn find(&self, name: &str) -> Result<&Entry, String> {
        let here = platform();
        self.packages
            .iter()
            .find(|e| e.name == name && (e.platform == here || e.platform == "any"))
            .ok_or_else(|| {
                if self.packages.iter().any(|e| e.name == name) {
                    format!("{name}: not made for {here}")
                } else {
                    format!("{name}: no such package in gvnix {VERSION}")
                }
            })
    }

    /// `names` and all that they need, what is needed first.
    pub fn with_needs(&self, names: &[String]) -> Result<Vec<&Entry>, String> {
        fn add<'l>(
            l: &'l List,
            name: &str,
            way: &mut Vec<String>,
            out: &mut Vec<&'l Entry>,
        ) -> Result<(), String> {
            if out.iter().any(|e| e.name == name) {
                return Ok(());
            }
            if way.iter().any(|w| w == name) {
                return Err(format!("{name} needs itself"));
            }
            let e = l.find(name).map_err(|m| match way.last() {
                Some(w) => format!("{w} needs {m}"),
                None => m,
            })?;
            way.push(name.to_string());
            for n in &e.needs {
                add(l, n, way, out)?;
            }
            way.pop();
            out.push(e);
            Ok(())
        }
        let mut out = Vec::new();
        for n in names {
            add(self, n, &mut Vec::new(), &mut out)?;
        }
        Ok(out)
    }
}

/// A package's own files in a folder, signed by a trusted key.
#[derive(Clone, Debug)]
pub struct Signed {
    pub package: Package,
    pub sums: Sums,
    /// The sum of `SHA256SUMS`: two packages with one are the same.
    pub id: String,
    /// The name of the key.
    pub key: String,
}

fn read_text(p: &Path) -> Result<String, String> {
    let name = p.file_name().unwrap_or_default().to_string_lossy(); // lint: allow(lossy) a name of ours
    let bad = |e: std::io::Error| format!("{name}: {}", gvnix_sys::error_text(&e));
    let f = gvnix_sys::open_read_nofollow(p).map_err(bad)?;
    let most = Limits::DEFAULT.text;
    let mut v = Vec::new();
    f.take(most + 1).read_to_end(&mut v).map_err(bad)?;
    if v.len() as u64 > most {
        return Err(format!("{name}: larger than {most} bytes"));
    }
    String::from_utf8(v).map_err(|_| format!("{name}: not UTF-8"))
}

/// The three texts of a package: what signs it and what describes it.
pub fn read_texts(dir: &Path) -> Result<[String; 3], String> {
    Ok([
        read_text(&dir.join(SUMS))?,
        read_text(&dir.join(SIG))?,
        read_text(&dir.join(YML))?,
    ])
}

impl Signed {
    /// Checks the signature and `package.yml`; not yet the other files.
    pub fn open([sums, sig, yml]: &[String; 3], keys: &[PublicKey]) -> Result<Signed, String> {
        let key = gvnix_sign::verify(Purpose::PACKAGES, sums.as_bytes(), sig, keys)?;
        let id = sha256(sums.as_bytes());
        let sums = Sums::parse(sums)?;
        if sums.0.get(YML) != Some(&sha256(yml.as_bytes())) {
            return Err(format!("{YML} was changed"));
        }
        let package = Package::parse(yml)?;
        for (n, _) in sums.0.iter().filter(|(n, _)| n.starts_with("bin")) {
            if Some(n) != package.program().as_ref() {
                return Err(format!("{n} is not a program of this package"));
            }
        }
        if let Some(p) = package.program()
            && !sums.0.contains_key(&p)
        {
            return Err(format!("{p} is missing"));
        }
        if !sums.0.contains_key("LICENSE") {
            return Err("LICENSE is missing".into());
        }
        Ok(Signed {
            package,
            sums,
            id,
            key,
        })
    }

    /// Checks every file in `dir` against its sum, and that there is nothing else: the bytes
    /// of all files.
    pub fn check_files(&self, dir: &Path) -> Result<u64, String> {
        let mut left: BTreeSet<&str> = self.sums.0.keys().map(String::as_str).collect();
        left.extend([SUMS, SIG]);
        let mut total = 0;
        walk(dir, "", 0, &mut |rel, file| {
            if !left.remove(rel) {
                return Err(format!("{rel} is not a file of this package"));
            }
            let bad = |e: std::io::Error| format!("{rel}: {}", gvnix_sys::error_text(&e));
            let mut f = gvnix_sys::open_read_nofollow(file).map_err(bad)?;
            let (sum, n) = sha256_of(&mut f).map_err(bad)?;
            total += n;
            match self.sums.0.get(rel) {
                Some(s) if *s != sum => Err(format!("{rel} was changed")),
                _ => Ok(()),
            }
        })?;
        match left.first() {
            Some(n) => Err(format!("{n} is missing")),
            None => Ok(total),
        }
    }

    /// The program's path in `dir`, when its sum is right.
    pub fn checked_program(&self, dir: &Path) -> Result<std::path::PathBuf, String> {
        let rel = self.package.program().ok_or("it has no program")?;
        let p = dir.join(&rel);
        let bad = |e: std::io::Error| format!("{rel}: {}", gvnix_sys::error_text(&e));
        let mut f = gvnix_sys::open_read_nofollow(&p).map_err(bad)?;
        let (sum, _) = sha256_of(&mut f).map_err(bad)?;
        if self.sums.0.get(&rel) != Some(&sum) {
            return Err(format!("{rel} was changed"));
        }
        Ok(p)
    }
}

/// Every file below `dir`, by name; anything but a file or a folder is an error.
pub fn walk(
    dir: &Path,
    rel: &str,
    depth: usize,
    f: &mut dyn FnMut(&str, &Path) -> Result<(), String>,
) -> Result<(), String> {
    let bad = |e: std::io::Error| format!("{}: {}", dir.display(), gvnix_sys::error_text(&e));
    if depth > 16 {
        return Err(format!("{rel}: too deep"));
    }
    let mut names = std::fs::read_dir(dir)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(bad)?;
    names.sort_by_key(std::fs::DirEntry::file_name);
    for e in names {
        let name = e.file_name();
        let Some(name) = name.to_str() else {
            return Err(format!("{rel}: a file whose name is not UTF-8"));
        };
        let rel = if rel.is_empty() {
            name.to_string()
        } else {
            format!("{rel}/{name}")
        };
        let t = e.file_type().map_err(bad)?;
        if t.is_dir() {
            walk(&e.path(), &rel, depth + 1, f)?;
        } else if t.is_file() {
            f(&rel, &e.path())?;
        } else {
            return Err(format!("{rel} is neither a file nor a folder"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const COMMAND: &str = r#"
form: 1
name: hello
version: 0.0.1
kind: command
platform: linux-x86_64
license: MIT
about: says hello
command:
  fields:
    - { name: word, type: text, about: what it says }
    - { name: size, type: int, about: how long it is, extra: true }
  text: "{word}"
"#;

    #[test]
    fn package_yml() {
        let p = Package::parse(COMMAND).unwrap();
        assert_eq!(p.program().unwrap(), "bin/gvnix-hello");
        for (from, to, why) in [
            ("form: 1", "form: 2", "form 2"),
            ("name: hello", "name: ../x", "no name for a package"),
            ("version: 0.0.1", "version: 1/2", "no version"),
            ("kind: command", "kind: data", "no part `command`"),
            ("linux-x86_64", "any", "platform"),
            ("license: MIT", "license: ' '", "must say"),
            ("says hello", "\"a\\eb\"", "control character"),
            (
                "about: says hello",
                "about: x\nhooks: [sh]",
                "unknown field",
            ),
            ("about: says hello", "about: x\nneeds: [hello]", "needs"),
            ("  text: \"{word}\"", "  text: \"{wrd}\"", "text"),
            ("name: word", "name: size", "twice"),
            (
                "command:",
                "command:\n  options: [{name: sql, about: x}]",
                "option",
            ),
        ] {
            let e = Package::parse(&COMMAND.replace(from, to)).unwrap_err();
            assert!(e.contains(why), "{from} → {to}: {e}");
        }
    }

    #[test]
    fn names_in_an_archive() {
        let top = "gvnix-pkg-a-1";
        assert_eq!(inside("gvnix-pkg-a-1", top), Ok(None));
        assert_eq!(
            inside("gvnix-pkg-a-1/data/a/b.txt", top),
            Ok(Some("data/a/b.txt"))
        );
        for bad in [
            "etc/passwd",
            "/etc/passwd",
            "gvnix-pkg-a-1x/README",
            "gvnix-pkg-a-1/../README",
            "gvnix-pkg-a-1/data/../../x",
            "gvnix-pkg-a-1/data/./x",
            "gvnix-pkg-a-1/data//x",
            "gvnix-pkg-a-1/data/.hidden",
            "gvnix-pkg-a-1/data/a\\b",
            "gvnix-pkg-a-1/data/a:b",
            "gvnix-pkg-a-1/install.sh",
        ] {
            assert!(inside(bad, top).is_err(), "{bad}");
        }
    }

    #[test]
    fn sums() {
        let s = format!("{}  package.yml\n", "0".repeat(64));
        assert_eq!(Sums::parse(&s).unwrap().text(), s);
        for bad in [
            String::new(),
            s.repeat(2),
            s.replace("package.yml", "../package.yml"),
            s.replace("  ", " "),
            s.replace('0', "G"),
            format!("{s}{}  SHA256SUMS\n", "0".repeat(64)),
        ] {
            assert!(Sums::parse(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn what_is_needed_comes_first() {
        let e = |name: &str, needs: &[&str]| Entry {
            name: name.into(),
            platform: "any".into(),
            kind: Kind::Data,
            size: 1,
            sha256: "0".repeat(64),
            needs: needs.iter().map(|n| n.to_string()).collect(),
            about: String::new(),
            license: String::new(),
        };
        let mut l = List {
            form: 1,
            version: VERSION.into(),
            packages: vec![e("a", &["b", "c"]), e("b", &["c"]), e("c", &[])],
        };
        let names = |l: &List, n: &str| {
            l.with_needs(&[n.to_string()])
                .map(|v| v.iter().map(|e| e.name.clone()).collect::<Vec<_>>())
        };
        assert_eq!(names(&l, "a").unwrap(), ["c", "b", "a"]);
        assert!(names(&l, "x").unwrap_err().contains("no such package"));
        l.packages[2].needs = vec!["a".into()];
        assert!(names(&l, "a").unwrap_err().contains("needs itself"));
        l.packages[2].needs = vec!["x".into()];
        assert!(names(&l, "a").unwrap_err().contains("c needs x"));
        l.packages[2].platform = "windows-aarch64".into();
        let e = names(&l, "c").unwrap_err();
        assert!(e.contains("not made for") || cfg!(windows), "{e}");
    }
}
