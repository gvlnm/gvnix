//! The packages `file` and `file-rules` as a user has them: made, signed with a key of this
//! test, installed from a folder and from a server here, run by gvnix, removed.
#![cfg(target_os = "linux")]

use gvnix_pkg::format::{VERSION, list_name, platform};
use gvnix_pkg::make::{self, Signer};
use gvnix_sign::Purpose;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// gvnix, built beside this program (`cargo test --workspace` builds both).
fn gvnix() -> PathBuf {
    let p = Path::new(env!("CARGO_BIN_EXE_gvnix-file")).with_file_name("gvnix");
    assert!(p.exists(), "first: cargo build -p gvnix-cli");
    p
}

/// The release, its key, and a home where the packages are installed: made once.
struct World {
    d: PathBuf,
}

fn world() -> &'static World {
    static W: OnceLock<World> = OnceLock::new();
    W.get_or_init(|| {
        // not a `TempDir`: a static is never dropped. The next run begins anew
        let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gvnix-file");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let w = World { d };
        w.make();
        w.new_home("home");
        let o = w.gvnix("home", &["pkg", "install", "file"]);
        assert_eq!((o.code, o.err.as_str()), (0, ""), "{}", o.out);
        let names: Vec<&str> = o.out.lines().filter_map(|l| l.split(' ').next()).collect();
        assert_eq!(names, ["file-rules", "file"]);
        w
    })
}

struct Out {
    out: String,
    err: String,
    code: i32,
}

impl World {
    fn p(&self, rel: &str) -> PathBuf {
        self.d.join(rel)
    }

    fn make(&self) {
        let (key, public) = gvnix_sign::keygen(Purpose::PACKAGES, "test").unwrap();
        std::fs::create_dir(self.p("release")).unwrap();
        std::fs::write(self.p("test.pub"), public.line()).unwrap();
        let signer = Signer {
            key: &key,
            id: "test",
        };
        let mut entries = Vec::new();
        for name in ["file-rules", "file"] {
            let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name);
            let to = self.p("src").join(name);
            std::fs::create_dir_all(to.join("bin")).unwrap();
            let yml = std::fs::read_to_string(from.join("package.yml")).unwrap();
            let yml = yml
                .replace("version: VERSION", &format!("version: {VERSION}"))
                .replace("platform: PLATFORM", &format!("platform: {}", platform()));
            std::fs::write(to.join("package.yml"), yml).unwrap();
            std::fs::copy(from.join("README"), to.join("README")).unwrap();
            std::fs::write(to.join("LICENSE"), "see there\n").unwrap();
            if name == "file" {
                let program = env!("CARGO_BIN_EXE_gvnix-file");
                std::fs::copy(program, to.join("bin/gvnix-file")).unwrap();
            } else {
                std::fs::create_dir(to.join("data")).unwrap();
                let db = gvnix_file_rules::make().unwrap();
                std::fs::write(to.join("data/magic.db"), db).unwrap();
            }
            let m = make::package(&to, signer).unwrap();
            std::fs::write(self.p("release").join(&m.file_name), &m.bytes).unwrap();
            entries.push(m.entry);
        }
        let (list, sig) = make::list(entries, signer).unwrap();
        let p = self.p("release").join(list_name(VERSION));
        std::fs::write(&p, list).unwrap();
        std::fs::write(format!("{}.sig", p.display()), sig).unwrap();
    }

    /// A home that trusts the key and takes packages from the folder.
    fn new_home(&self, name: &str) {
        let h = self.p(name);
        for d in [&h, &h.join("keys"), &h.join("work")] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let key = h.join("keys/test.pub");
        std::fs::copy(self.p("test.pub"), &key).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
        let from = format!("packages: {{ from: {:?} }}\n", self.p("release"));
        std::fs::write(h.join("config.yml"), from).unwrap();
    }

    fn command(&self, home: &str, args: &[&str]) -> Command {
        let mut c = Command::new(gvnix());
        c.args(args)
            .current_dir(self.p(home).join("work"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.p(home))
            .env("GVNIX_HOME", self.p(home))
            .env("GVNIX_SYSTEM_DIR", self.p("system"))
            .stdin(Stdio::null());
        c
    }

    fn gvnix(&self, home: &str, args: &[&str]) -> Out {
        out(self.command(home, args).output().unwrap())
    }

    /// A folder of files to look at, for one test.
    fn files(&self, name: &str) -> PathBuf {
        let d = self.p("home/work").join(name);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}

fn out(o: std::process::Output) -> Out {
    Out {
        out: String::from_utf8(o.stdout).unwrap(),
        err: String::from_utf8(o.stderr).unwrap(),
        code: o.status.code().unwrap_or(-1),
    }
}

fn with_input(mut c: Command, input: &[u8]) -> Out {
    let mut c = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // a command that does not read it may be gone
    let _ = c.stdin.take().unwrap().write_all(input);
    out(c.wait_with_output().unwrap())
}

/// The lines of file 5.45 for these, in every form.
#[test]
fn text_as_file_has_it() {
    let w = world();
    let d = w.files("text");
    std::fs::write(d.join("a.txt"), "a\n").unwrap();
    std::fs::write(d.join("long name.sh"), "#!/bin/sh\n").unwrap();
    std::fs::write(d.join("empty"), "").unwrap();
    std::fs::write(d.join("x\ny\x1b[1m"), "é\n").unwrap();
    std::fs::write(d.join("日本"), "{}\n").unwrap();
    std::fs::set_permissions(d.join("empty"), std::fs::Permissions::from_mode(0o4755)).unwrap();
    let all = [
        "a.txt",
        "empty",
        "long name.sh",
        "x\ny\x1b[1m",
        "日本",
        "nope",
    ];
    let run = |opts: &[&str]| {
        let mut a = vec!["file"];
        a.extend(opts);
        a.extend(all);
        let mut c = w.command("home", &a);
        let o = out(c.current_dir(&d).output().unwrap());
        assert_eq!((o.code, o.err.as_str()), (0, ""));
        o.out
    };
    assert_eq!(
        run(&[]),
        "a.txt:         ASCII text\n\
         empty:         setuid, empty\n\
         long name.sh:  POSIX shell script, ASCII text executable\n\
         x\\012y\\033[1m: Unicode text, UTF-8 text\n\
         日本:          JSON text data\n\
         nope:          cannot open `nope' (No such file or directory)\n"
    );
    assert_eq!(
        run(&["-bi"]),
        "text/plain; charset=us-ascii\n\
         inode/x-empty; charset=binary\n\
         text/x-shellscript; charset=us-ascii\n\
         text/plain; charset=utf-8\n\
         application/json; charset=us-ascii\n\
         cannot open `nope' (No such file or directory)\n"
    );
    assert!(run(&["--mime-type"]).starts_with("a.txt:         text/plain\n"));
    assert!(run(&["-b", "--mime-encoding"]).starts_with("us-ascii\nbinary\n"));
    let both = run(&["-b", "--mime-type", "--mime-encoding"]);
    assert!(both.starts_with("text/plain; charset=us-ascii\n"), "{both}");
}

#[test]
fn a_very_long_name() {
    let w = world();
    let long = "a".repeat(100_000);
    let o = w.gvnix("home", &["file", ".", &long]);
    assert_eq!((o.code, o.err.as_str()), (0, ""));
    let (first, second) = o.out.split_once('\n').unwrap();
    assert!(
        first.starts_with(".:  ") && first.len() < 5000,
        "{}",
        first.len()
    );
    assert!(second.ends_with("(File name too long)\n"));
}

/// What is no regular file is never opened, and no link is followed without `-L`.
#[test]
fn special_files() {
    let w = world();
    let d = w.files("special");
    let fifo = d.join("fifo");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(d.join("t"), "a\n").unwrap();
    std::fs::write(d.join("secret"), "a\n").unwrap();
    std::fs::set_permissions(d.join("secret"), std::fs::Permissions::from_mode(0o0)).unwrap();
    symlink("t", d.join("link")).unwrap();
    symlink("no\nwhere", d.join("broken")).unwrap();
    symlink("fifo", d.join("to-fifo")).unwrap();
    let run = |args: &[&str]| {
        let mut a = vec!["file", "-b"];
        a.extend(args);
        out(w.command("home", &a).current_dir(&d).output().unwrap()).out
    };
    let all = ["fifo", "/dev/null", ".", "link", "broken", "to-fifo"];
    assert_eq!(
        run(&all),
        "fifo (named pipe)\n\
         character special (1/3)\n\
         directory\n\
         symbolic link to t\n\
         broken symbolic link to no\\012where\n\
         symbolic link to fifo\n"
    );
    assert_eq!(
        run(&["-L", "link", "broken", "to-fifo"]),
        "ASCII text\nbroken symbolic link to no\\012where\nfifo (named pipe)\n"
    );
    assert!(run(&["-i", "fifo"]).starts_with("inode/fifo; charset=binary"));
    // root can read it
    if std::fs::read(d.join("secret")).is_err() {
        assert_eq!(run(&["secret"]), "regular file, no read permission\n");
    }
}

#[test]
fn rows_and_sql() {
    let w = world();
    let d = w.files("rows");
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x40\0\0\0\x30\x08\x02\0\0\0";
    std::fs::write(d.join("a.png"), png).unwrap();
    std::fs::write(d.join("a.txt"), "a\n").unwrap();
    let run = |args: &[&str]| {
        let mut a = vec!["file", "a.png", "a.txt", "nope"];
        a.extend(args);
        let o = out(w.command("home", &a).current_dir(&d).output().unwrap());
        assert_eq!((o.code, o.err.as_str()), (0, ""), "{args:?}");
        o.out
    };
    let rows: Vec<serde_json::Value> = run(&["--emit", "jsonl"])
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        rows[0],
        serde_json::json!({
            "file": "a.png", "mime": "image/png", "encoding": "binary",
            "description": "PNG image data, 64 x 48, 8-bit/color RGB, non-interlaced",
            "extensions": ["png"], "size": 29, "error": null
        })
    );
    assert_eq!(rows[2]["error"], "No such file or directory");
    assert!(rows[2].get("mime").is_none_or(serde_json::Value::is_null));
    assert_eq!(
        run(&[
            "--sql",
            "SELECT file WHERE mime LIKE 'image/%' AND size > 20"
        ]),
        "a.png\n"
    );
    assert_eq!(
        run(&[
            "--sql",
            "SELECT mime, count(*) AS n GROUP BY mime HAVING mime IS NOT NULL ORDER BY mime"
        ]),
        "image/png\t1\ntext/plain\t1\n"
    );
    assert_eq!(
        run(&["--select", "size", "--emit", "csv"]),
        "size\n29\n2\n\n"
    );
}

#[test]
fn names_from_a_list_and_standard_input() {
    let w = world();
    let d = w.files("lists");
    std::fs::write(d.join("a"), "a\n").unwrap();
    std::fs::write(d.join("-"), "{}\n").unwrap();
    let odd = OsStr::from_bytes(b"b\nc\xff");
    std::fs::write(d.join(odd), "é\n").unwrap();
    let c = |args: &[&str]| {
        let mut c = w.command("home", args);
        c.current_dir(&d);
        c
    };
    let list = b"a\0-\0b\nc\xff\0nope";
    let want = "a: ASCII text\n-: JSON text data\nb\\012c\\377: Unicode text, UTF-8 text\n\
                nope: cannot open `nope' (No such file or directory)\n";
    let o = with_input(c(&["file", "--files0-from=-"]), list);
    assert_eq!((o.out.as_str(), o.err.as_str()), (want, ""));
    std::fs::write(d.join("list"), list).unwrap();
    assert_eq!(
        out(c(&["file", "--files0-from", "list"]).output().unwrap()).out,
        want
    );
    let o = out(c(&["file", "--files0-from", "none"]).output().unwrap());
    assert_eq!(
        (o.code, o.err.as_str()),
        (1, "file: none: No such file or directory\n")
    );
    let o = out(c(&["file", "--files0-from", "list", "a"]).output().unwrap());
    assert!(
        o.code == 1 && o.err.contains("cannot be combined"),
        "{}",
        o.err
    );
    let o = out(c(&["file"]).output().unwrap());
    assert!(
        o.code == 1 && o.err.contains("missing file operand"),
        "{}",
        o.err
    );

    let o = with_input(c(&["file", "-", "a"]), b"#!/bin/sh\n");
    assert_eq!(
        o.out,
        "/dev/stdin: POSIX shell script, ASCII text executable\na:          ASCII text\n"
    );
    // without `-` the input is left to the others: the loop goes on
    let o = with_input(
        {
            let mut s = Command::new("/bin/sh");
            s.args(["-c", "while read n; do \"$0\" file -b \"$n\"; done"]);
            s.arg(gvnix()).current_dir(&d).env_clear();
            s.env("GVNIX_HOME", w.p("home"));
            s.env("GVNIX_SYSTEM_DIR", w.p("system"));
            s
        },
        b"a\na\na\n",
    );
    assert_eq!(o.out, "ASCII text\n".repeat(3), "{}", o.err);
    // in a pipeline of gvnix
    let o = w.gvnix(
        "home",
        &[
            "run",
            "find lists -name a -print0 | file --files0-from=- | wc -l",
        ],
    );
    assert_eq!(o.out, "1\n", "{}", o.err);
}

#[test]
fn a_policy_is_asked() {
    let w = world();
    let d = w.files("policy");
    for n in ["open", "closed", "list"] {
        std::fs::write(d.join(n), "a\0").unwrap();
    }
    let refuse = |rule: &str, args: &[&str]| {
        let p = format!(r#"{{"version":1,"deny":[{{{rule}}}]}}"#);
        let mut c = w.command("home", args);
        out(c
            .current_dir(&d)
            .env("GVNIX_RESTRICT_POLICY", p)
            .output()
            .unwrap())
    };
    assert_eq!(
        refuse(r#""actions":["pkg.run"]"#, &["file", "open"]).code,
        126
    );
    let closed = r#""actions":["file.read"],"paths":["/**/closed"]"#;
    assert_eq!(refuse(closed, &["file", "open"]).code, 0);
    assert_eq!(refuse(closed, &["file", "open", "closed"]).code, 126);
    let list = r#""actions":["file.read"],"paths":["/**/list"]"#;
    assert_eq!(refuse(list, &["file", "--files0-from", "list"]).code, 126);
}

/// From a server: what it offers, a missing command, install, verify, remove.
#[test]
fn from_a_server() {
    let w = world();
    w.new_home("other");
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let from = format!("http://{}/r", l.local_addr().unwrap());
    let dir = w.p("release");
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut first = String::new();
            r.read_line(&mut first).unwrap();
            let mut line = String::new();
            while r.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            let name = first.split(' ').nth(1).unwrap().trim_start_matches("/r/");
            let b = std::fs::read(dir.join(name)).unwrap();
            let mut c = c;
            let _ = write!(c, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", b.len());
            let _ = c.write_all(&b);
        }
    });
    std::fs::write(
        w.p("other/config.yml"),
        format!("packages: {{ from: '{from}' }}\n"),
    )
    .unwrap();
    let run = |args: &[&str]| w.gvnix("other", args);
    let o = run(&["file", "x"]);
    assert_eq!(o.code, 127);
    assert!(
        !o.err.contains("pkg install"),
        "nothing is known yet: {}",
        o.err
    );
    let o = run(&["pkg", "list", "--available"]);
    assert_eq!(
        o.out.matches(" available ").count(),
        2,
        "{}{}",
        o.out,
        o.err
    );
    let o = run(&["file", "x"]);
    assert_eq!(
        o.err,
        "gvnix: unknown applet 'file': a package has it: gvnix pkg install file\n"
    );
    let o = run(&["pkg", "install", "file"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(run(&["file", "-b", "."]).out, "directory\n");
    assert_eq!(run(&["pkg", "verify"]).code, 0);
    assert_eq!(run(&["pkg", "remove", "file", "file-rules"]).code, 0);
    assert_eq!(run(&["file", "-b", "."]).code, 127);
}
