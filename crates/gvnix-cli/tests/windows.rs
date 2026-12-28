//! `gvnix sh`, `kill`, `free`, `ip` and `ping` on Windows, run there with the program in
//! `GVNIX_TEST_EXE` (as `serve.rs`).
#![cfg(windows)]

use std::process::{Command, Stdio};

fn gvnix(args: &[&str]) -> (String, String, Option<i32>) {
    let exe = std::env::var_os("GVNIX_TEST_EXE");
    let o = Command::new(exe.unwrap_or_else(|| env!("CARGO_BIN_EXE_gvnix").into()))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&o.stdout), text(&o.stderr), o.status.code())
}

/// A command keeps its name, and a pipeline runs, though a child has no `argv[0]` of its own.
#[test]
fn the_shell_runs_commands_and_pipelines() {
    for (script, want) in [
        (
            "printf 'b\\na\\n' > sh-test.txt; cat sh-test.txt; rm sh-test.txt",
            "b\na\n",
        ),
        ("seq 5 | sort -r | head -n 2", "5\n4\n"),
        ("seq 3 | while read x; do echo n$x; done", "n1\nn2\nn3\n"),
        ("seq 100000 | head -n 1", "1\n"),
        (
            "ls no-such-file 2>/dev/null | cat; echo ${PIPESTATUS[*]}",
            "2 0\n",
        ),
        ("x=$(echo a | cat); echo $x", "a\n"),
        ("sh -c 'echo in'", "in\n"),
    ] {
        let (out, err, code) = gvnix(&["sh", "-c", script]);
        assert_eq!((out.as_str(), code), (want, Some(0)), "{script}: {err}");
    }
}

/// A path has one kind of separator: the one it was typed with, and `/` in the shell, in which
/// `\` is an escape.
#[test]
fn separators_are_not_mixed() {
    let d = std::env::temp_dir().join(format!("gvnix-sep-{}", std::process::id()));
    std::fs::create_dir_all(d.join("s")).unwrap();
    std::fs::write(d.join("s").join("f.txt"), "x\n").unwrap();
    let back = d.to_str().unwrap().replace('/', "\\");
    let slash = back.replace('\\', "/");
    for (dir, sep, other) in [(&back, '\\', '/'), (&slash, '/', '\\')] {
        let to = format!("{dir}{sep}t");
        let file = format!("{dir}{sep}s{sep}f.txt");
        for args in [
            &["find", dir.as_str(), "-name", "f.txt"] as &[&str],
            &["find", dir, "-path", "*/s/f*"],
            &["find", dir, "-regex", ".*/s/f.txt"],
            &["du", "-a", dir],
            &["grep", "-r", "x", dir],
            &["ls", "-R", dir],
            &["mktemp", "-u", "-p", dir],
            &["cp", "-rv", &format!("{dir}{sep}s"), &to],
            &["mv", "-v", &format!("{to}{sep}f.txt"), dir],
            &["rm", "-v", &format!("{dir}{sep}s{sep}f.txt")],
            &["mv", "-v", &format!("{dir}{sep}f.txt"), &to],
            &[
                "ln",
                "-v",
                &format!("{to}{sep}f.txt"),
                &format!("{dir}{sep}s"),
            ],
            &["install", "-v", &format!("{to}{sep}f.txt"), dir],
            &["install", "-dv", &format!("{dir}{sep}m{sep}n")],
            &[
                "install",
                "-Dv",
                &format!("{dir}{sep}f.txt"),
                &format!("{dir}{sep}m{sep}o{sep}g"),
            ],
            &["rm", "-v", &format!("{dir}{sep}f.txt")],
            &["rm", "-rv", &format!("{dir}{sep}m"), &to],
        ] {
            let (out, err, code) = gvnix(args);
            assert_eq!(code, Some(0), "{args:?}: {err}");
            assert!(out.contains(dir.as_str()), "{args:?}: {out}");
            assert!(!out.contains(other), "{args:?}: {out}");
        }
        assert_eq!(gvnix(&["find", dir, "-name", "f.txt"]).0.trim(), file);
    }
    let script = format!(
        "cd '{back}'; pwd; pwd -P; echo $PWD ~+; cd s; echo $OLDPWD; ls ../s/*; cd -; \
         HOME='{back}'; echo ~ ~/s; echo ~/s/*; cmd /c 'echo ran'"
    );
    let (out, err, code) = gvnix(&["sh", "-c", &script]);
    assert_eq!(code, Some(0), "{err}");
    assert!(!out.contains('\\') && out.contains("ran"), "{out}{err}");
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn kill_ends_a_process() {
    let mut c = Command::new("cmd")
        .args(["/c", "pause"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid = c.id().to_string();
    assert_eq!(gvnix(&["kill", "-0", &pid]).2, Some(0));
    assert!(c.try_wait().unwrap().is_none(), "0 only asks");
    assert_eq!(gvnix(&["kill", &pid]).2, Some(0));
    assert_eq!(c.wait().unwrap().code(), Some(128 + 15));
    let (_, err, code) = gvnix(&["kill", &pid]);
    assert_eq!(code, Some(1));
    assert!(err.contains("No such process"), "{err}");
}

#[test]
fn memory_interfaces_and_an_echo() {
    let (out, err, code) = gvnix(&["free"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Mem:") && out.contains("Swap:"), "{out}");
    let (out, err, code) = gvnix(&["ip", "addr"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("inet 127.0.0.1/8 scope host"), "{out}");
    let (out, err, code) = gvnix(&["ping", "-c", "1", "127.0.0.1"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("1 received, 0% packet loss"), "{out}");
}

/// What Windows says of itself; an ordinary user is told how much memory is free too.
#[test]
fn the_system_and_its_memory() {
    let (out, _, code) = gvnix(&["uname", "-svo"]);
    let w: Vec<&str> = out.split_whitespace().collect();
    assert_eq!(
        (w[0], w[1], w[3], code),
        ("Windows_NT", "Build", "Windows", Some(0))
    );
    let ver = Command::new("cmd")
        .args(["/c", "ver"])
        .output()
        .unwrap()
        .stdout;
    assert!(String::from_utf8_lossy(&ver).contains(w[2]), "{out}");
    let (out, _, _) = gvnix(&["free", "-b"]);
    let n: Vec<u64> = out
        .lines()
        .nth(1)
        .unwrap()
        .split_whitespace()
        .skip(1)
        .map(|x| x.parse().unwrap())
        .collect();
    let (free, cache, available) = (n[2], n[4], n[5]);
    assert!(free > 0 && cache > 0, "{out}");
    assert!((free + cache).abs_diff(available) < 256 << 20, "{out}");
}

/// A server that hangs up in the handshake: a build without TLS would not start one.
#[test]
fn https_is_built_in() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}/", l.local_addr().unwrap());
    let hello = std::thread::spawn(move || {
        let mut first = [0];
        std::io::Read::read_exact(&mut l.accept().unwrap().0, &mut first).unwrap();
        first[0]
    });
    let (_, err, code) = gvnix(&["curl", "-m", "10", &url]);
    assert_ne!(code, Some(0));
    assert!(!err.contains("not built in"), "{err}");
    assert_eq!(hello.join().unwrap(), 0x16, "a TLS handshake record");
}

/// A listener, a connection and a UDP socket of this process, with its name and number.
#[test]
fn sockets_and_who_has_them() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
    let u = std::net::UdpSocket::bind("[::1]:0").unwrap();
    let (lp, cp) = (
        l.local_addr().unwrap().port(),
        c.local_addr().unwrap().port(),
    );
    let up = u.local_addr().unwrap().port();
    let pid = std::process::id();
    let row = |out: &str, start: &str, ends: &[String]| {
        out.lines()
            .find(|l| l.starts_with(start) && ends.iter().all(|e| l.contains(e.as_str())))
            .unwrap_or_else(|| panic!("no {start} {ends:?} in {out}"))
            .to_string()
    };
    let (out, err, code) = gvnix(&["ss", "-tuanp"]);
    assert_eq!((err.as_str(), code), ("", Some(0)));
    for (start, port) in [("tcp", lp), ("udp", up)] {
        let r = row(&out, start, &[format!(":{port} "), format!("pid={pid})")]);
        assert!(!r.contains("fd="), "{r}");
        assert_eq!(r.split_whitespace().nth(2), Some("-"), "{r}");
    }
    let r = row(
        &out,
        "tcp",
        &[format!("127.0.0.1:{cp} "), format!("127.0.0.1:{lp} ")],
    );
    assert!(r.contains(" ESTAB "), "{r}");
    let (out, err, code) = gvnix(&["netstat", "-tulnp"]);
    assert_eq!((err.as_str(), code), ("", Some(0)));
    row(
        &out,
        "tcp ",
        &[
            format!("127.0.0.1:{lp} "),
            "LISTEN".into(),
            format!("{pid}/"),
        ],
    );
    row(&out, "udp6", &[format!("::1:{up} "), format!("{pid}/")]);
    // the owner's name, and a question about a process
    let sql = format!("WHERE pid = {pid} AND state = 'LISTEN'");
    let (out, err, _) = gvnix(&["ss", "-tl", "--sql", &sql, "--select", "local_port,user,fd"]);
    let me = std::env::var("USERNAME").unwrap().to_lowercase();
    assert!(
        out.contains(&format!("{lp}")) && out.to_lowercase().contains(&me),
        "{out}{err}"
    );
    let (out, _, _) = gvnix(&["ss", "-s"]);
    // this connection has two ends
    let n = out
        .split("(estab ")
        .nth(1)
        .and_then(|t| t.split(',').next());
    assert!(n.unwrap().parse::<u32>().unwrap() >= 2, "{out}");
    let (_, err, code) = gvnix(&["ss", "-x"]);
    assert!(code != Some(0) && err.contains("unix sockets"), "{err}");
}

/// Windows hands on the name as it was typed.
#[test]
fn a_link_runs_by_every_spelling_of_its_name() {
    let t = tempfile::tempdir().unwrap();
    for (how, names) in [
        ("--prefixed", ["gv-seq", "gv-seq.exe", "GV-SEQ.EXE"]),
        ("--plain", ["seq", "seq.exe", "Seq.Exe"]),
    ] {
        let dir = t.path().join(&how[2..]);
        let (_, err, code) = gvnix(&["install-links", how, dir.to_str().unwrap()]);
        assert_eq!(code, Some(0), "{err}");
        for n in names {
            let o = Command::new(dir.join(n)).arg("2").output().unwrap();
            let out = String::from_utf8_lossy(&o.stdout).into_owned();
            assert_eq!(out, "1\n2\n", "{n}: {}", String::from_utf8_lossy(&o.stderr));
        }
    }
}
