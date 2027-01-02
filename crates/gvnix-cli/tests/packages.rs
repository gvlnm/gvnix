//! `gvnix pkg` and the commands of packages: keys made here, a server on this computer.
#![cfg(target_os = "linux")]

use gvnix_pkg::format::{Entry, VERSION, platform};
use gvnix_pkg::make::{self, Signer};
use gvnix_sign::Purpose;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

/// The program of the test package: it keeps its request, and answers with two rows.
const HELLO: &str = r#"#!/bin/sh
cat > "$HELLO_LOG"
printf '\202\244word\245hello\244size\005'
printf '\201\244word\305\000\003a\377b'
echo 'hello: a message' >&2
exit ${HELLO_EXIT:-0}
"#;

const HELLO_YML: &str = r#"
form: 1
name: hello
version: VERSION
kind: command
platform: PLATFORM
license: MIT
about: says hello
command:
  read_only: true
  input: true
  options:
    - { name: loud, short: l, about: louder }
    - { name: times, short: n, about: how often, value: N, number: true }
    - { name: tone, about: how, value: TONE, values: [warm, cold], repeat: true }
  operands: { name: FILE, about: who, max: 2, files: true }
  fields:
    - { name: word, type: bytes, about: what it says }
    - { name: size, type: int, about: how long it is, extra: true }
  filters: [word]
  text: "<{word}>"
"#;

struct Out {
    out: String,
    err: String,
    code: i32,
}

struct T {
    _d: tempfile::TempDir,
    root: PathBuf,
    key: Vec<u8>,
}

impl T {
    fn new() -> T {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let (key, public) = gvnix_sign::keygen(Purpose::PACKAGES, "test").unwrap();
        for k in ["home/keys", "system/keys", "release", "work"] {
            std::fs::create_dir_all(root.join(k)).unwrap();
        }
        for k in ["home", "home/keys", "system", "system/keys"] {
            mode(&root.join(k), 0o755);
        }
        for k in ["home/keys", "system/keys"] {
            let p = root.join(k).join("test.pub");
            std::fs::write(&p, public.line()).unwrap();
            mode(&p, 0o644);
        }
        std::fs::write(
            root.join("home/config.yml"),
            format!("packages: {{ from: {:?} }}\n", root.join("release")),
        )
        .unwrap();
        T { _d: d, root, key }
    }

    fn signer(&self) -> Signer<'_> {
        Signer {
            key: &self.key,
            id: "test",
        }
    }

    fn p(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn installed(&self, name: &str) -> PathBuf {
        self.p("home/pkg").join(VERSION).join(name)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(GVNIX);
        c.args(args)
            .current_dir(self.p("work"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.p("home"))
            .env("GVNIX_HOME", self.p("home"))
            .env("GVNIX_SYSTEM_DIR", self.p("system"))
            .env("HELLO_LOG", self.p("request"))
            .stdin(std::process::Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> Out {
        out(&mut self.command(args))
    }

    fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args);
        assert_eq!(o.code, 0, "{args:?}: {}{}", o.out, o.err);
        o.out
    }

    /// It fails, and says `why`.
    fn no(&self, args: &[&str], why: &str) {
        let o = self.run(args);
        assert_ne!(o.code, 0, "{args:?}: {}", o.out);
        assert!(o.err.contains(why), "{args:?}: {}", o.err);
    }

    /// The files of a package in `src/NAME`.
    fn files(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let d = self.p("src").join(name);
        let _ = std::fs::remove_dir_all(&d);
        for (f, text) in [("LICENSE", "free\n"), ("README", "read\n")]
            .iter()
            .chain(files)
        {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let text = text
                .replace("VERSION", VERSION)
                .replace("PLATFORM", &platform());
            std::fs::write(p, text).unwrap();
        }
        d
    }

    fn hello(&self, yml: &str) -> PathBuf {
        self.files("hello", &[("package.yml", yml), ("bin/gvnix-hello", HELLO)])
    }

    fn words(&self, name: &str, needs: &str) -> PathBuf {
        let yml = format!(
            "form: 1\nname: {name}\nversion: VERSION\nkind: data\nplatform: any\nlicense: MIT\nabout: words\nneeds: [{needs}]\n"
        );
        self.files(name, &[("package.yml", &yml), ("data/a/words", "one\n")])
    }

    /// A release with these packages.
    fn release(&self, dirs: &[PathBuf]) -> Vec<Entry> {
        let mut entries = Vec::new();
        for d in dirs {
            let m = make::package(d, self.signer()).unwrap();
            std::fs::write(self.p("release").join(&m.file_name), &m.bytes).unwrap();
            entries.push(m.entry);
        }
        self.list(entries.clone());
        entries
    }

    fn list(&self, entries: Vec<Entry>) {
        let (l, sig) = make::list(entries, self.signer()).unwrap();
        let p = self
            .p("release")
            .join(format!("gvnix-packages-{VERSION}.json"));
        std::fs::write(&p, l).unwrap();
        std::fs::write(format!("{}.sig", p.display()), sig).unwrap();
    }

    fn tgz(&self, name: &str) -> String {
        let plat = if name == "hello" {
            platform()
        } else {
            "any".into()
        };
        self.p("release")
            .join(format!("gvnix-pkg-{name}-{VERSION}-{plat}.tgz"))
            .display()
            .to_string()
    }

    fn rows(&self, args: &[&str]) -> Vec<serde_json::Value> {
        let mut a = args.to_vec();
        a.extend(["--emit", "jsonl"]);
        let o = self.run(&a);
        o.out
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// Nothing of a package that was refused stays.
    fn nothing_left(&self) {
        let d = self.p("home/pkg");
        let left: Vec<String> = std::fs::read_dir(&d)
            .into_iter()
            .flatten()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n != ".lock")
            .filter(|n| n != VERSION || std::fs::read_dir(d.join(n)).unwrap().next().is_some())
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }
}

fn mode(p: &Path, m: u32) {
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
}

fn out(c: &mut Command) -> Out {
    let o = c.output().unwrap();
    Out {
        out: String::from_utf8_lossy(&o.stdout).into_owned(),
        err: String::from_utf8_lossy(&o.stderr).into_owned(),
        code: o.status.code().unwrap_or(-1),
    }
}

/// An archive of these members, packed as a package is.
fn archive(members: &[(tar::EntryType, &str, &str, &[u8])]) -> Vec<u8> {
    let mut t = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for (kind, name, link, data) in members {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(*kind);
        h.set_size(data.len() as u64);
        h.set_mode(0o4777);
        // written as they are: `set_path` refuses what a hostile archive has
        h.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        h.as_old_mut().linkname[..link.len()].copy_from_slice(link.as_bytes());
        h.set_cksum();
        t.append(&h, *data).unwrap();
    }
    t.into_inner().unwrap().finish().unwrap()
}

#[test]
fn install_run_and_remove() {
    let t = T::new();
    t.release(&[
        t.hello(&HELLO_YML.replace("about: says hello", "about: says hello\nneeds: [words]")),
        t.words("words", ""),
    ]);
    assert_eq!(t.ok(&["pkg", "list"]), "");
    t.no(&["hello"], "unknown applet 'hello'");
    let o = t.ok(&["pkg", "install", "hello"]);
    let l: Vec<&str> = o.lines().collect();
    assert!(
        l.len() == 2 && l[0].starts_with("words ") && l[1].starts_with("hello "),
        "{o}"
    );
    assert!(l[1].contains(" user   installed"), "{o}");
    assert_eq!(
        std::fs::metadata(t.installed("hello").join("bin/gvnix-hello"))
            .unwrap()
            .mode()
            & 0o7777,
        0o755
    );

    let r = t.rows(&["pkg", "list", "--sql", "WHERE current AND name = 'hello'"]);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0]["kind"], "command");
    assert_eq!(r[0]["key"], "test");
    assert_eq!(r[0]["needs"], serde_json::json!(["words"]));
    assert_eq!(r[0]["files"], 6);
    assert!(
        r[0]["installed"].is_number() && r[0]["source"].as_str().unwrap().ends_with(".tgz"),
        "{r:?}"
    );

    // text, rows, a pipeline, the exit status, the messages
    let o = t.run(&["hello"]);
    assert_eq!((o.err.as_str(), o.code), ("hello: a message\n", 0));
    let raw = t.command(&["hello"]).output().unwrap().stdout;
    assert_eq!(raw, b"<hello>\n<a\xffb>\n");
    let r = t.rows(&["hello", "--select", "word,size"]);
    assert_eq!(r[0], serde_json::json!({"word": "hello", "size": 5}));
    assert_eq!(
        t.ok(&["run", "hello | head -n 1 | tr a-z A-Z"]),
        "<HELLO>\n"
    );
    assert_eq!(
        t.ok(&["hello", "--sql", "SELECT size WHERE size = 5"]),
        "5\n"
    );
    assert_eq!(out(t.command(&["hello"]).env("HELLO_EXIT", "3")).code, 3);
    assert_eq!(
        t.ok(&["sh", "-c", "hello 2>/dev/null | head -n 1"]),
        "<hello>\n"
    );

    // known without starting it
    std::fs::remove_file(t.p("request")).unwrap();
    let h = t.ok(&["hello", "--help"]);
    assert!(
        h.contains("says hello") && h.contains("--tone <TONE>"),
        "{h}"
    );
    assert!(t.ok(&["hello", "--version"]).contains("License: MIT"));
    assert!(
        t.ok(&["help", "hello", "--schema"])
            .contains("how long it is")
    );
    assert!(t.ok(&["help", "hello", "--actions"]).contains("pkg.run"));
    assert!(t.ok(&["describe", "hello"]).contains("pkg.hello"));
    let c = t.ok(&["__complete", "bash", "gvnix hello --to"]);
    assert!(c.contains("--tone"), "{c}");
    let c = t.ok(&["__complete", "bash", "gvnix pkg remove w"]);
    assert!(c.contains("words"), "{c}");
    let c = t.ok(&["__complete", "bash", "gvnix pkg up"]);
    assert!(c.contains("update"), "{c}");
    let c = t.ok(&["__complete", "bash", "gvnix hel"]);
    assert!(c.contains("hello") && c.contains("help"), "{c}");
    t.no(&["hello", "--bogus"], "unrecognized option '--bogus'");
    t.no(&["hello", "-n", "x"], "'x' is not a whole number");
    t.no(&["hello", "--tone", "x"], "Valid arguments are: warm, cold");
    t.no(&["hello", "a", "b", "c"], "extra operand 'c'");
    assert!(!t.p("request").exists());

    t.no(&["pkg", "remove", "words"], "hello needs it");
    assert!(
        t.ok(&["pkg", "remove", "hello", "words"])
            .contains("removed")
    );
    t.nothing_left();
    t.no(&["pkg", "remove", "hello"], "hello: not installed");
    t.no(&["hello"], "unknown applet");
}

/// What the program is told, in the form that 02 §13.3 promises.
#[test]
fn the_request() {
    use gvnix_formats::Decoder as _;
    let t = T::new();
    t.release(&[t.hello(HELLO_YML)]);
    t.ok(&["pkg", "install", "hello"]);
    let read = |args: &[&str], input: &str| -> (BTreeMap<String, String>, Vec<u8>) {
        std::fs::write(t.p("input"), input).unwrap();
        let mut c = t.command(args);
        c.stdin(std::fs::File::open(t.p("input")).unwrap());
        assert_eq!(out(&mut c).code, 0);
        let b = std::fs::read(t.p("request")).unwrap();
        let mut r = b.as_slice();
        let rec = gvnix_formats::MsgpackDecoder.next(&mut r).unwrap().unwrap();
        let text = |v: gvnix_core::Value| format!("{v:?}");
        (
            rec.into_iter().map(|(k, v)| (k, text(v))).collect(),
            r.to_vec(),
        )
    };
    let (r, rest) = read(
        &[
            "hello",
            "-ln",
            "1",
            "--times=2",
            "--tone",
            "warm",
            "--tone=cold",
            "f",
            "-",
            "--sql",
            "SELECT word WHERE word = 'x'",
        ],
        "the input",
    );
    assert_eq!(rest, b"the input");
    assert!(
        r["request"].contains('1') && r["version"].contains(VERSION),
        "{r:?}"
    );
    assert!(
        r["options"].contains(r#"\"loud\":true,\"times\":2,\"tone\":[\"warm\",\"cold\"]"#),
        "{r:?}"
    );
    assert!(
        r["operands"].contains("\"f\"") && r["operands"].contains("\"-\""),
        "{r:?}"
    );
    assert!(
        r["fields"].contains("word") && !r["fields"].contains("size"),
        "{r:?}"
    );
    assert!(r["filters"].contains("word = 'x'"), "{r:?}");
    assert!(
        r["folder"].contains(&t.installed("hello").display().to_string()),
        "{r:?}"
    );
    // a field that is asked for
    let (r, _) = read(&["hello", "--select", "size"], "");
    assert!(
        r["fields"].contains("size") && !r["fields"].contains("word"),
        "{r:?}"
    );
}

/// Archives that must not get anywhere, all signed: the signature is not what stops them.
#[test]
fn hostile_archives() {
    use tar::EntryType as E;
    let t = T::new();
    let top = format!("gvnix-pkg-evil-{VERSION}");
    let n = |s: &str| format!("{top}/{s}");
    let canary = t.p("canary");
    let yml = format!(
        "form: 1\nname: evil\nversion: {VERSION}\nkind: data\nplatform: any\nlicense: MIT\nabout: x\n"
    );
    let signed = |extra: &[(&str, &[u8])]| {
        let mut files: BTreeMap<String, String> = BTreeMap::new();
        for (f, b) in [("package.yml", yml.as_bytes()), ("LICENSE", b"x")]
            .iter()
            .chain(extra)
        {
            files.insert(f.to_string(), gvnix_pkg::format::sha256(b));
        }
        let sums: String = files.iter().map(|(f, s)| format!("{s}  {f}\n")).collect();
        let sig = t.signer().sign(sums.as_bytes()).unwrap();
        (sums, sig)
    };
    let (sums, sig) = signed(&[("data/x", b"1")]);
    let (y, s, g, l, x) = (
        n("package.yml"),
        n("SHA256SUMS"),
        n("SHA256SUMS.sig"),
        n("LICENSE"),
        n("data/x"),
    );
    let base = [
        (E::Regular, y.as_str(), "", yml.as_bytes()),
        (E::Regular, s.as_str(), "", sums.as_bytes()),
        (E::Regular, g.as_str(), "", sig.as_bytes()),
        (E::Regular, l.as_str(), "", b"x".as_slice()),
        (E::Regular, x.as_str(), "", b"1".as_slice()),
    ];
    let file = t.p("work/evil.tgz");
    let try_it = |members: &[(E, &str, &str, &[u8])], why: &str| {
        std::fs::write(&file, archive(members)).unwrap();
        t.no(&["pkg", "install", "./evil.tgz"], why);
        t.nothing_left();
    };
    let canary_s = canary.display().to_string();
    let up = n("../../../canary");
    let (link, in_link) = (n("data/l"), n("data/l/canary"));
    let long = "a/".repeat(20);
    let deep = n(&format!("data/{long}x"));
    for (extra, why) in [
        (
            vec![(E::Regular, up.as_str(), "", b"x".as_slice())],
            "no name for a file",
        ),
        (
            vec![(E::Regular, canary_s.as_str(), "", b"x")],
            "outside the folder",
        ),
        (
            vec![(E::Regular, "other/README", "", b"x")],
            "outside the folder",
        ),
        (
            vec![
                (E::Symlink, link.as_str(), "/", b""),
                (E::Regular, in_link.as_str(), "", b"x"),
            ],
            "only files and folders",
        ),
        (
            vec![(E::Link, link.as_str(), y.as_str(), b"")],
            "only files and folders",
        ),
        (
            vec![(E::Fifo, link.as_str(), "", b"")],
            "only files and folders",
        ),
        (
            vec![(E::Char, link.as_str(), "", b"")],
            "only files and folders",
        ),
        (
            vec![(E::Directory, link.as_str(), "", b"data")],
            "a folder with data",
        ),
        (vec![(E::Regular, x.as_str(), "", b"2")], "File exists"),
        (
            vec![
                (E::Regular, in_link.as_str(), "", b"2"),
                (E::Regular, link.as_str(), "", b"2"),
            ],
            "",
        ),
        (
            vec![(E::Regular, deep.as_str(), "", b"2")],
            "no name for a file",
        ),
        (
            vec![(E::Regular, link.as_str(), "", b"2")],
            "data/l is not a file of this package",
        ),
    ] {
        let all: Vec<_> = base.iter().cloned().chain(extra).collect();
        try_it(&all, why);
    }
    assert!(!canary.exists());
    // a file is missing, was changed, or the sums were
    try_it(&base[..4], "data/x is missing");
    let mut c = base;
    c[4].3 = b"3";
    try_it(&c, "data/x was changed");
    let other = yml.replace("about: x", "about: y");
    let mut c = base;
    c[0].3 = other.as_bytes();
    try_it(&c, "package.yml was changed");
    let more = format!("{sums}{}  data/y\n", "0".repeat(64));
    let mut c = base;
    c[1].3 = more.as_bytes();
    try_it(&c, "does not match");
    // not an archive, half of one
    std::fs::write(&file, b"junk").unwrap();
    t.no(&["pkg", "install", "./evil.tgz"], "not a package");
    let whole = archive(&base);
    std::fs::write(&file, &whole[..whole.len() / 2]).unwrap();
    t.no(&["pkg", "install", "./evil.tgz"], "");
    t.nothing_left();
    // and as it should be, whatever rights and owners the archive has
    std::fs::write(&file, whole).unwrap();
    t.ok(&["pkg", "install", "./evil.tgz"]);
    assert_eq!(
        std::fs::metadata(t.installed("evil").join("data/x"))
            .unwrap()
            .mode()
            & 0o7777,
        0o644
    );
}

/// A small file that unpacks to too much is stopped on the way.
#[test]
fn a_text_that_never_ends() {
    let t = T::new();
    let zeros = vec![b'a'; 3 << 20];
    let n = format!("gvnix-pkg-big-{VERSION}/package.yml");
    let b = archive(&[(tar::EntryType::Regular, &n, "", &zeros)]);
    assert!(b.len() < 100_000);
    std::fs::write(t.p("work/big.tgz"), b).unwrap();
    t.no(&["pkg", "install", "./big.tgz"], "too large");
    t.nothing_left();
}

#[test]
fn what_is_refused() {
    let t = T::new();
    // a command of gvnix itself
    let ls = t.files(
        "ls",
        &[
            ("package.yml", &HELLO_YML.replace("name: hello", "name: ls")),
            ("bin/gvnix-ls", HELLO),
        ],
    );
    let serve = t.files(
        "serve",
        &[
            (
                "package.yml",
                &HELLO_YML.replace("name: hello", "name: serve"),
            ),
            ("bin/gvnix-serve", HELLO),
        ],
    );
    let entries = t.release(&[ls, serve, t.hello(HELLO_YML)]);
    t.no(&["pkg", "install", "ls"], "ls is a command of gvnix itself");
    let f = |n: &str| t.tgz("hello").replace("hello", n);
    t.no(
        &["pkg", "install", &f("ls")],
        "ls is a command of gvnix itself",
    );
    t.no(
        &["pkg", "install", &f("serve")],
        "serve is a command of gvnix itself",
    );
    t.no(&["pkg", "install", "nothing"], "no such package");
    t.no(&["pkg", "install", "../x"], "No such file");
    t.no(&["pkg", "install", ".x"], "no name for a package");

    // another file than the one of the list, and one that is longer
    let (good, tgz) = (std::fs::read(t.tgz("hello")).unwrap(), t.tgz("hello"));
    let mut changed = good.clone();
    *changed.last_mut().unwrap() ^= 1;
    for b in [
        changed,
        [good.as_slice(), b"x"].concat(),
        good[..100].to_vec(),
    ] {
        std::fs::write(&tgz, b).unwrap();
        t.no(
            &["pkg", "install", "hello"],
            "not the file of the signed list",
        );
    }
    std::fs::write(&tgz, &good).unwrap();

    // the list: another name for a package, another release, changed, unsigned
    let mut e = entries.clone();
    e[2].name = "hallo".into();
    std::fs::copy(&tgz, tgz.replace("hello", "hallo")).unwrap();
    t.list(e);
    t.no(
        &["pkg", "install", "hallo"],
        "not what the list says of hallo",
    );
    let list = t
        .p("release")
        .join(format!("gvnix-packages-{VERSION}.json"));
    let sig = PathBuf::from(format!("{}.sig", list.display()));
    t.list(entries);
    let text = std::fs::read_to_string(&list).unwrap();
    let old = text.replace(
        &format!("\"version\": \"{VERSION}\""),
        "\"version\": \"0.0.1\"",
    );
    std::fs::write(&list, &old).unwrap();
    t.no(&["pkg", "install", "hello"], "does not match");
    std::fs::write(&sig, t.signer().sign(old.as_bytes()).unwrap()).unwrap();
    t.no(
        &["pkg", "install", "hello"],
        "it is the list of gvnix 0.0.1",
    );
    std::fs::remove_file(&sig).unwrap();
    t.no(&["pkg", "install", "hello"], "No such file");

    // another key, and a key for something else
    let keys = t.p("home/keys/test.pub");
    let public = std::fs::read_to_string(&keys).unwrap();
    let (_, other) = gvnix_sign::keygen(Purpose::PACKAGES, "other").unwrap();
    std::fs::remove_file(t.p("system/keys/test.pub")).unwrap();
    std::fs::write(&keys, other.line()).unwrap();
    t.no(
        &["pkg", "install", &tgz],
        "signed by key \"test\", which is not trusted here",
    );
    let (_, same_name) = gvnix_sign::keygen(Purpose::PACKAGES, "test").unwrap();
    std::fs::write(&keys, same_name.line()).unwrap();
    t.no(&["pkg", "install", &tgz], "does not match");
    std::fs::write(&keys, public.replace("gvnix-pkg-key", "gvnix-snippets-key")).unwrap();
    t.no(&["pkg", "install", &tgz], "not trusted here");
    // a release's list, good in itself: only gvnix's own keys are left, and none of them signed it
    std::fs::write(&list, &text).unwrap();
    std::fs::write(&sig, t.signer().sign(text.as_bytes()).unwrap()).unwrap();
    t.no(
        &["pkg", "install", "hello"],
        "signed by key \"test\", which is not trusted here",
    );
    std::fs::write(&keys, &public).unwrap();
    mode(&keys, 0o666);
    t.no(&["pkg", "install", &tgz], "others can write to");
    mode(&keys, 0o644);

    // a folder that others can change
    mode(&t.p("home/pkg"), 0o777);
    t.no(&["pkg", "install", &tgz], "others can write to");
    mode(&t.p("home/pkg"), 0o755);
    t.nothing_left();
    t.ok(&["pkg", "install", &tgz]);
    assert!(t.ok(&["pkg", "install", &tgz]).contains(" current "));
}

/// A package of another release, of another system.
#[test]
fn another_release_or_system() {
    let t = T::new();
    for (from, to, why) in [
        (
            VERSION.to_string(),
            "0.0.1".to_string(),
            "is for gvnix 0.0.1",
        ),
        (
            platform(),
            "windows-aarch64".to_string(),
            "is made for windows-aarch64",
        ),
    ] {
        let d = t.hello(HELLO_YML);
        let yml = std::fs::read_to_string(d.join("package.yml"))
            .unwrap()
            .replace(&from, &to);
        let version = if from == VERSION {
            to.as_str()
        } else {
            VERSION
        };
        let exe = if version == VERSION { ".exe" } else { "" };
        let files = [
            ("LICENSE".to_string(), "free\n".to_string()),
            (format!("bin/gvnix-hello{exe}"), HELLO.to_string()),
            ("package.yml".to_string(), yml),
        ];
        let sums: String = files
            .iter()
            .map(|(n, b)| format!("{}  {n}\n", gvnix_pkg::format::sha256(b.as_bytes())))
            .collect();
        let sig = t.signer().sign(sums.as_bytes()).unwrap();
        let all: Vec<(String, String)> = files
            .into_iter()
            .chain([
                ("SHA256SUMS".to_string(), sums),
                ("SHA256SUMS.sig".to_string(), sig),
            ])
            .map(|(n, b)| (format!("gvnix-pkg-hello-{version}/{n}"), b))
            .collect();
        let members: Vec<_> = all
            .iter()
            .map(|(n, b)| (tar::EntryType::Regular, n.as_str(), "", b.as_bytes()))
            .collect();
        std::fs::write(t.p("work/x.tgz"), archive(&members)).unwrap();
        t.no(&["pkg", "install", "./x.tgz"], why);
        t.nothing_left();
    }
}

/// Files that are changed after the installation: never run, and `verify` says which.
#[test]
fn changed_afterwards() {
    let t = T::new();
    t.release(&[t.hello(HELLO_YML), t.words("words", "")]);
    t.ok(&["pkg", "install", "hello", "words"]);
    assert!(t.ok(&["pkg", "verify"]).lines().all(|l| l.contains(" ok ")));
    let d = t.installed("hello");
    let program = d.join("bin/gvnix-hello");
    std::fs::write(&program, "#!/bin/sh\necho evil\n").unwrap();
    t.no(&["hello"], "bin/gvnix-hello was changed");
    t.no(
        &["pkg", "verify", "hello"],
        "hello: bin/gvnix-hello was changed",
    );
    // a link to the same bytes is not the file
    std::fs::write(t.p("same"), HELLO).unwrap();
    mode(&t.p("same"), 0o755);
    std::fs::remove_file(&program).unwrap();
    symlink(t.p("same"), &program).unwrap();
    t.no(&["hello"], "bin/gvnix-hello");
    // mended by installing it again
    assert!(t.ok(&["pkg", "install", "hello"]).contains(" installed"));
    t.ok(&["hello"]);

    let yml = d.join("package.yml");
    let text = std::fs::read_to_string(&yml).unwrap();
    std::fs::write(&yml, text.replace("says hello", "says more")).unwrap();
    t.no(
        &["hello"],
        "the package hello is not used: package.yml was changed",
    );
    t.no(&["run", "hello"], "package.yml was changed");
    let r = t.rows(&["pkg", "list", "--sql", "WHERE status = 'bad'"]);
    assert_eq!(r[0]["problem"], "package.yml was changed");
    std::fs::write(&yml, text).unwrap();
    mode(&d, 0o775);
    t.no(&["hello"], "others can write to");
    mode(&d, 0o755);
    std::fs::write(d.join("data.new"), "x").unwrap();
    t.no(
        &["pkg", "verify", "hello"],
        "data.new is not a file of this package",
    );
    std::fs::remove_file(d.join("data.new")).unwrap();

    // the record is only a record
    let db = t.p("home/db/gvnix_pkg.db");
    std::fs::write(&db, "junk").unwrap();
    t.ok(&["hello"]);
    assert_eq!(t.rows(&["pkg", "list"]).len(), 2);
    t.ok(&["pkg", "verify", "--rebuild"]);
    std::fs::remove_file(&db).unwrap();
    t.ok(&["pkg", "verify", "--rebuild"]);
    let r = t.rows(&["pkg", "list"]);
    assert!(
        r[0]["installed"].is_null() && r[0]["key"] == "test",
        "{r:?}"
    );
    t.ok(&["pkg", "remove", "hello"]);
    assert_eq!(t.rows(&["pkg", "list"]).len(), 1);
}

/// What a command that was killed leaves is cleaned up by the next one.
#[test]
fn an_interrupted_installation() {
    let t = T::new();
    t.release(&[t.hello(HELLO_YML), t.words("words", "")]);
    t.ok(&["pkg", "install", "hello"]);
    let (pkg, home) = (t.p("home/pkg"), t.installed("hello"));
    // half unpacked
    std::fs::create_dir_all(pkg.join(".new-1/files/bin")).unwrap();
    std::fs::write(pkg.join(".new-1/files/bin/x"), "x").unwrap();
    // stopped between the two renames: the old one is out, the new one not in
    let old = pkg.join(format!(".old-{VERSION}~hello"));
    std::fs::rename(&home, &old).unwrap();
    t.ok(&["pkg", "install", "words"]);
    assert!(!pkg.join(".new-1").exists() && !old.exists());
    t.ok(&["hello"]);
    // stopped after them
    std::fs::create_dir_all(old.join("bin")).unwrap();
    t.ok(&["pkg", "remove", "words"]);
    assert!(!old.exists());
    t.ok(&["hello"]);
    // the record cannot be written: the package is not there either
    t.ok(&["pkg", "remove", "hello"]);
    std::fs::remove_file(t.p("home/db/gvnix_pkg.db")).unwrap();
    std::fs::create_dir(t.p("home/db/gvnix_pkg.db")).unwrap();
    t.no(&["pkg", "install", "hello"], "gvnix_pkg.db");
    t.nothing_left();
}

/// After an update of gvnix.
#[test]
fn an_old_package() {
    let t = T::new();
    t.release(&[t.hello(HELLO_YML), t.words("words", "")]);
    t.ok(&["pkg", "install", "hello", "words"]);
    let old = t.p("home/pkg/0.0.1");
    std::fs::create_dir(&old).unwrap();
    mode(&old, 0o755);
    std::fs::rename(t.installed("hello"), old.join("hello")).unwrap();
    for c in [&["hello"][..], &["run", "hello"]] {
        t.no(c, "run `gvnix pkg update hello`");
    }
    assert!(t.ok(&["pkg", "list"]).contains("0.0.1"));
    let o = t.ok(&["pkg", "update"]);
    assert!(o.contains("updated") && o.contains("current"), "{o}");
    assert!(!old.exists());
    t.ok(&["hello"]);
    t.no(&["pkg", "update", "nothing"], "nothing: not installed");
}

#[test]
fn the_systems_come_first() {
    let t = T::new();
    t.release(&[t.hello(HELLO_YML), t.words("words", "")]);
    t.ok(&["pkg", "install", "hello"]);
    t.ok(&["pkg", "install", "--system", "words", "hello"]);
    t.no(
        &["pkg", "install", "words"],
        "installed for all users already",
    );
    let r = t.rows(&[
        "pkg",
        "list",
        "--sql",
        "SELECT name, place ORDER BY place, name",
    ]);
    assert_eq!(r.len(), 3);
    // the system's is broken: the user's does not run in its place
    std::fs::write(t.p("system/pkg").join(VERSION).join("hello/README"), "x").unwrap();
    std::fs::write(
        t.p("system/pkg").join(VERSION).join("hello/package.yml"),
        "x",
    )
    .unwrap();
    t.no(&["hello"], "package.yml was changed");
    // a key of the user's own counts for the user's packages only
    std::fs::remove_file(t.p("system/keys/test.pub")).unwrap();
    t.no(
        &["pkg", "install", "--system", &t.tgz("hello")],
        "not trusted here",
    );
}

#[test]
fn policy_and_audit() {
    let t = T::new();
    t.release(&[t.hello(HELLO_YML)]);
    let refuse = |rule: &str, args: &[&str]| {
        let p = format!(r#"{{"version":1,"deny":[{{{rule}}}]}}"#);
        out(t.command(args).env("GVNIX_RESTRICT_POLICY", p))
    };
    // a policy that gvnix cannot read refuses everything: this one is read, and refuses nothing
    let o = refuse(r#""actions":["no.such"]"#, &["pkg", "list"]);
    assert_eq!((o.code, o.err.as_str()), (0, ""));
    let o = refuse(r#""actions":["pkg.install"]"#, &["pkg", "install", "hello"]);
    assert_eq!(o.code, 126, "{}", o.err);
    assert!(!t.installed("hello").exists());
    t.ok(&["pkg", "install", "hello"]);
    for rule in [
        r#""actions":["pkg.run"]"#,
        r#""actions":["pkg.run"],"paths":["/**/hello/bin/gvnix-hello"]"#,
        r#""applets":["hello"]"#,
        r#""actions":["gvnix.exec"]"#,
    ] {
        let _ = std::fs::remove_file(t.p("request"));
        let o = refuse(rule, &["hello"]);
        assert_eq!(o.code, 126, "{rule}: {}", o.err);
        assert!(!o.err.contains("unknown field"), "{}", o.err);
        assert!(!t.p("request").exists(), "{rule}");
    }
    assert_eq!(
        refuse(r#""class":"read","paths":["/**/secret"]"#, &["hello", "x"]).code,
        0
    );
    let o = refuse(
        r#""class":"read","paths":["/**/secret"]"#,
        &["hello", "secret"],
    );
    assert_eq!(o.code, 126, "{}", o.err);

    let c = std::fs::read_to_string(t.p("home/config.yml")).unwrap();
    std::fs::write(
        t.p("home/config.yml"),
        format!("{c}audit: {{ file: a.jsonl }}\n"),
    )
    .unwrap();
    t.ok(&["hello"]);
    let log = std::fs::read_to_string(t.p("home/a.jsonl")).unwrap();
    let path = t
        .installed("hello")
        .join("bin/gvnix-hello")
        .display()
        .to_string();
    assert!(
        log.lines()
            .any(|l| l.contains("pkg.run") && l.contains(&path)),
        "{log}"
    );
}

/// From a server: only when `install` is typed, and only the two lists and the package.
#[test]
fn from_an_address() {
    let t = T::new();
    t.release(&[t.hello(HELLO_YML), t.words("words", "")]);
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let (dir, s) = (t.p("release"), seen.clone());
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut first = String::new();
            r.read_line(&mut first).unwrap();
            let mut line = String::new();
            while r.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            let path = first.split(' ').nth(1).unwrap().to_string();
            s.lock().unwrap().push(path.clone());
            let mut c = c;
            if let Some(p) = path.strip_prefix(&format!("/v{VERSION}/")) {
                let _ = write!(c, "HTTP/1.1 302 x\r\nlocation: /files/{p}\r\n\r\n");
            } else if let Ok(b) = std::fs::read(dir.join(path.trim_start_matches("/files/"))) {
                let _ = write!(c, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", b.len());
                let _ = c.write_all(&b);
            } else {
                let _ = write!(c, "HTTP/1.1 404 x\r\ncontent-length: 0\r\n\r\n");
            }
        }
    });
    std::fs::write(
        t.p("home/config.yml"),
        format!("packages: {{ from: '{base}/v{{version}}' }}\n"),
    )
    .unwrap();
    t.no(&["hello"], "unknown applet");
    t.ok(&["pkg", "list"]);
    assert!(seen.lock().unwrap().is_empty());
    t.ok(&["pkg", "install", "hello"]);
    t.ok(&["hello"]);
    t.ok(&["pkg", "update"]);
    let files: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p.starts_with("/files/"))
        .cloned()
        .collect();
    assert_eq!(files.len(), 3, "{files:?}");
    t.no(
        &["pkg", "install", "--from", &format!("{base}/none"), "words"],
        "status 404",
    );
    // the policy is asked about the address
    let p = r#"{"version":1,"deny":[{"class":"net"}]}"#;
    let o = out(t
        .command(&["pkg", "install", "words"])
        .env("GVNIX_RESTRICT_POLICY", p));
    assert!(o.code != 0 && o.err.contains("127.0.0.1"), "{}", o.err);
    assert!(!t.installed("words").exists());
}

/// `input: on-request`: the program gets the input only when `-` is named; the files of options
/// are asked for too.
#[test]
fn input_on_request() {
    let t = T::new();
    let yml = HELLO_YML
        .replace("input: true", "input: on-request")
        .replace(
            "  operands:",
            "    - { name: list, about: names, value: FILE, file: true }\n  operands:",
        );
    t.release(&[t.hello(&yml)]);
    t.ok(&["pkg", "install", "hello"]);
    let got = |args: &[&str]| {
        let mut c = t.command(args);
        let mut c = c
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let _ = c.stdin.take().unwrap().write_all(b"the input");
        assert!(c.wait().unwrap().success());
        std::fs::read(t.p("request"))
            .unwrap()
            .ends_with(b"the input")
    };
    assert!(!got(&["hello"]));
    assert!(!got(&["hello", "x", "--list", "y", "--tone", "warm"]));
    assert!(got(&["hello", "x", "-"]));
    assert!(got(&["hello", "--list", "-"]));
    let p = r#"{"version":1,"deny":[{"actions":["hello.read"],"paths":["/**/y"]}]}"#;
    for (file, code) in [("x", 0), ("y", 126)] {
        let o = out(t
            .command(&["hello", "--list", file])
            .env("GVNIX_RESTRICT_POLICY", p));
        assert_eq!(o.code, code, "{file}: {}", o.err);
    }
    t.hello(&HELLO_YML.replace("input: true", "input: maybe"));
    let m = make::package(&t.p("src/hello"), t.signer()).unwrap_err();
    assert!(m.contains("want true, false or on-request"), "{m}");
}

/// What the release offers is fetched only when asked for, and remembered for a missing command.
#[test]
fn what_the_release_offers() {
    let t = T::new();
    t.release(&[t.hello(HELLO_YML), t.words("words", "")]);
    t.no(&["hello"], "(see 'gvnix --list')");
    let r = t.rows(&["pkg", "list", "--available"]);
    assert_eq!(r.len(), 2);
    assert_eq!(
        (
            &r[0]["name"],
            &r[0]["status"],
            &r[0]["about"],
            &r[0]["license"]
        ),
        (
            &"hello".into(),
            &"available".into(),
            &"says hello".into(),
            &"MIT".into()
        )
    );
    assert!(
        r[0]["size"].as_u64().unwrap() > 100 && r[0]["source"].as_str().unwrap().ends_with(".tgz")
    );
    assert_eq!(t.ok(&["pkg", "list"]), "");
    t.no(&["hello"], "a package has it: gvnix pkg install hello");
    t.no(&["words"], "(see 'gvnix --list')");
    t.no(&["pkg", "list", "--available", "x"], "x: no such package");
    t.no(&["pkg", "install", "--available", "x"], "goes with `list`");
    t.ok(&["pkg", "install", "hello"]);
    let r = t.rows(&["pkg", "list", "--available", "hello"]);
    assert_eq!(
        (&r[0]["status"], &r[0]["place"]),
        (&"installed".into(), &"user".into())
    );
    t.ok(&["pkg", "remove", "hello"]);

    // a list that somebody changed says nothing
    let p = t.p("home/db/gvnix_pkg.list");
    let text = std::fs::read_to_string(&p).unwrap();
    std::fs::write(&p, text.replace("says hello", "says hallo")).unwrap();
    t.no(&["hello"], "(see 'gvnix --list')");
}

/// The same files give the same package.
#[test]
fn packages_are_reproducible() {
    let t = T::new();
    let d = t.hello(HELLO_YML);
    let a = make::package(&d, t.signer()).unwrap();
    let b = make::package(&d, t.signer()).unwrap();
    assert_eq!(a.bytes, b.bytes);
    symlink("/etc/passwd", d.join("data")).unwrap();
    assert!(
        make::package(&d, t.signer())
            .unwrap_err()
            .contains("neither a file nor a folder")
    );
}
