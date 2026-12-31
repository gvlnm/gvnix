//! telegram out-ports (02 §7.1.4) against a fake Bot API server on this computer: what is sent,
//! how refusals are taken, and that the token never shows.
#![cfg(unix)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TOKEN: &str = "4242:c4n4ry-never-printed_X";

struct T {
    d: tempfile::TempDir,
    port: u16,
    /// Method and body of each request.
    seen: Arc<Mutex<Vec<(String, Value)>>>,
}

fn ok() -> (u16, Value) {
    (200, json!({ "ok": true, "result": { "message_id": 1 } }))
}

impl T {
    /// `answers` in turn, then every request is fine.
    fn new(answers: Vec<(u16, Value)>) -> T {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            let mut answers = answers.into_iter();
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let (mut first, mut len) = (String::new(), 0);
                r.read_line(&mut first).unwrap();
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = h.strip_prefix("content-length: ") {
                        len = n.trim().parse().unwrap();
                    }
                }
                let mut b = vec![0; len];
                r.read_exact(&mut b).unwrap();
                let path = first.split(' ').nth(1).unwrap();
                let method = path
                    .strip_prefix(&format!("/bot{TOKEN}/"))
                    .unwrap_or("WRONG");
                let body = serde_json::from_slice(&b).unwrap();
                log.lock().unwrap().push((method.to_string(), body));
                let (status, v) = answers.next().unwrap_or_else(ok);
                if status == 0 {
                    continue; // hangs up
                }
                let v = v.to_string();
                let _ = write!(
                    s,
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\n\r\n{v}",
                    v.len()
                );
            }
        });
        let d = tempfile::tempdir().unwrap();
        let t = T { d, port, seen };
        t.cred(TOKEN);
        t
    }

    fn cred(&self, token: &str) {
        let c = self.d.path().join("home/creds");
        std::fs::create_dir_all(&c).unwrap();
        std::fs::set_permissions(&c, std::fs::Permissions::from_mode(0o700)).unwrap();
        let f = c.join("bot.yml");
        std::fs::write(&f, format!("token: \"{token}\"\n")).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn uri(&self, chats: &str, more: &str) -> String {
        format!(
            "out=telegram://{chats}?cred=bot&api=http://127.0.0.1:{}{more}",
            self.port
        )
    }

    /// Output, errors and status of `gvnix ARGS` with `input`.
    fn run(&self, args: &[&str], input: &str) -> (String, String, i32) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_gvnix"))
            .args(args)
            .current_dir(self.d.path())
            .env("GVNIX_HOME", self.d.path().join("home"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let _ = c.stdin.take().unwrap().write_all(input.as_bytes());
        let o = c.wait_with_output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        let (out, err) = (text(&o.stdout), text(&o.stderr));
        assert!(
            !format!("{out}{err}").contains("c4n4ry"),
            "the token shows: {out}{err}"
        );
        (out, err, o.status.code().unwrap_or(-1))
    }

    /// `(chat, text)` of what was sent.
    fn sent(&self) -> Vec<(Value, String)> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .inspect(|(m, _)| assert_eq!(m, "sendMessage"))
            .map(|(_, b)| {
                (
                    b["chat_id"].clone(),
                    b["text"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }
}

#[test]
fn many_lines_are_one_message_to_each_chat() {
    let t = T::new(vec![]);
    let (out, err, rc) = t.run(
        &["cat", "--port", &t.uri("-1001,@our_ops", "&silent=true")],
        "a <b>\nü\n",
    );
    assert_eq!((out.as_str(), err.as_str(), rc), ("", "", 0));
    let text = "a <b>\nü".to_string();
    assert_eq!(
        t.sent(),
        [(json!(-1001), text.clone()), (json!("@our_ops"), text)]
    );
    let b = t.seen.lock().unwrap()[0].1.clone();
    assert_eq!(b["disable_notification"], true);
    assert_eq!(b["link_preview_options"]["is_disabled"], true);
    assert!(b.get("parse_mode").is_none());
}

#[test]
fn rows_with_a_template_and_nothing_for_no_rows() {
    let t = T::new(vec![]);
    std::fs::write(t.d.path().join("big"), vec![b'x'; 5000]).unwrap();
    let port = t.uri("7", "&format=fmt:{name} is {size}% bytes");
    let ask = |w: &str| t.run(&["ls", "--sql", w, "--port", &port], "");
    assert_eq!(ask("WHERE size > 4000 AND name = 'big'").2, 0);
    assert_eq!(ask("WHERE size > 9000 AND name = 'big'").2, 0);
    assert_eq!(t.sent(), [(json!(7), "big is 5000% bytes".to_string())]);
}

#[test]
fn no_more_than_max_then_how_many_are_left() {
    let t = T::new(vec![]);
    let (_, err, rc) = t.run(
        &["cat", "--port", &t.uri("7", "&each=true&max=2")],
        "1\n2\n3\n4\n5\n",
    );
    assert_eq!((err.as_str(), rc), ("", 0));
    let texts: Vec<String> = t.sent().into_iter().map(|s| s.1).collect();
    assert_eq!(texts, ["1", "2", "… and 3 more lines, not sent (max=2)"]);
}

#[test]
fn told_to_wait_it_waits_and_sends_again() {
    let slow = json!({"ok": false, "error_code": 429, "description": "Too Many Requests: retry after 2",
                      "parameters": {"retry_after": 2}});
    let t = T::new(vec![
        (429, slow.clone()),
        (0, Value::Null),
        (502, Value::Null),
    ]);
    let start = Instant::now();
    let (_, err, rc) = t.run(&["cat", "--port", &t.uri("7", "")], "x\n");
    assert_eq!((err.as_str(), rc, t.sent().len()), ("", 0, 4));
    assert!(start.elapsed() >= Duration::from_secs(4));
    // longer than it may take
    let t = T::new(vec![(429, slow)]);
    let (_, err, rc) = t.run(&["cat", "--port", &t.uri("7", "&timeout=1")], "x\n");
    assert!(rc == 1 && err.contains("wants us to wait 2 s"), "{err}");
}

#[test]
fn a_group_that_moved_and_a_chat_that_refuses() {
    let moved = json!({"ok": false, "description": "Bad Request: group chat was upgraded to a supergroup chat",
                       "parameters": {"migrate_to_chat_id": -100777}});
    let t = T::new(vec![(400, moved)]);
    let (_, err, rc) = t.run(&["cat", "--port", &t.uri("-5", "")], "x\n");
    assert!(rc == 0 && err.contains("number is -100777 now"), "{err}");
    assert_eq!(t.sent()[1].0, json!(-100_777));
    // the second chat gets it although the first refuses
    let no = json!({"ok": false, "description": "Forbidden: bot was blocked by the user"});
    let t = T::new(vec![(403, no)]);
    let (_, err, rc) = t.run(&["cat", "--port", &t.uri("5,6", "")], "x\n");
    assert!(
        rc == 1 && err.contains("telegram://5: Forbidden: bot was blocked by the user (403)"),
        "{err}"
    );
    assert_eq!(t.sent()[1].0, json!(6));
}

/// Wrong tokens, and answers that repeat the token: it never shows (see `run`).
#[test]
fn the_token_never_shows() {
    let echo = json!({"ok": false, "description": format!("no such bot {TOKEN}")});
    let t = T::new(vec![(401, echo)]);
    let port = t.uri("7", "");
    let (_, err, rc) = t.run(&["cat", "--port", &port], "x\n");
    assert!(
        rc == 1 && err.contains("is the token right?") && err.contains("***"),
        "{err}"
    );
    let (out, _, _) = t.run(&["cat", "--port", &port, "--explain"], "");
    assert!(
        out.contains("telegram.send") && out.contains("telegram://7"),
        "{out}"
    );
    t.cred("4242:c4n4ry/../x");
    let (_, err, rc) = t.run(&["cat", "--port", &port], "x\n");
    assert!(rc == 1 && err.contains("not one from @BotFather"), "{err}");
    let closed = "out=telegram://7?cred=bot&api=http://127.0.0.1:1&timeout=1";
    t.cred(TOKEN);
    let (_, err, rc) = t.run(&["cat", "--port", closed], "x\n");
    assert!(
        rc == 1 && err.contains("telegram://7: Connection refused"),
        "{err}"
    );
}

#[test]
fn a_profile_its_test_and_the_chats() {
    let me = (200, json!({"ok": true, "result": {"username": "ops_bot"}}));
    let updates = json!({"ok": true, "result": [
        {"update_id": 1, "message": {"chat": {"id": 55, "type": "private", "first_name": "Ana"}, "text": "/start"}},
        {"update_id": 2, "my_chat_member": {"chat": {"id": -1009, "type": "supergroup", "title": "Ops"}}},
        {"update_id": 3, "message": {"chat": {"id": 55, "type": "private", "first_name": "Ana"}, "text": "hi"}}]});
    let t = T::new(vec![me.clone(), me, (200, updates)]);
    let f = t.d.path().join("home/ports/telegram/ops.yml");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    let yml = |more: &str| {
        let text = format!(
            "kind: telegram\nversion: 1\ncredential: \"@cred:bot\"\napi: http://127.0.0.1:{}\n{more}",
            t.port
        );
        std::fs::write(&f, text).unwrap();
    };
    yml("chats: [-1009, 55]\n");
    let (out, err, rc) = t.run(&["ports", "test", "telegram/ops"], "");
    assert!(
        rc == 0 && out.contains("the bot is @ops_bot; nothing sent"),
        "{out}{err}"
    );
    yml("");
    let (out, err, rc) = t.run(&["ports", "chats", "telegram/ops"], "");
    assert_eq!(
        (out.as_str(), rc),
        ("-1009\tsupergroup\tOps\n55\tprivate\tAna\n", 0),
        "{err}"
    );
    t.seen.lock().unwrap().clear();
    yml("chats: 55\nsilent: false\n");
    assert_eq!(
        t.run(
            &["echo", "hello", "--gvnix", "--port", "out=@telegram/ops"],
            ""
        )
        .2,
        0
    );
    assert_eq!(t.sent(), [(json!(55), "hello".to_string())]);
    yml("chats: 55\ntoken: x\n");
    let (_, err, rc) = t.run(&["cat", "--port", "out=@telegram/ops"], "");
    assert!(
        rc != 0 && err.contains("does not belong in a port profile"),
        "{err}"
    );
}
