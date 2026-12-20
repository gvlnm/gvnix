//! The input corpus (06 §6): committed small files plus deterministic generated ones.

use anyhow::{Result, bail};
use std::io::Write;
use std::path::PathBuf;

pub const COMMITTED: &[&str] = &[
    "empty",
    "one-line",
    "no-trailing-nl",
    "crlf",
    "utf8-multibyte",
    "invalid-utf8",
    "nul-bytes",
    "csv-sample",
    "jsonl-sample",
];
pub const GENERATED: &[&str] = &[
    "random-1mib",
    "random-1mib-x100",
    "numbers-1e6",
    "numbers-fields-1e6",
    "numbers-si-1e6",
    "sorted-dups-1e6",
    "jsonl-1e6",
    "long-line-64mib",
    "1g-lines",
    "log-1gb",
    "tree",
    "tree-10k",
    "dir-100k",
    "tree-200k",
    "locate-200k",
];

fn generated_dir() -> PathBuf {
    crate::ws::target_dir().join("ubox-corpus")
}

/// Path of corpus item `name`, generating it first if needed.
pub fn path(name: &str) -> Result<PathBuf> {
    if COMMITTED.contains(&name) {
        return Ok(crate::ws::root().join("tests/corpus").join(name));
    }
    if !GENERATED.contains(&name) {
        bail!("unknown corpus item '{name}' (known: {COMMITTED:?} {GENERATED:?})");
    }
    let p = generated_dir().join(name);
    if !p.exists() {
        generate(name)?;
    }
    Ok(p)
}

/// xorshift64*: deterministic, dependency-free.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

fn text_lines(target: u64, seed: u64, w: &mut impl Write) -> Result<()> {
    const WORDS: &[&str] = &[
        "alpha",
        "beta",
        "gamma",
        "delta",
        "ERROR",
        "WARN",
        "info",
        "debug",
        "/var/log/x",
        "42",
        "3.14",
        "caf\u{e9}",
        "",
        "\t",
        "the",
        "quick",
        "brown",
        "fox",
    ];
    let mut r = Rng(seed);
    let mut n = 0u64;
    while n < target {
        let words = 1 + r.next() % 12;
        let mut line = String::new();
        for i in 0..words {
            if i > 0 {
                line.push(' ');
            }
            line.push_str(WORDS[(r.next() % WORDS.len() as u64) as usize]);
        }
        line.push('\n');
        n += line.len() as u64;
        w.write_all(line.as_bytes())?;
    }
    Ok(())
}

pub fn generate(name: &str) -> Result<()> {
    let dir = generated_dir();
    std::fs::create_dir_all(&dir)?;
    let p = dir.join(name);
    let tmp = dir.join(format!(".{name}.tmp"));
    match name {
        "random-1mib" => {
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            text_lines(1 << 20, 0x9e37_79b9_7f4a_7c15, &mut w)?;
            w.flush()?;
        }
        "random-1mib-x100" => {
            // `cat {corpus:random-1mib}x100` as one file, for `stdin:` benchmarks (tee).
            let one = std::fs::read(path("random-1mib")?)?;
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            for _ in 0..100 {
                w.write_all(&one)?;
            }
            w.flush()?;
        }
        "1g-lines" => {
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            text_lines(1 << 30, 0x0123_4567_89ab_cdef, &mut w)?;
            w.flush()?;
        }
        "log-1gb" => {
            // grep's benchmark (card §10 `grep ERROR {corpus:log-1gb}`): a 1 GiB service
            // log, text throughout, deterministic. Every 512th line is a WARN and every
            // 4096th an ERROR, so `grep ERROR` finds some 260 000 lines in it: the bench
            // measures a search that matches, not one that misses.
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            let (mut written, mut i) = (0u64, 0u64);
            while written < 1 << 30 {
                i += 1;
                let level = if i % 4096 == 0 {
                    "ERROR"
                } else if i % 512 == 0 {
                    "WARN"
                } else {
                    "INFO"
                };
                let mut line = Vec::new();
                writeln!(
                    &mut line,
                    "{} svc{} {} request {i} done in {} ms",
                    1_767_225_600_000u64 + i,
                    i % 7,
                    level,
                    (i * 37) % 1000
                )?;
                written += line.len() as u64;
                w.write_all(&line)?;
            }
            w.flush()?;
        }
        "numbers-1e6" => {
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            for i in 1..=1_000_000u32 {
                writeln!(w, "{i}")?;
            }
            w.flush()?;
        }
        // numfmt's benchmarks (spec card §10): the lines `seq 1000000 | sed 's/$/ x 2048/'`
        // and `… | sed 's/$/K/'` print, as files, so the row times numfmt alone and not a
        // pipeline whose every extra stage pays gvnix's per-process start-up (job 242)
        "numbers-fields-1e6" => {
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            for i in 1..=1_000_000u32 {
                writeln!(w, "{i} x 2048")?;
            }
            w.flush()?;
        }
        "numbers-si-1e6" => {
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            for i in 1..=1_000_000u32 {
                writeln!(w, "{i}K")?;
            }
            w.flush()?;
        }
        "sorted-dups-1e6" => {
            // uniq's benchmarks (spec card §10): sorted lines in runs of 1-19 equal lines
            // (about ten on average), ~1e6 lines, deterministic
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            let mut rng = Rng(0x5eed_1e6d_0bb5_7a11);
            let (mut k, mut n) = (0u32, 0u32);
            while n < 1_000_000 {
                let run = 1 + (rng.next() % 19) as u32;
                for _ in 0..run {
                    writeln!(w, "{k:06} the quick brown fox {}", k % 13)?;
                }
                n += run;
                k += 1;
            }
            w.flush()?;
        }
        "jsonl-1e6" => {
            // a log-like stream for `from` (G10): ~70 MB, deterministic
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            let levels = ["INFO", "INFO", "INFO", "WARN", "ERROR"];
            for i in 1..=1_000_000u32 {
                writeln!(
                    w,
                    "{{\"ts\":{},\"level\":\"{}\",\"service\":\"svc{}\",\"msg\":\"request {i} done\",\"ms\":{}}}",
                    1_767_225_600_000u64 + u64::from(i),
                    levels[i as usize % levels.len()],
                    i % 7,
                    (i * 37) % 1000
                )?;
            }
            w.flush()?;
        }
        "long-line-64mib" => {
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            let chunk = [b'x'; 1 << 16];
            for _ in 0..1024 {
                w.write_all(&chunk)?;
            }
            w.write_all(b"\n")?;
            w.flush()?;
        }
        "tree" => {
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(tmp.join("sub/deeper"))?;
            for (f, c) in [
                ("a.txt", "a\n"),
                ("with space.txt", "s\n"),
                ("-leading-dash", "d\n"),
                ("new\nline", "n\n"),
                ("sub/b.log", "b\n"),
                ("sub/deeper/c", "c\n"),
            ] {
                std::fs::write(tmp.join(f), c)?;
            }
            crate::platform::make_tree_specials(&tmp)?;
        }
        // ls's benchmarks (spec card §10): a tree of 10 000 files in 100 directories of 10
        // subdirectories, and one directory of 100 000 entries; empty files, fixed names
        "tree-10k" => {
            let _ = std::fs::remove_dir_all(&tmp);
            for d in 0..100 {
                for s in 0..10 {
                    let sub = tmp.join(format!("d{d:03}/s{s}"));
                    std::fs::create_dir_all(&sub)?;
                    for f in 0..10 {
                        std::fs::write(sub.join(format!("file{f}.txt")), b"")?;
                    }
                }
            }
        }
        // the query-memory benchmarks (api-0.72): 200 000 files in 200 directories of 10
        // subdirectories, with sizes and mtimes that differ (sparse files: no disk use), so
        // that sorting by size or by time is real work
        "tree-200k" => {
            let _ = std::fs::remove_dir_all(&tmp);
            let mut x = 0x2545_f491_4f6c_dd1du64;
            for d in 0..200 {
                for s in 0..10 {
                    let sub = tmp.join(format!("d{d:03}/s{s}"));
                    std::fs::create_dir_all(&sub)?;
                    for f in 0..100 {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        let file = std::fs::File::create(sub.join(format!("file-{f:03}.dat")))?;
                        file.set_len(x % (1 << 20))?;
                        let t = std::time::UNIX_EPOCH
                            + std::time::Duration::from_secs(1_600_000_000 + x % 100_000_000);
                        file.set_modified(t)?;
                    }
                }
            }
        }
        // locate's G10 (card §10: `locate PATTERN` over a 200k-path database):
        // the database is built the way `updatedb`'s own row builds one — the
        // release `gvnix updatedb` over `tree-200k`, whose names, sizes and
        // mtimes are fixed — so every corpus build hands out the same ~30 MB
        // snapshot (`-o` fixes the file's name; a query never depends on the
        // clock). It needs the release binary, which is why it is in LARGE:
        // `xtask corpus` leaves it out unless the caller asks.
        "locate-200k" => {
            let tree = path("tree-200k")?;
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp)?;
            let db = tmp.join("db.sqlite");
            let out = std::process::Command::new(crate::ws::gvnix_bin_release()?)
                .args(["updatedb", "-U"])
                .arg(&tree)
                .args(["-o"])
                .arg(&db)
                .output()?;
            anyhow::ensure!(
                out.status.success(),
                "gvnix updatedb over tree-200k failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        "dir-100k" => {
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp)?;
            for f in 0..100_000 {
                std::fs::write(tmp.join(format!("entry-{f:06}")), b"")?;
            }
        }
        _ => bail!("not a generated corpus item: {name}"),
    }
    std::fs::rename(&tmp, &p)?;
    Ok(())
}

/// The generated items `cargo xtask corpus` leaves out unless the caller asks for the
/// large set (`generate_all(true)`): about a gigabyte each, or — like `locate-200k` —
/// needing the release binary to build.
const LARGE: &[&str] = &["1g-lines", "log-1gb", "locate-200k"];

pub fn generate_all(include_large: bool) -> Result<()> {
    for g in GENERATED {
        if LARGE.contains(g) && !include_large {
            continue;
        }
        let p = path(g)?;
        println!("{}", p.display());
    }
    Ok(())
}

/// Replaces `{corpus:<name>}` in `s` with corpus paths.
pub fn expand(s: &str) -> Result<String> {
    let re = regex::Regex::new(r"\{corpus:([a-z0-9-]+)\}")?;
    let mut out = String::new();
    let mut last = 0;
    for c in re.captures_iter(s) {
        let m = c.get(0).map(|m| m.range()).unwrap_or(0..0);
        out.push_str(&s[last..m.start]);
        out.push_str(&path(&c[1])?.display().to_string());
        last = m.end;
    }
    out.push_str(&s[last..]);
    Ok(out)
}
