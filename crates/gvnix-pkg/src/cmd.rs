//! `gvnix pkg list | install | update | remove | verify`.

use crate::db::{Db, Row};
use crate::fetch::{RELEASES, Source};
use crate::format::{Entry, Limits, List, Signed, VERSION, good_name, list_name};
use crate::place::{Env, Found, Place, Settings, Whose};
use crate::store::{From, Store};
use clap::{Arg, ArgAction};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{PlanError, RowRef, RunCtx, StageIo, TextFormatter, TextWriter, UsageError};
use gvnix_core::{Action, ActionClass, ActionDef, ErrRecord, Resource, Schema, Status, Value};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Words after `gvnix` that are no commands of packages (`gvnix-cli` checks that none is
/// missing here).
pub const RESERVED: &[&str] = &[
    "actions",
    "completion",
    "describe",
    "explain",
    "gvnix",
    "help",
    "install-links",
    "pkg",
    "ports",
    "run",
    "secret",
    "serve",
    "sh",
    "snapshot",
    "sql",
];

/// A name that is gvnix's own: no package may have it.
pub fn is_taken(name: &str) -> bool {
    RESERVED.contains(&name) || gvnix_applet_api::built_in(name).is_some()
}

/// For a command that is not there: the line that installs it, when a list of the release that
/// was fetched before has it. Nothing is fetched here.
pub fn hint(name: &str, env: Env<'_>) -> Option<String> {
    let there = good_name(name) && crate::known::offers(name, env, &crate::settings());
    there.then(|| format!("gvnix pkg install {name}"))
}

gvnix_applet_api::define_schema! {
    pub PKG = "gvnix.pkg" @ 1 {
        name      : Str  [Free] "the package",
        version   : Str  [Free] "its version: the release of gvnix that it belongs to",
        place     : Str  [Free] "system (for all users) or user",
        status    : Str  [Free] "installed, available (of the release, not installed), old (of an earlier gvnix: not run), current (nothing to do), updated, removed, ok, bad",
        current   : Bool [Free] "whether it is of this gvnix's release",
        kind      : Str  [Free] "command or data",
        about     : Str  [Free] "what it is for",
        license   : Str  [Free] "its licence",
        needs     : List [Free] "packages that it needs",
        files     : U64  [Free] "how many files it has",
        size      : U64  [Free] "bytes of all its files; of the packed file when it is not installed",
        key       : Str  [Free] "the key that signed it",
        source    : Str  [Free] "where it came from",
        installed : Time [Free] "when it was installed",
        path      : Path [Free] "its folder",
        problem   : Str  [Free] "why it is not used",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    List,
    Install,
    Update,
    Remove,
    Verify,
}

#[derive(Clone, Debug)]
pub struct Args {
    what: Do,
    names: Vec<OsString>,
    whose: Option<Whose>,
    from: Option<String>,
    rebuild: bool,
    available: bool,
}

pub struct Pkg;

const LONG: &str = "\
Commands:
  gvnix pkg list                 what is installed
  gvnix pkg list --available     what the release of this gvnix has
  gvnix pkg install NAME...      from the release of this gvnix, with what it needs
  gvnix pkg install ./FILE.tgz   from a file
  gvnix pkg update [NAME...]     after an update of gvnix: the packages of its release
  gvnix pkg remove NAME...
  gvnix pkg verify [NAME...]     every file against its signed sum

Only packages signed by a trusted key are installed: gvnix's own, those in
/etc/gvnix/keys, and for your own packages those in ~/.gvnix/keys. root installs
for all users, everyone else for themselves. Only install, update and
list --available fetch anything.";

fn is_file(n: &OsStr) -> bool {
    n.to_str()
        .is_none_or(|s| s.contains(['/', '\\']) || s.ends_with(".tgz"))
}

impl AppletImpl for Pkg {
    type Args = Args;

    const META: AppletMeta = AppletMeta {
        name: "pkg",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "n/a (gvnix-native)",
        upstream: "fresh",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    fn command() -> clap::Command {
        let flag = |n: &'static str, h: &'static str| {
            Arg::new(n).long(n).action(ArgAction::SetTrue).help(h)
        };
        clap::Command::new("pkg")
            .about("more commands and data for gvnix, in signed packages")
            .override_usage("gvnix pkg list|install|update|remove|verify [OPTION]... [NAME]...")
            .after_help(LONG)
            .arg(
                Arg::new("command")
                    .value_name("COMMAND")
                    .required(true)
                    .help("list, install, update, remove or verify"),
            )
            .arg(
                Arg::new("names")
                    .value_name("NAME")
                    .help("a package, or its file")
                    .num_args(0..)
                    .value_parser(clap::value_parser!(OsString)),
            )
            .arg(flag("system", "the packages for all users"))
            .arg(flag("user", "your own packages").conflicts_with("system"))
            .arg(
                Arg::new("from")
                    .long("from")
                    .value_name("ADDRESS")
                    .help("where the release is: https://…, or a folder"),
            )
            .arg(flag(
                "available",
                "list: what the release has, installed or not (fetches its list)",
            ))
            .arg(flag(
                "rebuild",
                "verify: make the record gvnix_pkg.db again from the files",
            ))
    }

    fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<Args, UsageError> {
        let word = m.get_one::<String>("command").map_or("", String::as_str);
        let what = match word {
            "list" => Do::List,
            "install" => Do::Install,
            "update" => Do::Update,
            "remove" => Do::Remove,
            "verify" => Do::Verify,
            w => {
                return Err(UsageError::new(format!(
                    "'{w}': want list, install, update, remove or verify"
                )));
            }
        };
        let names: Vec<OsString> = m.get_many("names").into_iter().flatten().cloned().collect();
        if names.is_empty() && matches!(what, Do::Install | Do::Remove) {
            return Err(UsageError::new(format!("{word}: which package?")));
        }
        for n in &names {
            let good = n.to_str().is_some_and(good_name) || (what == Do::Install && is_file(n));
            if !good {
                return Err(UsageError::new(format!(
                    "'{}' is no name for a package",
                    Path::new(n).display()
                )));
            }
        }
        let a = Args {
            what,
            names,
            whose: if m.get_flag("system") {
                Some(Whose::System)
            } else if m.get_flag("user") {
                Some(Whose::User)
            } else {
                None
            },
            from: m.get_one::<String>("from").cloned(),
            rebuild: m.get_flag("rebuild"),
            available: m.get_flag("available"),
        };
        if a.available && what != Do::List {
            return Err(UsageError::new("--available goes with `list`"));
        }
        if a.rebuild && (what != Do::Verify || !a.names.is_empty()) {
            return Err(UsageError::new(
                "--rebuild goes with `verify`, without names",
            ));
        }
        if a.from.is_some() && !a.available && !matches!(what, Do::Install | Do::Update) {
            return Err(UsageError::new(
                "--from goes with `install`, `update` and `list --available`",
            ));
        }
        if let Some(f) = &a.from {
            Source::parse(f).map_err(UsageError::new)?;
        }
        Ok(a)
    }

    fn manifest() -> &'static [ActionDef] {
        const M: &[ActionDef] = &[
            ActionDef {
                name: "pkg.list",
                class: ActionClass::Read,
                doc: "list the installed packages, and those of the release",
            },
            ActionDef {
                name: "pkg.verify",
                class: ActionClass::Read,
                doc: "check the files of the installed packages",
            },
            ActionDef {
                name: "pkg.install",
                class: ActionClass::Write,
                doc: "install or update packages",
            },
            ActionDef {
                name: "pkg.remove",
                class: ActionClass::Delete,
                doc: "remove packages",
            },
            ActionDef {
                name: "pkg.rebuild",
                class: ActionClass::Write,
                doc: "make the record of packages again",
            },
            ActionDef {
                name: "pkg.run",
                class: ActionClass::Exec,
                doc: "run the command of a package (its program is the resource)",
            },
        ];
        M
    }

    fn actions(a: &Args, _: &PlanCtx) -> Vec<Action> {
        let name = match a.what {
            Do::List => "pkg.list",
            Do::Verify => "pkg.verify",
            Do::Install | Do::Update => "pkg.install",
            Do::Remove => "pkg.remove",
        };
        let mut act = Action::new(name);
        for n in a.names.iter().filter(|n| is_file(n)) {
            act = act.resource(Resource::Path(n.into()));
        }
        let mut v = vec![act];
        if a.rebuild {
            v.push(Action::new("pkg.rebuild"));
        }
        v
    }

    fn describe(
        _: &Args,
        _: &[Arc<Schema>],
        _: &Requirements,
        _: &PlanCtx,
    ) -> Result<Described, PlanError> {
        Ok(Described::rows(PKG.clone()).build())
    }

    fn run(a: &Args, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        let env = |k: &str| ctx.env(k).map(OsStr::to_os_string);
        let set = crate::settings();
        let mut w = Work {
            a,
            ctx,
            env: &env,
            set: &set,
            places: Place::all(&env, &set),
            io,
        };
        match a.what {
            Do::List if a.available => w.available(),
            Do::List => w.list(),
            Do::Install => w.install(),
            Do::Update => w.update(),
            Do::Remove => w.remove(),
            Do::Verify => w.verify(),
        }
        .map_err(RunError::Other)?;
        Ok(io.status())
    }

    fn text_formatter(_: &Args, s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        let at = |n: &str| s.field_id(n);
        Some(Box::new(Text([
            at("name")?,
            at("version")?,
            at("place")?,
            at("status")?,
            at("about")?,
            at("problem")?,
        ])))
    }
}

struct Text([gvnix_core::FieldId; 6]);

impl TextFormatter for Text {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let [name, version, place, status, about, problem] = self.0.map(|i| match r.get(i) {
            Value::Str(s) => s.to_string(),
            _ => String::new(),
        });
        let last = if problem.is_empty() { about } else { problem };
        let l = format!("{name:<16} {version:<10} {place:<6} {status:<9} {last}");
        writeln!(w, "{}", l.trim_end())
    }
}

/// One run of the command.
struct Work<'a, 'i> {
    a: &'a Args,
    ctx: &'a RunCtx,
    env: Env<'a>,
    set: &'a Settings,
    places: Vec<Place>,
    io: &'i mut StageIo,
}

/// What a row says besides the package itself.
struct Said<'a> {
    status: &'a str,
    problem: String,
    size: Option<u64>,
}

fn said(status: &str) -> Said<'_> {
    Said {
        status,
        problem: String::new(),
        size: None,
    }
}

impl Work<'_, '_> {
    /// The places that are asked for; both without `--system` and `--user`.
    fn shown(&self) -> Vec<Place> {
        self.places
            .iter()
            .filter(|p| self.a.whose.is_none_or(|w| w == p.whose))
            .cloned()
            .collect()
    }

    /// The place that is changed: root's for all, everyone's own otherwise.
    fn target(&self) -> Result<Place, String> {
        let whose = self.a.whose.unwrap_or(match gvnix_sys::euid() {
            Some(0) => Whose::System,
            _ => Whose::User,
        });
        Place::of(whose, self.env, self.set).ok_or_else(|| {
            match whose {
                Whose::System => "this system has no place for the packages of all users",
                Whose::User => "no home folder for your packages (set GVNIX_HOME or HOME)",
            }
            .to_string()
        })
    }

    fn fail(&mut self, m: String) {
        self.io.set_failed(1);
        let _ = self.io.err_record(ErrRecord::new("pkg", m));
    }

    fn row(&mut self, f: &Found, s: Option<&Signed>, r: Option<&Row>, t: Said<'_>) {
        let p = s.map(|s| &s.package);
        let text = |v: Option<&str>| v.map_or(Value::Null, Value::from);
        let _ = self.io.out().emit_values(vec![
            f.name.as_str().into(),
            f.version.as_str().into(),
            f.whose.word().into(),
            t.status.into(),
            f.current().into(),
            text(p.map(|p| p.kind.word())),
            text(p.map(|p| p.about.as_str())),
            text(p.map(|p| p.license.as_str())),
            p.map_or(Value::Null, |p| {
                Value::List(p.needs.iter().map(|n| n.as_str().into()).collect())
            }),
            s.map_or(Value::Null, |s| (s.sums.0.len() as u64 + 2).into()),
            t.size.map_or(Value::Null, Value::from),
            text(s.map(|s| s.key.as_str())),
            text(r.map(|r| r.source.as_str()).filter(|s| !s.is_empty())),
            r.filter(|r| r.installed != 0)
                .map_or(Value::Null, |r| Value::Time(r.installed)),
            f.dir.as_os_str().into(),
            text(Some(t.problem.as_str()).filter(|p| !p.is_empty())),
        ]);
    }

    fn named(&self, f: &Found) -> bool {
        self.a.names.is_empty() || self.a.names.iter().any(|n| *n == *f.name)
    }

    /// Names that no package shown has.
    fn missing(&mut self, seen: &[String]) {
        for n in &self.a.names {
            let n = n.to_string_lossy(); // lint: allow(lossy) checked: a plain name
            if !seen.iter().any(|s| *s == n) {
                self.fail(format!("{n}: not installed"));
            }
        }
    }

    fn list(&mut self) -> Result<(), String> {
        let mut seen = Vec::new();
        for p in self.shown() {
            let rows = Db::read(&p.db());
            let keys = p.keys(self.env);
            for f in p.found() {
                if !self.named(&f) {
                    continue;
                }
                seen.push(f.name.clone());
                let r = rows
                    .iter()
                    .find(|r| r.name == f.name && r.version == f.version);
                let status = if f.current() { "installed" } else { "old" };
                match keys.clone().and_then(|k| p.open(&f, &k)) {
                    Ok(s) => {
                        let mut t = said(status);
                        t.size = bytes(&f.dir);
                        if !f.current() {
                            t.problem = format!("run: gvnix pkg update {}", f.name);
                        }
                        self.row(&f, Some(&s), r, t);
                    }
                    Err(m) => self.row(&f, None, r, bad(m)),
                }
            }
        }
        self.missing(&seen);
        Ok(())
    }

    fn verify(&mut self) -> Result<(), String> {
        let mut seen = Vec::new();
        for p in self.shown() {
            let rows = Db::read(&p.db());
            let keys = p.keys(self.env);
            for f in p.found() {
                if !self.named(&f) {
                    continue;
                }
                seen.push(f.name.clone());
                let r = rows
                    .iter()
                    .find(|r| r.name == f.name && r.version == f.version);
                let checked = keys.clone().and_then(|k| {
                    let s = p.open(&f, &k)?;
                    let n = s.check_files(&f.dir)?;
                    if let Some(m) = self.lacks(&p, &s) {
                        return Err(format!("it needs the package {m}"));
                    }
                    Ok((s, n))
                });
                match checked {
                    Ok((s, n)) => {
                        let mut t = said("ok");
                        t.size = Some(n);
                        self.row(&f, Some(&s), r, t);
                    }
                    Err(m) => {
                        self.fail(format!("{}: {m}", f.name));
                        self.row(&f, None, r, bad(m));
                    }
                }
            }
        }
        self.missing(&seen);
        if self.a.rebuild {
            let p = self.target()?;
            let keys = p.keys(self.env)?;
            let good: Vec<(Found, Signed)> = p
                .found()
                .into_iter()
                .filter_map(|f| {
                    let s = p.open(&f, &keys).ok()?;
                    s.check_files(&f.dir).ok()?;
                    Some((f, s))
                })
                .collect();
            // a record that cannot be read any more: a new one
            if let Err(m) = Db::open(&p.db())
                && p.db().exists()
            {
                self.ctx
                    .fs()
                    .remove_file(&p.db())
                    .map_err(|e| format!("{m}: {}", gvnix_sys::error_text(&e)))?;
            }
            Store::open(self.ctx, &p, keys)?.rebuild(&good)?;
        }
        Ok(())
    }

    /// A package that `s`, in the place `p`, needs and that is not there. The system's packages
    /// use only the system's.
    fn lacks(&self, p: &Place, s: &Signed) -> Option<String> {
        s.package.needs.iter().find(|n| !self.there(p, n)).cloned()
    }

    /// Whether the package `name` of this release is there for a package in `p`.
    fn there(&self, p: &Place, name: &str) -> bool {
        self.places
            .iter()
            .filter(|q| p.whose == Whose::User || q.whose == Whose::System)
            .any(|q| {
                let f = Found {
                    whose: q.whose,
                    name: name.to_string(),
                    version: VERSION.to_string(),
                    dir: q.package_dir(VERSION, name),
                };
                q.keys(self.env).and_then(|k| q.open(&f, &k)).is_ok()
            })
    }

    fn source(&self) -> Result<Source, String> {
        let s = self
            .a
            .from
            .as_deref()
            .or(self.set.from.as_deref())
            .unwrap_or(RELEASES);
        Source::parse(s)
    }

    fn release(&self, src: &Source, p: &Place) -> Result<List, String> {
        let keys = p.keys(self.env)?;
        if keys.is_empty() {
            return Err(format!(
                "no key is trusted here, so no release can be checked: put the key file into {}",
                match p.whose {
                    Whose::System => "/etc/gvnix/keys".to_string(),
                    Whose::User => p.root.join("keys").display().to_string(),
                }
            ));
        }
        let name = list_name(VERSION);
        let l = Limits::DEFAULT;
        let text = src.text(self.ctx, &name, l.list)?;
        let sig = src.text(self.ctx, &format!("{name}.sig"), l.text)?;
        let sig = String::from_utf8(sig).map_err(|_| format!("{name}.sig: not text"))?;
        let list =
            List::open(&text, &sig, &keys).map_err(|m| format!("{}: {m}", src.shown(&name)))?;
        crate::known::keep(self.ctx, p, &text, &sig);
        Ok(list)
    }

    /// What the release has for this system.
    fn available(&mut self) -> Result<(), String> {
        let p = self.target()?;
        let src = self.source()?;
        let list = self.release(&src, &p)?;
        let mut seen = Vec::new();
        for e in list.here() {
            if !self.a.names.is_empty() && !self.a.names.iter().any(|n| *n == *e.name) {
                continue;
            }
            seen.push(e.name.clone());
            let at = self.shown().into_iter().find_map(|q| {
                let f = q.found();
                f.into_iter().find(|f| f.name == e.name && f.current())
            });
            let text = |s: &str| match s {
                "" => Value::Null,
                s => Value::from(s),
            };
            let file = crate::format::file_name(&e.name, VERSION, &e.platform);
            let _ = self.io.out().emit_values(vec![
                e.name.as_str().into(),
                VERSION.into(),
                at.as_ref().map_or(Value::Null, |f| f.whose.word().into()),
                if at.is_some() {
                    "installed"
                } else {
                    "available"
                }
                .into(),
                true.into(),
                e.kind.word().into(),
                text(&e.about),
                text(&e.license),
                Value::List(e.needs.iter().map(|n| n.as_str().into()).collect()),
                Value::Null,
                e.size.into(),
                Value::Null,
                src.shown(&file).as_str().into(),
                Value::Null,
                at.map_or(Value::Null, |f| f.dir.as_os_str().into()),
                Value::Null,
            ]);
        }
        for n in &self.a.names {
            let n = n.to_string_lossy(); // lint: allow(lossy) checked: a plain name
            if !seen.iter().any(|s| *s == n) {
                self.fail(format!("{n}: no such package in gvnix {VERSION}"));
            }
        }
        Ok(())
    }

    /// Why a package of this name cannot be in `p`.
    fn refused(&self, p: &Place, name: &str) -> Result<(), String> {
        if is_taken(name) {
            return Err(format!(
                "{name} is a command of gvnix itself: no package can take its name"
            ));
        }
        if p.whose == Whose::User
            && let Some(sys) = self.places.iter().find(|q| q.whose == Whose::System)
            && std::fs::symlink_metadata(sys.package_dir(VERSION, name)).is_ok()
        {
            return Err(format!("{name} is installed for all users already"));
        }
        Ok(())
    }

    fn install(&mut self) -> Result<(), String> {
        let p = self.target()?;
        let (files, names): (Vec<&OsString>, Vec<&OsString>) =
            self.a.names.iter().partition(|n| is_file(n));
        let names: Vec<String> = names
            .into_iter()
            .filter_map(|n| n.to_str().map(str::to_string))
            .collect();
        for n in &names {
            self.refused(&p, n)?;
        }
        let mut store = None;
        if !names.is_empty() {
            let src = self.source()?;
            let list = self.release(&src, &p)?;
            let all: Vec<Entry> = list
                .with_needs(&names)?
                .into_iter()
                .filter(|e| names.contains(&e.name) || !self.there(&p, &e.name))
                .cloned()
                .collect();
            let s = store.insert(Store::open(self.ctx, &p, p.keys(self.env)?)?);
            self.put_all(s, &src, &all, "installed")?;
        }
        for f in files {
            let s = match &mut store {
                Some(s) => s,
                None => store.insert(Store::open(self.ctx, &p, p.keys(self.env)?)?),
            };
            self.put(s, From::File(Path::new(f)), "installed")?;
        }
        Ok(())
    }

    /// The packages in order; the first that fails is the end, as the next may need it.
    fn put_all(
        &mut self,
        s: &mut Store<'_>,
        src: &Source,
        all: &[Entry],
        word: &str,
    ) -> Result<(), String> {
        for e in all {
            self.refused(s.place, &e.name)?;
            if self.ctx.cancelled() {
                return Err("stopped".into());
            }
            self.put(s, From::Release(src, e), word)?;
        }
        Ok(())
    }

    fn put(&mut self, s: &mut Store<'_>, from: From<'_>, word: &str) -> Result<(), String> {
        let place = s.place;
        let put = s.install(from, &|g: &Signed| {
            self.refused(place, &g.package.name)?;
            match self.lacks(place, g) {
                Some(n) => Err(format!("it needs the package {n}: install that first")),
                None => Ok(()),
            }
        })?;
        let name = &put.signed.package.name;
        let f = Found {
            whose: place.whose,
            name: name.clone(),
            version: VERSION.to_string(),
            dir: place.package_dir(VERSION, name),
        };
        let rows = Db::read(&place.db());
        let mut t = said(if put.new { word } else { "current" });
        t.size = Some(put.size);
        let r = rows.iter().find(|r| r.name == f.name);
        self.row(&f, Some(&put.signed), r, t);
        Ok(())
    }

    fn update(&mut self) -> Result<(), String> {
        let p = self.target()?;
        let found = p.found();
        let names: std::collections::BTreeSet<String> = found
            .iter()
            .filter(|f| self.named(f))
            .map(|f| f.name.clone())
            .collect();
        self.missing(&names.iter().cloned().collect::<Vec<_>>());
        let keys = p.keys(self.env)?;
        // whole and of this release: nothing newer can be there
        let (good, rest): (Vec<String>, Vec<String>) = names.into_iter().partition(|n| {
            found.iter().any(|f| {
                f.name == *n
                    && f.current()
                    && p.open(f, &keys)
                        .is_ok_and(|s| s.check_files(&f.dir).is_ok())
            })
        });
        let rows = Db::read(&p.db());
        for n in &good {
            if let Some(f) = found.iter().find(|f| f.name == *n && f.current()) {
                let s = p.open(f, &keys).ok();
                let mut t = said("current");
                t.size = bytes(&f.dir);
                self.row(f, s.as_ref(), rows.iter().find(|r| r.name == *n), t);
            }
        }
        if rest.is_empty() {
            return Ok(());
        }
        let src = self.source()?;
        let list = self.release(&src, &p)?;
        let mut s = Store::open(self.ctx, &p, keys)?;
        for n in rest {
            // one that this release does not have must not keep the others from it
            let r = list.with_needs(std::slice::from_ref(&n)).and_then(|all| {
                let all: Vec<Entry> = all
                    .into_iter()
                    .filter(|e| !self.there(&p, &e.name))
                    .cloned()
                    .collect();
                self.put_all(&mut s, &src, &all, "updated")
            });
            if let Err(m) = r {
                self.fail(m);
            }
        }
        Ok(())
    }

    fn remove(&mut self) -> Result<(), String> {
        let p = self.target()?;
        let found = p.found();
        let keys = p.keys(self.env)?;
        let names: Vec<String> = self
            .a
            .names
            .iter()
            .filter_map(|n| n.to_str().map(str::to_string))
            .collect();
        let signed: Vec<(Found, Option<Signed>)> = found
            .into_iter()
            .map(|f| {
                let s = p.open(&f, &keys).ok();
                (f, s)
            })
            .collect();
        for n in &names {
            let needed = signed.iter().find(|(f, s)| {
                f.current()
                    && !names.contains(&f.name)
                    && s.as_ref().is_some_and(|s| s.package.needs.contains(n))
            });
            if let Some((f, _)) = needed {
                return Err(format!("{n}: {} needs it", f.name));
            }
        }
        let here: Vec<String> = signed.iter().map(|(f, _)| f.name.clone()).collect();
        self.missing(&here);
        let mut store: Option<Store<'_>> = None;
        for n in names.iter().filter(|n| here.contains(n)) {
            let s = match &mut store {
                Some(s) => s,
                None => store.insert(Store::open(self.ctx, &p, keys.clone())?),
            };
            for f in s.remove(n)? {
                let g = signed.iter().find(|(x, _)| x.dir == f.dir);
                let g = g.and_then(|(_, s)| s.as_ref()).cloned();
                self.row(&f, g.as_ref(), None, said("removed"));
            }
        }
        Ok(())
    }
}

fn bad(m: String) -> Said<'static> {
    Said {
        status: "bad",
        problem: m,
        size: None,
    }
}

/// The bytes of the files in a package's folder.
fn bytes(dir: &Path) -> Option<u64> {
    let mut n = 0;
    crate::format::walk(dir, "", 0, &mut |_, p: &Path| {
        n += std::fs::symlink_metadata(p).map_or(0, |m| m.len());
        Ok(())
    })
    .ok()?;
    Some(n)
}

/// For completion: the names that are installed.
pub fn installed(env: Env<'_>) -> Vec<String> {
    let set = crate::settings();
    let mut v: Vec<String> = Place::all(env, &set)
        .iter()
        .flat_map(Place::found)
        .map(|f| f.name)
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Where the program of a package may look for the data of those that it needs.
pub(crate) fn needed_dirs(
    env: Env<'_>,
    whose: Whose,
    needs: &[String],
) -> Result<Vec<PathBuf>, String> {
    let set = crate::settings();
    let places = Place::all(env, &set);
    needs
        .iter()
        .map(|n| {
            places
                .iter()
                .filter(|q| whose == Whose::User || q.whose == Whose::System)
                .find_map(|q| {
                    let f = Found {
                        whose: q.whose,
                        name: n.clone(),
                        version: VERSION.to_string(),
                        dir: q.package_dir(VERSION, n),
                    };
                    let s = q.open(&f, &q.keys(env).ok()?).ok()?;
                    Some((f.dir, s))
                })
                .ok_or_else(|| format!("it needs the package {n}: gvnix pkg install {n}"))
                .and_then(|(d, s)| {
                    s.check_files(&d)
                        .map(|_| d)
                        .map_err(|m| format!("{n}: {m}"))
                })
        })
        .collect()
}
