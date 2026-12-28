//! `gvnix snapshot list|show|rm` (01 M5.7): the snapshots `--snapshot NAME` stored.

use gvnix_runner::snapshot::{self as snap, Place};
use std::ffi::OsString;
use std::io::Write;

const USAGE: &str = "usage: gvnix snapshot list [APPLET]\n\
\x20      gvnix snapshot show [s:|u:]APPLET/NAME\n\
\x20      gvnix snapshot rm [s:|u:]APPLET/NAME...   (a bare name is the user's)\n\
\x20      gvnix snapshot rows [QUERY] [s:|u:]APPLET/NAME\n\
\x20      gvnix snapshot diff [--diff-ignore F,...] [--fail-on-change] [QUERY] OLD NEW\n\
\x20          (OLD, NEW: [s:|u:]APPLET/NAME or a file, e.g. two weekly locate databases)\n\
\x20      QUERY: --sql SQL, --select FIELDS, --emit FORMAT, as after a command";

pub fn main(args: &[OsString]) -> u8 {
    let env = |k: &str| std::env::var_os(k);
    let words: Option<Vec<&str>> = args.iter().map(|a| a.to_str()).collect();
    let Some(words) = words else {
        eprintln!("gvnix snapshot: arguments must be valid UTF-8");
        return 2;
    };
    let out = &mut std::io::stdout().lock();
    match words.as_slice() {
        ["list"] => list(out, &env, None),
        ["list", applet] => list(out, &env, Some(applet)),
        ["show", q] => show(out, &env, q),
        ["rm", qs @ ..] if !qs.is_empty() => rm(&env, qs),
        ["rows", rest @ ..] => rows(out, &env, rest),
        ["diff", rest @ ..] => diff(out, &env, rest),
        ["--help" | "-h" | "help"] => {
            let _ = writeln!(out, "{USAGE}");
            0
        }
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}

fn created(ns: i64) -> String {
    gvnix_sql::timetext::format(ns)
}

fn list(out: &mut dyn Write, env: &dyn Fn(&str) -> Option<OsString>, applet: Option<&str>) -> u8 {
    let mut status = 0;
    for l in snap::list(env, applet) {
        match snap::read_meta_only(&l.path) {
            Ok(m) => {
                let _ = writeln!(
                    out,
                    "{}\t{} rows\t{}\t{}",
                    l.label(),
                    m.rows,
                    created(m.created),
                    m.command
                );
            }
            Err(e) => {
                eprintln!("gvnix snapshot: {e}");
                status = 1;
            }
        }
    }
    status
}

fn show(out: &mut dyn Write, env: &dyn Fn(&str) -> Option<OsString>, q: &str) -> u8 {
    let (applet, r) = match snap::parse_qualified(q) {
        Ok(x) => x,
        Err(m) => {
            eprintln!("gvnix snapshot: {m}");
            return 2;
        }
    };
    let (place, path) = match snap::read_source(&r, &applet, env) {
        Ok(x) => x,
        Err(m) => {
            eprintln!("gvnix snapshot: {m}");
            return 1;
        }
    };
    let s = match snap::read(&path) {
        Ok(s) => s,
        Err(m) => {
            eprintln!("gvnix snapshot: {m}");
            return 1;
        }
    };
    let m = &s.meta;
    let _ = writeln!(out, "name: {}", r.name);
    let _ = writeln!(out, "place: {} ({})", place.label(), path.display());
    let _ = writeln!(out, "command: {}", m.command);
    let _ = writeln!(out, "schema: {}", m.schema);
    let _ = writeln!(out, "key: {}", m.key.join(", "));
    let _ = writeln!(out, "created: {}", created(m.created));
    let _ = writeln!(out, "rows: {}", m.rows);
    let _ = writeln!(out);
    let names: Vec<&str> = s.fields.iter().map(|(n, _)| n.as_str()).collect();
    let _ = writeln!(out, "{}", names.join("\t"));
    for row in &s.rows {
        let mut line: Vec<u8> = Vec::new();
        for (i, (c, (_, ty))) in row.iter().zip(&s.fields).enumerate() {
            if i > 0 {
                line.push(b'\t');
            }
            match c.display(*ty) {
                gvnix_core::Value::Null => {}
                v => line.extend_from_slice(v.as_bytes().unwrap_or_default()),
            }
        }
        line.push(b'\n');
        if out.write_all(&line).is_err() {
            return 1;
        }
    }
    0
}

fn rm(env: &dyn Fn(&str) -> Option<OsString>, qs: &[&str]) -> u8 {
    let mut status = 0;
    for q in qs {
        let (applet, r) = match snap::parse_qualified(q) {
            Ok(x) => x,
            Err(m) => {
                eprintln!("gvnix snapshot: {m}");
                status = 2;
                continue;
            }
        };
        // a bare name removes the user's snapshot: the system's only when asked for
        let place = r.place.unwrap_or(Place::User);
        let Some(path) = snap::file(place, &applet, &r.name, env) else {
            eprintln!("gvnix snapshot: no home directory for snapshots (set GVNIX_HOME or HOME)");
            status = 1;
            continue;
        };
        if let Err(e) = std::fs::remove_file(&path) {
            eprintln!(
                "gvnix snapshot: cannot remove '{}': {}",
                path.display(),
                gvnix_applet_api::error_text(&e)
            );
            status = status.max(1);
        }
    }
    status
}

/// A snapshot named `[s:|u:]APPLET/NAME`, or a file given by its path (one with a `.sqlite`
/// suffix, or starting with `/` or `.`).
fn resolve(
    env: &dyn Fn(&str) -> Option<OsString>,
    a: &str,
) -> Result<std::path::PathBuf, (String, u8)> {
    if a.starts_with('/') || a.starts_with('.') || a.ends_with(".sqlite") {
        return Ok(std::path::PathBuf::from(a));
    }
    let (applet, r) = snap::parse_qualified(a).map_err(|m| (m, 2))?;
    // a file index is named like a snapshot: `locate/2026-W52`, `locate/docs`
    if applet == "locate" {
        let places = r
            .place
            .map_or(vec![Place::System, Place::User], |p| vec![p]);
        let index = places
            .into_iter()
            .filter_map(|p| snap::locate_dir(p, env))
            .flat_map(|d| snap::indexes(&d))
            .find(|(w, _)| *w == r.name);
        if let Some((_, p)) = index {
            return Ok(p);
        }
    }
    snap::read_source(&r, &applet, env)
        .map(|(_, p)| p)
        .map_err(|m| (m, 1))
}

/// `--sql`, `--select` and `--emit` of `rows` and `diff`, and the words left.
#[derive(Default)]
struct Query {
    sql: Vec<String>,
    select: Vec<String>,
    emit: Option<String>,
    ignore: Vec<String>,
    fail: bool,
    files: Vec<String>,
}

fn options(args: &[&str]) -> Result<Query, String> {
    let mut q = Query::default();
    let mut it = args.iter();
    while let Some(&a) = it.next() {
        if a == "--" {
            q.files.extend(it.by_ref().map(|s| s.to_string()));
            break;
        }
        if a == "--fail-on-change" {
            q.fail = true;
            continue;
        }
        if !a.starts_with("--") {
            q.files.push(a.to_string());
            continue;
        }
        let (name, v) = match a.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (a, None),
        };
        if !matches!(name, "--sql" | "--select" | "--emit" | "--diff-ignore") {
            return Err(format!("unrecognized option '{a}'"));
        }
        let v = match v {
            Some(v) => v,
            None => it
                .next()
                .ok_or_else(|| format!("option '{name}' requires an argument"))?
                .to_string(),
        };
        match name {
            "--sql" => q.sql.push(v),
            "--select" => q.select.push(v),
            "--emit" => q.emit = Some(v),
            _ => q
                .ignore
                .extend(v.split(',').filter(|f| !f.is_empty()).map(str::to_string)),
        }
    }
    Ok(q)
}

/// Rows through a query to an output, as a stage's: [`Printer::row`] is false when no more
/// are wanted.
struct Printer<'a> {
    exec: gvnix_plan::Exec,
    schema: std::sync::Arc<gvnix_core::Schema>,
    enc: Option<Box<dyn gvnix_formats::Encoder>>,
    out: &'a mut dyn Write,
    written: u64,
    broken: bool,
}

impl<'a> Printer<'a> {
    fn new(
        q: &gvnix_plan::StageQuery,
        emit: Option<&str>,
        schema: &std::sync::Arc<gvnix_core::Schema>,
        out: &'a mut dyn Write,
    ) -> Result<Printer<'a>, String> {
        let c = q
            .compile(
                schema,
                gvnix_sql::FunctionRegistry::builtin(),
                gvnix_core::PlatformSet::current(),
            )
            .map_err(|e| e.to_string())?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as i64);
        let mut enc = match emit {
            Some(f) => gvnix_formats::encoder(f, &c.schema).map_err(|m| format!("--emit: {m}"))?,
            None => None,
        };
        let mut broken = false;
        if let Some(e) = &mut enc {
            let mut b = Vec::new();
            e.header(&mut b);
            broken = out.write_all(&b).is_err();
        }
        Ok(Printer {
            exec: c.exec(gvnix_sql::Env::seeded(now, None)),
            schema: c.schema.clone(),
            enc,
            out,
            written: 0,
            broken,
        })
    }

    fn step(&mut self, row: Option<Vec<gvnix_core::Value>>) -> bool {
        let Printer {
            exec,
            schema,
            enc,
            out,
            written,
            broken,
        } = self;
        let mut sink = |mut r: Vec<gvnix_core::Value>| {
            *written += 1;
            let mut line: Vec<u8> = Vec::new();
            for (i, v) in r.iter_mut().enumerate() {
                if v.is_absent() && schema.is_present(i as u32) {
                    *v = gvnix_core::Value::Null;
                }
            }
            match enc {
                Some(e) => e.row(schema, &r, &mut line),
                None => {
                    let shown = r
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| schema.is_present(*i as u32));
                    for (n, (_, v)) in shown.enumerate() {
                        if n > 0 {
                            line.push(b'\t');
                        }
                        line.extend(gvnix_sql::value_ops::to_text(v).unwrap_or_default());
                    }
                    line.push(b'\n');
                }
            }
            *broken = *broken || out.write_all(&line).is_err();
            !*broken
        };
        match row {
            Some(r) => exec.push(r, &mut sink),
            None => {
                exec.finish(&mut sink);
                false
            }
        }
    }

    /// The input ended: what sorting held back, then the status.
    fn end(mut self) -> Result<u64, u8> {
        self.step(None);
        if let Some(e) = self.exec.take_error() {
            eprintln!("gvnix snapshot: {}", gvnix_applet_api::error_text(&e));
            return Err(1);
        }
        if self.broken {
            Err(1)
        } else {
            Ok(self.written)
        }
    }
}

/// A usage error, on stderr.
fn wrong(m: &str) -> u8 {
    eprintln!("gvnix snapshot: {m}");
    2
}

/// The rows of one snapshot, as the command gave them.
fn rows(out: &mut dyn Write, env: &dyn Fn(&str) -> Option<OsString>, args: &[&str]) -> u8 {
    let q = match options(args) {
        Ok(q) => q,
        Err(m) => return wrong(&m),
    };
    let ([file], true, false) = (q.files.as_slice(), q.ignore.is_empty(), q.fail) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let sq = match gvnix_plan::StageQuery::parse(&q.sql, &q.select) {
        Ok(s) => s,
        Err(e) => return wrong(&e.to_string()),
    };
    let s = match open(env, file) {
        Ok(s) => s,
        Err(code) => return code,
    };
    let schema = std::sync::Arc::new(s.schema());
    let mut p = match Printer::new(&sq, q.emit.as_deref(), &schema, out) {
        Ok(p) => p,
        Err(m) => return wrong(&m),
    };
    for row in &s.rows {
        let v = row
            .iter()
            .zip(&s.fields)
            .map(|(c, (_, t))| c.value(*t))
            .collect();
        if !p.step(Some(v)) {
            break;
        }
    }
    p.end().map_or_else(|c| c, |_| 0)
}

/// A snapshot or file read whole; a failure is reported.
fn open(env: &dyn Fn(&str) -> Option<OsString>, a: &str) -> Result<snap::Stored, u8> {
    resolve(env, a)
        .and_then(|p| snap::read(&p).map_err(|m| (m, 1)))
        .map_err(|(m, code)| {
            eprintln!("gvnix snapshot: {m}");
            code
        })
}

fn diff(out: &mut dyn Write, env: &dyn Fn(&str) -> Option<OsString>, args: &[&str]) -> u8 {
    let q = match options(args) {
        Ok(q) => q,
        Err(m) => return wrong(&m),
    };
    let [old, new] = q.files.as_slice() else {
        eprintln!("{USAGE}");
        return 2;
    };
    let sq = match gvnix_plan::StageQuery::parse(&q.sql, &q.select) {
        Ok(s) => s,
        Err(e) => return wrong(&e.to_string()),
    };
    let (old, new) = match (open(env, old), open(env, new)) {
        (Ok(o), Ok(n)) => (o, n),
        (Err(c), _) | (_, Err(c)) => return c,
    };
    let mut d = match snap::differ_of(old, &new, &q.ignore) {
        Ok(d) => d,
        Err(m) => return wrong(&m),
    };
    let wanted = match sq.need() {
        gvnix_plan::Need::All => Vec::new(),
        gvnix_plan::Need::AllPlus(f) | gvnix_plan::Need::Fields(f) => f,
    };
    d.carry(&new.schema(), &wanted);
    let mut p = match Printer::new(&sq, q.emit.as_deref(), &d.schema(), out) {
        Ok(p) => p,
        Err(m) => return wrong(&m),
    };
    if snap::diff_with(&mut d, &new, &mut |r| p.step(Some(r))) {
        d.finish(&mut |r| p.step(Some(r)));
    }
    match p.end() {
        Ok(n) => u8::from(q.fail && n > 0),
        Err(c) => c,
    }
}
