//! The run (spec card §6): read each pid's maps (and smaps) with [`RunCtx::proc_read`],
//! render the format the arguments picked, and set the exit code the reference sets.
//!
//! The formulas are the vendored uutils/procps ones (uu/pmap/src/pmap.rs), which match
//! procps-ng 4.0.4 on every format the card keeps (measured with `cargo xtask gnu-run
//! pmap -- <args>`, card §7). The exit code is the reference's (card §7.2): a pid whose
//! command line cannot be read prints nothing and sets 42 (the next pid still runs); a
//! format whose file cannot be read or parsed prints what it had and sets 1.
//!
//! The data rows are the card's schema (one row per mapping, `pid`/`address`/`kbytes`/
//! `mode`/`mapping`, plus `rss`/`dirty` with `-x`); the header line, the column headers
//! and the trailers are side rows ([`crate::schema::line_schema`]), and so are the data
//! lines of `-d` and `-X`/`-XX`, which carry fields the schema does not (NOTES.md).

use std::io;
use std::sync::Arc;

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{ProcInfo, Want};

use crate::args::{Display, Format, PmapArgs, USAGE};
use crate::schema;
use crate::upstream::{
    MapLine, PmapConfig, SmapTable, parse_map_line, parse_smaps, pmap_field_name,
};

/// The exit code a run ends with: the OR of the reference's codes (review round 1, job
/// 293 item 2, pmap.c's `ret |= one_proc(…)`): 1 when a maps/smaps of a pid could not be
/// read or parsed, 42 when a pid is missing, 43 when both happened. The reference keeps
/// the last code only in its last pid; the OR is what the codes mean.
struct RunState {
    code: u8,
}

impl RunState {
    fn new() -> Self {
        RunState { code: 0 }
    }
}

/// The field ids the rows are set by, resolved once.
struct Ids {
    pid: FieldId,
    address: FieldId,
    kbytes: FieldId,
    rss: FieldId,
    dirty: FieldId,
    mode: FieldId,
    mapping: FieldId,
}

fn ids(s: &Schema) -> Result<Ids, RunError> {
    let f = |n: &str| {
        s.field_id(n)
            .ok_or_else(|| RunError::Other(format!("the schema does not define {n:?}")))
    };
    Ok(Ids {
        pid: f("pid")?,
        address: f("address")?,
        kbytes: f("kbytes")?,
        rss: f("rss")?,
        dirty: f("dirty")?,
        mode: f("mode")?,
        mapping: f("mapping")?,
    })
}

pub fn run(a: &PmapArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let data = schema::with_present(a.format == Format::Extended)
        .map_err(|e| RunError::Other(e.to_string()))?;
    let line = schema::line_schema();
    let ids = ids(&data)?;
    if a.ignored_r {
        // `-r` (pmap.c 1060-1061): the reference warns while it reads the options; the
        // error paths of `args::parse` carry the same line, a run prints it here.
        let _ = io
            .err()
            .line(b"pmap: option -r is ignored as SunOS compatibility");
    }
    if a.display == Some(Display::Help) {
        // Review round 2, job 316 item 3: `-h`/`--help` print the usage text on stdout
        // and exit 0 — measured byte for byte the no-operand usage error's text
        // (`pmap -h`, `-hx`, `-h 1`, `--help` all identical). The core's clap help is
        // not procps's, so `command()` disables it and `parse()` records the request.
        let text = format!("\n{USAGE}");
        if io.out().bytes(text.as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }
    let mut st = RunState::new();
    for &pid in &a.pids {
        // A pid that cannot be read prints nothing at all and sets 42; the next pid
        // still runs (uu/pmap/src/pmap.rs `uumain`, measured `pmap 1 999999`).
        let info = match ctx.process(pid, Want::LEAN) {
            Ok(Some(info)) => info,
            _ => {
                st.code |= 42;
                continue;
            }
        };
        // The header line: `{tgid}:   {cmdline}` (review round 1, job 293 item 3):
        // the pid is printed as the thread group id from `/proc/<pid>/status` (the
        // pids library's `PIDS_ID_TGID`, falling back to the pid itself), and the
        // command line is procps's escaped one (`src/pids.c`'s `read_unvectored`).
        let tgid = read_tgid(ctx, pid).unwrap_or(pid);
        let cmdline = header_cmdline(&info);
        io.out().side_row(
            &line,
            vec![Value::Str(format!("{tgid}:   {cmdline}").into())],
        );
        if emit(a, ctx, io, tgid, &data, &line, &ids).is_err() {
            st.code |= 1;
        }
    }
    Ok(Status::code(st.code))
}

/// The thread group id of one pid: `Tgid:` from `/proc/<pid>/status` (the pids library's
/// `PIDS_ID_TGID`); `None` when the status cannot be read, and the run prints the pid.
fn read_tgid(ctx: &mut RunCtx, pid: u32) -> Option<u32> {
    let status = ctx.proc_read(format!("{pid}/status")).ok()?;
    let text = String::from_utf8_lossy(&status); // lint: allow(lossy) key/value scan
    for l in text.lines() {
        if let Some(rest) = l.strip_prefix("Tgid:") {
            return rest.trim().parse().ok();
        }
    }
    None
}

/// procps `escape_str`: control characters print as `?` (`applets/ps/src/cols.rs`).
fn escape(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

/// The header command line of one process: the arguments joined by blanks, a newline a
/// blank too, other control characters `?`, and procps's `?` for every byte that is not
/// part of a valid UTF-8 character (procps's `read_unvectored` + `escape_str` in a
/// UTF-8 locale; review round 2, job 316 item 2 — valid multi-byte characters stay,
/// each invalid byte becomes its own `?`, so `from_utf8_lossy` alone would fold a
/// truncated sequence like `\xe2\x82` into one `?` where procps prints two). An empty
/// command line shows `[comm]`, a zombie's `[comm] <defunct>`. The library read the file
/// at most `CMDLINE_CAP` bytes, and the header is cut there too (job 293 item 3).
fn header_cmdline(info: &ProcInfo) -> String {
    let mut joined = String::new();
    for (i, arg) in info.args.iter().enumerate() {
        if i > 0 {
            joined.push(' ');
        }
        for chunk in arg.as_encoded_bytes().utf8_chunks() {
            for c in chunk.valid().chars() {
                // control characters are `?` (escape_str); a newline is a blank
                joined.push(match c {
                    '\n' => ' ',
                    c if c.is_control() => '?',
                    c => c,
                });
            }
            // one `?` per byte of an invalid sequence, as procps does
            for _ in chunk.invalid() {
                joined.push('?');
            }
        }
    }
    let s = if joined.is_empty() {
        let comm = escape(&info.comm);
        if info.state == 'Z' {
            format!("[{comm}] <defunct>")
        } else {
            format!("[{comm}]")
        }
    } else {
        joined
    };
    let mut s = s;
    if s.len() > CMDLINE_CAP {
        let mut end = CMDLINE_CAP;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

/// The library's read limit for a command line (`src/pids.c`): the header is cut at it.
const CMDLINE_CAP: usize = 131_071;

/// One pid's mapping table in the format the arguments picked. The files are opened
/// through the thread group id (`/proc/<tgid>/maps`, pmap.c 557 and 561), which the
/// header and the rows' `pid` field print too.
fn emit(
    a: &PmapArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    tgid: u32,
    data: &Arc<Schema>,
    line: &Arc<Schema>,
    ids: &Ids,
) -> io::Result<()> {
    let config = PmapConfig {
        quiet: a.quiet,
        show_path: a.show_path,
        range_low: a.range_low,
        range_high: a.range_high,
        ..PmapConfig::default()
    };
    match a.format {
        Format::Default => emit_default(ctx, io, tgid, data, line, ids, &config),
        Format::Extended => emit_extended(ctx, io, tgid, data, line, ids, &config),
        Format::Device => emit_device(ctx, io, tgid, data, line, ids, &config),
        Format::More | Format::Most => {
            emit_custom(ctx, io, tgid, line, ids, &config, a.format == Format::Most)
        }
    }
}

/// One parsed mapping line and the mapping column procps would print for it.
struct ParsedMap<'a> {
    line: &'a MapLine,
    mapping: String,
}

/// The maps file of one pid as text; a read failure (or a missing file) is the pid's
/// error before anything of the format prints (job 293 item 5: the reference's `fopen`
/// comes before its column header).
fn read_maps(ctx: &mut RunCtx, pid: u32) -> io::Result<String> {
    let contents = ctx.proc_read(format!("{pid}/maps"))?;
    Ok(String::from_utf8_lossy(&contents).into_owned()) // lint: allow(lossy) display text
}

/// The maps file of one pid, parsed line by line; the callback gets each line inside
/// the range. A line that does not parse ends the pid's output (uu/pmap/src/pmap.rs
/// `process_maps`: the `?` stops the loop, the rows before it stay).
fn maps_of<F>(ctx: &mut RunCtx, tgid: u32, config: &PmapConfig, mut f: F) -> io::Result<()>
where
    F: FnMut(ParsedMap<'_>),
{
    let text = read_maps(ctx, tgid)?;
    for line in text.lines() {
        let parsed = parse_map_line(line)?;
        if parsed.address.is_within_range(config) {
            f(ParsedMap {
                line: &parsed,
                mapping: parsed.parse_mapping(config),
            });
        }
    }
    Ok(())
}

/// One data row: the card's fields, set through the stage's masked schema.
fn data_row(
    io: &mut StageIo,
    ids: &Ids,
    pid_num: u64,
    address: u64,
    kbytes: u64,
    mode: &str,
    mapping: &str,
) {
    let mut row = io.out().row();
    row = row
        .set(ids.pid, pid_num)
        .set(ids.address, address)
        .set(ids.kbytes, kbytes)
        .set(ids.mode, mode.to_string())
        // The row's value is the display text with the reference's padding off (job 293
        // nit): `[ anon ]`, not `"  [ anon ]"`. The text lines keep the padding.
        .set(ids.mapping, mapping.trim().to_string());
    let _ = row.emit();
}

/// `pmap PID`: the address, size, mode and mapping columns and the ` total  NNNNK`
/// trailer (uu/pmap/src/pmap.rs `output_default_format`).
fn emit_default(
    ctx: &mut RunCtx,
    io: &mut StageIo,
    tgid: u32,
    data: &Arc<Schema>,
    line: &Arc<Schema>,
    ids: &Ids,
    config: &PmapConfig,
) -> io::Result<()> {
    let mut total = 0u64;
    maps_of(ctx, tgid, config, |m| {
        data_row(
            io,
            ids,
            u64::from(tgid),
            m.line.address.low,
            m.line.size_in_kb,
            &m.line.perms.mode(),
            &m.mapping,
        );
        total += m.line.size_in_kb;
    })?;
    if !config.quiet {
        io.out().side_row(
            line,
            vec![Value::Str(format!(" total {total:>16}K").into())],
        );
    }
    let _ = data;
    Ok(())
}

/// `pmap -x PID`: the smaps numbers; the `rss` and `dirty` fields the card adds (§4.1)
/// and the `total kB` footer (uu/pmap/src/pmap.rs `output_extended_format`).
fn emit_extended(
    ctx: &mut RunCtx,
    io: &mut StageIo,
    tgid: u32,
    data: &Arc<Schema>,
    line: &Arc<Schema>,
    ids: &Ids,
    config: &PmapConfig,
) -> io::Result<()> {
    // The table is read and parsed first: a failure prints nothing at all, not even the
    // column header (uu/pmap/src/pmap.rs `output_extended_format`).
    let table = read_smaps(ctx, tgid)?;
    if !config.quiet {
        io.out().side_row(
            line,
            vec![Value::Str(
                "Address           Kbytes     RSS   Dirty Mode  Mapping".into(),
            )],
        );
    }
    let pid_num = u64::from(tgid);
    let mut total_size = 0u64;
    let mut total_rss = 0u64;
    let mut total_dirty = 0u64;
    for entry in &table.entries {
        if !entry.map_line.address.is_within_range(config) {
            continue;
        }
        let dirty = entry.shared_dirty_in_kb + entry.private_dirty_in_kb;
        let mut row = io.out().row();
        row = row
            .set(ids.pid, pid_num)
            .set(ids.address, entry.map_line.address.low)
            .set(ids.kbytes, entry.map_line.size_in_kb)
            .set(ids.rss, entry.rss_in_kb)
            .set(ids.dirty, dirty)
            .set(ids.mode, entry.map_line.perms.mode().to_string())
            // The row's value: the display text without procps's padding (data_row).
            .set(
                ids.mapping,
                entry.map_line.parse_mapping(config).trim().to_string(),
            );
        let _ = row.emit();
        total_size += entry.map_line.size_in_kb;
        total_rss += entry.rss_in_kb;
        total_dirty += dirty;
    }
    if !config.quiet {
        io.out().side_row(
            line,
            vec![Value::Str(
                "---------------- ------- ------- ------- ".into(),
            )],
        );
        io.out().side_row(
            line,
            vec![Value::Str(
                format!("total kB         {total_size:>7} {total_rss:>7} {total_dirty:>7}").into(),
            )],
        );
    }
    let _ = data;
    Ok(())
}

/// `pmap -d PID`: the offset and device columns and the `mapped: …` footer
/// (uu/pmap/src/pmap.rs `output_device_format`). The line carries fields the card's
/// schema does not, so it goes out as a side row and the data row keeps the default
/// fields (NOTES.md).
fn emit_device(
    ctx: &mut RunCtx,
    io: &mut StageIo,
    tgid: u32,
    data: &Arc<Schema>,
    line: &Arc<Schema>,
    ids: &Ids,
    config: &PmapConfig,
) -> io::Result<()> {
    // The maps are read and parsed before the column header prints (job 293 item 5):
    // the reference's `fopen` (one_proc, pmap.c 561) comes first, so an unreadable
    // maps leaves only the pid's header line and exit 1.
    let text = read_maps(ctx, tgid)?;
    let mut rows = Vec::new();
    let mut failed = false;
    for text_line in text.lines() {
        match parse_map_line(text_line) {
            Ok(parsed) if parsed.address.is_within_range(config) => rows.push(parsed),
            Ok(_) => {}
            Err(_) => {
                // A line that does not parse ends the pid's output after the rows
                // before it (maps_of, above).
                failed = true;
                break;
            }
        }
    }
    if !config.quiet {
        io.out().side_row(
            line,
            vec![Value::Str(
                "Address           Kbytes Mode  Offset           Device    Mapping".into(),
            )],
        );
    }
    let mut total_mapped = 0u64;
    let mut total_writeable_private = 0u64;
    let mut total_shared = 0u64;
    let pid_num = u64::from(tgid);
    for m_line in &rows {
        let mapping = m_line.parse_mapping(config);
        io.out().side_row(
            line,
            vec![Value::Str(
                format!(
                    "{} {:>7} {} {:0>16} {} {}",
                    m_line.address.zero_pad(),
                    m_line.size_in_kb,
                    &m_line.perms.mode(),
                    m_line.offset,
                    m_line.device.device(),
                    mapping
                )
                .into(),
            )],
        );
        data_row(
            io,
            ids,
            pid_num,
            m_line.address.low,
            m_line.size_in_kb,
            &m_line.perms.mode(),
            &mapping,
        );
        total_mapped += m_line.size_in_kb;
        if m_line.perms.writable && !m_line.perms.shared {
            total_writeable_private += m_line.size_in_kb;
        }
        if m_line.perms.shared {
            total_shared += m_line.size_in_kb;
        }
    }
    if !config.quiet {
        io.out().side_row(
            line,
            vec![Value::Str(format!(
                "mapped: {total_mapped}K    writeable/private: {total_writeable_private}K    shared: {total_shared}K"
            ).into())],
        );
    }
    let _ = data;
    if failed {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unparsable maps line",
        ));
    }
    Ok(())
}

/// `pmap -X PID` and `pmap -XX PID`: the smaps field table
/// (uu/pmap/src/pmap.rs `output_custom_format`). Every line carries fields the card's
/// schema does not, so the lines go out as side rows and the data rows keep the default
/// fields (NOTES.md). The range does not filter here (uu/pmap: the option applies to the
/// default, extended or device formats only, yet raises no error).
fn emit_custom(
    ctx: &mut RunCtx,
    io: &mut StageIo,
    tgid: u32,
    line: &Arc<Schema>,
    ids: &Ids,
    config: &PmapConfig,
    most: bool,
) -> io::Result<()> {
    let mut config = config.clone();
    if most {
        config.set_most_extended();
    } else {
        config.set_more_extended();
    }
    let mut table = read_smaps(ctx, tgid)?;
    // An empty smaps prints nothing after the pid's header line (job 293 item 4b):
    // no column header, no `====` rule, no zero totals — the kernel threads and the
    // zombies have no smaps, and the reference's `print_extended_maps` reads zero
    // mappings and prints nothing.
    if table.entries.is_empty() {
        return Ok(());
    }
    if !config.quiet {
        // With the column headers the widths grow by the headers and the totals
        // (procps pmap.c 412-432; job 293 item 4a, corrected job 316 item 1); with `-q`
        // they are the values' own, which the parser keeps (pmap.c 388-393).
        table.info.finalize_widths();
    }
    if !table.info.has_ksm {
        config.disable_field(pmap_field_name::KSM);
    }
    if !table.info.has_protection_key {
        config.disable_field(pmap_field_name::PROTECTION_KEY);
    }

    // Header
    if !config.quiet {
        let mut head = format!(
            "{:>width$} ",
            pmap_field_name::ADDRESS,
            width = table.info.get_width(pmap_field_name::ADDRESS)
        );
        // The reference mutates `quiet` here: any field that needs a footer keeps the
        // footer alive (uu/pmap/src/pmap.rs `output_custom_format`).
        config.quiet = true;
        for field_name in config.get_field_list() {
            if config.is_enabled(field_name) {
                if config.needs_footer(field_name) {
                    config.quiet = false;
                }
                head += &format!(
                    "{:>width$} ",
                    field_name,
                    width = table.info.get_width(field_name)
                );
            }
        }
        if config.is_enabled(pmap_field_name::MAPPING) {
            head += pmap_field_name::MAPPING;
        }
        io.out().side_row(line, vec![Value::Str(head.into())]);
    }

    // Main
    let pid_num = u64::from(tgid);
    for entry in &table.entries {
        let mut row_line = format!(
            "{:>width$} ",
            entry.get_field(pmap_field_name::ADDRESS),
            width = table.info.get_width(pmap_field_name::ADDRESS)
        );
        for field_name in config.get_field_list() {
            if config.is_enabled(field_name) {
                row_line += &format!(
                    "{:>width$} ",
                    entry.get_field(field_name),
                    width = table.info.get_width(field_name)
                );
            }
        }
        if config.is_enabled(pmap_field_name::MAPPING) {
            row_line += &entry.map_line.parse_mapping(&config);
        }
        io.out().side_row(line, vec![Value::Str(row_line.into())]);
        data_row(
            io,
            ids,
            pid_num,
            entry.map_line.address.low,
            entry.map_line.size_in_kb,
            &entry.map_line.perms.mode(),
            &entry.map_line.parse_mapping(&config),
        );
    }

    // Footer
    if !config.quiet {
        // Separator
        let mut sep = format!(
            "{:>width$} ",
            "",
            width = table.info.get_width(pmap_field_name::ADDRESS)
        );
        for field_name in config.get_field_list() {
            if config.is_enabled(field_name) && field_name != pmap_field_name::VMFLAGS {
                if config.needs_footer(field_name) {
                    sep += &format!("{:=>width$} ", "", width = table.info.get_width(field_name));
                } else {
                    sep += &format!("{:>width$} ", "", width = table.info.get_width(field_name));
                }
            }
        }
        io.out().side_row(line, vec![Value::Str(sep.into())]);

        // Total values
        let mut total = format!(
            "{:>width$} ",
            "",
            width = table.info.get_width(pmap_field_name::ADDRESS)
        );
        for field_name in config.get_field_list() {
            if config.is_enabled(field_name) && field_name != pmap_field_name::VMFLAGS {
                if config.needs_footer(field_name) {
                    total += &format!(
                        "{:>width$} ",
                        table.info.get_total(field_name),
                        width = table.info.get_width(field_name)
                    );
                } else {
                    total += &format!("{:>width$} ", "", width = table.info.get_width(field_name));
                }
            }
        }
        io.out()
            .side_row(line, vec![Value::Str(format!("{total}KB ").into())]);
    }
    Ok(())
}

/// The smaps file of one pid, parsed (uu/pmap/src/pmap.rs `get_smap_table`); a parse
/// failure is the run's format error (exit 1), like any other read failure.
fn read_smaps(ctx: &mut RunCtx, pid: u32) -> io::Result<SmapTable> {
    let contents = ctx.proc_read(format!("{pid}/smaps"))?;
    let text = String::from_utf8_lossy(&contents);
    parse_smaps(&text).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("pmap: failed to parse smaps: {e}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::run_env;

    /// The fixture tree every in-process run reads instead of `/proc`
    /// (`GVNIX_TEST_PROC`, `gvnix_sys::process_source_at`).
    fn run_fixture(tree: &str, args: &[&str]) -> (String, String, u8) {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pmap/");
        let root = format!("{root}{tree}");
        let out = run_env::<crate::Pmap>(args, b"", &[("GVNIX_TEST_PROC", root.as_str())]);
        (
            String::from_utf8_lossy(&out.stdout).into_owned(), // lint: allow(lossy) test output
            String::from_utf8_lossy(&out.stderr).into_owned(), // lint: allow(lossy) test output
            out.code,
        )
    }

    /// The default format over the fixture: the header line, one data row per mapping
    /// and the ` total  NNNNK` trailer (the goldens pin the bytes; this pins the shape
    /// and the exit code).
    #[test]
    fn default_format_over_the_fixture() {
        let (out, err, code) = run_fixture("proc", &["1"]);
        assert_eq!(code, 0, "stderr: {err}");
        assert!(out.starts_with("1:   /bin/sh -c echo hi\n"), "{out}");
        assert!(out.contains("r---- sh\n"), "{out}");
        assert!(out.ends_with(&format!(" total {:>16}K\n", 52)), "{out}");
    }

    /// `-x`: the Kbytes/RSS/Dirty columns and the `total kB` footer.
    #[test]
    fn extended_format_over_the_fixture() {
        let (out, err, code) = run_fixture("proc", &["-x", "1"]);
        assert_eq!(code, 0, "stderr: {err}");
        assert!(
            out.contains("Address           Kbytes     RSS   Dirty Mode  Mapping\n"),
            "{out}"
        );
        assert!(out.contains("total kB"), "{out}");
    }

    /// `-d`: the Offset/Device columns and the `mapped: …` footer.
    #[test]
    fn device_format_over_the_fixture() {
        let (out, err, code) = run_fixture("proc", &["-d", "1"]);
        assert_eq!(code, 0, "stderr: {err}");
        assert!(
            out.contains("Address           Kbytes Mode  Offset           Device    Mapping\n"),
            "{out}"
        );
        assert!(out.contains("mapped:"), "{out}");
        assert!(out.contains("writeable/private:"), "{out}");
    }

    /// `-X` and `-XX`: the smaps field table and the `KB ` footer.
    #[test]
    fn custom_formats_over_the_fixture() {
        for flag in ["-X", "-XX"] {
            let (out, err, code) = run_fixture("proc", &[flag, "1"]);
            assert_eq!(code, 0, "stderr: {err}");
            assert!(out.contains("Address Perm   Offset"), "{out} {flag}");
            assert!(
                out.ends_with(
                    "KB 
"
                ) || out.contains(" KB \n"),
                "{out} {flag}"
            );
        }
    }

    /// `-q`: the column header and the trailer go; the `pid:   cmdline` line stays
    /// (measured: procps prints it unconditionally).
    #[test]
    fn quiet_drops_the_trailer() {
        let (out, err, code) = run_fixture("proc", &["-q", "1"]);
        assert_eq!(code, 0, "stderr: {err}");
        assert!(out.starts_with("1:   /bin/sh -c echo hi\n"), "{out}");
        assert!(!out.contains(" total "), "{out}");
    }

    /// `-p`: the mapping column keeps its full path.
    #[test]
    fn show_path_keeps_the_path() {
        let (out, err, code) = run_fixture("proc", &["-p", "1"]);
        assert_eq!(code, 0, "stderr: {err}");
        assert!(out.contains("/bin/sh\n"), "{out}");
    }

    /// `-A`: only the mappings inside the range stay; a range around the first mapping
    /// keeps exactly it.
    #[test]
    fn range_filters_the_rows() {
        // 0000555555554000-0000555555556000: the first mapping alone.
        let (out, err, code) = run_fixture("proc", &["-A", "555555554000,555555556000", "1"]);
        assert_eq!(code, 0, "stderr: {err}");
        assert!(out.contains("555555554000"), "{out}");
        assert!(!out.contains("ld-linux"), "{out}");
    }

    /// Pitfall 4 (card §7): a pid whose command line cannot be read prints nothing and
    /// sets 42; the next pid still runs.
    #[test]
    fn missing_pid_is_42_and_the_next_runs() {
        let (out, err, code) = run_fixture("proc", &["999999", "1"]);
        assert_eq!(code, 42, "stderr: {err}");
        assert!(out.starts_with("1:   /bin/sh -c echo hi\n"), "{out}");
        assert_eq!(err, "");
    }

    /// A `-x` whose smaps cannot be read prints nothing at all for the pid and sets 1
    /// (uu/pmap `output_extended_format` reads the table first).
    #[test]
    fn extended_without_smaps_is_1() {
        let (out, _err, code) = run_fixture("proc-nosmaps", &["-x", "1"]);
        assert_eq!(code, 1);
        assert_eq!(out, "1:   /bin/sh -c echo hi\n", "{out}");
    }

    /// A maps line that does not parse ends the pid's table: the rows before it stay,
    /// the run sets 1 (uu/pmap `process_maps`: the `?` stops the loop).
    #[test]
    fn unparseable_maps_line_sets_1() {
        let (out, _err, code) = run_fixture("proc-bad", &["1"]);
        assert_eq!(code, 1);
        assert!(out.starts_with("1:   /bin/sh -c echo hi\n"), "{out}");
        assert!(!out.contains(" total "), "{out}");
    }

    /// Card §7.2's exit codes: 42 for a pid whose command line cannot be read, 1 for a
    /// format that cannot be read or parsed. `run()` needs a `RunCtx`, so the codes are
    /// pinned in the golden suite (`pmap-missing`); this pins the shape of the state.
    #[test]
    fn the_run_state_starts_at_zero() {
        assert_eq!(RunState::new().code, 0);
    }

    /// Review round 1, job 293 item 2: the exit status is the OR of 1 and 42 (pmap.c's
    /// `ret |= one_proc(…)`, `ret |= 42`), not the last code.
    #[test]
    fn the_run_state_ors_the_codes() {
        let mut st = RunState::new();
        st.code |= 1;
        st.code |= 42;
        assert_eq!(st.code, 43);
        let mut st = RunState::new();
        st.code |= 42;
        st.code |= 42;
        assert_eq!(st.code, 42);
        let mut st = RunState::new();
        st.code |= 1;
        st.code |= 1;
        assert_eq!(st.code, 1);
    }

    /// Review round 1, job 293 item 3: the header line is `{tgid}:   {cmdline}` — the
    /// thread group id from `/proc/<pid>/status` (the pid when there is no status) and
    /// procps's escaped command line: a zombie `[comm] <defunct>`, an empty command
    /// line `[comm]`, control characters `?`, a newline a blank, and procps's `?` for
    /// every byte that is not part of a valid UTF-8 character (review round 2, job 316
    /// item 2).
    #[test]
    fn header_lines() {
        let (out, err, code) = run_fixture("proc-header", &["2"]);
        assert_eq!(code, 0, "err: {err}");
        assert!(out.starts_with("2:   [died] <defunct>\n"), "{out}");
        assert!(out.ends_with(&format!(" total {:>16}K\n", 0)), "{out}");

        let (out, _err, code) = run_fixture("proc-header", &["3"]);
        assert_eq!(code, 0);
        assert!(out.starts_with("3:   [agent3]\n"), "{out}");

        let (out, _err, code) = run_fixture("proc-header", &["4"]);
        assert_eq!(code, 0);
        assert!(out.starts_with("4:   /bin/tool a?b\n"), "{out}");

        // The status's Tgid, not the pid, and the maps come from /proc/<tgid>/maps.
        let (out, _err, code) = run_fixture("proc-header", &["5"]);
        assert_eq!(code, 0);
        assert!(out.starts_with("42:   /five\n"), "{out}");

        // An argument that is not valid UTF-8 keeps its good bytes and one `?` per
        // invalid byte (procps's escape_str in a UTF-8 locale; job 316 item 2).
        let (out, _err, code) = run_fixture("proc-header", &["6"]);
        assert_eq!(code, 0);
        assert!(out.starts_with("6:   /bin/tool bad?arg\n"), "{out}");

        // A truncated multi-byte sequence: one `?` per byte of it, not one per sequence
        // (`from_utf8_lossy` would fold `\xe2\x82` into a single `?`).
        let (out, _err, code) = run_fixture("proc-header", &["8"]);
        assert_eq!(code, 0);
        assert!(out.starts_with("8:   /bin/tool a??b\n"), "{out}");

        // A newline inside an argument is a blank.
        let (out, _err, code) = run_fixture("proc-header", &["7"]);
        assert_eq!(code, 0);
        assert!(out.starts_with("7:   /bin/tool line1 line2\n"), "{out}");
    }

    /// Review round 1, job 293 item 4b: an empty smaps (a kernel thread, a zombie)
    /// prints nothing after the pid's header line — no column header, no `====` rule,
    /// no zero totals — and the run stays 0.
    #[test]
    fn empty_smaps_prints_nothing_after_the_header() {
        for args in [
            vec!["-X", "1"],
            vec!["-XX", "1"],
            vec!["-X", "-q", "1"],
            vec!["-X", "-p", "1"],
        ] {
            let (out, err, code) = run_fixture("proc-emptysmaps", &args);
            assert_eq!(code, 0, "{err} {args:?}");
            assert_eq!(out, "1:   /bin/sh -c echo hi\n", "{args:?}: {out}");
        }
    }

    /// Review round 1, job 293 item 5: `-d` reads the maps before its column header —
    /// an unreadable maps leaves only the pid's header line, and the run sets 1.
    #[test]
    fn device_without_maps_prints_only_the_header() {
        let (out, _err, code) = run_fixture("proc-nomaps", &["-d", "1"]);
        assert_eq!(code, 1);
        assert_eq!(out, "1:   /bin/sh -c echo hi\n", "{out}");
    }

    /// Review round 1, job 293 item 7: `-r` warns on stderr and the run continues.
    #[test]
    fn ignored_r_warns_and_runs() {
        let (out, err, code) = run_fixture("proc", &["-r", "1"]);
        assert_eq!(code, 0, "{err}");
        assert_eq!(err, "pmap: option -r is ignored as SunOS compatibility\n");
        assert!(out.starts_with("1:   /bin/sh -c echo hi\n"), "{out}");
        let (out, err, code) = run_fixture("proc", &["-r", "999999"]);
        assert_eq!(code, 42);
        assert_eq!(err, "pmap: option -r is ignored as SunOS compatibility\n");
        assert_eq!(out, "", "{out}");
    }

    /// Review round 1, job 293 item 4a, corrected by review round 2 (job 316 item 1):
    /// with `-q`, the `-X` column widths are the values' own (procps pmap.c 388-393);
    /// without it, they are the headers' and the totals' digits (pmap.c 412-432). The
    /// wide fixture's `Size` values are 7 digits (1048576), so without `-q` the column
    /// is 7 wide — not 8: `integer_width` counts digits, starting at one for zero.
    #[test]
    fn custom_widths() {
        let (out, err, code) = run_fixture("proc-wide", &["-X", "1"]);
        assert_eq!(code, 0, "err: {err}");
        // Without `-q` the widths grow by the headers and the totals' digits (7).
        assert!(out.contains("Size     Rss"), "{out}");
        assert!(
            out.lines().nth(2).is_some_and(
                |l| l.starts_with("0000555555554000 r-xp 00000000  08:01   100 1048576 ")
            ),
            "{out}"
        );
        let (out, _err, code) = run_fixture("proc-wide", &["-X", "-q", "1"]);
        assert_eq!(code, 0);
        // With `-q`: no column headers at all, and the widths are the values' own.
        assert!(
            out.lines()
                .nth(1)
                .is_some_and(|l| l.starts_with("0000555555554000 r-xp 00000000 08:01 100 1048576 ")),
            "{out}"
        );
    }

    /// Review round 2, job 316 item 3: `-h`/`--help` print procps's usage text on
    /// stdout and exit 0 — byte for byte the no-operand usage error's text, measured
    /// against procps-ng 4.0.4.
    #[test]
    fn help_prints_the_usage_on_stdout() {
        for args in [vec!["-h"], vec!["--help"], vec!["-hx"], vec!["-h", "1"]] {
            let (out, err, code) = run_fixture("proc", &args);
            assert_eq!(code, 0, "{err} {:?}", args);
            assert!(err.is_empty(), "{err:?}");
            assert_eq!(out, format!("\n{}", crate::args::USAGE), "{args:?}");
        }
    }
}
