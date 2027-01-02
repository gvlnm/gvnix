//! `gvnix explain`, `--explain`, `--dry-run [--stats]` (C4.5): the plan as text, nothing run.
//!
//! One block per stage as written, with the core's stages after it (`+ query`, `+ decode`);
//! then the actions the command needs. `--dry-run` also authorizes them, and `--stats` adds
//! what can be known before running: the files the command will read and their sizes.

use super::{Kind, Stage};
use crate::pipeline::StageSpec;
use crate::split::split_for;
use gvnix_core::{Action, ActionClass, Resource, Schema};
use gvnix_plan::PlanFragment;
use std::fmt::Write as _;
use std::path::Path;

/// What the command asks for, from its stages' gvnix options and `gvnix explain`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Ask {
    pub explain: bool,
    pub dry_run: bool,
    pub stats: bool,
}

pub(super) fn asked(specs: &[StageSpec], explain: bool) -> Result<Ask, super::Refusal> {
    let mut a = Ask {
        explain,
        ..Default::default()
    };
    for s in specs {
        let Some(name) = s.argv.first().map(super::prog_name) else {
            continue;
        };
        let Some(applet) = gvnix_applet_api::find(&name) else {
            continue;
        };
        // a splitting error is reported by the plan, with its message
        if let Ok((_, o)) = split_for(
            &s.argv[1..],
            &applet.options(),
            applet.verbatim_args(),
            applet.claimed_options(),
        ) {
            a.explain |= o.explain;
            a.dry_run |= o.dry_run;
            a.stats |= o.stats;
        }
    }
    if a.stats && !a.dry_run {
        return Err(super::refuse(
            "gvnix: --stats goes with --dry-run (estimates before running; run statistics are F13)",
            2,
        ));
    }
    // --explain wins: nothing is authorized either
    if a.explain {
        a.dry_run = false;
    }
    Ok(a)
}

/// A word as a shell would need it written back.
fn shq(w: &str) -> String {
    let w = &*gvnix_auth::redact_command(w);
    if !w.is_empty()
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./=:,@%+".contains(c))
    {
        return w.to_string();
    }
    if !w.contains('\'') {
        return format!("'{w}'");
    }
    let mut s = String::from("\"");
    for c in w.chars() {
        if "\"\\$`".contains(c) {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('"');
    s
}

fn fields(s: &Schema) -> String {
    format!("{} {{{}}}", s.id.applet, s.present_names().join(", "))
}

fn fragment(f: &PlanFragment) -> String {
    match f {
        PlanFragment::None => "none".into(),
        PlanFragment::Opaque => "opaque".into(),
        PlanFragment::Limit(n) => format!("limit {n}"),
        PlanFragment::Project(v) => format!("project {}", v.join(", ")),
        PlanFragment::Filter(e) => format!("filter {e}"),
        PlanFragment::Sort(k) => format!("sort {}", sort_keys(k)),
        PlanFragment::SortWithin { group, keys } => {
            format!("sort within {group}: {}", sort_keys(keys))
        }
        PlanFragment::Aggregate { group, aggs } => {
            let a: Vec<String> = aggs.iter().map(|x| format!("{x:?}")).collect();
            if group.is_empty() {
                format!("aggregate {}", a.join(", "))
            } else {
                format!("aggregate {} by {}", a.join(", "), group.join(", "))
            }
        }
        PlanFragment::Seq(v) => v.iter().map(fragment).collect::<Vec<_>>().join(", then "),
    }
}

fn sort_keys(k: &[gvnix_plan::SortKey]) -> String {
    k.iter()
        .map(|k| format!("{}{}", k.expr, if k.desc { " DESC" } else { "" }))
        .collect::<Vec<_>>()
        .join(", ")
}

fn port(name: &str, spec: &gvnix_ports::PortSpec) -> String {
    use gvnix_ports::PortTarget as T;
    let mut s = match &spec.target {
        T::File(p) => format!("{name}=file:{}", p.display()),
        T::Fd(n) => format!("{name}=fd:{n}"),
        T::Null => format!("{name}=null:"),
        T::Stdout => format!("{name}=stdout:"),
        T::Stderr => format!("{name}=stderr:"),
        T::S3(t) => format!("{name}={}", t.uri()),
        T::Mqtt(t) => format!("{name}={}", t.uri()),
        T::Nats(t) => format!("{name}={}/{}", t.server(), t.subject),
        T::Telegram(t) => format!("{name}={}", t.uri()),
        T::Http(t) => format!("{name}={}", t.uri()),
    };
    let mut q = Vec::new();
    if let Some(f) = &spec.format {
        q.push(format!("format={f}"));
    }
    if let T::S3(t) = &spec.target {
        // names and places only: a credential's value is never shown
        if let Some(c) = &t.cred {
            q.push(format!("cred={c}"));
        }
        if let Some(r) = &t.region {
            q.push(format!("region={r}"));
        }
        if let Some(e) = &t.endpoint {
            q.push(format!("endpoint={e}"));
        }
        if let Some(p) = t.path_style {
            q.push(format!("path_style={p}"));
        }
        if let Some(c) = &t.ca {
            q.push(format!("ca={c}"));
        }
    }
    if let T::Mqtt(t) = &spec.target {
        q.push(format!("qos={}", t.qos.unwrap_or(1)));
        if t.retain {
            q.push("retain=true".into());
        }
        if let Some(c) = &t.cred {
            q.push(format!("cred={c}"));
        }
        if let Some(c) = &t.ca {
            q.push(format!("ca={c}"));
        }
        if let Some(c) = &t.client_id {
            q.push(format!("client_id={c}"));
        }
    }
    if let T::Nats(t) = &spec.target {
        // names and places only: a credential's value is never shown
        let pairs: [(&str, Option<String>); 13] = [
            ("cred", t.cred.clone()),
            ("ca", t.ca.clone()),
            ("tls", t.tls.map(|b| b.to_string())),
            ("name", t.name.clone()),
            ("js", t.js.then(|| "true".to_string())),
            ("expect_stream", t.expect_stream.clone()),
            ("kv", t.kv.clone()),
            ("heartbeat", t.heartbeat.map(|n| n.to_string())),
            ("timeout", t.timeout.map(|n| n.to_string())),
            ("queue", t.queue.clone()),
            ("max", t.max.map(|n| n.to_string())),
            ("idle", t.idle.map(|n| n.to_string())),
            ("for", t.run_for.map(|n| n.to_string())),
        ];
        for (k, v) in pairs {
            if let Some(v) = v {
                q.push(format!("{k}={v}"));
            }
        }
    }
    if let T::Telegram(t) = &spec.target {
        if let Some(c) = &t.cred {
            q.push(format!("cred={c}"));
        }
        if t.silent {
            q.push("silent=true".into());
        }
        if t.each {
            q.push("each=true".into());
        }
        q.push(format!("max={}", t.max()));
        if let Some(n) = t.thread {
            q.push(format!("thread={n}"));
        }
        if let Some(a) = &t.api {
            q.push(format!("api={a}"));
        }
    }
    if spec.append {
        q.push("append=true".into());
    }
    match (spec.packing(), spec.compress) {
        (Some((p, _)), _) => q.push(format!("compress={}", p.name())),
        (None, gvnix_ports::Unpacking::None) => q.push("compress=none".into()),
        (None, _) => {}
    }
    match &spec.on_error {
        gvnix_ports::OnError::Fail => {}
        gvnix_ports::OnError::Skip => q.push("on_error=skip".into()),
        gvnix_ports::OnError::Drop => q.push("on_error=drop".into()),
        gvnix_ports::OnError::Port(y) => q.push(format!("on_error=port:{y}")),
    }
    if !q.is_empty() {
        s.push('?');
        s.push_str(&q.join("&"));
    }
    s
}

fn rule_line(out: &mut String, r: &gvnix_plan::RouteCond, err: bool, ports: &[(String, String)]) {
    let to = ports
        .iter()
        .find(|(n, _)| *n == r.port)
        .map_or(r.port.clone(), |(_, p)| p.clone());
    let _ = writeln!(out, "    route {}={} -> {to}", r.flag(err), shq(&r.cond));
}

/// The `--port in=` of a stage, in the order they are read.
fn reads(ports: &[super::InPort]) -> String {
    let mut s = String::new();
    for p in ports {
        let how = match p.how {
            gvnix_ports::Unpacking::Auto => " (unpacked, if it is packed)".to_string(),
            gvnix_ports::Unpacking::None => String::new(),
            gvnix_ports::Unpacking::As(k) => format!(" (unpacked: {})", k.name()),
        };
        let skip = if p.skip { " (skipped if it fails)" } else { "" };
        let _ = writeln!(s, "  input: {}{how}{skip}", p.name());
        for c in p.schemas.iter() {
            let w = &c.when;
            let mut when = Vec::new();
            when.extend(w.from.iter().map(|d| format!("dated {d} or later")));
            when.extend(w.key.iter().map(|k| format!("named {k}")));
            if !w.has.is_empty() {
                when.push(format!("with the fields {}", w.has.join(", ")));
            }
            let when = match when.is_empty() {
                true => "any other".to_string(),
                false => when.join(" and "),
            };
            let schema = match w.schema.as_str() {
                "" => "no schema".to_string(),
                n => format!("schema {n}"),
            };
            let _ = writeln!(s, "    {schema}: {when}");
            if let Some(r) = &c.select {
                let _ = writeln!(s, "      select: {}", r.text);
            }
        }
        if let Some(r) = &p.select {
            let _ = writeln!(s, "    select: {}", r.text);
        }
    }
    s
}

/// The plan, one block per stage.
pub(super) fn render(stages: &[Stage], actions: &[Action]) -> String {
    let mut out = String::new();
    let mut n = 0;
    // an input decode stage comes before its applet: printed under the applet's header
    let mut first: Option<String> = None;
    let header = |out: &mut String, n: usize, args: &str, first: &mut Option<String>| {
        let _ = writeln!(out, "stage {n}: {args}");
        if let Some(f) = first.take() {
            out.push_str(&f);
        }
    };
    for st in stages {
        let args = st
            .argv
            .iter()
            .map(|a| shq(&a.to_string_lossy())) // lint: allow(lossy) explain text
            .collect::<Vec<_>>()
            .join(" ");
        let input = if st.rows_in { "rows" } else { "bytes" };
        match &st.kind {
            Kind::Native {
                early, err_routes, ..
            } => {
                n += 1;
                header(&mut out, n, &args, &mut first);
                let _ = writeln!(out, "  runs: in process");
                match st.in_port.is_empty() {
                    true => out.push_str(&format!("  input: {input}\n")),
                    false => out.push_str(&reads(&st.in_port)),
                }
                let output = if st.rows_out {
                    format!("rows {}", fields(&st.schema))
                } else {
                    format!("text ({})", fields(&st.schema))
                };
                let _ = writeln!(out, "  output: {output}");
                if let Some((n, s)) = &st.out_port {
                    let how = match s.packing() {
                        None => ", as it is",
                        Some((_, true)) => "",
                        Some((_, false)) => " (packed, unless it is already)",
                    };
                    let _ = writeln!(out, "  written to {}{how}", port(n, s));
                }
                let _ = writeln!(out, "  lowering: {}", fragment(&st.lowering));
                if let Some(f) = early {
                    let _ = writeln!(out, "  early filter: {}", f.texts().join(" AND "));
                }
                if let Some(r) = err_routes {
                    let ports: Vec<(String, String)> = r
                        .ports
                        .iter()
                        .map(|(n, s, _)| (n.clone(), port(n, s)))
                        .collect();
                    for rule in &r.rules {
                        rule_line(&mut out, rule, true, &ports);
                    }
                }
            }
            Kind::Text { code, .. } => {
                n += 1;
                header(&mut out, n, &args, &mut first);
                let _ = writeln!(
                    out,
                    "  runs: nothing (--help, --version or a usage error; exit {code})"
                );
            }
            Kind::Legacy => {
                n += 1;
                header(&mut out, n, &args, &mut first);
                let _ = writeln!(out, "  runs: legacy child process (bytes in, bytes out)");
            }
            Kind::External => {
                n += 1;
                header(&mut out, n, &args, &mut first);
                let _ = writeln!(out, "  runs: external program (bytes in, bytes out)");
            }
            Kind::Query {
                compiled,
                routes,
                texts,
                emit,
                ..
            } => {
                let what = if texts.is_empty() {
                    "every row".to_string()
                } else {
                    texts.join(" ")
                };
                let _ = writeln!(out, "  + query: {what}");
                let _ = writeln!(out, "    plan: {}", compiled.plan.chain().join(" > "));
                let written = match emit.as_deref() {
                    Some(e) if e != "text" => e.to_string(),
                    _ if compiled.keeps_schema => "the applet's text".into(),
                    _ => "fields separated by tabs".into(),
                };
                let _ = writeln!(out, "    output: {} as {written}", fields(&compiled.schema));
                if let Some(r) = routes {
                    let ports: Vec<(String, String)> = r
                        .policy
                        .names
                        .iter()
                        .zip(&r.ports)
                        .map(|(n, p)| (n.clone(), port(n, &p.spec)))
                        .collect();
                    for rule in &r.rules {
                        rule_line(&mut out, rule, false, &ports);
                    }
                }
            }
            Kind::Decode(j) if j.emit.is_none() => {
                first = Some(format!(
                    "  + decode first: {} records on its input ({})\n",
                    j.fmt,
                    fields_from(j)
                ));
            }
            Kind::Decode(j) => {
                // several inputs: the applet itself has nothing to do
                let whose = if st.argv.is_empty() {
                    "the applet writes"
                } else {
                    n += 1;
                    header(&mut out, n, &args, &mut first);
                    let _ = writeln!(out, "  runs: in process");
                    out.push_str(&reads(&st.in_port));
                    "of each input"
                };
                let _ = writeln!(
                    out,
                    "  + decode: {} records {whose} ({})",
                    j.fmt,
                    fields_from(j)
                );
                if let Some(q) = &j.query {
                    let t: Vec<String> = q.parts.iter().map(|(o, _)| o.to_string()).collect();
                    if !t.is_empty() {
                        let _ = writeln!(out, "    query: {}", t.join(" "));
                    }
                }
                if let Some(e) = &j.emit {
                    let _ = writeln!(out, "    output: {e}");
                }
                if let Some(r) = &j.routes {
                    let ports: Vec<(String, String)> = r
                        .ports
                        .iter()
                        .map(|(n, s)| (n.clone(), port(n, s)))
                        .collect();
                    for rule in &r.rules {
                        rule_line(&mut out, rule, false, &ports);
                    }
                }
            }
        }
    }
    let _ = writeln!(out, "actions:");
    if actions.is_empty() {
        let _ = writeln!(out, "  (none)");
    }
    for a in actions {
        let class = a.class.map_or("-".to_string(), |c| format!("{c:?}"));
        let res: Vec<String> = a
            .resources
            .iter()
            .map(|r| match r {
                Resource::Path(p) => p.display().to_string(),
                Resource::Pid(p) => format!("pid {p}"),
                Resource::Host(h) => format!("host {h}"),
                Resource::Clock => "clock".into(),
                Resource::User(u) => format!("user {u}"),
                // never the secret's value, only that one is read
                Resource::Secret(_) => "a secret".into(),
                Resource::Net(t) => format!("net {t}"),
                Resource::None => String::new(),
            })
            .filter(|s| !s.is_empty())
            .collect();
        let _ = writeln!(out, "  {} ({class}) {}", a.name, res.join(", "));
    }
    out
}

/// `--stats` (dry-run estimates): the regular files the command reads, and their size.
pub(super) fn stats(cwd: &Path, actions: &[Action]) -> String {
    let mut files = 0u64;
    let mut bytes = 0u64;
    let mut missing = 0u64;
    for a in actions {
        if a.class != Some(ActionClass::Read) {
            continue;
        }
        for r in &a.resources {
            if let Resource::Path(p) = r {
                match gvnix_sys::sys().metadata(&gvnix_sys::absolutize(cwd, p), true) {
                    Ok(m) if m.kind == gvnix_sys::FileKind::File => {
                        files += 1;
                        bytes += m.size;
                    }
                    Ok(_) => {}
                    Err(_) => missing += 1,
                }
            }
        }
    }
    let mut s = format!("estimate: reads {files} file(s), {bytes} bytes");
    if missing > 0 {
        s.push_str(&format!("; {missing} path(s) not found"));
    }
    s.push_str(" (directories and standard input not counted)\n");
    s
}

/// Where a decode stage's fields come from: a schema file (named, with its fields), or the
/// first records.
fn fields_from(j: &crate::decode::DecodeJob) -> String {
    match &j.declared {
        Some(d) => format!(
            "fields from --schema {}: {}",
            d.path.display(),
            d.schema.present_names().join(", ")
        ),
        None => format!("fields from the first {} records", crate::decode::INFER),
    }
}
