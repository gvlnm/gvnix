//! `gvnix ports list | show | check | test | new` (C4.10, 02 §7.1): port profiles from the
//! command line. Secret values are shown as `***`; `new` writes a 0600 template and never
//! overwrites.

use gvnix_ports::PortTarget;
use gvnix_runner::Session;
use gvnix_runner::profile;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

const USAGE: &str = "usage: gvnix ports list\n\
     \x20      gvnix ports show SCHEME/NAME [--profile P]\n\
     \x20      gvnix ports check\n\
     \x20      gvnix ports test SCHEME/NAME [--profile P]\n\
     \x20      gvnix ports chats telegram/NAME|CRED   (the chats that wrote to your bot)\n\
     \x20      gvnix ports new SCHEME/NAME [--here]";

pub fn dirs(sess: &Session) -> Vec<PathBuf> {
    gvnix_runner::config::search_path(&sess.cwd, &|k| sess.env.get(&OsString::from(k)).cloned())
}

fn env_profile(sess: &Session) -> Option<String> {
    sess.env
        .get(&OsString::from("GVNIX_PROFILE"))
        .and_then(|v| v.to_str())
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn target(t: &PortTarget) -> String {
    match t {
        PortTarget::File(p) => format!("file:{}", p.display()),
        PortTarget::Fd(n) => format!("fd:{n}"),
        PortTarget::Null => "null:".into(),
        PortTarget::Stdout => "stdout:".into(),
        PortTarget::Stderr => "stderr:".into(),
        PortTarget::S3(t) => t.uri(),
        PortTarget::Mqtt(t) => t.uri(),
        PortTarget::Nats(t) => t.uri(),
        PortTarget::Telegram(t) => t.uri(),
        PortTarget::Http(t) => t.uri(),
    }
}

pub fn main(sess: &Session, args: &[OsString]) -> u8 {
    let args: Vec<String> = match args
        .iter()
        .map(|a| a.to_str().map(str::to_string))
        .collect()
    {
        Some(v) => v,
        None => {
            eprintln!("gvnix ports: arguments must be valid UTF-8");
            return 2;
        }
    };
    let mut rest: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut prof = env_profile(sess);
    let mut here = false;
    let mut i = 0;
    while i < rest.len() {
        match rest[i] {
            "--profile" if i + 1 < rest.len() => {
                prof = Some(rest[i + 1].to_string());
                rest.drain(i..i + 2);
            }
            s if s.starts_with("--profile=") => {
                prof = Some(s["--profile=".len()..].to_string());
                rest.remove(i);
            }
            "--here" => {
                here = true;
                rest.remove(i);
            }
            _ => i += 1,
        }
    }
    let mut out = std::io::stdout().lock();
    let dirs = dirs(sess);
    match rest.as_slice() {
        ["list"] => {
            let l = profile::list(&dirs);
            if l.is_empty() {
                let _ = writeln!(
                    out,
                    "no port profiles (looked in ports/ under {})",
                    show_dirs(&dirs)
                );
            }
            for p in l {
                let mut line = format!("{:<24} {}", p.name, p.file.display());
                if !p.overlays.is_empty() {
                    line.push_str(&format!("  (overlays: {})", p.overlays.join(", ")));
                }
                if p.shadowed {
                    line.push_str("  (shadowed by an earlier directory)");
                }
                let _ = writeln!(out, "{line}");
            }
            0
        }
        ["show", name] => match (
            profile::resolve(&format!("@{name}"), prof.as_deref(), &dirs),
            profile::masked(name, prof.as_deref(), &dirs),
        ) {
            (Ok(r), Ok(yaml)) => {
                for f in &r.files {
                    let _ = writeln!(out, "# {}", f.display());
                }
                let _ = write!(out, "{yaml}");
                let mut uri = target(&r.spec.target);
                let mut q = Vec::new();
                if let Some(f) = &r.spec.format {
                    q.push(format!("format={f}"));
                }
                if r.spec.append {
                    q.push("append=true".into());
                }
                match &r.spec.on_error {
                    gvnix_ports::OnError::Fail => {}
                    gvnix_ports::OnError::Drop => q.push("on_error=drop".into()),
                    gvnix_ports::OnError::Skip => q.push("on_error=skip".into()),
                    gvnix_ports::OnError::Port(y) => q.push(format!("on_error=port:{y}")),
                }
                if !q.is_empty() {
                    uri.push('?');
                    uri.push_str(&q.join("&"));
                }
                let _ = writeln!(out, "# resolves to: {uri}");
                0
            }
            (Err(e), _) | (_, Err(e)) => {
                eprintln!("gvnix ports: {e}");
                1
            }
        },
        ["check"] => {
            let mut bad = 0;
            let l = profile::list(&dirs);
            for p in l.iter().filter(|p| !p.shadowed) {
                let mut combos = vec![None];
                combos.extend(p.overlays.iter().map(|o| Some(o.as_str())));
                for c in combos {
                    let label = match c {
                        Some(o) => format!("{} --profile {o}", p.name),
                        None => p.name.clone(),
                    };
                    let r = profile::resolve(&format!("@{}", p.name), c, &dirs);
                    match r.and_then(|r| schemas(sess, &r.spec)) {
                        Ok(_) => {
                            let _ = writeln!(out, "ok   {label}");
                        }
                        Err(e) => {
                            bad += 1;
                            let _ = writeln!(out, "FAIL {label}: {e}");
                        }
                    }
                }
            }
            let _ = writeln!(
                out,
                "{} profile(s), {bad} problem(s)",
                l.iter().filter(|p| !p.shadowed).count()
            );
            u8::from(bad > 0)
        }
        ["test", name] => match profile::resolve(&format!("@{name}"), prof.as_deref(), &dirs)
            .and_then(|r| schemas(sess, &r.spec).map(|()| r))
        {
            Ok(r) => match try_port(sess, &r.spec.target, prof.as_deref()) {
                Ok(m) => {
                    let _ = writeln!(out, "ok: {} {m}", target(&r.spec.target));
                    0
                }
                Err(m) => {
                    eprintln!("gvnix ports: {name}: {} {m}", target(&r.spec.target));
                    1
                }
            },
            Err(e) => {
                eprintln!("gvnix ports: {e}");
                1
            }
        },
        ["chats", name] => chats(sess, name, prof.as_deref(), &dirs, &mut out),
        ["new", name] => new(sess, &dirs, name, here, &mut out),
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}

fn show_dirs(dirs: &[PathBuf]) -> String {
    dirs.iter()
        .map(|d| d.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Reads the schema files that a port names.
fn schemas(sess: &Session, spec: &gvnix_ports::PortSpec) -> Result<(), String> {
    let env = |k: &str| sess.env.get(&OsString::from(k)).cloned();
    for s in spec.schemas.iter().filter(|s| !s.schema.is_empty()) {
        gvnix_runner::schema_file::load(&s.schema, &sess.cwd, &env)?;
    }
    Ok(())
}

/// Opens and closes the port without writing to it: an existing file is opened for appending
/// (nothing truncated); a new one is not created, its directory must exist.
fn try_port(sess: &Session, t: &PortTarget, prof: Option<&str>) -> Result<String, String> {
    match t {
        PortTarget::File(p) => {
            let abs = gvnix_sys::absolutize(&sess.cwd, p);
            if abs.exists() {
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(&abs)
                    .map(|_| "(exists, opens for writing; nothing written)".to_string())
                    .map_err(|e| {
                        format!(
                            "cannot be opened for writing: {}",
                            gvnix_sys::error_text(&e)
                        )
                    })
            } else {
                match abs.parent() {
                    Some(d) if d.is_dir() => Ok(format!(
                        "(will be created in {}; nothing created now)",
                        d.display()
                    )),
                    Some(d) => Err(format!("directory {} does not exist", d.display())),
                    None => Err("has no directory".into()),
                }
            }
        }
        PortTarget::Fd(n) => gvnix_sys::inherited_fd(*n)
            .map(|_| "(open in this process)".to_string())
            .map_err(|e| format!("is not open: {}", gvnix_sys::error_text(&e))),
        PortTarget::Null | PortTarget::Stdout | PortTarget::Stderr => Ok(String::new()),
        // the preview (02 §7.1) checks an S3 object when a stage opens it
        PortTarget::S3(_) => Ok("(not reached: gvnix ports test does not contact S3 yet)".into()),
        PortTarget::Http(_) => Ok("(not reached: gvnix ports test does not contact it yet)".into()),
        PortTarget::Mqtt(_) => {
            Ok("(not reached: gvnix ports test does not contact MQTT brokers yet)".into())
        }
        PortTarget::Nats(_) => {
            Ok("(not reached: gvnix ports test does not contact NATS servers yet)".into())
        }
        PortTarget::Telegram(t) => gvnix_runner::telegram_ask(sess, t, prof, false)
            .map(|(bot, _)| format!("(the bot is {bot}; nothing sent)")),
    }
}

/// The chats that wrote to a bot, and their numbers: for `chats:` of a profile. Before there is
/// a profile, the bot is named by its credential.
fn chats(
    sess: &Session,
    name: &str,
    prof: Option<&str>,
    dirs: &[PathBuf],
    out: &mut dyn Write,
) -> u8 {
    let target = if name.contains('/') {
        // a new profile has no chats yet: any stands in
        let r = profile::resolve(&format!("@{name}"), prof, dirs)
            .or_else(|_| profile::resolve(&format!("@{name}?chat=1"), prof, dirs));
        match r.map(|r| r.spec.target) {
            Ok(PortTarget::Telegram(t)) => Ok(*t),
            Ok(_) => Err(format!("{name}: only telegram ports have chats")),
            Err(e) => Err(e),
        }
    } else {
        Ok(gvnix_ports::TelegramTarget {
            cred: Some(name.strip_prefix("@cred:").unwrap_or(name).to_string()),
            ..Default::default()
        })
    };
    match target.and_then(|t| gvnix_runner::telegram_ask(sess, &t, prof, true)) {
        Ok((bot, list)) => {
            for c in &list {
                let _ = writeln!(out, "{}\t{}\t{}", c.id, c.kind, c.name);
            }
            if list.is_empty() {
                eprintln!(
                    "gvnix ports: nobody wrote to {bot} in the last 24 hours: write to it, or \
                     add it to a group and write /start@{} there",
                    bot.trim_start_matches('@')
                );
            }
            0
        }
        Err(e) => {
            eprintln!("gvnix ports: {e}");
            1
        }
    }
}

fn new(sess: &Session, dirs: &[PathBuf], name: &str, here: bool, out: &mut dyn Write) -> u8 {
    let Some((scheme, n)) = name.split_once('/') else {
        eprintln!("gvnix ports: new: SCHEME/NAME, e.g. file/daily-logs");
        return 2;
    };
    let Some(text) = profile::template(scheme) else {
        eprintln!(
            "gvnix ports: new: scheme '{scheme}' has no profiles yet (schemes: {})",
            profile::schemes().join(", ")
        );
        return 2;
    };
    if n.is_empty()
        || n.starts_with('.')
        || n.contains('.')
        || !n
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
    {
        eprintln!("gvnix ports: new: '{n}': letters, digits, _ and - only");
        return 2;
    }
    // $GVNIX_HOME (the second search directory), or the project's with --here
    let base = if here {
        sess.cwd.join(".gvnix")
    } else {
        match dirs.get(1) {
            Some(d) => d.clone(),
            None => sess.cwd.join(".gvnix"),
        }
    };
    let dir = base.join("ports").join(scheme);
    let file = dir.join(format!("{n}.yml"));
    let made = if here {
        std::fs::create_dir_all(&dir)
    } else {
        gvnix_sys::create_private_dirs(&dir)
    };
    if let Err(e) = made {
        eprintln!(
            "gvnix ports: {}: {}",
            dir.display(),
            gvnix_sys::error_text(&e)
        );
        return 1;
    }
    match gvnix_sys::create_private(&file, text.as_bytes()) {
        Ok(()) => {
            let _ = writeln!(
                out,
                "wrote {} (mode 0600); use it as --port NAME=@{name}",
                file.display()
            );
            0
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            eprintln!("gvnix ports: {}: exists; not overwritten", file.display());
            1
        }
        Err(e) => {
            eprintln!(
                "gvnix ports: {}: {}",
                file.display(),
                gvnix_sys::error_text(&e)
            );
            1
        }
    }
}
