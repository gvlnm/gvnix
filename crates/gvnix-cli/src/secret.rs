//! `gvnix secret` (02 §10): the stored secrets by name and field name, the master key, and
//! values set encrypted. A value is never printed.

use gvnix_secrets::{FileProvider, SecretRef};
use std::ffi::OsString;
use std::io::{IsTerminal as _, Read as _};
use std::process::ExitCode;

const USAGE: &str = "\
Usage: gvnix secret list                               the secrets there are
       gvnix secret check NAME [--profile P]           can it be read; its fields, never values
       gvnix secret init [--pin] [--force]             make a master key, sealed by the TPM
       gvnix secret set NAME FIELD [--profile P]       store a value encrypted: asked for on the
                                                       terminal, or read from standard input";

/// The words after `gvnix secret`, taken apart.
enum Cmd {
    List,
    Check(SecretRef),
    Init { pin: bool, force: bool },
    Set(SecretRef, String),
}

fn parse(args: &[OsString]) -> Result<Cmd, String> {
    let (mut words, mut profile) = (Vec::new(), None);
    let (mut pin, mut force) = (false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let a = a.to_str().ok_or("a name must be UTF-8 text")?;
        match a {
            "--profile" => {
                let p = it.next().and_then(|p| p.to_str());
                profile = Some(p.ok_or("--profile needs a name")?);
            }
            "--pin" => pin = true,
            "--force" => force = true,
            _ if a.starts_with('-') => return Err(format!("unknown option '{a}'")),
            _ => match a.strip_prefix("--profile=") {
                Some(p) => profile = Some(p),
                None => words.push(a),
            },
        }
    }
    let init = words.first() == Some(&"init");
    if (pin || force) && !init {
        return Err("--pin and --force belong to init".into());
    }
    if profile.is_some() && (init || words.first() == Some(&"list")) {
        return Err("--profile belongs to check and set".into());
    }
    match words.as_slice() {
        ["list"] => Ok(Cmd::List),
        ["check", name] => Ok(Cmd::Check(SecretRef::parse(name, profile)?)),
        ["init"] => Ok(Cmd::Init { pin, force }),
        ["set", name, field] => {
            gvnix_secrets::check_field(field)?;
            Ok(Cmd::Set(
                SecretRef::parse(name, profile)?,
                field.to_string(),
            ))
        }
        ["set", _, _, ..] => Err(
            "the value is not an argument (others could see it): it is asked for, or read from \
             standard input"
                .into(),
        ),
        [] => Err("what to do?".into()),
        _ => Err(format!("'{}' is not understood", words.join(" "))),
    }
}

pub fn main(args: &[OsString]) -> ExitCode {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let cmd = match parse(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("gvnix secret: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&cmd) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("gvnix secret: {e}");
            }
            ExitCode::from(1)
        }
    }
}

fn run(cmd: &Cmd) -> Result<(), String> {
    let sess = crate::session();
    let home = gvnix_sys::gvnix_home(&|k| sess.env.get(&OsString::from(k)).cloned())
        .ok_or("no home directory (set GVNIX_HOME or HOME)")?;
    let files = FileProvider::new(home.join("creds"));
    match cmd {
        Cmd::List => {
            let mut failed = false;
            // the names so far, as the environment has them: the first place of a name wins
            let mut seen: Vec<(Option<String>, String)> = Vec::new();
            let mut show = |from: &str, r: &SecretRef, encrypted: bool| {
                let key = (
                    r.profile.as_deref().map(gvnix_secrets::env_word),
                    gvnix_secrets::env_word(&r.name),
                );
                let hidden = seen.contains(&key);
                let notes: Vec<&str> = [(encrypted, "encrypted"), (hidden, "not used")]
                    .iter()
                    .filter_map(|(yes, t)| yes.then_some(*t))
                    .collect();
                let tab = if notes.is_empty() { "" } else { "\t" };
                println!("{from}\t{}{tab}{}", r.resource(), notes.join(", "));
                if !hidden {
                    seen.push(key);
                }
            };
            for p in gvnix_secrets::default_chain(&home) {
                match p.list() {
                    Ok(v) => {
                        for r in v {
                            // a file that cannot be read is listed; `check` says why
                            let encrypted =
                                p.scheme() == "file" && files.encrypted_here(&r).unwrap_or(false);
                            show(p.scheme(), &r, encrypted);
                        }
                    }
                    Err(e) => {
                        eprintln!("gvnix secret: {}: {e}", p.scheme());
                        failed = true;
                    }
                }
            }
            match vault(&home) {
                Ok(v) => {
                    for n in v.iter().flat_map(|v| v.names()) {
                        // `prod-db.staging` is `prod-db` under the profile `staging`
                        let (name, profile) = match n.split_once('.') {
                            Some((a, b)) => (a, Some(b.to_string())),
                            None => (n, None),
                        };
                        let name = name.to_string();
                        show("vault", &SecretRef { profile, name }, false);
                    }
                }
                Err(e) => {
                    eprintln!("gvnix secret: {e}");
                    failed = true;
                }
            }
            if failed { Err(String::new()) } else { Ok(()) }
        }
        Cmd::Check(r) => {
            let (s, from) = gvnix_runner::read_secret(&sess, r)?
                .ok_or_else(|| format!("{}: not found", r.resource()))?;
            let encrypted = match from {
                "file" => files.encrypted(r)?,
                _ => Vec::new(),
            };
            let fields: Vec<String> = s
                .fields
                .keys()
                .map(|f| match (s.origin(f), encrypted.contains(f)) {
                    (Some(o), _) => format!("{f} ({o})"),
                    (None, true) => format!("{f} (encrypted)"),
                    (None, false) => f.clone(),
                })
                .collect();
            println!(
                "{}: fields {} ({})",
                r.resource(),
                fields.join(", "),
                gvnix_applet_api::cred::place_text(from)
            );
            Ok(())
        }
        Cmd::Init { pin, force } => {
            gvnix_runner::authorize_secret_write(&sess, "secret.init", "master key")?;
            // before a PIN is asked for
            if !force && files.has_master()?.is_some() {
                return Err(files.second());
            }
            let pin = if *pin { Some(new_pin()?) } else { None };
            let p = files.init(pin.as_deref(), *force)?;
            println!(
                "{}: a new master key, sealed by this computer's TPM{}",
                p.display(),
                if pin.is_some() { ", with your PIN" } else { "" }
            );
            println!(
                "Values that `gvnix secret set` encrypts can be read on this computer only. Keep \
                 their originals: if the TPM is cleared or the board replaced, they are lost."
            );
            Ok(())
        }
        Cmd::Set(r, field) => {
            gvnix_runner::authorize_secret_write(&sess, "secret.write", &r.resource())?;
            if files.has_master()?.is_none() {
                return Err("there is no master key yet: gvnix secret init".into());
            }
            let value = value(&format!("{} {field}: ", r.resource()))?;
            let p = files.set(r, field, &value)?;
            println!("{}: {field} is stored encrypted", p.display());
            Ok(())
        }
    }
}

/// `vault.yml`, if there is one.
pub fn vault(home: &std::path::Path) -> Result<Option<gvnix_vault::Config>, String> {
    let env = |k: &str| std::env::var_os(k);
    let user = gvnix_sys::user_home(&env).map(std::path::PathBuf::from);
    gvnix_vault::Config::load(home, user.as_deref())
}

fn new_pin() -> Result<String, String> {
    let ask = |t: &str| {
        gvnix_sys::ask_unseen(t)
            .map_err(|e| gvnix_sys::error_text(&e))?
            .ok_or_else(|| "a PIN is typed on a terminal, and there is none".to_string())
    };
    let pin = ask("New PIN for your master key (it is not shown): ")?;
    if pin.chars().count() < 4 {
        return Err("a PIN has at least 4 characters".into());
    }
    if ask("The same PIN again: ")? != pin {
        return Err("the two PINs differ; nothing was changed".into());
    }
    Ok(pin)
}

fn value(prompt: &str) -> Result<String, String> {
    let v = if std::io::stdin().is_terminal() {
        gvnix_sys::ask_unseen(prompt)
            .map_err(|e| gvnix_sys::error_text(&e))?
            .ok_or("there is no terminal to ask on")?
    } else {
        let mut b = Vec::new();
        std::io::stdin()
            .take(1024 * 1024 + 1)
            .read_to_end(&mut b)
            .map_err(|e| gvnix_sys::error_text(&e))?;
        if b.len() > 1024 * 1024 {
            return Err("the value is longer than 1 MiB".into());
        }
        let mut t = String::from_utf8(b).map_err(|_| "the value is not UTF-8 text")?;
        // the line's end that echo and files add
        if t.ends_with('\n') {
            t.pop();
            if t.ends_with('\r') {
                t.pop();
            }
        }
        t
    };
    if v.is_empty() {
        return Err("the value is empty; nothing was changed".into());
    }
    Ok(v)
}
