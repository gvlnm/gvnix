//! The command of a package: gvnix knows its options and fields from `package.yml`, starts the
//! program with a request and reads its rows (contract A, 02 §13.3).
//!
//! ```text
//! stdin   one MessagePack map, the request; then the bytes of the input, when the command reads it
//! stdout  rows: a MessagePack map for each, field → value
//! stderr  messages, as they are; the exit status is the command's
//! ```

use crate::format::{CommandDef, InputUse, OptionDef, Signed};
use crate::place::{Env, Found, Place, Whose};
use clap::{Arg, ArgAction};
use gvnix_applet_api::getopt::OptTable;
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{
    DynApplet, EnvDelta, FilterSupport, ParseFailure, ParsedArgs, PlanError, RowRef, RunCtx,
    StageIo, TextFormatter, TextWriter, Waited,
};
use gvnix_core::{Action, ActionClass, ActionDef, Resource, Schema, Status, Value};
use gvnix_formats::{Decoder as _, Encoder as _, TemplateEncoder, msgpack};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The form of the request.
const REQUEST: i64 = 1;

/// A command that is described while gvnix runs: its texts live as long as the process, as
/// those of the built-in commands do.
pub struct Packaged {
    meta: &'static AppletMeta,
    /// What is wrong with the package: the command then only says it.
    what: Result<Good, String>,
    options: Arc<OptTable>,
}

struct Good {
    signed: Signed,
    dir: PathBuf,
    whose: Whose,
    schema: Arc<Schema>,
    manifest: &'static [ActionDef],
    read: &'static str,
    filters: &'static [&'static str],
    about: &'static str,
    args: Vec<ArgText>,
}

/// An option or the operands with texts for clap.
struct ArgText {
    name: &'static str,
    help: &'static str,
    value: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq)]
enum Given {
    Set,
    Text(OsString),
    Number(i64),
    Many(Vec<Given>),
}

#[derive(Clone, Debug)]
struct Parsed {
    options: Vec<(String, Given)>,
    operands: Vec<OsString>,
}

fn forever(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

/// The command `name` of a package, when one is installed: the system's before the user's. One
/// that cannot be used says why when it is run; nothing else runs in its place.
pub fn find(name: &str, env: Env<'_>) -> Option<&'static dyn DynApplet> {
    if !crate::format::good_name(name) || crate::cmd::is_taken(name) {
        return None;
    }
    let set = crate::settings();
    for p in Place::all(env, &set) {
        let here = Found {
            whose: p.whose,
            name: name.to_string(),
            version: crate::format::VERSION.to_string(),
            dir: p.package_dir(crate::format::VERSION, name),
        };
        if std::fs::symlink_metadata(&here.dir).is_ok() {
            return load(&p, &here, env);
        }
        if std::fs::symlink_metadata(&p.dir).is_ok()
            && let Some(old) = p.found().into_iter().rfind(|f| f.name == name)
        {
            let m = format!(
                "the package {name} is of gvnix {}, this is {}: run `gvnix pkg update {name}`",
                old.version,
                crate::format::VERSION
            );
            return Some(Packaged::broken(name, m));
        }
    }
    None
}

/// The packages used so far, by folder; each once per process and content.
static LOADED: Mutex<Option<HashMap<PathBuf, Loaded>>> = Mutex::new(None);

/// What signs and describes it, and the command made from that.
type Loaded = ([String; 3], &'static Packaged);

fn load(p: &Place, f: &Found, env: Env<'_>) -> Option<&'static dyn DynApplet> {
    let broken = |m: String| {
        let m = format!("the package {} is not used: {m}", f.name);
        Some(Packaged::broken(&f.name, m) as &'static dyn DynApplet)
    };
    if let Err(m) = p.check_owner(&f.dir) {
        return broken(m);
    }
    let texts = match crate::format::read_texts(&f.dir) {
        Ok(t) => t,
        Err(m) => return broken(m),
    };
    let mut all = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    if let Some((t, a)) = all.get(&f.dir)
        && *t == texts
    {
        return Some(*a);
    }
    let signed = match p.keys(env).and_then(|k| p.open(f, &k)) {
        Ok(s) => s,
        Err(m) => return broken(m),
    };
    let command = signed.package.command.clone()?;
    let a: &'static Packaged = Box::leak(Box::new(Packaged::new(f, signed, &command)));
    all.insert(f.dir.clone(), (texts, a));
    Some(a)
}

fn meta(
    name: &'static str,
    version: &'static str,
    kind: AppletKind,
    input: bool,
) -> &'static AppletMeta {
    Box::leak(Box::new(AppletMeta {
        name,
        version,
        gnu_ref: "n/a (a package)",
        upstream: "package",
        kind,
        input: if input {
            InputKind::Bytes
        } else {
            InputKind::None
        },
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: if input { &[PortDef::IN] } else { &[] },
        outputs: &[PortDef::OUT, PortDef::ERR],
    }))
}

impl Packaged {
    fn broken(name: &str, why: String) -> &'static Packaged {
        // asked for several times in one run
        static ALL: Mutex<Vec<&'static Packaged>> = Mutex::new(Vec::new());
        let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
        let same =
            |p: &&&'static Packaged| p.meta.name == name && matches!(&p.what, Err(m) if *m == why);
        if let Some(p) = all.iter().find(same) {
            return p;
        }
        let meta = meta(forever(name), "0", AppletKind::Effect, false);
        let p: &'static Packaged = Box::leak(Box::new(Packaged {
            meta,
            what: Err(why),
            options: Arc::new(OptTable::new(&clap::Command::new(meta.name))),
        }));
        all.push(p);
        p
    }

    fn new(f: &Found, signed: Signed, c: &CommandDef) -> Packaged {
        let name = forever(&f.name);
        let input = c.input != InputUse::Never;
        let kind = match (c.read_only, input) {
            (false, _) => AppletKind::Effect,
            (true, true) => AppletKind::Transform,
            (true, false) => AppletKind::Source,
        };
        let version = forever(&f.version);
        let read = forever(&format!("{name}.read"));
        let manifest: Vec<ActionDef> = vec![
            ActionDef {
                name: "pkg.run",
                class: ActionClass::Exec,
                doc: "run the program of the package",
            },
            ActionDef {
                name: read,
                class: ActionClass::Read,
                doc: "read the files that are named",
            },
        ];
        let mut args: Vec<ArgText> = c
            .options
            .iter()
            .map(|o| ArgText {
                name: forever(&o.name),
                help: forever(&o.about),
                value: o.value.as_deref().map(forever),
            })
            .collect();
        if let Some(o) = &c.operands {
            args.push(ArgText {
                name: " operands",
                help: forever(&o.about),
                value: Some(forever(&o.name)),
            });
        }
        let filters: Vec<&'static str> = c.filters.iter().map(|f| forever(f)).collect();
        let good = Good {
            dir: f.dir.clone(),
            whose: f.whose,
            schema: Arc::new(c.schema(name, version)),
            manifest: Box::leak(manifest.into_boxed_slice()),
            read,
            filters: Box::leak(filters.into_boxed_slice()),
            about: forever(&signed.package.about),
            args,
            signed,
        };
        let mut p = Packaged {
            meta: meta(name, version, kind, input),
            what: Ok(good),
            options: Arc::new(OptTable::new(&clap::Command::new(name))),
        };
        p.options = Arc::new(OptTable::new(&p.command()));
        p
    }

    fn good(&self) -> Result<(&Good, &CommandDef), RunError> {
        let g = self.what.as_ref().map_err(|m| RunError::Other(m.clone()))?;
        let c = g.signed.package.command.as_ref();
        Ok((g, c.ok_or_else(|| RunError::Other("no command".into()))?))
    }

    fn version_text(&self) -> String {
        let n = self.meta.name;
        match &self.what {
            Ok(g) => format!(
                "{n} {} (a package of gvnix)\nLicense: {}\nThe text of the license: {}\n",
                self.meta.version,
                g.signed.package.license,
                g.dir.join("LICENSE").display()
            ),
            Err(m) => format!("{n}: {m}\n"),
        }
    }
}

fn value_of(o: &OptionDef, name: &str, v: &OsStr) -> Result<Given, String> {
    if !o.number {
        let listed = o.values.is_empty() || o.values.iter().any(|x| **x == *v);
        if !listed {
            return Err(format!(
                "invalid argument '{}' for '--{name}'\nValid arguments are: {}",
                v.display(),
                o.values.join(", ")
            ));
        }
        return Ok(Given::Text(v.to_os_string()));
    }
    v.to_str()
        .and_then(|s| s.parse().ok())
        .map(Given::Number)
        .ok_or_else(|| format!("--{name}: '{}' is not a whole number", v.display()))
}

impl Parsed {
    fn of(m: &clap::ArgMatches, c: &CommandDef) -> Result<Parsed, String> {
        let mut options = Vec::new();
        for o in &c.options {
            if o.value.is_none() {
                if m.get_flag(&o.name) {
                    options.push((o.name.clone(), Given::Set));
                }
                continue;
            }
            let mut v = m
                .get_many::<OsString>(&o.name)
                .into_iter()
                .flatten()
                .map(|v| value_of(o, &o.name, v))
                .collect::<Result<Vec<_>, _>>()?;
            // as GNU's commands have it: the last one counts
            match v.pop() {
                Some(last) if !o.repeat => options.push((o.name.clone(), last)),
                Some(last) => {
                    v.push(last);
                    options.push((o.name.clone(), Given::Many(v)));
                }
                None => {}
            }
        }
        let mut operands = Vec::new();
        if let Some(d) = &c.operands {
            operands = m
                .get_many::<OsString>(" operands")
                .into_iter()
                .flatten()
                .cloned()
                .collect();
            if operands.len() < d.min {
                return Err("missing operand".into());
            }
            if let Some(extra) = d.max.and_then(|n| operands.get(n)) {
                return Err(format!("extra operand '{}'", extra.display()));
            }
        }
        Ok(Parsed { options, operands })
    }

    /// The values of options with `file: true`.
    fn files(&self, c: &CommandDef) -> Vec<OsString> {
        let is_file = |n: &str| c.options.iter().any(|o| o.file && o.name == *n);
        let mut v = Vec::new();
        for (_, g) in self.options.iter().filter(|(n, _)| is_file(n)) {
            let all = match g {
                Given::Many(all) => all.as_slice(),
                one => std::slice::from_ref(one),
            };
            v.extend(all.iter().filter_map(|g| match g {
                Given::Text(s) => Some(s.clone()),
                _ => None,
            }));
        }
        v
    }
}

fn put_text(s: &OsStr, out: &mut Vec<u8>) {
    msgpack::value(&Value::from(s), out);
}

fn put_given(g: &Given, out: &mut Vec<u8>) {
    match g {
        Given::Set => msgpack::value(&Value::Bool(true), out),
        Given::Text(s) => put_text(s, out),
        Given::Number(n) => msgpack::value(&Value::I64(*n), out),
        Given::Many(v) => {
            msgpack::list_len(v.len(), out);
            for g in v {
                put_given(g, out);
            }
        }
    }
}

fn put_list<'a>(key: &str, v: impl ExactSizeIterator<Item = &'a OsStr>, out: &mut Vec<u8>) {
    msgpack::str_(key, out);
    msgpack::list_len(v.len(), out);
    for s in v {
        put_text(s, out);
    }
}

/// What the program is told.
fn request(
    p: &Parsed,
    version: &str,
    fields: &[&str],
    filters: &[String],
    dir: &std::path::Path,
    needs: &[(&String, PathBuf)],
) -> Vec<u8> {
    let mut b = Vec::new();
    msgpack::map_len(8, &mut b);
    msgpack::str_("request", &mut b);
    msgpack::value(&Value::I64(REQUEST), &mut b);
    msgpack::str_("version", &mut b);
    msgpack::str_(version, &mut b);
    msgpack::str_("options", &mut b);
    msgpack::map_len(p.options.len(), &mut b);
    for (n, g) in &p.options {
        msgpack::str_(n, &mut b);
        put_given(g, &mut b);
    }
    put_list(
        "operands",
        p.operands.iter().map(OsString::as_os_str),
        &mut b,
    );
    put_list("fields", fields.iter().map(OsStr::new), &mut b);
    put_list("filters", filters.iter().map(OsStr::new), &mut b);
    msgpack::str_("folder", &mut b);
    put_text(dir.as_os_str(), &mut b);
    msgpack::str_("needs", &mut b);
    msgpack::map_len(needs.len(), &mut b);
    for (n, d) in needs {
        msgpack::str_(n, &mut b);
        put_text(d.as_os_str(), &mut b);
    }
    b
}

impl DynApplet for Packaged {
    fn meta(&self) -> &'static AppletMeta {
        self.meta
    }

    fn command(&self) -> clap::Command {
        let mut c = clap::Command::new(self.meta.name)
            .version(self.meta.version)
            .infer_long_args(true);
        let Ok((g, def)) = self.good() else {
            return c;
        };
        c = c
            .about(g.about)
            .after_help("A package of gvnix (gvnix pkg list).");
        for (o, t) in def.options.iter().zip(&g.args) {
            let mut a = Arg::new(t.name).long(t.name).help(t.help);
            if let Some(s) = o.short {
                a = a.short(s);
            }
            a = match t.value {
                Some(v) => a
                    .value_name(v)
                    .action(ArgAction::Append)
                    .value_parser(clap::value_parser!(OsString)),
                // twice is no error, as with GNU's commands
                None => a.action(ArgAction::SetTrue).overrides_with(t.name),
            };
            c = c.arg(a);
        }
        if let Some(t) = g.args.get(def.options.len()) {
            c = c.arg(
                Arg::new(t.name)
                    .value_name(t.value.unwrap_or("ARG"))
                    .help(t.help)
                    .num_args(0..)
                    .value_parser(clap::value_parser!(OsString)),
            );
        }
        c
    }

    fn manifest(&self) -> &'static [ActionDef] {
        self.what.as_ref().map_or(&[], |g| g.manifest)
    }

    fn options(&self) -> Arc<OptTable> {
        self.options.clone()
    }

    fn verbatim_args(&self) -> bool {
        false
    }

    fn failure_exit(&self) -> u8 {
        1
    }

    fn claimed_options(&self) -> &'static [&'static str] {
        &[]
    }

    fn parse(&self, argv: &[OsString], _: &ParseCtx) -> Result<ParsedArgs, ParseFailure> {
        let usage = |message: String, code, hint| ParseFailure::Usage {
            earlier: Vec::new(),
            message,
            code,
            hint,
            tail: None,
            tail_on_stdout: false,
            raw: false,
        };
        let (_, c) = self.good().map_err(|e| usage(e.to_string(), 127, false))?;
        let m = gvnix_applet_api::parse_plain(self, argv, &self.version_text())?;
        Parsed::of(&m, c)
            .map(ParsedArgs::new)
            .map_err(|m| usage(m, 1, true))
    }

    fn actions(&self, a: &ParsedArgs, _: &PlanCtx) -> Vec<Action> {
        let (Ok((g, c)), Some(p)) = (self.good(), a.get::<Parsed>()) else {
            return Vec::new();
        };
        let program = g.signed.package.program().unwrap_or_default();
        let mut read = Action::new(g.read).class(ActionClass::Read);
        read = read.paths(&p.files(c));
        if c.operands.as_ref().is_some_and(|o| o.files) {
            read = read.paths(&p.operands);
        }
        vec![
            Action::new("pkg.run")
                .class(ActionClass::Exec)
                .resource(Resource::Path(g.dir.join(program)))
                .attr("package", self.meta.name)
                .attr("version", self.meta.version),
            read,
        ]
    }

    fn describe(
        &self,
        _: &ParsedArgs,
        _: &[Arc<Schema>],
        req: &Requirements,
        _: &PlanCtx,
    ) -> Result<Described, PlanError> {
        let (g, c) = self.good().map_err(|e| PlanError::new(e.to_string()))?;
        let mut want: Vec<String> = match (&req.fields, &c.text) {
            (Some(f), _) => f.clone(),
            (None, Some(t)) if req.text => gvnix_formats::template_fields(t),
            (None, _) => c
                .fields
                .iter()
                .filter(|f| !f.extra)
                .map(|f| f.name.clone())
                .collect(),
        };
        // a name that is no field is the core's to report
        want.retain(|n| g.schema.field_id(n).is_some());
        let names: Vec<&str> = want.iter().map(String::as_str).collect();
        let s = g.schema.with_present(&names).map_err(PlanError::new)?;
        Ok(Described::rows(Arc::new(s))
            .supports(Supports {
                projection_pushdown: true,
                filter_pushdown: FilterSupport::Fields(g.filters),
            })
            .build())
    }

    fn text_formatter(&self, _: &ParsedArgs, s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        let (_, c) = self.good().ok()?;
        let t = TemplateEncoder::new(c.text.as_deref()?, s).ok()?;
        Some(Box::new(Text(t, Vec::new())))
    }

    fn output_format(&self, _: &ParsedArgs) -> Option<&'static str> {
        None
    }

    fn unbounded(&self, _: &ParsedArgs) -> bool {
        false
    }

    fn run(&self, a: &ParsedArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        let (g, c) = self.good()?;
        let p = a
            .get::<Parsed>()
            .ok_or_else(|| RunError::Other("another command's arguments".into()))?;
        let package = &g.signed.package;
        let env = |k: &str| ctx.env(k).map(OsStr::to_os_string);
        let dirs =
            crate::cmd::needed_dirs(&env, g.whose, &package.needs).map_err(RunError::Other)?;
        let needs: Vec<(&String, PathBuf)> = package.needs.iter().zip(dirs).collect();
        let program = g
            .signed
            .checked_program(&g.dir)
            .map_err(|m| RunError::Other(format!("the package is not used: {m}")))?;
        let schema = io.out().schema().clone();
        let filters = io.early_filter().map(|f| f.texts().to_vec());
        let first = request(
            p,
            self.meta.version,
            &schema.present_names(),
            &filters.unwrap_or_default(),
            &g.dir,
            &needs,
        );
        let mut child = ctx.spawn_external_piped(program.as_os_str(), &[], &EnvDelta::default())?;
        let input = match c.input {
            InputUse::Never => false,
            InputUse::Always => true,
            InputUse::OnRequest => p.operands.iter().chain(&p.files(c)).any(|f| f == "-"),
        };
        child.feed(first, input.then(|| io.input(0)));
        let out = child
            .output()
            .ok_or_else(|| RunError::Other("the program has no output".into()))?;
        let mut r = io::BufReader::with_capacity(64 * 1024, out);
        let mut d = msgpack::MsgpackDecoder;
        let end = loop {
            if ctx.cancelled() {
                break Err(None);
            }
            let row = match d.next(&mut r) {
                Ok(None) => break Ok(()),
                Ok(Some(rec)) => gvnix_formats::fit(&schema, rec),
                Err(e) => Err(e),
            };
            match row {
                Ok(v) => {
                    if io.out().emit_values(v) == Flow::Stop {
                        break Err(None);
                    }
                }
                Err(e) => {
                    break Err(Some(format!(
                        "a row that the package does not describe: {e}"
                    )));
                }
            }
        };
        match end {
            Ok(()) => match child.wait_for(ctx, None)? {
                Waited::Exited(s) => Ok(s),
                Waited::TimedOut | Waited::Cancelled => Ok(Status::code(130)),
            },
            Err(m) => {
                let _ = child.kill();
                let _ = child.wait_for(ctx, None);
                match m {
                    Some(m) => Err(RunError::Other(m)),
                    None => Ok(Status::OK),
                }
            }
        }
    }
}

struct Text(TemplateEncoder, Vec<u8>);

impl TextFormatter for Text {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        self.1.clear();
        self.0.row(r.schema(), r.values(), &mut self.1);
        w.write_all(&self.1)
    }
}
