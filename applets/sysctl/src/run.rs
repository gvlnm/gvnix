use gvnix_applet_api::prelude::*;
use std::io::ErrorKind;

/// The keys procps hides from the listings by default (deprecated since the 2.6 days;
/// only the `_ms` variants are listed). procps' `DEPRECATED[]` is compared with `strcmp`
/// against the **basename** of the directory entry — no prefix condition — so any file
/// named `base_reachable_time` or `retrans_time` anywhere under `/proc/sys` is hidden
/// from the walk and from directory listings, while the `_ms` variants print. Measured
/// in 4.0.4: `-a`, `-N -a -r base_reachable`, `-A` and `-X` list
/// `net.ipv{4,6}.neigh.*.base_reachable_time_ms`/`…retrans_time_ms` and never the two
/// deprecated names — round 1 matched the whole dot name against the walk's *slash*
/// paths, so nothing was filtered (G12 round 2 item 3); by name they print. `--deprecated`
/// (job 365, release sweep 12a) lists them: procps accepts the flag, and 0.1 implements
/// it as the listing without the hide (NOTES.md).
fn is_deprecated(rel: &str) -> bool {
    matches!(
        rel.rsplit('/').next(),
        Some("base_reachable_time") | Some("retrans_time")
    )
}

/// Walk the /proc/sys tree below `rel` recursively and return all variable names
/// (relative to /proc/sys, with path separators as '/').
fn walk_sys(ctx: &mut RunCtx, rel: &str, out: &mut Vec<String>) -> Result<(), std::io::Error> {
    let entries = ctx.proc_list(rel)?;

    for (name, is_dir) in entries {
        // OsString to String for path building; /proc/sys names are ASCII
        let name_str = String::from_utf8_lossy(name.as_encoded_bytes()).to_string(); // lint: allow(lossy) /proc/sys names are ASCII
        let child_rel = if rel.is_empty() {
            name_str.clone()
        } else {
            format!("{}/{}", rel, name_str)
        };

        if is_dir {
            walk_sys(ctx, &child_rel, out)?;
        } else {
            out.push(child_rel);
        }
    }

    Ok(())
}

/// The name procps prints for an operand (pitfall 1, generalised, measured in 4.0.4):
/// look at the **first** separator. If it is a `/`, every separator flips to the other
/// kind (`/`<->`.`); if it is a `.`, the name is printed unchanged. Measured:
/// `kernel.ostype` -> `kernel.ostype` (first `.`); `kernel/ostype` -> `kernel.ostype`
/// (first `/`, flipped); `fs.binfmt_misc.python3/12` -> `fs.binfmt_misc.python3/12`
/// (first `.`); `fs/binfmt_misc/python3.12` -> `fs.binfmt_misc/python3/12` (first `/`,
/// flipped); `kernel..ostype` -> `kernel..ostype` (first `.`); `vm/../kernel/ostype` ->
/// `vm.//.kernel.ostype` (first `/`, flipped). An operand with no separator is printed
/// as typed.
fn display_name(var: &str) -> String {
    let first_slash = var.find('/');
    let first_dot = var.find('.');
    let flip = match (first_dot, first_slash) {
        // a `/` that comes first (or is the only separator): flip every separator
        (Some(dot), Some(slash)) => slash < dot,
        (None, Some(_)) => true,
        _ => false,
    };
    if !flip {
        return var.to_string();
    }
    var.chars()
        .map(|c| match c {
            '/' => '.',
            '.' => '/',
            _ => c,
        })
        .collect()
}

/// The stat path of an operand (procps' `slashdot(path, '.', '/')`, measured in 4.0.4;
/// G12 round 2 item 4): when a `.` comes before the first `/`, every separator flips —
/// dots to slashes **and slashes to dots**; otherwise (first separator `/`, or no
/// separator) the path is stat'ed as written. `fs.binfmt_misc.python3.12` →
/// `/proc/sys/fs/binfmt_misc/python3/12`; `a.b/c` → `/proc/sys/a/b.c` (the flip turns
/// the slash into a dot too — round 1's "dots up to the first slash only" rule was
/// wrong); `kernel.random/uuid` → `/proc/sys/kernel/random.uuid`; `kernel.ostype/` →
/// `/proc/sys/kernel/ostype.`. A slash-first operand stats the path as written
/// (`fs/binfmt_misc/python3.12` prints its value — the path exists).
fn stat_path(var: &str) -> String {
    let flip = match (var.find('.'), var.find('/')) {
        (Some(dot), Some(slash)) => dot < slash,
        (Some(_), None) => true,
        (None, _) => false,
    };
    if !flip {
        return var.to_string();
    }
    var.chars()
        .map(|c| match c {
            '/' => '.',
            '.' => '/',
            _ => c,
        })
        .collect()
}

/// What one operand resolves to before the read: the stat path and the note procps
/// prints alongside.
struct Resolved {
    /// `/proc/sys/...` path (without the prefix) to stat.
    rel: String,
    /// `separators should not be repeated: <operand>` (never fails a key by itself).
    note: Option<String>,
}

/// Resolve one operand to its stat path (procps' rules, measured in 4.0.4; G12 round 1
/// item 4).
///
/// - Two identical separators in a row (`..` or `//`) print
///   `separators should not be repeated: <the whole operand>` on stderr and never fail a
///   key by itself: `kernel..ostype` still prints its value, exit 0.
/// - The stat path is the operand with every dot a slash when its first separator is
///   `.`, and the operand as written when it is `/` (or there is no separator).
/// - Whether the operand escapes `/proc/sys` is `refuses_escape`'s question, asked at
///   run time on the resolved path: procps answers `Path is not under /proc/sys/: …`,
///   exit 255, only when the operand resolves outside `/proc/sys`.
fn resolve(var: &str) -> Resolved {
    // The note fires at the earliest position where two separators are adjacent — a `.`
    // or `/` followed by a `.` or `/`, of the same or mixed kind (procps' slashdot walks
    // every separator and warns once when `*(p+1)` is `/` or `.`; measured in 4.0.4:
    // `kernel..ostype` -> `..ostype`, `kernel/../ostype` -> `/../ostype`,
    // `vm.swappiness/../vm/dirty_ratio` -> `/../vm/dirty_ratio`, `kernel/./ostype` ->
    // `/./ostype`) — and carries the operand's tail from there. Exactly one of the two
    // conversions runs per operand (the one whose kind comes first), so scanning the
    // original string is the running conversion's own scan.
    let b = var.as_bytes();
    let sep = |c: u8| c == b'.' || c == b'/';
    let mut note = None;
    if let Some(at) = (0..b.len().saturating_sub(1)).find(|&i| sep(b[i]) && sep(b[i + 1])) {
        note = Some(format!("separators should not be repeated: {}", &var[at..]));
    }
    let rel = stat_path(var);
    Resolved { rel, note }
}

/// Lexical resolution of an operand's stat path (G12 round 2 item 5): `.` and `..`
/// components are resolved without touching the filesystem — `/proc/sys` holds no
/// symlinks, so lexical resolution is exactly what `stat(2)` does with them. Returns the
/// resolved path relative to `/proc/sys`, or `None` when the operand climbs out of it.
/// The read goes through the resolved path (`ctx.proc_read` never sees a `..`, and
/// nothing outside `/proc/sys` is ever read); the messages name the unresolved stat path
/// as procps builds it: `kernel/../kernel/ostype` reads `/proc/sys/kernel/ostype` and
/// prints `kernel.//.kernel.ostype = Linux`, exit 0; `kernel/../ostype` reads
/// `/proc/sys/ostype`, prints `cannot stat /proc/sys/kernel/../ostype`, exit 1.
/// (`kernel/..` = `/proc/sys` itself and `..` are still the refusals: an empty operand
/// path is procps' `Path is not under /proc/sys/`, exit 255, measured in round 1.)
fn lex_resolve(rel: &str) -> Option<String> {
    let mut stack: Vec<&str> = Vec::new();
    for comp in rel.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                // None when the stack is empty: climbed out of /proc/sys
                stack.pop()?;
            }
            c => stack.push(c),
        }
    }
    let mut out = stack.join("/");
    // A trailing `/` stays: `stat("/proc/sys/kernel/ostype/")` fails with ENOTDIR in
    // procps too, and that is the measured answer for `kernel.ostype.` (the swap turns
    // the trailing dot into the trailing slash).
    if rel.ends_with('/') && !out.is_empty() {
        out.push('/');
    }
    Some(out)
}

/// Read one stat path's bytes **as the file holds them**: procps prints one line per
/// line `getline` returns, so the formatter needs the raw bytes (G12 round 2 item 1) —
/// a file holding only `\n` prints `key = ` (`kernel.hotplug`), `dev.cdrom.info`'s
/// trailing blank lines are their own lines, and only a 0-byte file prints nothing at
/// all (`kernel.sched_energy_aware`). Round 1 trimmed the trailing newlines here, which
/// is what hid those lines; the formatter (`text.rs`) owns every line rule.
fn read_variable(ctx: &mut RunCtx, rel: &str) -> Result<Vec<u8>, std::io::Error> {
    ctx.proc_read(format!("sys/{rel}"))
}

/// Whether `/proc/sys/<rel>` (rel in slash form) has no read bits at all — procps' stat
/// check in ReadSetting/DisplayAll skips those silently, in the listings and by name
/// alike (measured in 4.0.4: `vm.drop_caches` (0200) and `fs/binfmt_misc/register`
/// (`--w-------`) print nothing, while `kernel.cad_pid` (0600) gets
/// `sysctl: permission denied on key '…'`). `None` under `GVNIX_TEST_PROC`: the core
/// exposes no stat for the fixture tree, so the mode is unknown and the callers fall
/// back to what the read itself says.
fn no_read_bits(ctx: &RunCtx, rel: &str) -> Option<bool> {
    if ctx.env("GVNIX_TEST_PROC").is_some() {
        return None;
    }
    ctx.sys()
        .metadata(&PathBuf::from(format!("/proc/sys/{rel}")), false)
        .ok()
        .and_then(|m| m.mode)
        .map(|mode| mode & 0o444 == 0)
}

/// The kind of one named operand's resolved path (slash form): what procps' ReadSetting
/// gets from `stat(2)` before the mode check, the pattern and NameOnly — under `-N` the
/// name prints without the file ever being opened (G12 round 4 finding 1). Under
/// `GVNIX_TEST_PROC` the core exposes no stat for the fixture tree, so a read stands in
/// and its bytes are dropped: the open's *result* is all the stat's answer is used for,
/// and a fixture file is owned by the test user anyway (NOTES.md 7).
fn stat_named(ctx: &mut RunCtx, rel: &str) -> Result<FileKind, std::io::Error> {
    if ctx.env("GVNIX_TEST_PROC").is_some() {
        return match ctx.proc_read(format!("sys/{rel}")) {
            Ok(_) => Ok(FileKind::File),
            Err(e) if e.kind() == ErrorKind::IsADirectory => Ok(FileKind::Dir),
            Err(e) => Err(e),
        };
    }
    ctx.sys()
        .metadata(&PathBuf::from(format!("/proc/sys/{rel}")), false)
        .map(|m| m.kind)
}

/// Whether a listed key is skipped silently because it has no read bits at all (G12
/// round 2 item 2: the listings, `-N` included, skip files with no read bits before any
/// output). On the real `/proc/sys` the mode answers directly; under `GVNIX_TEST_PROC`
/// the core exposes no stat for the fixture tree, so a trial read decides — a fixture
/// file made write-only (mode 0200) fails with EACCES and stands in for it.
fn skip_unreadable(ctx: &mut RunCtx, rel: &str) -> Result<bool, std::io::Error> {
    match no_read_bits(ctx, rel) {
        Some(v) => Ok(v),
        None => Ok(ctx.proc_read(format!("sys/{rel}")).is_err()),
    }
}

/// True when the kind should stop the pipeline (Flow::Stop on the last row).
fn stopped(flow: Flow) -> bool {
    flow == Flow::Stop
}

pub fn run(
    a: &crate::args::SysctlArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // -h: the reference prints procps' usage text on stdout, exit 0 (measured:
    // `cargo xtask gnu-run sysctl -- -h`).
    if a.help {
        let _ = io.out().bytes(crate::args::USAGE_TEXT.as_bytes());
        return Ok(io.status());
    }
    // -V: the core's version text (08 §2, api-0.137), exit 0.
    if a.version {
        let _ = io.out().bytes(crate::args::version_text().as_bytes());
        return Ok(io.status());
    }

    // -r: an invalid regex matches nothing, silently (measured: `sysctl -r '(' -a` prints
    // nothing, exit 0 in procps; G12 round 1 item 8 — gvnix dropped the filter and
    // printed everything). `Some(None)` is the failed compile.
    let pattern: Option<Option<regex::Regex>> =
        a.pattern.as_deref().map(|p| regex::Regex::new(p).ok());
    let keeps = |key: &str| match &pattern {
        None => true,
        Some(None) => false,
        Some(Some(re)) => re.is_match(key),
    };

    // The variables to process: every key of the tree under -a (sorted, deprecated ones
    // hidden from the walk as procps does by default — unless `--deprecated`, job 365),
    // else the operands as typed.
    let mut vars: Vec<String> = Vec::new();
    if a.all {
        let mut all_vars = Vec::new();
        walk_sys(ctx, "sys", &mut all_vars)?;
        all_vars.sort();
        vars.extend(
            all_vars
                .iter()
                .filter_map(|v| v.strip_prefix("sys/"))
                .filter(|v| a.deprecated || !is_deprecated(v))
                .map(str::to_string),
        );
    } else {
        vars = a.variables.clone();
    }

    // No operands and no -a: a completely empty command line (argc < 2) prints procps'
    // whole usage text on stderr (measured: bare `sysctl`); with at least one argument —
    // a flag getopt consumes, like `-r ostype` or `-x` — it prints the two-line refusal
    // `sysctl: no variables specified` + Try instead, exit 1 (measured in 4.0.4; G12
    // round 2 item 6 — round 1 printed the whole usage after `-r ostype`).
    if vars.is_empty() && !a.all {
        if a.had_args {
            let _ = io.err().bytes(
                b"sysctl: no variables specified\nTry `sysctl --help' for more information.\n",
            );
        } else {
            let _ = io.err().bytes(crate::args::USAGE_TEXT.as_bytes());
        }
        io.set_failed(1);
        return Ok(io.status());
    }

    // -b: every value with no key and no newline, concatenated, no trailing newline
    // (measured: `-b kernel.ostype` → `Linux`, no newline; `-b -N` prints the names).
    let binary = a.binary && !a.names;

    // `-b` prints the raw value bytes, not rows: its output is no line of gvnix.sysctl@1,
    // so 04 §9's row rules cannot carry it and a structured consumer would silently lose
    // every byte (G12 round 4 finding 2). With `--emit` anything but text, `--sql`,
    // `--select` or a routed output port the stage's output is a rows port
    // (`Output::renders_text()` is false): refuse the combination before reading
    // anything, with a usage error's message and exit status (`USAGE_EXIT` = 1).
    // `GVNIX_TEST_FORCE_ROWS` is G4/G7's rows-path pass, not a structured consumer:
    // under it the bytes path is what is under test and stays.
    if binary && !io.out().renders_text() && ctx.env("GVNIX_TEST_FORCE_ROWS").is_none() {
        let _ = io.err().bytes(
            b"sysctl: -b prints raw values; it cannot be combined with --sql/--select/--emit\n",
        );
        io.set_failed(1);
        return Ok(io.status());
    }

    // Keys that failed. procps exits with the count of the named failures (measured in
    // 4.0.4: 1→1, 2→2, 3→3; two empty operands wrap 255+1 to 254). Under -a the skipped
    // keys never count.
    let mut failures = 0u32;
    // Empty operands are procps' unknown key and drive the exit as `exit(-count)` (C
    // `exit(-(u8))`): one empty -> 255, two -> 254, three -> 253 (measured). Tracked
    // separately from `failures`, which is the stat-failure count (exit = min(count,255)).
    let mut empty_count = 0u32;

    // One -N listing line: a row with the key set and the value not computed. `-N`
    // lists the key; it never opens the file (procps' ReadSetting prints the name
    // before it opens — G12 round 4 finding 1), so there is no value to carry and the
    // field is `Value::Null` — the contract's answer for a present field with no value
    // (output.rs's row builder rejects anything else). The row, not raw bytes, is what
    // `--emit`, `--select key` and `--sql` see (finding 2: the old bytes-per-line lost
    // every listing to a structured consumer). The formatter renders the row as the
    // bare key under `-N`, so the text is unchanged. Returns true when the pipeline
    // stopped.
    let list_name = |io: &mut StageIo, key: &str| -> bool {
        let schema = io.out().schema().clone();
        let mut row = io.out().row();
        for f in crate::schema::present_of(&schema) {
            row = row.set(
                f.id,
                if f.id == crate::schema::SYSCTL::KEY {
                    Value::Str(key.into())
                } else {
                    Value::Null
                },
            );
        }
        stopped(row.emit())
    };

    if a.all {
        // -a listing (spec card §7.4): one entry per key of the tree, sorted. procps
        // never fails the whole run here: keys it cannot read get a stderr note and the
        // exit stays 0 (measured in procps-ng 4.0.4 as non-root; deep round 1's G10
        // failure was gvnix exiting 1). Deprecated keys never reach the walk. Keys that
        // vanished between the walk and the read are skipped silently: procps opens each
        // file while walking, so it never sees them.
        for rel in &vars {
            let key = display_name(rel);
            if !keeps(&key) {
                continue;
            }
            if a.names {
                // A file with no read bits at all is skipped before any output, as
                // procps' stat check does (G12 round 2 item 2: `fs/binfmt_misc/register`
                // is never listed).
                if skip_unreadable(ctx, rel)? {
                    continue;
                }
                if list_name(io, &key) {
                    return Ok(io.status());
                }
                continue;
            }
            match read_variable(ctx, rel) {
                Ok(bytes) => {
                    if emit(ctx, a, io, &key, &bytes, binary)? {
                        return Ok(io.status());
                    }
                }
                Err(e) => {
                    // no-read-bit keys are procps' silent skips; everything else
                    // permission-denied gets the note (measured: `-a` as uid 1000 notes
                    // `kernel.cad_pid`, exit stays 0).
                    if e.kind() == ErrorKind::PermissionDenied
                        && no_read_bits(ctx, rel) == Some(false)
                    {
                        let msg = format!("sysctl: permission denied on key '{key}'\n");
                        let _ = io.err().bytes(msg.as_bytes());
                    }
                }
            }
        }
        return Ok(io.status());
    }

    for var in &vars {
        // An empty operand is procps' unknown key, never a stat of the /proc/sys root
        // (measured: `sysctl ''` → `sysctl: "" is an unknown key`, exit 255; G12 round 1
        // item 10). Two of them wrap the count: `sysctl '' ''` exits 254, measured.
        if var.is_empty() {
            let _ = io
                .err()
                .bytes("sysctl: \"\" is an unknown key\n".as_bytes());
            empty_count = empty_count.saturating_add(1);
            continue;
        }

        let res = resolve(var);
        if let Some(note) = &res.note {
            let _ = io.err().bytes(format!("sysctl: {note}\n").as_bytes());
        }

        // `.` and `..` are resolved lexically and the read goes through the resolved
        // path; the messages name the unresolved stat path (G12 round 2 item 5):
        // `kernel/../kernel/ostype` reads /proc/sys/kernel/ostype and prints
        // `kernel.//.kernel.ostype = Linux`, exit 0; `kernel/../ostype` reads
        // /proc/sys/ostype and prints `cannot stat /proc/sys/kernel/../ostype`, exit 1.
        // A path that climbs out of /proc/sys keeps procps' refusal, exit 255 (round 1
        // item 4): `kernel/..` (= /proc/sys itself), `..`, `.` and
        // `kernel/../../../etc/hostname` print `Path is not under /proc/sys/`.
        let resolved = match lex_resolve(&res.rel) {
            Some(r) if !r.is_empty() => r,
            _ => {
                let _ = io.err().bytes(
                    format!(
                        "sysctl: Path is not under /proc/sys/: /proc/sys/{}\n",
                        res.rel
                    )
                    .as_bytes(),
                );
                io.set_failed(255);
                continue;
            }
        };

        // Stat the operand's path. `Is a directory` means the operand names a directory
        // under /proc/sys: it lists its subtree, as -a does but under that name
        // (G12 round 1 item 3; `sysctl kernel`, `sysctl -N kernel`). `Not a directory`
        // is a stat failure like any other (`kernel.ostype.` → `/proc/sys/kernel/ostype/`,
        // Not a directory).
        //
        // Under -N the stat IS the check (procps' ReadSetting order — stat → mode →
        // pattern → NameOnly → open, G12 round 4 finding 1): the name prints without
        // the file ever being opened, so a root-only key (`kernel.cad_pid`, 0600)
        // lists like any other — no permission note, no failure — and `-r` has had
        // its say before the name prints. The bytes are never read.
        let mut first_err: Option<(std::io::Error, String)> = None;
        let mut dir_operand = false;
        let mut value: Option<Vec<u8>> = None;
        if a.names {
            match stat_named(ctx, &resolved) {
                Ok(FileKind::Dir) => dir_operand = true,
                Ok(_) => {
                    // A file with no read bits at all is procps' silent skip even
                    // when asked by name (measured: `vm.drop_caches` (0200) prints
                    // nothing, exit 0), and -r matches the printed name.
                    if no_read_bits(ctx, &resolved) == Some(true) {
                        continue;
                    }
                    let key = display_name(var);
                    if keeps(&key) && list_name(io, &key) {
                        return Ok(io.status());
                    }
                    continue;
                }
                Err(e) => first_err = Some((e, format!("/proc/sys/{}", res.rel))),
            }
        } else {
            match read_variable(ctx, &resolved) {
                Ok(bytes) => value = Some(bytes),
                Err(e) => {
                    if e.kind() == ErrorKind::IsADirectory {
                        dir_operand = true;
                    } else {
                        first_err = Some((e, format!("/proc/sys/{}", res.rel)));
                    }
                }
            }
        }

        if dir_operand {
            let mut dir_failed = false;
            // Walk the subtree under /proc/sys/<operand>. proc_list needs the `sys/`-rooted
            // path; the entries come back rooted at `sys/` too, so strip that prefix to get
            // the key each child holds (the `-a` walk does the same).
            let mut sub = Vec::new();
            if let Err(e) = walk_sys(ctx, &format!("sys/{resolved}"), &mut sub) {
                // The directory cannot be read at all.
                let msg = format!(
                    "sysctl: cannot stat /proc/sys/{}: {}\n",
                    res.rel,
                    error_text(&e)
                );
                let _ = io.err().bytes(msg.as_bytes());
                failures = failures.saturating_add(1);
                continue;
            }
            let sub: Vec<String> = sub
                .iter()
                .filter_map(|r| r.strip_prefix("sys/").map(str::to_string))
                .collect();
            let mut sub = sub;
            sub.sort();
            for rel in sub {
                // procps hides the deprecated keys from the listing by basename
                // (G12 round 2 item 3), and -r matches the *printed* name, not the
                // operand as typed.
                if is_deprecated(&rel) {
                    continue;
                }
                let key = display_name(&rel);
                if !keeps(&key) {
                    continue;
                }
                if a.names {
                    // A file with no read bits at all is skipped before any output
                    // (procps stats every entry; round 1 printed the write-only files,
                    // G12 round 2 item 2).
                    if skip_unreadable(ctx, &rel)? {
                        continue;
                    }
                    if list_name(io, &key) {
                        return Ok(io.status());
                    }
                    continue;
                }
                match read_variable(ctx, &rel) {
                    Ok(bytes) => {
                        if emit(ctx, a, io, &key, &bytes, binary)? {
                            return Ok(io.status());
                        }
                    }
                    Err(e) => {
                        // no-read-bit keys are procps' silent skips; a key readable by
                        // someone but not by us gets the note and fails the operand.
                        if e.kind() == ErrorKind::PermissionDenied
                            && no_read_bits(ctx, &rel) == Some(false)
                        {
                            let msg = format!("sysctl: permission denied on key '{key}'\n");
                            let _ = io.err().bytes(msg.as_bytes());
                            dir_failed = true;
                        }
                    }
                }
            }
            // A directory operand is one operand: procps exits 1 when any key inside it
            // could not be read (permission or otherwise), never the inner count
            // (measured: `sysctl kernel` with 8 permission notes -> exit 1; `-e kernel`
            // still exit 1). A clean walk contributes nothing.
            if dir_failed {
                failures = failures.saturating_add(1);
            }
            continue;
        }

        match value {
            Some(bytes) => {
                // procps' order inside ReadSetting: stat -> mode -> is_proc_path ->
                // S_ISDIR -> pattern -> NameOnly -> open. Reached without -N only (the
                // -N named path above prints from the stat alone), so the open has
                // happened: a key with no read bits is skipped silently even when
                // asked by name (measured: `vm.drop_caches` prints nothing, exit 0),
                // and -r matches the printed name.
                if no_read_bits(ctx, &resolved) == Some(true) {
                    continue;
                }
                let key = display_name(var);
                if !keeps(&key) {
                    continue;
                }
                // Every path emits a row, never raw bytes — except -b, whose bytes
                // the run() head refuses unless the output renders text, and a 0-byte
                // file, whose row-less read is emit()'s.
                if emit(ctx, a, io, &key, &bytes, binary)? {
                    return Ok(io.status());
                }
            }
            None => {
                let (e, path) = first_err.unwrap_or_else(|| {
                    (
                        std::io::Error::from(ErrorKind::NotFound),
                        format!("/proc/sys/{}", res.rel),
                    )
                });
                // -e ignores only *unknown* keys (measured: `sysctl -e kernel.cad_pid`
                // still prints the permission note and exits 1; G12 round 1 item 7).
                if a.ignore && e.kind() == ErrorKind::NotFound {
                    continue;
                }
                if e.kind() == ErrorKind::PermissionDenied {
                    if no_read_bits(ctx, &resolved) == Some(true) {
                        // write-only key asked by name: procps prints nothing, exit 0
                        continue;
                    }
                    let msg = format!("sysctl: permission denied on key '{var}'\n");
                    let _ = io.err().bytes(msg.as_bytes());
                    failures = failures.saturating_add(1);
                    continue;
                }
                failures = failures.saturating_add(1);
                let msg = format!("sysctl: cannot stat {path}: {}\n", error_text(&e));
                let _ = io.err().bytes(msg.as_bytes());
            }
        }
    }

    if empty_count > 0 {
        // `exit(-(u8)count)`: one empty -> 255, two -> 254, three -> 253 (measured).
        io.set_failed((empty_count as i32).wrapping_neg() as u8);
    } else if failures > 0 {
        io.set_failed(failures.min(255) as u8);
    }

    Ok(io.status())
}

/// Emit one key/value: the row (the text formatter renders it, 04 §9), or under -b the
/// bare value bytes with every newline cut and nothing between keys (measured). The key
/// is the name the operand resolves to — display form, already flipped by `display_name`
/// at the call sites. Returns true when the pipeline stopped (Flow::Stop) and the run
/// is over.
///
/// The row's `value` is the file's bytes with ONE trailing `\n` removed (G12 round 3):
/// the bytes `text.rs` splits into the `key = line` lines, so `WHERE value = 'Linux'`
/// matches and `--select value` prints no blank line. A file holding only `\n`
/// (`kernel.hotplug`) carries `""`; a 0-byte file (`kernel.sched_energy_aware`) has no
/// line at all, and since the row cannot tell it from the `\n`-only file, a plain or `-n`
/// read emits no row (procps prints nothing for it) — the `-N` listing emits a row
/// with the value null instead (round 4: `-N` never opens the file, so it has no
/// value to carry).
fn emit(
    _ctx: &RunCtx,
    a: &crate::args::SysctlArgs,
    io: &mut StageIo,
    key: &str,
    value: &[u8],
    binary: bool,
) -> Result<bool, RunError> {
    if binary {
        // Raw value bytes, not a row (G12 round 4 finding 2): run()'s head refuses the
        // combination with a structured consumer, so this is reached only when the
        // output renders text and 04 §9.1's bytes fast path is legal.
        let mut buf = value.to_vec();
        buf.retain(|b| *b != b'\n');
        let _ = io.out().bytes(&buf);
        return Ok(false);
    }
    if value.is_empty() && !a.names {
        // A 0-byte file: getline sees no line, procps prints nothing, and the row —
        // whose value is the file's bytes minus a final newline it never had — would
        // render the `\n`-only file's line. Report nothing; `-N` lists the key instead.
        return Ok(false);
    }
    // One row per variable, with the fields of the settled mask (04 §2.2): the mask is
    // constant (spec card §4.1), so both fields are always there.
    let schema = io.out().schema().clone();
    let mut row = io.out().row();
    for f in crate::schema::present_of(&schema) {
        row = row.set(
            f.id,
            if f.id == crate::schema::SYSCTL::KEY {
                Value::Str(key.into())
            } else {
                Value::from_bytes(strip_final_newline(value))
            },
        );
    }
    Ok(stopped(row.emit()))
}

/// The file's bytes with ONE trailing `\n` removed (G12 round 3): a file ending in
/// exactly one `\n` has no empty last line, so that newline is the line separator the
/// formatter puts back, not part of the value; `dev.cdrom.info`'s trailing blank lines
/// are content and stay (its value still ends `\n\n`). A file that ends without one
/// stays as it is.
fn strip_final_newline(value: &[u8]) -> &[u8] {
    if value.last() == Some(&b'\n') {
        &value[..value.len() - 1]
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing;

    // ---- procps' name and path rules (G12 round 1 item 4), measured in 4.0.4 ----

    #[test]
    fn display_names() {
        // First separator `/` flips every separator; first `.` prints unchanged.
        assert_eq!(display_name("kernel.ostype"), "kernel.ostype");
        assert_eq!(display_name("kernel/ostype"), "kernel.ostype");
        assert_eq!(
            display_name("fs.binfmt_misc.python3/12"),
            "fs.binfmt_misc.python3/12"
        );
        assert_eq!(
            display_name("fs/binfmt_misc/python3.12"),
            "fs.binfmt_misc.python3/12"
        );
        assert_eq!(display_name("kernel/ostype.kernel"), "kernel.ostype/kernel");
        assert_eq!(display_name("a.b/c"), "a.b/c");
        assert_eq!(display_name("a/b.c"), "a.b/c");
        assert_eq!(display_name("kernel..ostype"), "kernel..ostype");
        assert_eq!(display_name("no.sep"), "no.sep");
    }

    #[test]
    fn repeated_separators_are_noted() {
        // the note carries the operand's tail from the first bad separator position
        // (measured: `kernel..ostype` -> `..ostype`, `kernel/../ostype` -> `/../ostype`),
        // and never fails the key by itself.
        let r = resolve("kernel..ostype");
        assert_eq!(
            r.note.as_deref(),
            Some("separators should not be repeated: ..ostype")
        );
        let r = resolve("kernel/../ostype");
        assert_eq!(
            r.note.as_deref(),
            Some("separators should not be repeated: /../ostype")
        );
        // a slash-first operand stats the path as written
        assert_eq!(r.rel, "kernel/../ostype");
        assert!(resolve("kernel.ostype").note.is_none());
        // any adjacent separator pair is noted, mixed kinds included (measured in
        // 4.0.4: `vm.swappiness/../vm/dirty_ratio` -> `/../vm/dirty_ratio`)
        assert_eq!(
            resolve("vm.swappiness/../vm/dirty_ratio").note.as_deref(),
            Some("separators should not be repeated: /../vm/dirty_ratio")
        );
        assert_eq!(
            resolve("kernel/./ostype").note.as_deref(),
            Some("separators should not be repeated: /./ostype")
        );
        assert_eq!(
            resolve("kernel//ostype").note.as_deref(),
            Some("separators should not be repeated: //ostype")
        );
        assert!(resolve("kernel/ostype").note.is_none());
    }

    #[test]
    fn dotdot_inside_proc_sys_is_resolved_lexically() {
        // G12 round 2 item 5: `..` is resolved lexically (procps stats the path; the
        // note prints first, then the value or the stat failure). Measured in 4.0.4:
        // `kernel/../kernel/ostype` -> stdout `kernel.//.kernel.ostype = Linux`,
        // stderr `sysctl: separators should not be repeated: /../kernel/ostype`, 0;
        // `kernel/../ostype` -> note, then cannot stat, exit 1.
        assert_eq!(
            lex_resolve("kernel/../kernel/ostype").as_deref(),
            Some("kernel/ostype")
        );
        assert_eq!(lex_resolve("kernel/../ostype").as_deref(), Some("ostype"));
        assert_eq!(lex_resolve("fs/epoll/..").as_deref(), Some("fs"));
        let out = testing::run::<crate::Sysctl>(&["kernel/../kernel/ostype"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "kernel.//.kernel.ostype = Linux\n"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains("sysctl: separators should not be repeated: /../kernel/ostype")
        );
        let out = testing::run::<crate::Sysctl>(&["kernel/../ostype"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("sysctl: separators should not be repeated: /../ostype"),
            "{err}"
        );
        assert!(
            err.contains("cannot stat /proc/sys/kernel/../ostype: No such file or directory"),
            "{err}"
        );
    }

    /// G12 round 2 item 4: with a `.` before the first `/`, the slash flips to a dot
    /// in the stat path too. Measured in 4.0.4: `kernel.random/uuid` ->
    /// `cannot stat /proc/sys/kernel/random.uuid: No such file or directory`, exit 1;
    /// `kernel.ostype/` -> `cannot stat /proc/sys/kernel/ostype.: ...`, exit 1.
    #[test]
    fn mixed_separators_stat_the_flipped_path() {
        for (argv, want) in [
            (
                &["kernel.random/uuid"][..],
                "cannot stat /proc/sys/kernel/random.uuid: No such file or directory",
            ),
            (
                &["kernel.ostype/"][..],
                "cannot stat /proc/sys/kernel/ostype.: No such file or directory",
            ),
        ] {
            let out = testing::run::<crate::Sysctl>(argv, b"");
            assert_eq!(
                out.code,
                1,
                "stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(err.contains(want), "{err}");
        }
    }

    /// G12 round 2 item 6: any argument but no operand prints the two-line refusal
    /// with the `sysctl: ` prefix; only a completely empty command line prints the
    /// usage text. Measured in 4.0.4: `-r ostype`, `-x`, `-o`, `-N`, `-q` all print
    /// `sysctl: no variables specified` + the Try line, exit 1, empty stdout.
    #[test]
    fn no_operands_with_an_argument_prints_the_refusal() {
        for argv in [
            &["-r", "ostype"][..],
            &["-x"][..],
            &["-o"][..],
            &["-N"][..],
            &["-q"][..],
            &["-N", "-r", "x"][..],
        ] {
            let out = testing::run::<crate::Sysctl>(argv, b"");
            assert_eq!(out.code, 1, "{argv:?}");
            assert_eq!(out.stdout, b"", "{argv:?}");
            assert_eq!(
                String::from_utf8_lossy(&out.stderr),
                "sysctl: no variables specified\nTry `sysctl --help' for more information.\n",
                "{argv:?}"
            );
        }
    }

    #[test]
    fn escapes_are_refused_and_never_read() {
        // procps: `sysctl: Path is not under /proc/sys/: /proc/sys/kernel/../../../etc/hostname`, exit 255
        let r = resolve("kernel/../../../etc/hostname");
        assert_eq!(r.rel, "kernel/../../../etc/hostname");
        // and the run refuses it (255) without ever reading the file outside /proc/sys.
        let out = testing::run::<crate::Sysctl>(&["kernel/../../../etc/hostname"], b"");
        assert_eq!(
            out.code,
            255,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stderr).contains("Path is not under /proc/sys/"));
        // `..` alone and `.` are refusals too (measured: exit 255, both)
        let out = testing::run::<crate::Sysctl>(&[".."], b"");
        assert_eq!(out.code, 255);
        assert!(String::from_utf8_lossy(&out.stderr).contains("Path is not under /proc/sys/"));
        let out = testing::run::<crate::Sysctl>(&["."], b"");
        assert_eq!(out.code, 255);
        assert!(String::from_utf8_lossy(&out.stderr).contains("Path is not under /proc/sys/"));
        // `kernel/..` canonicalises to /proc/sys itself — not strictly under — so it is
        // refused too (measured: exit 255).
        let out = testing::run::<crate::Sysctl>(&["kernel/.."], b"");
        assert_eq!(
            out.code,
            255,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stderr).contains("Path is not under"));
        // a path that stays strictly inside but does not exist (`kernel/../ostype` =
        // /proc/sys/ostype) is a plain stat failure, not a refusal (measured: rc 1).
        let out = testing::run::<crate::Sysctl>(&["kernel/../ostype"], b"");
        assert_eq!(
            out.code,
            1,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!String::from_utf8_lossy(&out.stderr).contains("Path is not under"));
    }

    #[test]
    fn conversion_is_one_way() {
        // dot-first with no slash: every dot becomes a slash (measured: `kernel.ostype`
        // stats /proc/sys/kernel/ostype, `a.b.c` -> /proc/sys/a/b/c).
        assert_eq!(
            resolve("fs.binfmt_misc.python3.12").rel,
            "fs/binfmt_misc/python3/12"
        );
        assert_eq!(resolve("kernel.ostype").rel, "kernel/ostype");
        assert_eq!(resolve("a.b.c").rel, "a/b/c");
        // dot before a slash: every separator flips, the slash to a dot included
        // (G12 round 2 item 4) — measured: `kernel.random/uuid` ->
        // /proc/sys/kernel/random.uuid
        assert_eq!(resolve("a.b/c").rel, "a/b.c");
        assert_eq!(resolve("kernel.random/uuid").rel, "kernel/random.uuid");
        assert_eq!(resolve("kernel.ostype/").rel, "kernel/ostype.");
        // a trailing dot with no slash: all dots flip, so it ends in a slash
        // (measured: `kernel.ostype.` -> /proc/sys/kernel/ostype/, Not a directory).
        assert_eq!(resolve("kernel.ostype.").rel, "kernel/ostype/");
        // slash-first: stat the path as written (measured: it prints its value).
        assert_eq!(
            resolve("fs/binfmt_misc/python3.12").rel,
            "fs/binfmt_misc/python3.12"
        );
    }

    #[test]
    fn deprecated_keys_are_hidden_from_all() {
        // slash-form rels, as they come out of the walk (round 1 matched the whole dot
        // name and hid nothing); the rule is procps' basename strcmp
        assert!(is_deprecated("net/ipv4/neigh/lo/base_reachable_time"));
        assert!(is_deprecated("net/ipv6/neigh/eth0/retrans_time"));
        assert!(is_deprecated("net/ipv4/neigh/br-7941f2dd0e26/retrans_time"));
        assert!(is_deprecated("some/other/dir/base_reachable_time"));
        assert!(!is_deprecated("net/ipv4/neigh/lo/base_reachable_time_ms"));
        assert!(!is_deprecated("net/ipv4/neigh/lo/retrans_time_ms"));
        assert!(!is_deprecated("net/ipv4/ip_forward"));
    }

    // ---- the behaviours from the review, end to end ----

    #[test]
    fn binary_flag_concatenates_values_without_newline() {
        // procps: `sysctl -b kernel.ostype` → `Linux` with no newline; two keys run on
        let out = testing::run::<crate::Sysctl>(&["-b", "kernel.ostype"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stdout.ends_with(b"Linux"),
            "got {:?}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(!out.stdout.ends_with(b"\n"));
        let out = testing::run::<crate::Sysctl>(&["-b", "kernel.ostype", "kernel.osrelease"], b"");
        assert!(
            out.stdout.ends_with(b"generic") && !out.stdout.ends_with(b"\n"),
            "got {:?}",
            String::from_utf8_lossy(&out.stdout)
        );
        // -b -N: the names print as usual (measured)
        let out = testing::run::<crate::Sysctl>(&["-b", "-N", "kernel.ostype"], b"");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"kernel.ostype\n");
    }

    #[test]
    fn all_aliases_accepted() {
        // -A and -X are aliases of -a (card §2; gvnix rejected them, G12 round 1 item 2)
        for flag in ["-A", "-X"] {
            let out = testing::run::<crate::Sysctl>(&[flag], b"");
            assert_eq!(
                out.code,
                0,
                "{flag} stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                out.stdout.windows(13).any(|w| w == b"kernel.ostype"),
                "{flag}"
            );
        }
    }

    #[test]
    fn empty_string_is_an_unknown_key() {
        // procps: `sysctl ''` → `sysctl: "" is an unknown key`, exit 255 (a stat of
        // /proc/sys/ is never the answer, G12 round 1 item 10)
        let out = testing::run::<crate::Sysctl>(&[""], b"");
        assert_eq!(out.code, 255);
        assert!(out.stdout.is_empty());
        assert!(
            out.stderr.ends_with(b"\"\" is an unknown key\n"),
            "got {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
        // two of them wrap the count (measured: exit 254)
        let out = testing::run::<crate::Sysctl>(&["", ""], b"");
        assert_eq!(out.code, 254);
    }

    #[test]
    fn invalid_regex_matches_nothing() {
        // procps: `sysctl -r '(' -a` → nothing, exit 0 (gvnix dropped the filter and
        // printed everything, G12 round 1 item 8)
        let out = testing::run::<crate::Sysctl>(&["-r", "(", "-a"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty());
        let out = testing::run::<crate::Sysctl>(&["-r", "[", "kernel.ostype"], b"");
        assert_eq!(out.code, 0);
        assert!(out.stdout.is_empty());
        assert!(out.stderr.is_empty());
    }

    #[test]
    fn repeated_separator_note_and_still_prints() {
        // procps: `kernel..ostype` prints the note (tail `..ostype`) on stderr and still
        // prints the value, exit 0. The displayed name flips every separator, so the
        // operand's `..` reads as `//`.
        let out = testing::run::<crate::Sysctl>(&["kernel..ostype"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains("separators should not be repeated: ..ostype")
        );
        // first separator is `.` so the name prints unchanged
        assert!(
            out.stdout.starts_with(b"kernel..ostype = Linux"),
            "got {:?}",
            out.stdout
        );
    }

    #[test]
    fn dot_operand_names_the_missing_slash_path() {
        // procps: `fs.binfmt_misc.python3.12` → cannot stat /proc/sys/fs/binfmt_misc/python3/12
        let out = testing::run::<crate::Sysctl>(&["fs.binfmt_misc.python3.12"], b"");
        assert_eq!(out.code, 1);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("cannot stat /proc/sys/fs/binfmt_misc/python3/12:"),
            "{err}"
        );
        assert!(!err.contains("os error"), "{err}");
    }

    #[test]
    fn no_os_error_suffix() {
        // procps: `cannot stat /proc/sys/kernel/ostype.: Not a directory` (no `(os error 20)`;
        // the core's error_text, as the other applets, G12 round 1 item 9)
        let out = testing::run::<crate::Sysctl>(&["kernel.ostype."], b"");
        assert_eq!(out.code, 1);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("cannot stat /proc/sys/"), "{err}");
        assert!(!err.contains("os error"), "{err}");
    }

    #[test]
    fn error_text_is_the_core_errno_text() {
        // the core's errno wording, with no `(os error N)` suffix (04 §9, G12 item 9)
        let e = std::io::Error::from_raw_os_error(libc_enoent());
        assert_eq!(error_text(&e), "No such file or directory");
        let e = std::io::Error::from_raw_os_error(libc_enotdir());
        assert_eq!(error_text(&e), "Not a directory");
    }

    fn libc_enoent() -> i32 {
        2
    }
    fn libc_enotdir() -> i32 {
        20
    }

    // Regression tests for the G10 deep-stage failure (deep round 1): `sysctl -a` as
    // non-root hit permission-denied keys and exited 1. Measured in procps-ng 4.0.4
    // (`cargo xtask gnu-run sysctl -- -a`): permission-denied keys get a note on stderr
    // and are skipped; the exit stays 0. Write-only keys (mode without read bits) are
    // skipped silently, even by name.

    #[test]
    fn test_run_all_live_permission_denied_exits_zero() {
        // Live /proc/sys (no GVNIX_TEST_PROC): as non-root some keys are unreadable.
        // procps skips them with a stderr note and exits 0; gvnix must do the same or
        // the G10 bench run fails.
        let out = testing::run::<crate::Sysctl>(&["-a"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stdout.windows(13).any(|w| w == b"kernel.ostype"),
            "stdout should list kernel.ostype"
        );
    }

    #[test]
    fn named_names_never_opens() {
        // G12 round 4 finding 1: procps' ReadSetting order is stat → mode → pattern →
        // NameOnly → open, and under -N it never opens a named key: `sysctl -N
        // kernel.cad_pid` prints the name, exit 0, on every host the key is root-only
        // (0600) — gvnix used to open first and answer `permission denied on key`.
        if !Path::new("/proc/sys/kernel/cad_pid").exists() {
            return; // CONFIG_BASE_SMALL kernels: nothing to compare
        }
        let out = testing::run::<crate::Sysctl>(&["-N", "kernel.cad_pid"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"kernel.cad_pid\n");
        assert!(out.stderr.is_empty());
        // -e changes nothing about a key that is now listed, and the pair prints both
        // names, exit 0
        let out = testing::run::<crate::Sysctl>(&["-N", "-e", "kernel.cad_pid"], b"");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"kernel.cad_pid\n");
        let out = testing::run::<crate::Sysctl>(&["-N", "kernel.cad_pid", "kernel.ostype"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"kernel.cad_pid\nkernel.ostype\n");
    }

    #[test]
    fn named_names_still_skip_write_only_and_report_missing() {
        // The stat-only -N path keeps procps' other answers: a key with no read bits at
        // all is skipped silently (0200), a missing key reports and exits 1, and -e
        // ignores only the missing one.
        if Path::new("/proc/sys/vm/drop_caches").exists() {
            let out = testing::run::<crate::Sysctl>(&["-N", "vm.drop_caches"], b"");
            assert_eq!(
                out.code,
                0,
                "stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(out.stdout.is_empty());
        }
        let out = testing::run::<crate::Sysctl>(&["-N", "no.such"], b"");
        assert_eq!(out.code, 1);
        assert!(String::from_utf8_lossy(&out.stderr).contains("cannot stat /proc/sys/no/such:"));
        let out = testing::run::<crate::Sysctl>(&["-N", "-e", "no.such"], b"");
        assert_eq!(out.code, 0);
        assert!(out.stdout.is_empty());
    }

    #[test]
    fn test_run_named_missing_key_exit_counts() {
        // procps exits with the number of failed keys (measured: 1→1, 2→2, 3→3).
        let out = testing::run::<crate::Sysctl>(&["no.such"], b"");
        assert_eq!(out.code, 1);
        let out2 = testing::run::<crate::Sysctl>(&["a.b", "c.d"], b"");
        assert_eq!(out2.code, 2);
        let out3 = testing::run::<crate::Sysctl>(&["a.b", "c.d", "e.f"], b"");
        assert_eq!(out3.code, 3);
    }

    #[test]
    fn test_run_slash_key_prints_dots() {
        // pitfall 1: procps prints the key with dots even when asked with slashes
        let out = testing::run::<crate::Sysctl>(&["kernel/ostype"], b"");
        assert_eq!(out.code, 0);
        assert!(out.stdout.starts_with(b"kernel.ostype = "));
    }

    #[test]
    fn test_run_no_args_prints_usage_exit_1() {
        // Measured: `cargo xtask gnu-run sysctl` prints procps' usage text on
        // stderr and exits 1. This was the G5 gnu-diff failure in CI round 1.
        let out = testing::run::<crate::Sysctl>(&[], b"");
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            crate::args::USAGE_TEXT
        );
        assert!(crate::args::USAGE_TEXT.starts_with('\n'));
        assert!(crate::args::USAGE_TEXT.ends_with("sysctl(8).\n"));
    }

    #[test]
    fn test_run_help_flag() {
        // Measured: `gnu-run sysctl -- -h` prints the same text on stdout, exit 0.
        let out = testing::run::<crate::Sysctl>(&["-h"], b"");
        assert_eq!(out.code, 0);
        assert!(out.stderr.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            crate::args::USAGE_TEXT
        );
        let out = testing::run::<crate::Sysctl>(&["--help"], b"");
        assert_eq!(out.code, 0);
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            crate::args::USAGE_TEXT
        );
    }

    #[test]
    fn test_run_version_flag() {
        // The core's version text (08 §2, api-0.137): the reference's shape on the first
        // line, exit 0. The applet never hand-writes it; G11 compares it with the core's.
        for flag in ["-V", "--version"] {
            let out = testing::run::<crate::Sysctl>(&[flag], b"");
            assert_eq!(out.code, 0, "{flag}");
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(
                text.starts_with("sysctl from gvnix (procps-ng compatible) 4.0.4\n"),
                "{flag}: {text:?}"
            );
            assert_eq!(text, crate::args::version_text(), "{flag}");
        }
    }

    #[test]
    fn test_run_single_var() {
        let out = testing::run::<crate::Sysctl>(&["kernel.ostype"], b"");
        assert_eq!(out.code, 0);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("kernel.ostype"));
    }

    #[test]
    fn test_run_values_only() {
        let out = testing::run::<crate::Sysctl>(&["-n", "kernel.ostype"], b"");
        assert_eq!(out.code, 0);
    }

    #[test]
    fn test_run_names_only() {
        let out = testing::run::<crate::Sysctl>(&["-N", "kernel.ostype"], b"");
        assert_eq!(out.code, 0);
    }

    #[test]
    fn test_run_nonexistent() {
        let out = testing::run::<crate::Sysctl>(&["nonexistent.var"], b"");
        assert_eq!(out.code, 1);
    }

    #[test]
    fn test_run_ignore_errors() {
        let out = testing::run::<crate::Sysctl>(&["-e", "nonexistent.var"], b"");
        assert_eq!(out.code, 0);
    }

    #[test]
    fn test_run_pattern() {
        // Pattern matching is tested in golden tests with fixtures
        // This test just verifies the flag is accepted
        let out = testing::run::<crate::Sysctl>(&["-r", "^kernel", "kernel.ostype"], b"");
        // May fail due to permissions on real /proc, but should not panic
        assert!(out.code == 0 || out.code == 1);
    }

    /// G12 round 3: the row's value is the file's bytes with ONE trailing `\n` removed —
    /// the bytes the formatter splits into `key = line` lines.
    #[test]
    fn strip_final_newline_takes_exactly_one_off() {
        assert_eq!(strip_final_newline(b"Linux\n"), b"Linux");
        // the `\n`-only file: one line, one separator away from `""`
        assert_eq!(strip_final_newline(b"\n"), b"");
        // dev.cdrom.info's trailing blank lines are content: only the separator goes
        assert_eq!(strip_final_newline(b"disk:\n\n\n"), b"disk:\n\n");
        // a 0-byte file stays 0 bytes (emit() reports no row for it)
        assert_eq!(strip_final_newline(b""), b"");
        // a file that ends without one stays as it is
        assert_eq!(strip_final_newline(b"abc"), b"abc");
        // inner newlines are never touched
        assert_eq!(strip_final_newline(b"a\nb\n"), b"a\nb");
    }
}
