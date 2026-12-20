//! `/etc/updatedb.conf` (§2's "the image's own defaults"), read the way plocate reads it
//! (`plocate-1.1.19/conf.cpp:120-318`): a four-token grammar — a name, `=`, a quoted
//! value, end of line — that dies on the first thing it cannot understand, printing
//! `<file>:<line>: <what>' with the line the token started on, and exit 1.
//!
//! Only four names exist, `PRUNE_BIND_MOUNTS`, `PRUNEFS`, `PRUNENAMES`, `PRUNEPATHS`; the
//! image's file is the reason §2 says the defaults are not the compiled-in ones. A missing
//! file is not an error (`ENOENT` is swallowed, `conf.cpp:210-215`).
//!
//! plocate reads this before the command line, and so does the plan: the command line then
//! either adds to a list the file filled (`-e`, `-f`, `-n`) or replaces it
//! (`--prunepaths`, `--prunefs`, `--prunenames`).

use gvnix_applet_api::prelude::*;

/// What the file said, in the shape plocate keeps it in.
#[derive(Clone, Debug, Default)]
pub struct Config {
    pub prune_bind_mounts: Option<bool>,
    pub prune_names: Vec<String>,
    pub prune_paths: Vec<String>,
    pub prune_fs: Vec<String>,
}

/// Where the file is. plocate has `UPDATEDB_CONF` baked in; gvnix reads it through the
/// stage's filesystem, so a test or a `--chroot` sees the file of its own stage, and
/// `GVNIX_UPDATEDB_CONF` names another file for the tests (spec card §2).
pub const PATH: &str = "/etc/updatedb.conf";

impl Config {
    /// `parse_updatedb_conf`: a file that is not there says nothing at all
    /// (`conf.cpp:206-215`); any other failure to read it is `perror` and exit 1.
    pub fn read(ctx: &RunCtx) -> Result<Config, String> {
        let alt = ctx.env("GVNIX_UPDATEDB_CONF").map(PathBuf::from);
        let path: &Path = alt.as_deref().unwrap_or_else(|| Path::new(PATH));
        let name = path.display().to_string(); // lint: allow(lossy) the file name, in messages
        let r = (|| -> std::io::Result<Vec<u8>> {
            use std::io::Read;
            let mut f = ctx.fs().open_read(path)?;
            let mut b = Vec::new();
            f.read_to_end(&mut b)?;
            Ok(b)
        })();
        match r {
            Ok(b) => parse(&b, &name),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("{name}: {}", gvnix_applet_api::error_text(&e))),
        }
    }

    /// `conf_prepare`'s tail (`conf.cpp:622-638`), which is what §2's lists are once the
    /// file and the command line have been joined: filesystem types upper-cased, every list
    /// sorted with duplicates removed, and the paths then re-sorted as paths.
    pub fn prepare(&mut self) {
        for s in &mut self.prune_fs {
            *s = s.to_ascii_uppercase();
        }
        for l in [&mut self.prune_fs, &mut self.prune_names] {
            l.sort();
            l.dedup();
        }
        crate::prune::sort_paths(&mut self.prune_paths);
    }
}

/// The four names the lexer knows, and nothing else (`conf.cpp:192-200`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Var {
    BindMounts,
    Fs,
    Names,
    Paths,
}

impl Var {
    /// The name as `uc_lex_buf` holds it, which is what a duplicate reports.
    fn name(self) -> &'static str {
        match self {
            Var::BindMounts => "PRUNE_BIND_MOUNTS",
            Var::Fs => "PRUNEFS",
            Var::Names => "PRUNENAMES",
            Var::Paths => "PRUNEPATHS",
        }
    }
    fn of(s: &str) -> Option<Var> {
        match s {
            "PRUNE_BIND_MOUNTS" => Some(Var::BindMounts),
            "PRUNEFS" => Some(Var::Fs),
            "PRUNENAMES" => Some(Var::Names),
            "PRUNEPATHS" => Some(Var::Paths),
            _ => None,
        }
    }
}

/// A token, as `uc_lex` returns one.
enum Tok {
    Eof,
    Eol,
    /// A word that starts with a letter or `_`; the four names above are the ones with a
    /// meaning, and everything else is the `unknown variable:` error.
    Word(String),
    Eq,
    Quoted(String),
    Other(char),
}

/// `parse_updatedb_conf` (`conf.cpp:206-318`).
pub fn parse(text: &[u8], file: &str) -> Result<Config, String> {
    let mut c = Config::default();
    let mut had = [false; 4];
    let mut lx = Lexer::new(text);
    loop {
        let line = lx.line;
        let tok = match lx.next() {
            Tok::Eof => return Ok(c),
            t => t,
        };
        let v = match tok {
            Tok::Eol => continue,
            Tok::Word(w) => match Var::of(&w) {
                Some(v) => v,
                None => return Err(at(file, line, &format!("unknown variable: `{w}'"))),
            },
            t => {
                let _ = t;
                return Err(at(file, line, "variable name expected"));
            }
        };
        if had[v as usize] {
            // The name in the message is the token's own text (`uc_lex_buf`).
            return Err(at(
                file,
                line,
                &format!("variable `{}' was already defined", v.name()),
            ));
        }
        had[v as usize] = true;
        let line2 = lx.line;
        if !matches!(lx.next(), Tok::Eq) {
            return Err(at(file, line2, "`=' expected after variable name"));
        }
        let line3 = lx.line;
        let value = match lx.next() {
            Tok::Quoted(v) => v,
            // a `"' that never closed: the lexer cannot carry on, and neither can plocate
            Tok::Other('"') => return Err(at(file, line3, "missing closing `\"'")),
            _ => return Err(at(file, line3, "value in quotes expected after `='")),
        };
        match v {
            Var::BindMounts => {
                c.prune_bind_mounts = Some(match value.as_str() {
                    "yes" | "1" => true,
                    "no" | "0" => false,
                    bad => {
                        return Err(at(
                            file,
                            line3,
                            &format!("invalid value `{bad}' of PRUNE_BIND_MOUNTS"),
                        ));
                    }
                })
            }
            Var::Fs => split_values(&mut c.prune_fs, &value),
            Var::Names => split_values(&mut c.prune_names, &value),
            Var::Paths => split_values(&mut c.prune_paths, &value),
        }
        let line4 = lx.line;
        match lx.next() {
            Tok::Eol | Tok::Eof => {}
            _ => return Err(at(file, line4, "unexpected data after variable value")),
        }
    }
}

fn at(file: &str, line: usize, msg: &str) -> String {
    format!("{file}:{line}: {msg}")
}

/// `var_add_values` (`conf.cpp:94-111`): the value is a whitespace-separated list; the
/// quoting is the file's, not part of the value, which is how `PRUNENAMES="a\ b"` names a
/// directory with a space in it (`PRUNENAMES` and `PATHS` share the same split).
pub fn split_values(list: &mut Vec<String>, value: &str) {
    list.extend(value.split_ascii_whitespace().map(str::to_string));
}

/// `uc_lex` (`conf.cpp:145-203`): whitespace skipped but a newline kept, `#` to the end of
/// the line, `"` up to the next `"` with nothing else recognised inside it, and a word as
/// long as letters, digits and underscores.
struct Lexer<'a> {
    b: &'a [u8],
    i: usize,
    line: usize,
}

impl<'a> Lexer<'a> {
    fn new(b: &'a [u8]) -> Lexer<'a> {
        Lexer { b, i: 0, line: 1 }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn next(&mut self) -> Tok {
        loop {
            let start = self.line;
            // Whitespace, but a newline is a token of its own.
            while let Some(c) = self.peek() {
                if c == b'\n' {
                    break;
                }
                if !c.is_ascii_whitespace() {
                    break;
                }
                self.i += 1;
            }
            if let Some(c) = self.peek()
                && c == b'#'
            {
                while let Some(ch) = self.peek() {
                    if ch == b'\n' {
                        break;
                    }
                    self.i += 1;
                }
                // The comment falls through into the newline token.
                continue;
            }
            self.line = start;
            return match self.peek() {
                None => Tok::Eof,
                Some(b'\n') => {
                    self.i += 1;
                    // `uc_current_line++` as the newline is consumed: the line a later
                    // token starts on is the one after it.
                    self.line = start + 1;
                    Tok::Eol
                }
                Some(b'=') => {
                    self.i += 1;
                    Tok::Eq
                }
                Some(b'"') => {
                    self.i += 1;
                    let mut s = Vec::new();
                    loop {
                        match self.peek() {
                            None | Some(b'\n') => {
                                // `missing closing `"'` — and this one has no way to carry
                                // on, as plocate exits there and then.
                                return Tok::Other('"');
                            }
                            Some(c) => {
                                self.i += 1;
                                if c == b'"' {
                                    break;
                                }
                                s.push(c);
                            }
                        }
                    }
                    Tok::Quoted(utf8(&s))
                }
                Some(c) if c.is_ascii_alphabetic() || c == b'_' => {
                    let mut s = Vec::new();
                    while let Some(ch) = self.peek() {
                        if !(ch.is_ascii_alphanumeric() || ch == b'_') {
                            break;
                        }
                        s.push(ch);
                        self.i += 1;
                    }
                    Tok::Word(utf8(&s))
                }
                Some(c) => {
                    self.i += 1;
                    Tok::Other(c as char)
                }
            };
        }
    }
}

/// The file's bytes as text: plocate's lexer is 8-bit clean for the values, and a config
/// file that is not UTF-8 has no defined meaning in either program.
fn utf8(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned() // lint: allow(lossy) a config file's value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> Config {
        parse(text.as_bytes(), "/etc/updatedb.conf").expect("a valid file")
    }
    fn bad(text: &str) -> String {
        parse(text.as_bytes(), "/etc/updatedb.conf").expect_err("a refusal")
    }

    /// The image's own file, which is what §2 says the defaults really come from.
    #[test]
    fn the_image_s_own_file_parses() {
        let c = ok("PRUNE_BIND_MOUNTS = \"yes\"\n\
             # PRUNENAMES=\".git .bzr .hg .svn\"\n\
             PRUNEPATHS = \"/tmp /var/spool /media /var/lib/os-prober\"\n\
             PRUNEFS = \"nfs smbfs tmpfs devtmpfs\"\n");
        assert_eq!(c.prune_bind_mounts, Some(true));
        assert!(c.prune_names.is_empty(), "a commented name is not a name");
        assert_eq!(
            c.prune_paths,
            ["/tmp", "/var/spool", "/media", "/var/lib/os-prober"]
        );
        assert_eq!(c.prune_fs, ["nfs", "smbfs", "tmpfs", "devtmpfs"]);
    }

    /// Every message the reference prints for a file it cannot use, measured against it.
    #[test]
    fn the_messages_are_the_reference_s() {
        assert_eq!(
            bad("FOO=\"1\"\n"),
            "/etc/updatedb.conf:1: unknown variable: `FOO'"
        );
        assert_eq!(
            bad("PRUNENAMES=\"a\"\nPRUNENAMES=\"b\"\n"),
            "/etc/updatedb.conf:2: variable `PRUNENAMES' was already defined"
        );
        assert_eq!(
            bad("PRUNENAMES \"a\"\n"),
            "/etc/updatedb.conf:1: `=' expected after variable name"
        );
        assert_eq!(
            bad("PRUNENAMES=a\n"),
            "/etc/updatedb.conf:1: value in quotes expected after `='"
        );
        assert_eq!(
            bad("PRUNENAMES=\"a\n"),
            "/etc/updatedb.conf:1: missing closing `\"'"
        );
        assert_eq!(
            bad("PRUNE_BIND_MOUNTS=\"maybe\"\n"),
            "/etc/updatedb.conf:1: invalid value `maybe' of PRUNE_BIND_MOUNTS"
        );
        assert_eq!(
            bad("PRUNENAMES=\"a\" b\n"),
            "/etc/updatedb.conf:1: unexpected data after variable value"
        );
        assert_eq!(bad("=1\n"), "/etc/updatedb.conf:1: variable name expected");
    }

    #[test]
    fn comments_and_blank_lines_are_not_statements() {
        let c = ok("# nothing\n\n# more\nPRUNEFS=\"iso9660\"\n# tail");
        assert_eq!(c.prune_fs, ["iso9660"]);
    }

    #[test]
    fn a_value_list_splits_on_spaces_only() {
        let mut v = Vec::new();
        split_values(&mut v, " a\tb \n c ");
        assert_eq!(v, ["a", "b", "c"]);
        let mut v = Vec::new();
        split_values(&mut v, "");
        assert!(v.is_empty());
        // Quoting is the file's business, so a value with a space in it is two names.
        let c = ok("PRUNENAMES=\"a b\"\n");
        assert_eq!(c.prune_names, ["a", "b"]);
    }

    #[test]
    fn preparing_uppercases_the_filesystems_and_sorts_every_list() {
        let mut c = Config {
            prune_fs: vec!["NFS".into(), "tmpfs".into(), "nfs".into()],
            prune_names: vec![".svn".into(), ".git".into()],
            prune_paths: vec!["/var/spool".into(), "/tmp".into(), "/tmp".into()],
            ..Config::default()
        };
        c.prepare();
        assert_eq!(c.prune_fs, ["NFS", "TMPFS"]);
        assert_eq!(c.prune_names, [".git", ".svn"]);
        assert_eq!(c.prune_paths, ["/tmp", "/var/spool"]);
    }

    /// plocate's `parse_bool` for the file: four spellings, and the name of the variable in
    /// the message.
    #[test]
    fn the_flag_takes_only_yes_no_1_and_0() {
        for (t, want) in [("yes", true), ("1", true), ("no", false), ("0", false)] {
            assert_eq!(
                ok(&format!("PRUNE_BIND_MOUNTS=\"{t}\"\n")).prune_bind_mounts,
                Some(want)
            );
        }
        for t in ["YES", "True", "", "="] {
            assert!(bad(&format!("PRUNE_BIND_MOUNTS=\"{t}\"\n")).contains("PRUNE_BIND_MOUNTS"));
        }
    }

    #[test]
    fn an_empty_file_says_nothing() {
        let c = ok("");
        assert_eq!(c.prune_bind_mounts, None);
        assert!(c.prune_names.is_empty());
    }

    /// Two assignments to the same name on one line: the second is the duplicate, and the
    /// line number in the message is the one the token started on.
    #[test]
    fn a_second_statement_on_the_same_line_reports_its_own_line() {
        assert_eq!(
            bad("PRUNEFS=\"a\" PRUNEPATHS=\"/tmp\"\n"),
            "/etc/updatedb.conf:1: unexpected data after variable value"
        );
        assert_eq!(
            bad("PRUNEFS=\"a\"\nPRUNEFS=\"a\"\n"),
            "/etc/updatedb.conf:2: variable `PRUNEFS' was already defined"
        );
    }
}
