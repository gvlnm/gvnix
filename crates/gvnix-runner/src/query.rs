//! `--sql` and `--select` (C3.4, C3.9, C3.11): the core's query stage.
//!
//! A stage with gvnix query options runs as two stages: the applet, writing rows to an
//! in-process edge, then the query stage, which reads those rows (bytes from a text applet
//! read as `gvnix.text@1` rows), runs the compiled plan, and writes the result where the
//! applet's output would have gone. When the plan keeps the applet's schema, the result is
//! rendered by the applet's own `TextFormatter` (so `ls -l --sql "WHERE size > 1M"` is
//! still `ls -l` text); otherwise by the default rendering (fields separated by tabs).
//!
//! The two stages are one logical stage for the exit status: the applet's failure wins.

use gvnix_applet_api::{Flow, StageIo};
use gvnix_core::{Schema, Status, Value};
use gvnix_plan::Compiled;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// `--sql` text: a fragment, `@file` (a path: it has a `/` or ends in `.sql`), or `@name`
/// (`name.sql` on the filter search path: `./.gvnix/filters`, `$GVNIX_HOME/filters`,
/// `/etc/gvnix/filters`). Returns the fragment and the file it came from.
pub fn resolve_sql(
    text: &str,
    cwd: &Path,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Result<(String, Option<PathBuf>), String> {
    let Some(name) = text.strip_prefix('@') else {
        return Ok((text.to_string(), None));
    };
    if name.is_empty() {
        return Err("--sql '@': missing a file or filter name".into());
    }
    let read = |p: &Path| -> Result<String, std::io::Error> { std::fs::read_to_string(p) };
    if name.contains('/') || name.ends_with(".sql") {
        let p = gvnix_sys::absolutize(cwd, Path::new(name));
        return read(&p)
            .map(|s| (s, Some(p)))
            .map_err(|e| format!("--sql '@{name}': {}", gvnix_sys::error_text(&e)));
    }
    let dirs = crate::config::search_path(cwd, env);
    for d in &dirs {
        let p = d.join("filters").join(format!("{name}.sql"));
        match read(&p) {
            Ok(s) => return Ok((s, Some(p))),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) => {}
            Err(e) => {
                return Err(format!(
                    "--sql '@{name}': {}: {}",
                    p.display(),
                    gvnix_sys::error_text(&e)
                ));
            }
        }
    }
    let searched: Vec<String> = dirs
        .iter()
        .map(|d| d.join("filters").display().to_string())
        .collect();
    Err(format!(
        "--sql '@{name}': no filter '{name}.sql' in {}",
        searched.join(", ")
    ))
}

/// What a failed write to a routed port does (`?on_error=`, C4.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnFail {
    /// Stop the stage and report the port (exit 1).
    Stop,
    /// Discard the port's rows from then on.
    Drop,
    /// Send them to this port instead.
    To(usize),
}

/// The routed ports' names (for messages) and policies, by port index.
#[derive(Clone, Debug, Default)]
pub struct PortPolicy {
    pub names: Vec<String>,
    pub on_error: Vec<OnFail>,
}

/// Runs the query stage: rows in, plan, rows out.
/// Routing at run time (02 §6, C4.6): the rules, their ports' `on_error`, and what failed.
/// Shared by the query stage and the decode stage.
pub struct Routing<'a> {
    router: &'a gvnix_plan::Router,
    policy: &'a PortPolicy,
    gone: Vec<bool>,
    copies: Vec<usize>,
    /// The first failure that stops the stage, as a message.
    pub fatal: Option<String>,
}

impl<'a> Routing<'a> {
    pub fn new(router: &'a gvnix_plan::Router, policy: &'a PortPolicy) -> Routing<'a> {
        Routing {
            router,
            policy,
            gone: vec![false; policy.on_error.len()],
            copies: Vec::new(),
            fatal: None,
        }
    }

    /// Copies to every matching `+=` port, then the first matching plain rule's port, else
    /// `out`. `false`: stop the stage (`out` closed, or a port failed with `on_error=fail`).
    pub fn send(
        &mut self,
        out: &mut gvnix_applet_api::Output,
        ports: &mut [gvnix_applet_api::Output],
        row: &[Value],
        write: &dyn Fn(&mut gvnix_applet_api::Output, &[Value]) -> bool,
    ) -> bool {
        self.copies.clear();
        let taken = self.router.route(row, &mut self.copies);
        let copies = std::mem::take(&mut self.copies);
        for &i in &copies {
            if !self.deliver(i, ports, row, write) {
                self.copies = copies;
                return false;
            }
        }
        self.copies = copies;
        match taken {
            Some(i) => self.deliver(i, ports, row, write),
            None => write(out, row),
        }
    }

    fn deliver(
        &mut self,
        mut i: usize,
        ports: &mut [gvnix_applet_api::Output],
        row: &[Value],
        write: &dyn Fn(&mut gvnix_applet_api::Output, &[Value]) -> bool,
    ) -> bool {
        // follow `on_error=port:Y` from ports that already failed
        for _ in 0..=ports.len() {
            if !self.gone.get(i).copied().unwrap_or(false) {
                break;
            }
            match self.policy.on_error.get(i) {
                Some(OnFail::To(j)) => i = *j,
                _ => return true,
            }
        }
        let Some(p) = ports.get_mut(i) else {
            return true;
        };
        if write(p, row) {
            return true;
        }
        let e = p.take_error();
        if let Some(g) = self.gone.get_mut(i) {
            *g = true;
        }
        match self.policy.on_error.get(i).copied().unwrap_or(OnFail::Stop) {
            OnFail::Stop => {
                let what = e.map_or("the port closed".to_string(), |e| {
                    format!("write error: {}", gvnix_sys::error_text(&e))
                });
                let name = self.policy.names.get(i).map_or("?", String::as_str);
                self.fatal.get_or_insert(format!("--port {name}: {what}"));
                false
            }
            OnFail::Drop => true,
            OnFail::To(j) => {
                if !self.gone.get(j).copied().unwrap_or(true)
                    && let Some(d) = ports.get_mut(j)
                {
                    let _ = write(d, row);
                }
                true
            }
        }
    }

    /// The ports' last buffered rows go out now; a failure follows its `on_error` too.
    pub fn finish(&mut self, io: &mut StageIo) {
        for (i, e) in io.finish_ports(Status::OK) {
            if self.gone.get(i).copied().unwrap_or(false) {
                continue;
            }
            match self.policy.on_error.get(i).copied().unwrap_or(OnFail::Stop) {
                OnFail::Drop => {}
                OnFail::Stop | OnFail::To(_) => {
                    let name = self.policy.names.get(i).map_or("?", String::as_str);
                    self.fatal.get_or_insert(format!(
                        "--port {name}: write error: {}",
                        gvnix_sys::error_text(&e)
                    ));
                }
            }
        }
    }
}

/// Ends a routing stage: a fatal port failure is reported after the output so far is
/// finished (a formatter's footer, `seq`'s last newline), as glibc's `error()` flushes stdout
/// before writing.
pub fn routing_status(prog: &str, fatal: Option<String>, io: &mut StageIo) -> Status {
    match fatal {
        Some(m) => {
            let _ = io.finish_out(Status::code(1));
            let _ = io.err_record(gvnix_core::ErrRecord::new(prog, m));
            Status::code(1)
        }
        None => Status::OK,
    }
}

/// Writes the present fields of `row` to `o` (an ABSENT value from a producer, its bug, is
/// passed on as unknown rather than aborting the stage).
/// [`write_row`] for a row the caller gives up (api-0.75): the values move into the
/// output, an absent present field becoming NULL in place, with no second row built.
pub fn write_row_owned(
    schema: &Schema,
    o: &mut gvnix_applet_api::Output,
    mut row: Vec<Value>,
) -> bool {
    if row.len() != o.schema().fields.len() {
        return write_row(schema, o, &row);
    }
    for (i, v) in row.iter_mut().enumerate() {
        if schema.is_present(i as u32) {
            if v.is_absent() {
                *v = Value::Null;
            }
        } else if !v.is_absent() {
            *v = Value::Absent;
        }
    }
    o.emit_values(row) == Flow::Continue
}

pub fn write_row(schema: &Schema, o: &mut gvnix_applet_api::Output, row: &[Value]) -> bool {
    let mut b = o.row();
    for (i, v) in row.iter().enumerate() {
        if schema.is_present(i as u32) {
            b = b.set(
                i as u32,
                if v.is_absent() {
                    Value::Null
                } else {
                    v.clone()
                },
            );
        }
    }
    b.emit() == Flow::Continue
}

/// Side rows are structure (a group starts, ends): every output that renders the
/// producer's rows sees them.
fn side(
    out: &mut gvnix_applet_api::Output,
    ports: &mut [gvnix_applet_api::Output],
    schema: &Arc<Schema>,
    values: &[Value],
) -> Flow {
    for p in ports.iter_mut() {
        let _ = p.side_row(schema, values.to_vec());
    }
    out.side_row(schema, values.to_vec())
}

/// The query operators' memory budget and temporary directory (api-0.72), from the
/// process environment: `GVNIX_QUERY_MEM`, `TMPDIR`.
pub(crate) fn spill_cfg() -> gvnix_plan::SpillCfg {
    gvnix_plan::SpillCfg::from_env(|k| std::env::var_os(k))
}

/// A sort, group or distinct that could not use its temporary files (a full disk): the
/// rows given out so far stand, the stage fails with GNU sort's status for it, 2.
pub(crate) fn spill_failed(prog: &str, e: &std::io::Error, io: &mut StageIo) -> Status {
    let _ = io
        .err()
        .line(format!("{prog}: {}", gvnix_applet_api::error_text(e)).as_bytes());
    Status::code(2)
}

/// Runs the query stage: rows in, plan, rows out (and to routed ports).
#[allow(
    clippy::too_many_arguments,
    reason = "the query stage's parts, as Kind::Query holds them"
)]
pub fn run_query(
    prog: &str,
    compiled: &Compiled,
    input_schema: &Arc<Schema>,
    env: gvnix_sql::Env,
    router: Option<(&gvnix_plan::Router, &PortPolicy)>,
    store: Option<gvnix_plan::Backend>,
    snap: Option<Box<crate::snapshot::SnapJob>>,
    io: &mut StageIo,
) -> Status {
    let mut cfg = spill_cfg();
    if let Some(b) = store {
        cfg.backend = b;
    }
    let mut exec = compiled.exec(env).with_spill(cfg);
    let out_schema = compiled.schema.clone();
    // `--snapshot`: the rows are stored as they pass; `--diff`: they are replaced by their
    // changes (01 M5.7)
    let mut snap_err: Option<String> = None;
    let mut writer: Option<(crate::snapshot::Writer, String)> = None;
    // where a snapshot went, said on a terminal's stderr (api-0.143)
    let mut saved_note: Option<(String, std::path::PathBuf, bool)> = None;
    let mut differ: Option<Box<crate::snapshot::Differ>> = None;
    let mut fail_on_change = false;
    match snap.map(|b| *b) {
        None => {}
        Some(crate::snapshot::SnapJob::Write {
            path,
            label,
            meta,
            fields,
            notice,
            replaces,
        }) => match crate::snapshot::Writer::create(&path, *meta, &fields) {
            Ok(w) => {
                saved_note = notice.map(|s| (s, path, replaces));
                writer = Some((w, label));
            }
            Err(m) => snap_err = Some(format!("--snapshot {label}: {m}")),
        },
        Some(crate::snapshot::SnapJob::Diff {
            differ: d,
            fail_on_change: f,
        }) => {
            differ = Some(d);
            fail_on_change = f;
        }
    }
    // a diff's rows are new rows: the applet's side rows (ls's group ends) mean nothing there
    let keeps = compiled.keeps_schema && differ.is_none();
    let mut written: u64 = 0;
    let write = |o: &mut gvnix_applet_api::Output, row: &[Value]| write_row(&out_schema, o, row);
    let mut routing = router.map(|(r, p)| Routing::new(r, p));
    let (input, out, ports) = io.route_split(0);
    let mut emit = |out: &mut gvnix_applet_api::Output,
                    ports: &mut [gvnix_applet_api::Output],
                    row: Vec<Value>|
     -> bool {
        written += 1;
        match &mut routing {
            Some(r) => r.send(out, ports, &row, &write),
            None => write_row_owned(&out_schema, out, row),
        }
    };
    // Data rows of the producer's schema go through the plan; rows of any other schema are
    // its side rows (`Output::side_row`): passed on in order when the producer's formatter
    // renders the result, dropped otherwise. Side rows that arrive while the plan holds data
    // rows (an ORDER BY) wait for them, so the formatter still sees each side row after the
    // rows that preceded it (ls's group end after its entries: the `total` line, widths).
    let mut held: Vec<(Arc<Schema>, Vec<Value>)> = Vec::new();
    // the query has all it wants (a LIMIT): a snapshot still takes the rest
    let mut query_done = false;
    {
        let mut rows = input.rows();
        loop {
            // about to wait for a slow producer: let out what is done
            if rows.would_block() {
                if out.flush() == Flow::Stop {
                    return Status::OK;
                }
                for p in ports.iter_mut() {
                    let _ = p.flush();
                }
            }
            let Some(r) = rows.next_row() else {
                break;
            };
            let Ok(r) = r else {
                break;
            };
            if r.schema().id != input_schema.id {
                if !keeps {
                    continue;
                }
                if exec.holds() || !held.is_empty() {
                    held.push((r.schema().clone(), r.values().to_vec()));
                } else if side(out, ports, r.schema(), r.values()) == Flow::Stop {
                    return Status::OK;
                }
                continue;
            }
            // the row is taken from its batch, not cloned (api-0.75)
            let values = rows.take_current();
            if let Some((w, label)) = &mut writer
                && let Err(m) = w.add(&values)
            {
                snap_err = Some(format!("--snapshot {label}: {m}"));
                writer = None;
            }
            if query_done {
                continue;
            }
            // false: a LIMIT is reached; the producer sees a closed edge, not an error
            let more = match &mut differ {
                Some(d) => d.live(&values, &mut |row| {
                    exec.push(row, &mut |r| emit(out, ports, r))
                }),
                None => exec.push(values, &mut |row| emit(out, ports, row)),
            };
            if !more {
                if writer.is_none() {
                    break;
                }
                query_done = true;
            }
        }
    }
    if let Some(d) = differ.take()
        && !query_done
    {
        d.finish(&mut |row| exec.push(row, &mut |r| emit(out, ports, r)));
    }
    // always: a later fragment's ORDER BY may still hold rows after an earlier LIMIT
    exec.finish(&mut |row| emit(out, ports, row));
    if let Some(e) = exec.take_error() {
        return spill_failed(prog, &e, io);
    }
    for (schema, values) in held {
        if side(out, ports, &schema, &values) == Flow::Stop {
            break;
        }
    }
    let fatal = match routing {
        Some(mut r) => {
            r.finish(io);
            r.fatal
        }
        None => None,
    };
    if let Some((w, label)) = writer {
        match w.finish() {
            Err(m) => snap_err = Some(format!("--snapshot {label}: {m}")),
            Ok(n) => {
                if let Some((shown, path, replaced)) = saved_note {
                    let line = format!(
                        "{prog}: snapshot {shown}{}: {n} row{} in {}",
                        if replaced { " replaced" } else { " saved" },
                        if n == 1 { "" } else { "s" },
                        path.display()
                    );
                    let _ = io.err().line(line.as_bytes());
                }
            }
        }
    }
    let st = routing_status(prog, fatal, io);
    if let Some(m) = snap_err {
        let _ = io.finish_out(Status::code(1));
        let _ = io.err_record(gvnix_core::ErrRecord::new(prog, m));
        return Status::code(1);
    }
    // --fail-on-change: a change written (after the stage's --sql) fails the stage
    if fail_on_change && written > 0 && st == Status::OK {
        return Status::code(1);
    }
    st
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_text_files_and_filters() {
        let t = tempfile::tempdir().unwrap();
        let cwd = t.path();
        std::fs::create_dir_all(cwd.join(".gvnix/filters")).unwrap();
        std::fs::write(cwd.join(".gvnix/filters/big.sql"), "WHERE size > 1M\n").unwrap();
        std::fs::write(cwd.join("q.sql"), "ORDER BY name").unwrap();
        let home = t.path().join("home");
        std::fs::create_dir_all(home.join("filters")).unwrap();
        std::fs::write(home.join("filters/recent.sql"), "WHERE mtime > now() - 7d").unwrap();
        let env = |k: &str| (k == "GVNIX_HOME").then(|| home.clone().into_os_string());
        assert_eq!(resolve_sql("WHERE x", cwd, &env).unwrap().0, "WHERE x");
        assert_eq!(
            resolve_sql("@big", cwd, &env).unwrap().0,
            "WHERE size > 1M\n"
        );
        assert_eq!(
            resolve_sql("@recent", cwd, &env).unwrap().0,
            "WHERE mtime > now() - 7d"
        );
        assert_eq!(resolve_sql("@q.sql", cwd, &env).unwrap().0, "ORDER BY name");
        assert_eq!(
            resolve_sql("@./q.sql", cwd, &env).unwrap().0,
            "ORDER BY name"
        );
        let e = resolve_sql("@nope", cwd, &env).unwrap_err();
        assert!(
            e.starts_with("--sql '@nope': no filter 'nope.sql' in "),
            "{e}"
        );
        assert!(e.contains(".gvnix/filters"), "{e}");
        let e = resolve_sql("@missing.sql", cwd, &env).unwrap_err();
        assert_eq!(e, "--sql '@missing.sql': No such file or directory");
        assert!(resolve_sql("@", cwd, &env).is_err());
    }
}
