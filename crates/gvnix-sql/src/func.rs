//! The function registry (02 §5, C3.10): every SQL function is a `ScalarFn`, an `AggFn`
//! or a `TableFn` registered in one `FunctionRegistry`. Built-ins register exactly as
//! plugin functions (`plugin.fn(x)`, M6) and the `sql` applet's table functions will.

use crate::types::Ty;
use crate::value_ops::{self, Key, Tri, compare, from_int, to_text};
use gvnix_core::Value;
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, OnceLock};

/// What a function sees at run time besides its arguments.
#[derive(Clone, Debug, Default)]
pub struct Env {
    /// `now()`: the stage's clock (`RunCtx::now`, pinned by `GVNIX_TEST_NOW` in tests).
    pub now_ns: i64,
    /// `random()`, `random_int()`: one generator per query (02 §5.2). `None`: each call
    /// seeds from the OS (only outside a query stage).
    pub rng: Option<Arc<crate::generate::Rng>>,
}

impl Env {
    /// The clock only.
    pub fn new(now_ns: i64) -> Env {
        Env { now_ns, rng: None }
    }

    /// The clock and a generator: `seed` from `--seed` / `GVNIX_SEED`, else from the OS.
    pub fn seeded(now_ns: i64, seed: Option<u64>) -> Env {
        let seed = seed.unwrap_or_else(crate::generate::Rng::os_seed);
        Env {
            now_ns,
            rng: Some(Arc::new(crate::generate::Rng::new(seed))),
        }
    }
}

/// A scalar function: one value from one row's arguments.
pub trait ScalarFn: Send + Sync {
    fn name(&self) -> &str;
    /// `lower(text) -> text`
    fn signature(&self) -> &str;
    fn doc(&self) -> &str;
    /// The result type for these argument types, or why they don't fit.
    fn check(&self, args: &[Ty]) -> Result<Ty, String>;
    fn call(&self, args: &[Value], env: &Env) -> Value;
    /// Same arguments, same result, independent of `Env`: the binder folds constant calls.
    fn pure(&self) -> bool {
        true
    }
    /// A new value on every call (`random()`): never folded, never pushed into an upstream
    /// applet, never shared between two calls (02 §5.2). Implies not pure.
    fn volatile(&self) -> bool {
        false
    }
}

/// An aggregate's running state for one group.
pub trait Accumulator: Send {
    fn add(&mut self, args: &[Value]);
    fn finish(&mut self) -> Value;
}

/// An aggregate function (`count`, `sum`, …).
pub trait AggFn: Send + Sync {
    fn name(&self) -> &str;
    fn signature(&self) -> &str;
    fn doc(&self) -> &str;
    /// `star`: called as `f(*)`.
    fn check(&self, args: &[Ty], star: bool) -> Result<Ty, String>;
    fn start(&self) -> Box<dyn Accumulator>;
}

/// A table function: the `FROM` source of `gvnix sql` (02 §5.2; `range`, `generate_series`
/// in M4, applet table functions such as `ls('/data')` in M6).
pub trait TableFn: Send + Sync {
    fn name(&self) -> &str;
    fn signature(&self) -> &str;
    fn doc(&self) -> &str;
    /// The columns of every row, in order.
    fn columns(&self) -> Vec<(&'static str, gvnix_core::LogicalType)>;
    /// The rows for these (constant) arguments, streamed; an error for bad arguments.
    fn open(&self, args: &[Value]) -> Result<Box<dyn Iterator<Item = Vec<Value>> + Send>, String>;
}

/// One row of `gvnix help functions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnInfo {
    pub kind: &'static str,
    pub name: String,
    pub signature: String,
    pub doc: String,
}

/// All functions by name.
#[derive(Default)]
pub struct FunctionRegistry {
    scalars: BTreeMap<String, Arc<dyn ScalarFn>>,
    aggs: BTreeMap<String, Arc<dyn AggFn>>,
    tables: BTreeMap<String, Arc<dyn TableFn>>,
}

impl std::fmt::Debug for FunctionRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FunctionRegistry")
            .field("scalars", &self.scalars.keys().collect::<Vec<_>>())
            .field("aggs", &self.aggs.keys().collect::<Vec<_>>())
            .field("tables", &self.tables.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl FunctionRegistry {
    /// A registry with the built-in functions.
    pub fn with_builtins() -> FunctionRegistry {
        let mut r = FunctionRegistry::default();
        for f in builtin_scalars() {
            r.register_scalar(f);
        }
        for f in builtin_aggs() {
            r.register_agg(f);
        }
        r.register_scalar(Arc::new(crate::generate::Random));
        r.register_scalar(Arc::new(crate::generate::RandomInt));
        r.register_table(Arc::new(crate::generate::Range { inclusive: false }));
        r.register_table(Arc::new(crate::generate::Range { inclusive: true }));
        r
    }

    /// The shared registry of built-ins.
    pub fn builtin() -> &'static FunctionRegistry {
        static R: OnceLock<FunctionRegistry> = OnceLock::new();
        R.get_or_init(FunctionRegistry::with_builtins)
    }

    pub fn register_scalar(&mut self, f: Arc<dyn ScalarFn>) {
        self.scalars.insert(f.name().to_ascii_lowercase(), f);
    }

    pub fn register_agg(&mut self, f: Arc<dyn AggFn>) {
        self.aggs.insert(f.name().to_ascii_lowercase(), f);
    }

    pub fn register_table(&mut self, f: Arc<dyn TableFn>) {
        self.tables.insert(f.name().to_ascii_lowercase(), f);
    }

    pub fn scalar(&self, name: &str) -> Option<&Arc<dyn ScalarFn>> {
        self.scalars.get(name)
    }

    pub fn aggregate(&self, name: &str) -> Option<&Arc<dyn AggFn>> {
        self.aggs.get(name)
    }

    pub fn table(&self, name: &str) -> Option<&Arc<dyn TableFn>> {
        self.tables.get(name)
    }

    pub fn is_aggregate(&self, name: &str) -> bool {
        self.aggs.contains_key(name)
    }

    /// Every function, scalars then aggregates then table functions, each by name.
    pub fn list(&self) -> Vec<FnInfo> {
        let mut v = Vec::new();
        for f in self.scalars.values() {
            v.push(FnInfo {
                kind: "scalar",
                name: f.name().into(),
                signature: f.signature().into(),
                doc: f.doc().into(),
            });
        }
        for f in self.aggs.values() {
            v.push(FnInfo {
                kind: "aggregate",
                name: f.name().into(),
                signature: f.signature().into(),
                doc: f.doc().into(),
            });
        }
        for f in self.tables.values() {
            v.push(FnInfo {
                kind: "table",
                name: f.name().into(),
                signature: f.signature().into(),
                doc: f.doc().into(),
            });
        }
        v
    }
}

// ---------------------------------------------------------------------------------------
// built-in scalar functions

type Check = fn(&[Ty]) -> Result<Ty, String>;
type Call = fn(&[Value], &Env) -> Value;

struct Builtin {
    name: &'static str,
    signature: &'static str,
    doc: &'static str,
    check: Check,
    call: Call,
    pure: bool,
}

impl ScalarFn for Builtin {
    fn name(&self) -> &str {
        self.name
    }
    fn signature(&self) -> &str {
        self.signature
    }
    fn doc(&self) -> &str {
        self.doc
    }
    fn check(&self, args: &[Ty]) -> Result<Ty, String> {
        (self.check)(args)
    }
    fn call(&self, args: &[Value], env: &Env) -> Value {
        (self.call)(args, env)
    }
    fn pure(&self) -> bool {
        self.pure
    }
}

/// Checks the argument count and that each argument fits `want` (open types fit all).
fn want(name: &str, args: &[Ty], want: &[&[Ty]], optional: usize) -> Result<(), String> {
    let (min, max) = (want.len() - optional, want.len());
    if args.len() < min || args.len() > max {
        let n = if min == max {
            format!("{min}")
        } else {
            format!("{min} to {max}")
        };
        return Err(format!(
            "{name}() takes {n} argument{}, got {}",
            if max == 1 { "" } else { "s" },
            args.len()
        ));
    }
    for (i, (a, w)) in args.iter().zip(want).enumerate() {
        if !a.is_open() && !w.contains(a) {
            let names: Vec<String> = w.iter().map(|t| t.to_string()).collect();
            return Err(format!(
                "argument {} of {name}() must be {}, not {a}",
                i + 1,
                names.join(" or ")
            ));
        }
    }
    Ok(())
}

const TEXT: &[Ty] = &[Ty::Text];
const NUM: &[Ty] = &[Ty::Int, Ty::Float];
const INT: &[Ty] = &[Ty::Int];

/// `has_mode()`'s bits (api-0.142, owner 2026-12-09: set-uid/set-gid scans in 0.1): octal
/// digits (`'4000'`), or symbolic clauses (`'u+s'`, `'g+s'`, `'o+w'`, `'+t'`, `'a+x'`,
/// comma-separated); a leading `/` asks for any of the bits, as `find -perm /MODE` (otherwise
/// all of them; a leading `-`, as `-perm -MODE`, says the same). `None`: not bits.
pub(crate) fn parse_mode_bits(s: &str) -> Option<(u32, bool)> {
    let (any, body) = match s.strip_prefix('/') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('-').unwrap_or(s)),
    };
    if body.is_empty() {
        return None;
    }
    if body.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return (body.len() <= 4)
            .then(|| u32::from_str_radix(body, 8).ok())
            .flatten()
            .map(|m| (m, any));
    }
    let mut bits = 0;
    for clause in body.split(',') {
        let (who, what) = clause.split_once('+')?;
        if what.is_empty() || !who.bytes().all(|b| b"ugoa".contains(&b)) {
            return None;
        }
        let all = who.is_empty() || who.contains('a');
        let (u, g, o) = (
            all || who.contains('u'),
            all || who.contains('g'),
            all || who.contains('o'),
        );
        let pick = |user: u32, group: u32, other: u32| {
            (if u { user } else { 0 }) | (if g { group } else { 0 }) | (if o { other } else { 0 })
        };
        for c in what.chars() {
            bits |= match c {
                'r' => pick(0o400, 0o040, 0o004),
                'w' => pick(0o200, 0o020, 0o002),
                'x' => pick(0o100, 0o010, 0o001),
                's' if u || g => pick(0o4000, 0o2000, 0),
                't' => 0o1000,
                _ => return None,
            };
        }
    }
    Some((bits, any))
}

/// A mode as a number (`mode` fields) or as octal text (a diff row's `old`/`new`).
fn mode_arg(v: &Value) -> Option<u32> {
    match v {
        Value::I64(n) => u32::try_from(*n).ok(),
        Value::U64(n) => u32::try_from(*n).ok(),
        Value::Str(s)
            if !s.is_empty() && s.len() <= 7 && s.bytes().all(|b| (b'0'..=b'7').contains(&b)) =>
        {
            u32::from_str_radix(s, 8).ok()
        }
        _ => None,
    }
}

fn text_arg(v: &Value) -> Option<&[u8]> {
    v.as_bytes()
}

/// A text result: `Str` when valid UTF-8, else `Bytes` (file names stay raw).
fn text_val(b: &[u8]) -> Value {
    Value::from_bytes(b)
}

fn map_text(v: &Value, f: impl Fn(&str) -> String, bytes: impl Fn(&[u8]) -> Vec<u8>) -> Value {
    match v {
        Value::Str(s) => Value::Str(f(s).into()),
        Value::Bytes(b) => text_val(&bytes(b)),
        _ => Value::Null,
    }
}

/// The last component of a path, without trailing slashes (`basename(1)` without a suffix).
fn path_base(p: &[u8]) -> &[u8] {
    let trimmed = {
        let mut e = p.len();
        while e > 1 && p[e - 1] == b'/' {
            e -= 1;
        }
        &p[..e]
    };
    if trimmed == b"/" {
        return trimmed;
    }
    match trimmed.iter().rposition(|&b| b == b'/') {
        Some(i) => &trimmed[i + 1..],
        None => trimmed,
    }
}

/// The directory part (`dirname(1)`).
fn path_dir(p: &[u8]) -> &[u8] {
    let mut e = p.len();
    while e > 1 && p[e - 1] == b'/' {
        e -= 1;
    }
    let t = &p[..e];
    match t.iter().rposition(|&b| b == b'/') {
        None => b".",
        Some(i) => {
            let mut j = i;
            while j > 0 && t[j - 1] == b'/' {
                j -= 1;
            }
            if j == 0 { b"/" } else { &t[..j] }
        }
    }
}

/// The extension: what follows the last `.` of the base name, unless that dot starts it
/// (`.bashrc` has none).
fn path_ext(p: &[u8]) -> &[u8] {
    let b = path_base(p);
    match b.iter().rposition(|&c| c == b'.') {
        Some(i) if i > 0 => &b[i + 1..],
        _ => b"",
    }
}

fn substr(s: &Value, start: &Value, len: Option<&Value>) -> Value {
    // SQLite semantics on characters: 1-based; 0 and negative starts count as SQLite does.
    let (Some(st), true) = (start.as_i64(), len.is_none_or(|l| l.as_i64().is_some())) else {
        return Value::Null;
    };
    let chars: Vec<char> = match s {
        Value::Str(x) => x.chars().collect(),
        Value::Bytes(b) => {
            let n = b.len() as i64;
            let (from, to) = range(st, len.and_then(Value::as_i64), n);
            return text_val(&b[from..to]);
        }
        _ => return Value::Null,
    };
    let (from, to) = range(st, len.and_then(Value::as_i64), chars.len() as i64);
    Value::Str(chars[from..to].iter().collect::<String>().into())
}

/// SQLite's `substr(X, Y, Z)` bounds over `n` units.
fn range(y: i64, z: Option<i64>, n: i64) -> (usize, usize) {
    let mut start = if y > 0 {
        y - 1
    } else if y < 0 {
        n + y
    } else {
        -1
    };
    let mut end = match z {
        None => n,
        Some(z) if z >= 0 => start.saturating_add(z),
        Some(z) => {
            let e = start;
            start = start.saturating_add(z);
            e
        }
    };
    if y == 0 && z.is_some_and(|z| z > 0) {
        end = end.max(0);
    }
    let clamp = |x: i64| x.clamp(0, n) as usize;
    let (a, b) = (clamp(start), clamp(end));
    if a > b { (a, a) } else { (a, b) }
}

fn json_get(doc: &Value, path: &Value) -> Value {
    let (Some(d), Some(p)) = (text_arg(doc), path.as_str()) else {
        return Value::Null;
    };
    let Ok(j) = serde_json::from_slice::<serde_json::Value>(d) else {
        return Value::Null;
    };
    let Some(steps) = json_path(p) else {
        return Value::Null;
    };
    let mut cur = &j;
    for s in &steps {
        let next = match s {
            Step::Key(k) => cur.get(k.as_str()),
            Step::Index(i) => cur.get(*i),
        };
        match next {
            Some(n) => cur = n,
            None => return Value::Null,
        }
    }
    match cur {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::I64(i)
            } else if let Some(u) = n.as_u64() {
                Value::U64(u)
            } else {
                n.as_f64().map_or(Value::Null, Value::F64)
            }
        }
        serde_json::Value::String(s) => Value::Str(s.as_str().into()),
        other => Value::Str(other.to_string().into()),
    }
}

enum Step {
    Key(String),
    Index(usize),
}

/// `$`, `.key`, `["key"]`/`['key']`, `[n]`.
fn json_path(p: &str) -> Option<Vec<Step>> {
    let mut cs = p.trim().strip_prefix('$')?.chars().peekable();
    let mut out = Vec::new();
    while let Some(c) = cs.next() {
        match c {
            '.' => {
                let mut k = String::new();
                while let Some(&n) = cs.peek() {
                    if n == '.' || n == '[' {
                        break;
                    }
                    k.push(n);
                    cs.next();
                }
                if k.is_empty() {
                    return None;
                }
                out.push(Step::Key(k));
            }
            '[' => {
                let mut inner = String::new();
                for n in cs.by_ref() {
                    if n == ']' {
                        break;
                    }
                    inner.push(n);
                }
                let t = inner.trim();
                if let Some(q) = t
                    .strip_prefix('"')
                    .and_then(|x| x.strip_suffix('"'))
                    .or_else(|| t.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')))
                {
                    out.push(Step::Key(q.to_string()));
                } else {
                    out.push(Step::Index(t.parse().ok()?));
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

thread_local! {
    /// The last dynamic pattern `regexp_extract` compiled (patterns are usually constant).
    static RX_CACHE: std::cell::RefCell<Option<(Vec<u8>, Option<regex::bytes::Regex>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Compiles `pat`, reusing the previous compilation of the same text.
pub(crate) fn cached_regex<R>(pat: &[u8], f: impl FnOnce(Option<&regex::bytes::Regex>) -> R) -> R {
    RX_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.as_ref().is_none_or(|(p, _)| p != pat) {
            let re = std::str::from_utf8(pat)
                .ok()
                .and_then(|s| regex::bytes::Regex::new(s).ok());
            *c = Some((pat.to_vec(), re));
        }
        f(c.as_ref().and_then(|(_, r)| r.as_ref()))
    })
}

fn round(x: &Value, digits: Option<&Value>) -> Value {
    let n = match digits {
        None => 0,
        Some(d) => match d.as_i64() {
            Some(n) => n.clamp(0, 30),
            None => return Value::Null,
        },
    };
    match x {
        Value::I64(_) | Value::U64(_) => Value::F64(as_f64(x)),
        Value::F64(v) => {
            let m = 10f64.powi(n as i32);
            // half away from zero, as SQLite
            let r = (v * m).abs().floor()
                + if ((v * m).abs().fract()) >= 0.5 {
                    1.0
                } else {
                    0.0
                };
            Value::F64(r.copysign(*v) / m)
        }
        _ => Value::Null,
    }
}

fn as_f64(v: &Value) -> f64 {
    match *v {
        Value::I64(n) => n as f64,
        Value::U64(n) => n as f64,
        Value::F64(x) => x,
        _ => f64::NAN,
    }
}

/// `hostname()`: uname's node name, read once; under `GVNIX_TEST_UNAME` (the applets' fake,
/// `RunCtx::uname`) its second word. NULL where the platform cannot tell.
fn host_name() -> Value {
    static HOST: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    HOST.get_or_init(|| {
        if let Some(fake) = std::env::var_os("GVNIX_TEST_UNAME") {
            return fake
                .to_string_lossy() // lint: allow(lossy) a test fake's words
                .split_whitespace()
                .nth(1)
                .map(|w| w.as_bytes().to_vec());
        }
        gvnix_sys::sys().uname().ok().map(|u| u.nodename)
    })
    .as_ref()
    .map_or(Value::Null, |b| text_val(b))
}

fn builtin_scalars() -> Vec<Arc<dyn ScalarFn>> {
    let b = |name, signature, doc, check: Check, call: Call| -> Arc<dyn ScalarFn> {
        Arc::new(Builtin {
            name,
            signature,
            doc,
            check,
            call,
            pure: true,
        })
    };
    vec![
        Arc::new(Builtin {
            name: "now",
            signature: "now() -> time",
            doc: "the stage's current time",
            check: |a| want("now", a, &[], 0).map(|()| Ty::Time),
            call: |_, env| Value::Time(env.now_ns),
            pure: false,
        }),
        Arc::new(Builtin {
            name: "hostname",
            signature: "hostname() -> text",
            doc: "this system's host name, as `uname -n`",
            check: |a| want("hostname", a, &[], 0).map(|()| Ty::Text),
            call: |_, _| host_name(),
            pure: false,
        }),
        Arc::new(Builtin {
            name: "within_last",
            signature: "within_last(t time, d duration) -> boolean",
            doc: "whether t lies between now() - d and now()",
            check: |a| want("within_last", a, &[&[Ty::Time], &[Ty::Dur]], 0).map(|()| Ty::Bool),
            call: |a, env| match (&a[0], &a[1]) {
                (Value::Time(t), Value::Dur(d)) => {
                    Tri::from_bool(env.now_ns.saturating_sub(*d) <= *t && *t <= env.now_ns).value()
                }
                _ => Value::Null,
            },
            pure: false,
        }),
        b(
            "basename",
            "basename(p text) -> text",
            "the last component of a path",
            |a| want("basename", a, &[TEXT], 0).map(|()| Ty::Text),
            |a, _| text_arg(&a[0]).map_or(Value::Null, |p| text_val(path_base(p))),
        ),
        b(
            "dirname",
            "dirname(p text) -> text",
            "a path without its last component ('.' when there is none)",
            |a| want("dirname", a, &[TEXT], 0).map(|()| Ty::Text),
            |a, _| text_arg(&a[0]).map_or(Value::Null, |p| text_val(path_dir(p))),
        ),
        b(
            "ext",
            "ext(p text) -> text",
            "the extension of a path's last component, without the dot ('' when none)",
            |a| want("ext", a, &[TEXT], 0).map(|()| Ty::Text),
            |a, _| text_arg(&a[0]).map_or(Value::Null, |p| text_val(path_ext(p))),
        ),
        b(
            "octal",
            "octal(n integer) -> text",
            "n in octal digits: octal(mode) is '4755' for a set-uid rwxr-xr-x",
            |a| want("octal", a, &[INT], 0).map(|()| Ty::Text),
            |a, _| match &a[0] {
                Value::I64(n) if *n >= 0 => Value::from(format!("{n:o}")),
                Value::U64(n) => Value::from(format!("{n:o}")),
                _ => Value::Null,
            },
        ),
        b(
            "has_mode",
            "has_mode(mode integer|text, bits text) -> boolean",
            "whether mode has all the bits ('4000', 'u+s', 'o+w'), or any of them with a leading / ('/6000': set-uid or set-gid), as find -perm; mode may be octal text (a diff row's old/new)",
            |a| want("has_mode", a, &[&[Ty::Int, Ty::Text], TEXT], 0).map(|()| Ty::Bool),
            |a, _| {
                let (Some(m), Some((bits, any))) =
                    (mode_arg(&a[0]), a[1].as_str().and_then(parse_mode_bits))
                else {
                    return Value::Null;
                };
                Value::Bool(if any {
                    bits == 0 || m & bits != 0
                } else {
                    m & bits == bits
                })
            },
        ),
        b(
            "lower",
            "lower(s text) -> text",
            "lowercase (Unicode; ASCII only for non-UTF-8 text)",
            |a| want("lower", a, &[TEXT], 0).map(|()| Ty::Text),
            |a, _| map_text(&a[0], str::to_lowercase, <[u8]>::to_ascii_lowercase),
        ),
        b(
            "upper",
            "upper(s text) -> text",
            "uppercase (Unicode; ASCII only for non-UTF-8 text)",
            |a| want("upper", a, &[TEXT], 0).map(|()| Ty::Text),
            |a, _| map_text(&a[0], str::to_uppercase, <[u8]>::to_ascii_uppercase),
        ),
        b(
            "length",
            "length(s text|list) -> integer",
            "characters in a text (bytes when it is not UTF-8), elements of a list",
            |a| want("length", a, &[&[Ty::Text, Ty::List]], 0).map(|()| Ty::Int),
            |a, _| match &a[0] {
                Value::Str(s) => Value::I64(s.chars().count() as i64),
                Value::Bytes(b) => Value::I64(b.len() as i64),
                Value::List(l) => Value::I64(l.len() as i64),
                _ => Value::Null,
            },
        ),
        b(
            "json_get",
            "json_get(doc text, path text) -> any",
            "the value at a JSONPath ($.a.b, $.a[0], $[\"k\"]) of a JSON text",
            |a| want("json_get", a, &[TEXT, TEXT], 0).map(|()| Ty::Any),
            |a, _| json_get(&a[0], &a[1]),
        ),
        b(
            "regexp_like",
            "regexp_like(s text, re text [, flags text]) -> boolean",
            "whether re matches anywhere in s (s REGEXP re); flags: i case-insensitive, m, s, x",
            |a| want("regexp_like", a, &[TEXT, TEXT, TEXT], 1).map(|()| Ty::Bool),
            // bound as `s REGEXP re` (bind.rs); this is the per-row fallback
            |a, _| {
                let (Some(s), Some(p)) = (text_arg(&a[0]), text_arg(&a[1])) else {
                    return Value::Null;
                };
                cached_regex(p, |re| match re {
                    None => Value::Null,
                    Some(re) => Value::Bool(re.is_match(s)),
                })
            },
        ),
        b(
            "regexp_expr",
            "regexp_expr(s text, expr text) -> boolean",
            "a pattern expression: /re/flags atoms with not, and, or and parentheses ('/\\.log$/ or (not /^tmp/i and /2026/)')",
            |a| want("regexp_expr", a, &[TEXT, TEXT], 0).map(|()| Ty::Bool),
            // bound as a tree of REGEXP tests (bind.rs); this per-row path is never reached
            |_, _| Value::Null,
        ),
        b(
            "regexp_extract",
            "regexp_extract(s text, re text [, group integer]) -> text",
            "the first match of re in s, or of its group; '' when there is no match",
            |a| want("regexp_extract", a, &[TEXT, TEXT, INT], 1).map(|()| Ty::Text),
            |a, _| {
                let (Some(s), Some(p)) = (text_arg(&a[0]), text_arg(&a[1])) else {
                    return Value::Null;
                };
                let g = match a.get(2) {
                    None => 0,
                    Some(v) => match v.as_u64() {
                        Some(g) => g as usize,
                        None => return Value::Null,
                    },
                };
                cached_regex(p, |re| match re {
                    None => Value::Null,
                    Some(re) => match re.captures(s) {
                        None => Value::Str("".into()),
                        Some(c) => c
                            .get(g)
                            .map_or(Value::Str("".into()), |m| text_val(m.as_bytes())),
                    },
                })
            },
        ),
        b(
            "coalesce",
            "coalesce(a, b, …) -> any",
            "the first argument that is not NULL or ABSENT",
            |a| {
                if a.len() < 2 {
                    return Err("coalesce() takes at least 2 arguments".into());
                }
                a.iter().try_fold(Ty::Null, |acc, t| {
                    acc.unify(*t)
                        .ok_or_else(|| format!("coalesce() mixes {acc} and {t}"))
                })
            },
            |a, _| {
                a.iter()
                    .find(|v| !v.is_unknown())
                    .cloned()
                    .unwrap_or(Value::Null)
            },
        ),
        b(
            "ifnull",
            "ifnull(a, b) -> any",
            "a, or b when a is NULL or ABSENT",
            |a| {
                if a.len() != 2 {
                    return Err(format!("ifnull() takes 2 arguments, got {}", a.len()));
                }
                a[0].unify(a[1])
                    .ok_or_else(|| format!("ifnull() mixes {} and {}", a[0], a[1]))
            },
            |a, _| {
                if a[0].is_unknown() {
                    a[1].clone()
                } else {
                    a[0].clone()
                }
            },
        ),
        b(
            "nullif",
            "nullif(a, b) -> any",
            "NULL when a = b, else a",
            |a| {
                if a.len() != 2 {
                    return Err(format!("nullif() takes 2 arguments, got {}", a.len()));
                }
                if !a[0].comparable(a[1]) {
                    return Err(format!("nullif() cannot compare {} with {}", a[0], a[1]));
                }
                Ok(a[0])
            },
            |a, _| {
                if compare(&a[0], &a[1]) == Some(std::cmp::Ordering::Equal) {
                    Value::Null
                } else {
                    a[0].clone()
                }
            },
        ),
        b(
            "abs",
            "abs(x number) -> number",
            "absolute value",
            |a| want("abs", a, &[NUM], 0).map(|()| a[0]),
            |a, _| match a[0] {
                Value::I64(n) => from_int(i128::from(n).abs()),
                Value::U64(n) => Value::U64(n),
                Value::F64(x) => Value::F64(x.abs()),
                _ => Value::Null,
            },
        ),
        b(
            "round",
            "round(x number [, digits integer]) -> real",
            "x rounded half away from zero",
            |a| want("round", a, &[NUM, INT], 1).map(|()| Ty::Float),
            |a, _| round(&a[0], a.get(1)),
        ),
        b(
            "substr",
            "substr(s text, start integer [, len integer]) -> text",
            "characters of s from start (1-based), SQLite's rules for 0 and negatives",
            |a| want("substr", a, &[TEXT, INT, INT], 1).map(|()| Ty::Text),
            |a, _| substr(&a[0], &a[1], a.get(2)),
        ),
        b(
            "trim",
            "trim(s text) -> text",
            "s without leading and trailing spaces",
            |a| want("trim", a, &[TEXT], 0).map(|()| Ty::Text),
            |a, _| text_arg(&a[0]).map_or(Value::Null, |s| text_val(trim_spaces(s))),
        ),
        b(
            "ltrim",
            "ltrim(s text) -> text",
            "s without leading spaces",
            |a| want("ltrim", a, &[TEXT], 0).map(|()| Ty::Text),
            |a, _| {
                text_arg(&a[0]).map_or(Value::Null, |s| {
                    let i = s.iter().position(|&c| c != b' ').unwrap_or(s.len());
                    text_val(&s[i..])
                })
            },
        ),
        b(
            "rtrim",
            "rtrim(s text) -> text",
            "s without trailing spaces",
            |a| want("rtrim", a, &[TEXT], 0).map(|()| Ty::Text),
            |a, _| {
                text_arg(&a[0]).map_or(Value::Null, |s| {
                    let e = s.iter().rposition(|&c| c != b' ').map_or(0, |i| i + 1);
                    text_val(&s[..e])
                })
            },
        ),
        b(
            "replace",
            "replace(s text, from text, to text) -> text",
            "every occurrence of from in s replaced by to",
            |a| want("replace", a, &[TEXT, TEXT, TEXT], 0).map(|()| Ty::Text),
            |a, _| {
                // SQLite's order: an empty `from` returns s unchanged, even when `to` is NULL.
                let (Some(s), Some(f)) = (text_arg(&a[0]), text_arg(&a[1])) else {
                    return Value::Null;
                };
                if f.is_empty() {
                    return text_val(s);
                }
                let Some(t) = text_arg(&a[2]) else {
                    return Value::Null;
                };
                let mut out = Vec::with_capacity(s.len());
                let mut i = 0;
                while i < s.len() {
                    if s[i..].starts_with(f) {
                        out.extend_from_slice(t);
                        i += f.len();
                    } else {
                        out.push(s[i]);
                        i += 1;
                    }
                }
                text_val(&out)
            },
        ),
    ]
}

/// `s` without leading and trailing spaces (SQLite's `trim` removes spaces only).
fn trim_spaces(s: &[u8]) -> &[u8] {
    let a = s.iter().position(|&c| c != b' ').unwrap_or(s.len());
    let e = s.iter().rposition(|&c| c != b' ').map_or(a, |i| i + 1);
    &s[a..e.max(a)]
}

// ---------------------------------------------------------------------------------------
// built-in aggregates

struct Agg {
    name: &'static str,
    signature: &'static str,
    doc: &'static str,
    check: fn(&[Ty], bool) -> Result<Ty, String>,
    start: fn() -> Box<dyn Accumulator>,
}

impl AggFn for Agg {
    fn name(&self) -> &str {
        self.name
    }
    fn signature(&self) -> &str {
        self.signature
    }
    fn doc(&self) -> &str {
        self.doc
    }
    fn check(&self, args: &[Ty], star: bool) -> Result<Ty, String> {
        (self.check)(args, star)
    }
    fn start(&self) -> Box<dyn Accumulator> {
        (self.start)()
    }
}

#[derive(Default)]
struct Count(u64);
impl Accumulator for Count {
    fn add(&mut self, args: &[Value]) {
        // count(*) has no arguments; count(x) skips unknown values
        if args.first().is_none_or(|v| !v.is_unknown()) {
            self.0 += 1;
        }
    }
    fn finish(&mut self) -> Value {
        Value::U64(self.0)
    }
}

#[derive(Default)]
struct Sum {
    int: i128,
    float: f64,
    is_float: bool,
    any: bool,
    overflow: bool,
}
impl Accumulator for Sum {
    fn add(&mut self, args: &[Value]) {
        let v = &args[0];
        match *v {
            Value::I64(n) => {
                self.any = true;
                self.int = self.int.checked_add(n.into()).unwrap_or_else(|| {
                    self.overflow = true;
                    0
                });
            }
            Value::U64(n) => {
                self.any = true;
                self.int = self.int.checked_add(n.into()).unwrap_or_else(|| {
                    self.overflow = true;
                    0
                });
            }
            Value::F64(x) => {
                self.any = true;
                self.is_float = true;
                self.float += x;
            }
            _ => {}
        }
    }
    fn finish(&mut self) -> Value {
        if !self.any || self.overflow {
            return Value::Null;
        }
        if self.is_float {
            Value::F64(self.float + self.int as f64)
        } else {
            from_int(self.int)
        }
    }
}

#[derive(Default)]
struct Avg {
    sum: Sum,
    n: u64,
}
impl Accumulator for Avg {
    fn add(&mut self, args: &[Value]) {
        if matches!(args[0], Value::I64(_) | Value::U64(_) | Value::F64(_)) {
            self.n += 1;
            self.sum.add(args);
        }
    }
    fn finish(&mut self) -> Value {
        if self.n == 0 {
            return Value::Null;
        }
        let total = self.sum.int as f64 + self.sum.float;
        Value::F64(total / self.n as f64)
    }
}

struct Extreme {
    best: Option<Value>,
    want: std::cmp::Ordering,
}
impl Accumulator for Extreme {
    fn add(&mut self, args: &[Value]) {
        let v = &args[0];
        if v.is_unknown() {
            return;
        }
        match &self.best {
            None => self.best = Some(v.clone()),
            Some(b) if compare(v, b) == Some(self.want) => self.best = Some(v.clone()),
            _ => {}
        }
    }
    fn finish(&mut self) -> Value {
        self.best.take().unwrap_or(Value::Null)
    }
}

/// `DISTINCT` inside an aggregate: each distinct known value is added once.
pub struct Distinct {
    seen: HashSet<Key>,
    inner: Box<dyn Accumulator>,
}

impl Distinct {
    pub fn new(inner: Box<dyn Accumulator>) -> Distinct {
        Distinct {
            seen: HashSet::new(),
            inner,
        }
    }
}

impl Accumulator for Distinct {
    fn add(&mut self, args: &[Value]) {
        let Some(v) = args.first() else {
            self.inner.add(args);
            return;
        };
        if v.is_unknown() {
            return;
        }
        if self.seen.insert(value_ops::key(v)) {
            self.inner.add(args);
        }
    }
    fn finish(&mut self) -> Value {
        self.inner.finish()
    }
}

fn one_arg(name: &str, a: &[Ty], star: bool) -> Result<Ty, String> {
    if star {
        return Err(format!("{name}(*) is only allowed for count"));
    }
    if a.len() != 1 {
        return Err(format!("{name}() takes 1 argument, got {}", a.len()));
    }
    Ok(a[0])
}

fn builtin_aggs() -> Vec<Arc<dyn AggFn>> {
    vec![
        Arc::new(Agg {
            name: "count",
            signature: "count(*) | count(x) -> integer",
            doc: "rows in the group, or the values of x that are not NULL/ABSENT",
            check: |a, star| {
                if star || a.len() == 1 {
                    Ok(Ty::Int)
                } else {
                    Err(format!("count() takes 1 argument or *, got {}", a.len()))
                }
            },
            start: || Box::<Count>::default(),
        }),
        Arc::new(Agg {
            name: "sum",
            signature: "sum(x number) -> number",
            doc: "sum of the known values (NULL for none)",
            check: |a, star| {
                let t = one_arg("sum", a, star)?;
                if t.is_numeric() || t.is_open() {
                    Ok(if t == Ty::Float { Ty::Float } else { Ty::Int })
                } else {
                    Err(format!("sum() needs a number, not {t}"))
                }
            },
            start: || Box::<Sum>::default(),
        }),
        Arc::new(Agg {
            name: "avg",
            signature: "avg(x number) -> real",
            doc: "mean of the known values (NULL for none)",
            check: |a, star| {
                let t = one_arg("avg", a, star)?;
                if t.is_numeric() || t.is_open() {
                    Ok(Ty::Float)
                } else {
                    Err(format!("avg() needs a number, not {t}"))
                }
            },
            start: || Box::<Avg>::default(),
        }),
        Arc::new(Agg {
            name: "min",
            signature: "min(x) -> x",
            doc: "smallest known value",
            check: |a, star| one_arg("min", a, star),
            start: || {
                Box::new(Extreme {
                    best: None,
                    want: std::cmp::Ordering::Less,
                })
            },
        }),
        Arc::new(Agg {
            name: "max",
            signature: "max(x) -> x",
            doc: "largest known value",
            check: |a, star| one_arg("max", a, star),
            start: || {
                Box::new(Extreme {
                    best: None,
                    want: std::cmp::Ordering::Greater,
                })
            },
        }),
    ]
}

/// The text form of a value (re-exported for functions defined outside this crate).
pub fn value_text(v: &Value) -> Option<Vec<u8>> {
    to_text(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: &[Value]) -> Value {
        FunctionRegistry::builtin()
            .scalar(name)
            .unwrap()
            .call(args, &Env::new(1_000))
    }

    fn s(x: &str) -> Value {
        Value::from(x)
    }

    #[test]
    fn paths() {
        assert_eq!(call("basename", &[s("/a/b/c.txt")]), s("c.txt"));
        assert_eq!(call("basename", &[s("/a/b/")]), s("b"));
        assert_eq!(call("basename", &[s("/")]), s("/"));
        assert_eq!(call("basename", &[s("c")]), s("c"));
        assert_eq!(call("dirname", &[s("/a/b/c")]), s("/a/b"));
        assert_eq!(call("dirname", &[s("/a")]), s("/"));
        assert_eq!(call("dirname", &[s("a")]), s("."));
        assert_eq!(call("dirname", &[s("a//b")]), s("a"));
        assert_eq!(call("ext", &[s("x/a.tar.gz")]), s("gz"));
        assert_eq!(call("ext", &[s(".bashrc")]), s(""));
        assert_eq!(call("ext", &[s("Makefile")]), s(""));
        assert_eq!(
            call("ext", &[Value::Bytes(b"\xff.log"[..].into())]),
            s("log")
        );
        assert_eq!(call("basename", &[Value::Null]), Value::Null);
    }

    #[test]
    fn text() {
        assert_eq!(call("lower", &[s("ÀbC")]), s("àbc"));
        assert_eq!(call("upper", &[s("straße")]), s("STRASSE"));
        assert_eq!(
            call("lower", &[Value::Bytes(b"A\xff"[..].into())]),
            Value::Bytes(b"a\xff"[..].into())
        );
        assert_eq!(call("length", &[s("héllo")]), Value::I64(5));
        assert_eq!(
            call("length", &[Value::Bytes(b"\xff\xfe"[..].into())]),
            Value::I64(2)
        );
        assert_eq!(call("trim", &[s("  a b  ")]), s("a b"));
        assert_eq!(call("ltrim", &[s("  a ")]), s("a "));
        assert_eq!(call("rtrim", &[s("  a ")]), s("  a"));
        assert_eq!(
            call("replace", &[s("a.b.c"), s("."), s("::")]),
            s("a::b::c")
        );
        assert_eq!(call("replace", &[s("abc"), s(""), s("x")]), s("abc"));
    }

    #[test]
    fn substr_follows_sqlite() {
        let sub = |st: i64, len: Option<i64>| {
            let mut a = vec![s("abcdef"), Value::I64(st)];
            if let Some(l) = len {
                a.push(Value::I64(l));
            }
            call("substr", &a)
        };
        assert_eq!(sub(2, Some(3)), s("bcd"));
        assert_eq!(sub(2, None), s("bcdef"));
        assert_eq!(sub(-2, None), s("ef"));
        assert_eq!(sub(0, Some(2)), s("a"));
        assert_eq!(sub(10, Some(2)), s(""));
        assert_eq!(sub(3, Some(-2)), s("ab"));
        assert_eq!(
            call("substr", &[s("héllo"), Value::I64(2), Value::I64(2)]),
            s("él")
        );
    }

    #[test]
    fn json() {
        let d = s(r#"{"a":{"b":[10,{"c":"x"}]},"n":null,"t":true,"f":1.5,"k y":2}"#);
        assert_eq!(
            call("json_get", &[d.clone(), s("$.a.b[0]")]),
            Value::I64(10)
        );
        assert_eq!(call("json_get", &[d.clone(), s("$.a.b[1].c")]), s("x"));
        assert_eq!(call("json_get", &[d.clone(), s("$.n")]), Value::Null);
        assert_eq!(call("json_get", &[d.clone(), s("$.t")]), Value::Bool(true));
        assert_eq!(call("json_get", &[d.clone(), s("$.f")]), Value::F64(1.5));
        assert_eq!(
            call("json_get", &[d.clone(), s("$[\"k y\"]")]),
            Value::I64(2)
        );
        assert_eq!(
            call("json_get", &[d.clone(), s("$.a.b")]),
            s(r#"[10,{"c":"x"}]"#)
        );
        assert_eq!(call("json_get", &[d.clone(), s("$.zz")]), Value::Null);
        assert_eq!(call("json_get", &[d, s("a.b")]), Value::Null);
        assert_eq!(call("json_get", &[s("not json"), s("$")]), Value::Null);
    }

    #[test]
    fn regexp_extract() {
        assert_eq!(call("regexp_extract", &[s("ab12cd"), s("[0-9]+")]), s("12"));
        assert_eq!(
            call(
                "regexp_extract",
                &[s("k=v"), s("(\\w)=(\\w)"), Value::I64(2)]
            ),
            s("v")
        );
        assert_eq!(call("regexp_extract", &[s("abc"), s("[0-9]")]), s(""));
        assert_eq!(call("regexp_extract", &[s("abc"), s("(")]), Value::Null);
    }

    #[test]
    fn null_handling() {
        assert_eq!(
            call("coalesce", &[Value::Absent, Value::Null, Value::I64(3)]),
            Value::I64(3)
        );
        assert_eq!(call("coalesce", &[Value::Null, Value::Null]), Value::Null);
        assert_eq!(call("ifnull", &[Value::Null, s("d")]), s("d"));
        assert_eq!(call("nullif", &[Value::I64(1), Value::I64(1)]), Value::Null);
        assert_eq!(
            call("nullif", &[Value::I64(1), Value::I64(2)]),
            Value::I64(1)
        );
    }

    #[test]
    fn numbers() {
        assert_eq!(call("abs", &[Value::I64(-3)]), Value::I64(3));
        assert_eq!(call("abs", &[Value::I64(i64::MIN)]), Value::U64(1 << 63));
        assert_eq!(call("round", &[Value::F64(2.5)]), Value::F64(3.0));
        assert_eq!(call("round", &[Value::F64(-2.5)]), Value::F64(-3.0));
        assert_eq!(
            call("round", &[Value::F64(1.2345), Value::I64(2)]),
            Value::F64(1.23)
        );
        assert_eq!(call("round", &[Value::I64(2)]), Value::F64(2.0));
    }

    #[test]
    fn time() {
        let d = 10;
        assert_eq!(call("now", &[]), Value::Time(1_000));
        // octal() and has_mode() (api-0.142)
        assert_eq!(call("octal", &[Value::U64(0o4755)]), s("4755"));
        assert_eq!(call("octal", &[Value::I64(-1)]), Value::Null);
        let has = |m: Value, b: &str| call("has_mode", &[m, s(b)]);
        assert_eq!(has(Value::U64(0o4755), "4000"), Value::Bool(true));
        assert_eq!(has(Value::U64(0o2755), "4000"), Value::Bool(false));
        assert_eq!(has(Value::U64(0o2755), "/6000"), Value::Bool(true));
        assert_eq!(has(Value::U64(0o2755), "6000"), Value::Bool(false));
        assert_eq!(has(Value::U64(0o2755), "-6000"), Value::Bool(false));
        assert_eq!(has(Value::U64(0o0755), "/6000"), Value::Bool(false));
        assert_eq!(has(Value::U64(0o4755), "u+s"), Value::Bool(true));
        assert_eq!(has(Value::U64(0o2755), "g+s"), Value::Bool(true));
        assert_eq!(has(Value::U64(0o0666), "o+w"), Value::Bool(true));
        assert_eq!(has(Value::U64(0o0664), "o+w"), Value::Bool(false));
        assert_eq!(has(Value::U64(0o1777), "+t"), Value::Bool(true));
        assert_eq!(has(Value::U64(0o0755), "a+x"), Value::Bool(true));
        assert_eq!(has(Value::U64(0o0744), "a+x"), Value::Bool(false));
        assert_eq!(has(Value::U64(0o0744), "/a+x"), Value::Bool(true));
        assert_eq!(has(Value::U64(0o0755), "u+rwx,go+rx"), Value::Bool(true));
        // a diff row's octal text
        assert_eq!(has(s("4755"), "4000"), Value::Bool(true));
        assert_eq!(has(s("755"), "/6000"), Value::Bool(false));
        assert_eq!(has(s("rwx"), "4000"), Value::Null);
        assert_eq!(has(Value::U64(0o4755), "o+s"), Value::Null);
        for bad in ["", "/", "9", "77777", "u=s", "q+w", "u+", "u+z"] {
            assert_eq!(parse_mode_bits(bad), None, "{bad}");
        }
        let h = call("hostname", &[]);
        let uname = gvnix_sys::sys().uname().unwrap().nodename;
        if std::env::var_os("GVNIX_TEST_UNAME").is_none() {
            assert_eq!(h, text_val(&uname));
        }
        assert_eq!(
            call("within_last", &[Value::Time(995), Value::Dur(d)]),
            Value::Bool(true)
        );
        assert_eq!(
            call("within_last", &[Value::Time(980), Value::Dur(d)]),
            Value::Bool(false)
        );
        assert_eq!(
            call("within_last", &[Value::Time(1_005), Value::Dur(d)]),
            Value::Bool(false)
        );
        assert_eq!(
            call("within_last", &[Value::Null, Value::Dur(d)]),
            Value::Null
        );
    }

    #[test]
    fn signatures_are_checked() {
        let r = FunctionRegistry::builtin();
        let lower = r.scalar("lower").unwrap();
        assert_eq!(lower.check(&[Ty::Text]), Ok(Ty::Text));
        assert!(
            lower
                .check(&[Ty::Int])
                .unwrap_err()
                .contains("must be text, not integer")
        );
        assert!(
            lower
                .check(&[])
                .unwrap_err()
                .contains("takes 1 argument, got 0")
        );
        assert!(
            r.scalar("substr")
                .unwrap()
                .check(&[Ty::Text])
                .unwrap_err()
                .contains("2 to 3")
        );
        assert!(
            r.scalar("coalesce")
                .unwrap()
                .check(&[Ty::Int, Ty::Text])
                .is_err()
        );
        assert_eq!(
            r.scalar("coalesce")
                .unwrap()
                .check(&[Ty::Null, Ty::Int, Ty::Float]),
            Ok(Ty::Float)
        );
        assert!(!r.scalar("now").unwrap().pure());
    }

    fn agg(name: &str, vals: &[Value]) -> Value {
        let mut a = FunctionRegistry::builtin().aggregate(name).unwrap().start();
        for v in vals {
            a.add(std::slice::from_ref(v));
        }
        a.finish()
    }

    #[test]
    fn aggregates() {
        let v = [
            Value::I64(3),
            Value::Null,
            Value::I64(1),
            Value::Absent,
            Value::I64(2),
        ];
        assert_eq!(agg("count", &v), Value::U64(3));
        assert_eq!(agg("sum", &v), Value::I64(6));
        assert_eq!(agg("avg", &v), Value::F64(2.0));
        assert_eq!(agg("min", &v), Value::I64(1));
        assert_eq!(agg("max", &v), Value::I64(3));
        assert_eq!(agg("sum", &[]), Value::Null);
        assert_eq!(agg("max", &[s("b"), s("a"), s("c")]), s("c"));
        assert_eq!(
            agg("sum", &[Value::I64(1), Value::F64(0.5)]),
            Value::F64(1.5)
        );
        let mut star = FunctionRegistry::builtin()
            .aggregate("count")
            .unwrap()
            .start();
        star.add(&[]);
        star.add(&[]);
        assert_eq!(star.finish(), Value::U64(2));
        let mut d = Distinct::new(
            FunctionRegistry::builtin()
                .aggregate("count")
                .unwrap()
                .start(),
        );
        for x in [1i64, 1, 2, 2, 3] {
            d.add(&[Value::I64(x)]);
        }
        d.add(&[Value::Null]);
        assert_eq!(d.finish(), Value::U64(3));
    }

    #[test]
    fn listing() {
        let l = FunctionRegistry::builtin().list();
        assert!(
            l.iter()
                .any(|f| f.kind == "scalar" && f.name == "within_last")
        );
        assert!(l.iter().any(|f| f.kind == "aggregate" && f.name == "count"));
        assert!(
            l.iter()
                .all(|f| !f.doc.is_empty() && !f.signature.is_empty())
        );
    }
}
