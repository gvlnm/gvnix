use gvnix_applet_api::prelude::*;

/// GNU 9.4's built-in database, exactly the bytes `dircolors -p` prints (the reference
/// container's `dircolors -p`, byte-checked 2026-12-07). GNU carries it as NUL-separated
/// lines of one blob (`dircolors.c:266-315`); `-p` prints each with `puts`, so the file's
/// newline-separated text is the same bytes.
pub const GNU_DB: &[u8] = include_bytes!("gnu_db.txt");

/// The `--help` text, verbatim from the reference container. `--version` is gvnix's own
/// text ([`crate::args::version_text`], 08 §2), never GNU's.
const GNU_HELP: &str = include_str!("gnu_help.txt");

pub fn run(
    a: &crate::args::DircolorsArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // GNU answers `--help`/`--version` inside its option loop and exits there, before any
    // other check (measured: `dircolors nope --help` is the help text, exit 0; the core
    // truncates the arguments at the option).
    if let Some(display) = a.display {
        match display {
            crate::args::Display::Help => {
                io.out().bytes(GNU_HELP.as_bytes());
            }
            crate::args::Display::Version => {
                io.out().bytes(crate::args::version_text().as_bytes());
            }
        }
        return Ok(io.status());
    }

    // `-p`: the database, verbatim; nothing else is read (`dircolors.c:491-499`).
    if a.print_database {
        io.out().bytes(GNU_DB);
        return Ok(io.status());
    }

    // `$TERM`/`$COLORTERM` as GNU sees them (`dircolors.c:281-288`): `TERM` unset or
    // empty is `none`; `COLORTERM` unset is empty, which matches no pattern.
    let term = match ctx.env("TERM") {
        Some(t) if !t.is_empty() => t.as_encoded_bytes().to_vec(),
        _ => b"none".to_vec(),
    };
    let colorterm = ctx
        .env("COLORTERM")
        .map(|t| t.as_encoded_bytes().to_vec())
        .unwrap_or_default();

    // The config stream: the built-in database with no operand, otherwise the first
    // operand (`dircolors.c:511-516`; more operands are already an argument error).
    // GNU prints its diagnostics *while* it parses (`dircolors.c:316-374`), so they go
    // straight out as records — a config of nothing but bad lines must not grow memory
    // (`bounded_memory`).
    let opened = if a.operands.is_empty() {
        None
    } else {
        let mut ops = io.open_operands(ctx, &a.operands);
        let opened = ops.next();
        drop(ops);
        Some(opened)
    };
    let outcome = match opened {
        None => {
            let mut on_error = |msg: String| {
                io.err_record(ErrRecord::new(crate::Dircolors::META.name, msg));
            };
            crate::parse::parse_config(&term, &colorterm, "<internal>", db_lines(), &mut on_error)
        }
        // `parse` already rejected every extra operand, so there is exactly one — and it
        // was matched above. Nothing to do here.
        Some(None) => return Ok(io.status()),
        Some(Some(Err(e))) => {
            // `dc_parse_file` (`dircolors.c:382-390`): `error (0, errno, "%s",
            // quotef (filename))` — the plain `<path>: <strerror>` of `soft_error`.
            io.soft_error(e.path(), e.io());
            return Ok(io.status());
        }
        Some(Some(Ok(mut op))) => {
            // The name goes to nothing but the diagnostics (`%s:%td: …`), which is
            // where 04 §7 lets a lossy conversion live.
            let name = op.name.to_string_lossy().into_owned(); // lint: allow(lossy) only in error messages
            // Lazily: the config can be any size, and the applied entries go into one
            // buffer, as GNU's `LS_COLORS` string does.
            let mut it = op.input.lines(b'\n');
            let lines = std::iter::from_fn(move || it.next_line().map(|r| r.map(|l| l.to_vec())));
            let mut on_error = |msg: String| {
                io.err_record(ErrRecord::new(crate::Dircolors::META.name, msg));
            };
            crate::parse::parse_config(&term, &colorterm, &name, lines, &mut on_error)
        }
    };

    // When any line was bad, GNU prints no `LS_COLORS` at all
    // (`dircolors.c:316-374,518-536`): the failures stop here with stdout empty, and the
    // diagnostics have already gone out as records.
    if !outcome.ok {
        return Ok(io.status());
    }

    // A successful run with no entries still prints the empty shell wrapper (measured:
    // `-b` with no matching `TERM` is `LS_COLORS='';` + the suffix; `--print-ls-colors`
    // prints nothing). The formatter does not do this itself — a failed run must print
    // nothing through it either, and it cannot tell the two apart (`crate::text`).
    if outcome.is_empty() {
        io.out().bytes(&crate::text::empty_run_bytes(
            crate::text::DircolorsText::fmt(a),
        ));
        return Ok(io.status());
    }

    // One row per entry of the resulting `LS_COLORS`, in the order GNU accumulates them
    // (spec card §4). The formatter adds the shell prefix, the escaping and the suffix.
    for i in 0..outcome.len() {
        let (key, value) = (outcome.key(i), outcome.value(i));
        io.out().emit_values(vec![
            crate::schema::value_of(outcome.line(i)),
            crate::schema::value_of(key),
            crate::schema::value_of(value),
        ]);
    }
    Ok(io.status())
}

/// The built-in database's lines: `\n`-delimited, as `getline` would hand them to
/// `parse_line` (the blob's NUL separators are its line ends, and `puts` prints them as
/// newlines under `-p`).
fn db_lines() -> impl Iterator<Item = std::io::Result<Vec<u8>>> {
    let mut rest = GNU_DB;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let (line, tail) = match rest.iter().position(|&b| b == b'\n') {
            Some(n) => (&rest[..=n], &rest[n + 1..]),
            None => (rest, &rest[0..0]),
        };
        rest = tail;
        Some(Ok(line.to_vec()))
    })
}
