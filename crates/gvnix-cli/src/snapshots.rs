//! `gvnix snapshot list|show|rm` (01 M5.7): the snapshots `--snapshot NAME` stored.

use gvnix_runner::snapshot::{self as snap, Place};
use std::ffi::OsString;
use std::io::Write;

const USAGE: &str = "usage: gvnix snapshot list [APPLET]\n\
\x20      gvnix snapshot show [s:|u:]APPLET/NAME\n\
\x20      gvnix snapshot rm [s:|u:]APPLET/NAME...   (a bare name is the user's)\n\
\x20      gvnix snapshot diff [--diff-ignore F,...] [--fail-on-change] OLD NEW\n\
\x20          (OLD, NEW: [s:|u:]APPLET/NAME or a file, e.g. two weekly locate databases)";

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
    snap::read_source(&r, &applet, env)
        .map(|(_, p)| p)
        .map_err(|m| (m, 1))
}

fn diff(out: &mut dyn Write, env: &dyn Fn(&str) -> Option<OsString>, args: &[&str]) -> u8 {
    let mut ignore: Vec<String> = Vec::new();
    let mut fail = false;
    let mut files = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--fail-on-change" => fail = true,
            "--diff-ignore" if i + 1 < args.len() => {
                i += 1;
                ignore.extend(
                    args[i]
                        .split(',')
                        .filter(|f| !f.is_empty())
                        .map(str::to_string),
                );
            }
            a if a.starts_with("--diff-ignore=") => ignore.extend(
                a["--diff-ignore=".len()..]
                    .split(',')
                    .filter(|f| !f.is_empty())
                    .map(str::to_string),
            ),
            a => files.push(a),
        }
        i += 1;
    }
    let [old, new] = files.as_slice() else {
        eprintln!("{USAGE}");
        return 2;
    };
    let mut stored = Vec::new();
    for a in [old, new] {
        match resolve(env, a).and_then(|p| snap::read(&p).map_err(|m| (m, 1))) {
            Ok(s) => stored.push(s),
            Err((m, code)) => {
                eprintln!("gvnix snapshot: {m}");
                return code;
            }
        }
    }
    let new_s = stored.pop().expect("two");
    let old_s = stored.pop().expect("two");
    let mut changes = 0u64;
    let mut broken = false;
    let r = snap::diff_stored(old_s, &new_s, &ignore, &mut |row| {
        changes += 1;
        let mut line: Vec<u8> = Vec::new();
        for (i, v) in row.iter().enumerate() {
            if i > 0 {
                line.push(b'\t');
            }
            match v {
                gvnix_core::Value::I64(n) => line.extend_from_slice(n.to_string().as_bytes()),
                v => line.extend_from_slice(v.as_bytes().unwrap_or_default()),
            }
        }
        line.push(b'\n');
        broken = out.write_all(&line).is_err();
        !broken
    });
    if let Err(m) = r {
        eprintln!("gvnix snapshot: {m}");
        return 2;
    }
    if broken {
        return 1;
    }
    u8::from(fail && changes > 0)
}
