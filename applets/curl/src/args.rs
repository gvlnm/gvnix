use gvnix_applet_api::prelude::*;
use std::time::Duration;

// In-scope flags: spec card §2 (docs/applets/curl.md), docs/13-curl.md §8 step 1a.

/// Where a piece of request data comes from (`-d`, `--data-binary`, `--data-raw`, `--json`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    /// The text itself.
    Literal(Vec<u8>),
    /// `@FILE`; `strip`: `-d` drops CR and LF from a file, `--data-binary` keeps them.
    File { path: OsString, strip: bool },
    /// `@-`: the stage's input.
    Stdin { strip: bool },
}

#[derive(Clone, Debug)]
pub struct CurlArgs {
    pub urls: Vec<String>,
    pub method: Option<String>,
    /// `Name: value` as given; `Name:` removes a default header.
    pub headers: Vec<String>,
    pub data: Vec<Data>,
    pub json: bool,
    pub get: bool,
    pub head: bool,
    pub include: bool,
    pub outputs: Vec<OsString>,
    pub remote_name: bool,
    pub fail: bool,
    pub fail_with_body: bool,
    pub silent: bool,
    pub show_error: bool,
    pub location: bool,
    /// -1: no limit.
    pub max_redirs: i64,
    pub insecure: bool,
    pub cacert: Option<OsString>,
    pub write_out: Option<String>,
    pub max_time: Option<Duration>,
    pub connect_timeout: Option<Duration>,
    pub retry: u32,
    pub retry_delay: Option<Duration>,
    pub retry_max_time: Option<Duration>,
    pub user_agent: Option<String>,
    pub referer: Option<String>,
    /// `-u`: `@cred:NAME`, or a literal `user[:password]` (refused at run time unless inline
    /// secrets are allowed).
    pub user: Option<String>,
    pub bearer: Option<String>,
    pub verbose: bool,
}

/// curl's last line for every usage error (exit 2).
pub const TRY: &str = "curl: try 'curl --help' or 'curl --manual' for more information\n";

fn flag(name: &'static str, short: Option<char>, long: &'static str) -> Arg {
    let a = Arg::new(name).long(long).action(ArgAction::SetTrue);
    match short {
        Some(c) => a.short(c),
        None => a,
    }
}

fn value(name: &'static str, short: Option<char>, long: &'static str) -> Arg {
    let a = Arg::new(name)
        .long(long)
        .num_args(1)
        .allow_hyphen_values(true)
        .action(ArgAction::Append)
        .value_parser(value_parser!(OsString));
    match short {
        Some(c) => a.short(c),
        None => a,
    }
}

pub fn command() -> clap::Command {
    clap::Command::new("curl")
        .about("Transfer a URL (HTTP/1.1, HTTPS)")
        .disable_version_flag(true)
        .infer_long_args(true)
        .after_help(
            "Credentials by reference: -u @cred:NAME, --oauth2-bearer @cred:NAME, \
             -H 'Name: {@cred:NAME.FIELD}'.\n\
             --allow-inline-secrets (a gvnix stage option) accepts a \
             literal password or token instead.",
        )
        .args([
            Arg::new("urls")
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
            value("request", Some('X'), "request"),
            value("header", Some('H'), "header"),
            value("data", Some('d'), "data"),
            value("data-ascii", None, "data-ascii"),
            value("data-binary", None, "data-binary"),
            value("data-raw", None, "data-raw"),
            value("json", None, "json"),
            flag("get", Some('G'), "get"),
            flag("head", Some('I'), "head"),
            flag("include", Some('i'), "include"),
            value("output", Some('o'), "output"),
            flag("remote-name", Some('O'), "remote-name"),
            flag("fail", Some('f'), "fail"),
            flag("fail-with-body", None, "fail-with-body"),
            flag("silent", Some('s'), "silent"),
            flag("show-error", Some('S'), "show-error"),
            flag("location", Some('L'), "location"),
            value("max-redirs", None, "max-redirs"),
            flag("insecure", Some('k'), "insecure"),
            value("cacert", None, "cacert"),
            value("write-out", Some('w'), "write-out"),
            value("max-time", Some('m'), "max-time"),
            value("connect-timeout", None, "connect-timeout"),
            value("retry", None, "retry"),
            value("retry-delay", None, "retry-delay"),
            value("retry-max-time", None, "retry-max-time"),
            value("user-agent", Some('A'), "user-agent"),
            value("referer", Some('e'), "referer"),
            value("user", Some('u'), "user"),
            value("oauth2-bearer", None, "oauth2-bearer"),
            flag("verbose", Some('v'), "verbose"),
            flag("version", Some('V'), "version"),
        ])
}

/// curl's message for a bad option value, then the try line (exit 2).
fn bad_number(long: &str) -> UsageError {
    UsageError::raw(
        format!("curl: option --{long}: expected a proper numerical parameter\n{TRY}"),
        2,
    )
}

fn text(v: &OsStr, long: &str) -> Result<String, UsageError> {
    v.to_str().map(str::to_string).ok_or_else(|| {
        UsageError::raw(
            format!("curl: option --{long}: the value is not valid text\n{TRY}"),
            2,
        )
    })
}

fn last<'a>(m: &'a clap::ArgMatches, id: &str) -> Option<&'a OsString> {
    m.get_many::<OsString>(id).and_then(|mut v| v.next_back())
}

fn all(m: &clap::ArgMatches, id: &str) -> Vec<OsString> {
    m.get_many::<OsString>(id)
        .map(|v| v.cloned().collect())
        .unwrap_or_default()
}

/// curl's seconds: a decimal number, fractions allowed, not negative.
pub fn seconds(v: &str) -> Option<Duration> {
    let f: f64 = v.trim().parse().ok()?;
    (f.is_finite() && f >= 0.0).then(|| Duration::from_secs_f64(f))
}

fn secs(m: &clap::ArgMatches, long: &str) -> Result<Option<Duration>, UsageError> {
    match last(m, long) {
        None => Ok(None),
        Some(v) => seconds(&text(v, long)?)
            .map(Some)
            .ok_or_else(|| bad_number(long)),
    }
}

fn data(m: &clap::ArgMatches) -> Result<Vec<Data>, UsageError> {
    // clap keeps each option's values apart; curl joins all data in command-line order, so
    // take the indices to restore it.
    let mut v: Vec<(usize, Data)> = Vec::new();
    for (id, at, strip) in [
        ("data", true, true),
        ("data-ascii", true, true),
        ("data-binary", true, false),
        ("data-raw", false, false),
        ("json", true, false),
    ] {
        let (Some(vals), Some(idx)) = (m.get_many::<OsString>(id), m.indices_of(id)) else {
            continue;
        };
        for (val, i) in vals.zip(idx) {
            let b = val.as_encoded_bytes();
            let d = match b.strip_prefix(b"@") {
                Some(b"-") if at => Data::Stdin { strip },
                Some(_) if at => Data::File {
                    path: OsString::from(&val.to_string_lossy()[1..]), // lint: allow(lossy) a file name after '@' that is not UTF-8 is refused by the open below with its own name
                    strip,
                },
                _ => Data::Literal(b.to_vec()),
            };
            v.push((i, d));
        }
    }
    v.sort_by_key(|(i, _)| *i);
    Ok(v.into_iter().map(|(_, d)| d).collect())
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<CurlArgs, UsageError> {
    if m.get_flag("version") {
        return Ok(CurlArgs::version());
    }
    let urls = all(m, "urls")
        .iter()
        .map(|u| text(u, "url"))
        .collect::<Result<Vec<_>, _>>()?;
    if urls.is_empty() {
        return Err(UsageError::raw(TRY, 2));
    }
    let max_redirs = match last(m, "max-redirs") {
        None => 50,
        Some(v) => match text(v, "max-redirs")?.trim().parse::<i64>() {
            Ok(n) if n >= -1 => n,
            _ => return Err(bad_number("max-redirs")),
        },
    };
    let retry = match last(m, "retry") {
        None => 0,
        Some(v) => text(v, "retry")?
            .trim()
            .parse::<u32>()
            .map_err(|_| bad_number("retry"))?,
    };
    let one = |id: &str| -> Result<Option<String>, UsageError> {
        last(m, id).map(|v| text(v, id)).transpose()
    };
    Ok(CurlArgs {
        urls,
        method: one("request")?,
        headers: all(m, "header")
            .iter()
            .map(|h| text(h, "header"))
            .collect::<Result<_, _>>()?,
        data: data(m)?,
        json: m.contains_id("json"),
        get: m.get_flag("get"),
        head: m.get_flag("head"),
        include: m.get_flag("include"),
        outputs: all(m, "output"),
        remote_name: m.get_flag("remote-name"),
        fail: m.get_flag("fail"),
        fail_with_body: m.get_flag("fail-with-body"),
        silent: m.get_flag("silent"),
        show_error: m.get_flag("show-error"),
        location: m.get_flag("location"),
        max_redirs,
        insecure: m.get_flag("insecure"),
        cacert: last(m, "cacert").cloned(),
        write_out: one("write-out")?,
        max_time: secs(m, "max-time")?,
        connect_timeout: secs(m, "connect-timeout")?,
        retry,
        retry_delay: secs(m, "retry-delay")?,
        retry_max_time: secs(m, "retry-max-time")?,
        user_agent: one("user-agent")?,
        referer: one("referer")?,
        user: one("user")?,
        bearer: one("oauth2-bearer")?,
        verbose: m.get_flag("verbose"),
    })
}

impl CurlArgs {
    /// `-V`: only the version is printed (an empty URL list means that in `run`).
    fn version() -> CurlArgs {
        CurlArgs {
            urls: Vec::new(),
            method: None,
            headers: Vec::new(),
            data: Vec::new(),
            json: false,
            get: false,
            head: false,
            include: false,
            outputs: Vec::new(),
            remote_name: false,
            fail: false,
            fail_with_body: false,
            silent: false,
            show_error: false,
            location: false,
            max_redirs: 50,
            insecure: false,
            cacert: None,
            write_out: None,
            max_time: None,
            connect_timeout: None,
            retry: 0,
            retry_delay: None,
            retry_max_time: None,
            user_agent: None,
            referer: None,
            user: None,
            bearer: None,
            verbose: false,
        }
    }

    /// Messages go to stderr unless `-s` without `-S`.
    pub fn show_errors(&self) -> bool {
        !self.silent || self.show_error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<CurlArgs, UsageError> {
        let mut v = vec!["curl"];
        v.extend_from_slice(args);
        let m = command().try_get_matches_from(v).expect("clap");
        parse(&m, &ParseCtx::default())
    }

    #[test]
    fn data_keeps_the_command_line_order_across_options() {
        let a = p(&[
            "-d",
            "a=1",
            "--data-binary",
            "@f",
            "--data-raw",
            "@x",
            "-d",
            "@-",
            "u",
        ])
        .unwrap();
        assert_eq!(
            a.data,
            vec![
                Data::Literal(b"a=1".to_vec()),
                Data::File {
                    path: "f".into(),
                    strip: false
                },
                Data::Literal(b"@x".to_vec()),
                Data::Stdin { strip: true },
            ]
        );
    }

    #[test]
    fn combined_short_flags_and_values() {
        let a = p(&["-sSLo", "out", "-w", "%{http_code}", "http://h/"]).unwrap();
        assert!(a.silent && a.show_error && a.location);
        assert_eq!(a.outputs, vec![OsString::from("out")]);
        assert_eq!(a.write_out.as_deref(), Some("%{http_code}"));
        assert!(a.show_errors());
        assert!(!p(&["-s", "u"]).unwrap().show_errors());
    }

    #[test]
    fn usage_errors_are_curls() {
        let e = p(&[]).unwrap_err();
        assert_eq!((e.message.as_str(), e.code), (TRY, Some(2)));
        let e = p(&["--max-redirs", "-2", "u"]).unwrap_err();
        assert!(
            e.message
                .starts_with("curl: option --max-redirs: expected a proper numerical parameter\n")
        );
        assert!(p(&["-m", "x", "u"]).is_err());
        assert_eq!(
            p(&["-m", "0.5", "u"]).unwrap().max_time,
            Some(Duration::from_millis(500))
        );
        assert_eq!(p(&["--max-redirs", "-1", "u"]).unwrap().max_redirs, -1);
    }
}
