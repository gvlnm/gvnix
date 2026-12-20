//! ss's filter expression (`ssfilter.y` + `run_ssfilter`), restricted to §2's terms:
//! `sport`/`dport` and `src`/`dst` comparisons joined by `and`/`or`/`not` and parentheses.
//!
//! ss parses these with bison into a `sockfilter` program; we keep the tree, evaluate it in
//! `run()` and lower it to a plan predicate in `plan.rs` (§4.2), which is the same thing
//! over the row fields.

use std::ffi::OsStr;
use std::net::{IpAddr, Ipv4Addr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

impl Cmp {
    pub fn apply_int(self, a: u64, b: u64) -> bool {
        match self {
            Cmp::Eq => a == b,
            Cmp::Ne => a != b,
            Cmp::Lt => a < b,
            Cmp::Gt => a > b,
            Cmp::Le => a <= b,
            Cmp::Ge => a >= b,
        }
    }

    pub fn apply_ord<T: Ord>(self, a: T, b: T) -> bool {
        match self {
            Cmp::Eq => a == b,
            Cmp::Ne => a != b,
            Cmp::Lt => a < b,
            Cmp::Gt => a > b,
            Cmp::Le => a <= b,
            Cmp::Ge => a >= b,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    /// `sport`/`dport`: a port number, or a name to look up in `/etc/services` (Lookup).
    Port {
        local: bool,
        op: Cmp,
        value: PortValue,
    },
    /// `src`/`dst`: a host or prefix compared against one or both ends.
    Addr {
        local: Option<bool>,
        op: Cmp,
        addr: AddrValue,
    },
    /// A name in the port or address position that neither parses: ss's `get_port`/
    /// `get_aifilter` answer decides it.
    Host {
        name: String,
        port: Option<PortValue>,
        local: Option<bool>,
    },
    And(Box<Filter>, Box<Filter>),
    Or(Box<Filter>, Box<Filter>),
    Not(Box<Filter>),
}

/// A `HOSTCOND` address: `get_prefix_1` answers a plain address or an `addr/len`
/// prefix (`ss -t 'src = 10.0.0.0/8'`); the prefix is compared masked (`match_netaddr`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddrValue {
    Host(IpAddr),
    Net(IpAddr, u8),
    /// A bare decimal number: `get_prefix_1`'s inet_aton reading (classful network,
    /// `ss 22` is 22.0.0.0/8), carried as the address with its implied prefix.
    Classful(IpAddr, u8),
    /// A `:port` given where `src`/`dst` wanted an address: accepted, and matched
    /// against the port of that end (NOTES.md).
    Port(u16),
    /// A unix path condition (`-x src = /tmp/u.sock`); the bytes of a socket's name.
    Path(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortValue {
    Num(u16),
    /// A service name; `proto` is `tcp`/`udp` per the socket's kind, as ss's `dg_proto`.
    Name(String),
}

/// One lexer token. iproute2's scanner is NOT a character class machine: it splits
/// each argument at whitespace only (`get_token_from_line`, ssfilter.y:182) and then
/// asks whether the whole token names a keyword. So `(sport`, `sport=`, `>8.8.8.8`,
/// `=:22` and `fe80::1` stay single WORDS (all measured; NOTES.md), and only a token
/// that IS exactly `(` or `)` is a parenthesis.
///
/// A WORD keeps the bytes of its argument: `get_token_from_line` cuts at `isspace`, the
/// keywords it recognises are ASCII, and the one value a word can become that is not
/// ASCII text is an AF_UNIX path condition (`Vec<u8>`, 04 §8).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Word(Vec<u8>),
    Op(String),
    Open,
    Close,
}

/// the tokens yylex recognises before falling through to HOSTCOND (ssfilter.y:262-322)
const OPS: &[&str] = &[
    "!", "not", "&", "&&", "and", "|", "||", "or", "=", "==", "!=", "<", ">", "<=", ">=", "eq",
    "ne", "neq", "lt", "le", "leq", "gt", "ge", "geq",
];

fn tokenize<'a, W: AsRef<OsStr> + 'a, I: IntoIterator<Item = &'a W>>(words: I) -> Vec<Tok> {
    let mut out = Vec::new();
    for w in words {
        for t in w
            .as_ref()
            .as_encoded_bytes()
            .split(|b| b.is_ascii_whitespace())
            .filter(|t| !t.is_empty())
        {
            let low = t.to_ascii_lowercase();
            match low.as_slice() {
                b"(" => out.push(Tok::Open),
                b")" => out.push(Tok::Close),
                // an OPS spelling is ASCII, so the fold of a matching token is text
                _ if OPS.iter().any(|o| o.as_bytes() == low) => {
                    out.push(Tok::Op(String::from_utf8(low).unwrap_or_default()));
                }
                _ => out.push(Tok::Word(t.to_vec())),
            }
        }
    }
    out
}

/// What ss answers for a filter WORD that reaches the lexer's `parse_hostcond`
/// fallback (ssfilter.y:348) but cannot be part of a rule. Three shapes, all
/// measured against 6.1.0 (see NOTES.md's table):
///
/// * port mode (the last keyword was `sport`/`dport`, ss's `tok_type`): the word
///   lands in the port slot whole (`port = addr`, ss.c:2334). One the port rules
///   reject — a dotted quad, `>=80`, an unknown name — prints `"{quoted}" does not
///   look like a port` (with the leading `:` of a `:name` stripped, as ss.c:2337
///   does); one it accepts (`22`, `ssh`, `:22`) lexes fine and then meets bison
///   without a rule: a bellow.
/// * address mode: one `get_prefix_1`/`get_dns_host` rejects prints the `an inet
///   prefix is expected rather than "{address part}"` line; one it accepts is again
///   a bare HOSTCOND bison has no rule for (`src = 1.2.3.4 5.6.7.8`,
///   `dport = :22 22`, a known name juxtaposed under `src`) — a bellow.
/// * a word that is really one of yylex's keyword tokens (`and`, `!`, a second `=`)
///   or punctuation that is no token at all (`&&`, `=>`) is pure grammar: a bellow,
///   in either mode.
///
pub fn word_error(w: &str, port_pos: bool, unix: bool) -> String {
    if w.is_empty() {
        // bison meets `end of file` where the rule wants a HOSTCOND.
        return bell_message();
    }
    if yylex_keyword(w) {
        return bell_message();
    }
    let quoted = w.trim_start_matches([':', '%']);
    let known_port =
        !quoted.is_empty() && (quoted.parse::<u16>().is_ok() || service_port(quoted).is_some());
    if unix {
        // ss.c:2244's AF_UNIX branch of `parse_hostcond` runs before any address or
        // port rule: EVERY token becomes a path condition. Nothing can fail to lex;
        // whatever reaches bison here is a rule failure.
        return bell_message();
    }
    if port_pos {
        if !known_port {
            return format!(
                "Error: \"{quoted}\" does not look like a port.\nCannot parse dst/src address."
            );
        }
        return bell_message();
    }
    if hostcond_ok(w) {
        // a HOSTCOND that lexes; the grammar only ever wants one right behind a
        // condition keyword, and there is none here (`ss -t 127.0.0.1`): a bellow.
        bell_message()
    } else {
        let (a, _) = split_host_port(w);
        if a.is_empty() {
            // a pure `:port` word that the service table does not know (`:nosuchsvc`)
            // answered through the port rules in address mode as well: measured with
            // the port mode flag, so the caller in address mode never sees this form
            // unless the port is unknown — and an unknown port is the port line.
            return format!(
                "Error: \"{quoted}\" does not look like a port.\nCannot parse dst/src address."
            );
        }
        format!(
            "Error: an inet prefix is expected rather than \"{a}\".\nCannot parse dst/src address."
        )
    }
}

/// yylex answers these before the HOSTCOND fallback (ssfilter.y:262-322): they are
/// operator/keyword tokens, never a value — where they land is a grammar failure.
fn yylex_keyword(w: &str) -> bool {
    matches!(
        w.to_ascii_lowercase().as_str(),
        "!" | "not"
            | "&"
            | "&&"
            | "and"
            | "|"
            | "||"
            | "or"
            | "("
            | ")"
            | "dst"
            | "src"
            | "dport"
            | "sport"
            | "dev"
            | "fwmark"
            | "cgroup"
            | "autobound"
            | "="
            | "=="
            | "!="
            | "<"
            | ">"
            | "<="
            | ">="
            | "eq"
            | "ne"
            | "neq"
            | "ge"
            | "geq"
            | "lt"
            | "le"
            | "leq"
            | "gt"
    )
}

/// `get_prefix_1`'s numeric readings: a full address, a 1..=3 part inet_aton form,
/// or a bare number (classful).
fn addr_of(w: &str) -> Option<AddrValue> {
    let (host, port) = split_host_port(w);
    if let Some(p) = port
        && !(p.is_empty() || p == "*" || p.parse::<u16>().is_ok() || service_port(p).is_some())
    {
        return None;
    }
    if host.is_empty() {
        return None;
    }
    if let Some((a, len)) = host.split_once('/') {
        let max = if a.contains(':') { 128 } else { 32 };
        let len = len.parse::<u8>().ok().filter(|l| u16::from(*l) <= max)?;
        let a = a.parse::<IpAddr>().ok().or_else(|| dotted_quad_addr(a))?;
        return Some(AddrValue::Net(a, len));
    }
    if is_bare_number(host) {
        // inet_aton("10") = 10.0.0.0, inet_aton("10.0") = 10.0.0.0/16: the number
        // fills the LEADING bytes, and the mask is the classful one for its width.
        let n: u32 = host.parse().ok()?;
        let (v, bits) = if n < 256 {
            (n << 24, 8)
        } else if n < 65536 {
            (n << 16, 16)
        } else {
            (n << 8, 24)
        };
        return Some(AddrValue::Classful(IpAddr::V4(Ipv4Addr::from(v)), bits));
    }
    if let Ok(a) = host.parse::<IpAddr>() {
        return Some(AddrValue::Host(a));
    }
    let parts = host.split('.').count();
    let v = dotted_quad_addr(host)?;
    Some(match parts {
        2 => AddrValue::Net(v, 16),
        3 => AddrValue::Net(v, 24),
        _ => AddrValue::Host(v),
    })
}

/// ss.c:2330's `strrchr(strchr(addr, '/') ? : addr, ':')`: the last `:` at or after
/// the slash when the token is a prefix, the last `:` otherwise.
fn split_host_port(w: &str) -> (&str, Option<&str>) {
    let from = w.find('/').unwrap_or(0);
    // `rfind` counts from the slash: the cut is `from + k` in the whole word (review: the
    // fuzzer's `\u{FFFD}/:` cut inside a character, and `10.0.0.0/8:80` cut after `10`)
    match w[from..].rfind(':') {
        Some(k) => (&w[..from + k], Some(&w[from + k + 1..])),
        None => (w, None),
    }
}

/// `getservbyname` over the built-in list only. The lexer has to decide what a word LOOKS
/// like (a port, an address, a plain word) before `/etc/services` can be opened; the value
/// itself resolves later, through [`crate::services::Services::number`].
fn service_port(name: &str) -> Option<u16> {
    crate::services::port_number(name)
}

/// The first `sport`/`dport` service name the run's service table does not answer, if any.
/// iproute2 refuses it in the lexer; this applet can only know once `/etc/services` is
/// open, and then says the same thing (`word_error(name, true)`), before a row is printed.
pub fn unknown_port(f: &Filter, services: &crate::services::Services) -> Option<String> {
    match f {
        Filter::Port {
            value: PortValue::Name(n),
            ..
        } => services.number(n).is_none().then(|| n.clone()),
        Filter::And(a, b) | Filter::Or(a, b) => {
            unknown_port(a, services).or_else(|| unknown_port(b, services))
        }
        Filter::Not(a) => unknown_port(a, services),
        _ => None,
    }
}

/// ss's `parse_hostcond` on a bare word (ss.c:2330): a numeric address or prefix
/// (`get_prefix_1`, which takes a bare number and a 1..4-part inet_aton form too), or
/// `:port`/`%port` through the service table (`get_port`; the applet's `Services` stands
/// in for getservbyname). A name that would need DNS is treated as unresolvable: the
/// core has no resolver (NOTES.md).
fn hostcond_ok(w: &str) -> bool {
    let plain = w
        .trim_start_matches(['[', '%'])
        .trim_end_matches(']')
        .to_string();
    if plain.starts_with(':') {
        let p = plain.trim_start_matches([':', '%']);
        return !p.is_empty() && (p.parse::<u16>().is_ok() || service_port(p).is_some());
    }
    addr_of(&plain).is_some()
}

/// `get_prefix_1`'s first try: a plain decimal number is an address (`ss 22` is host
/// 0.0.0.22, or 22.0.0.0 in inet_aton's classful reading — the value barely matters, it
/// is the difference between bellowing and the inet-prefix error).
fn is_bare_number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `get_prefix_1`'s inet_aton: 1 to 4 dot-separated numbers, each 0..=255.
/// `inet_aton` over the 1..=4-part form (a short one is a classful network:
/// `10` is 10.0.0.0/8 — `get_prefix_1`'s reading of a partial address).
fn dotted_quad_addr(s: &str) -> Option<IpAddr> {
    let parts: Vec<&str> = s.split('.').collect();
    if !(1..=4).contains(&parts.len()) {
        return None;
    }
    let mut nums = Vec::with_capacity(parts.len());
    for p in parts {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        nums.push(p.parse::<u32>().ok().filter(|v| *v <= 255)?);
    }
    if nums.len() == 1 && nums[0] <= 255 && s.len() < 4 {
        // a lone small number keeps the classful reading of the caller below
        return None;
    }
    while nums.len() < 4 {
        nums.push(0);
    }
    Some(IpAddr::from([
        nums[0] as u8,
        nums[1] as u8,
        nums[2] as u8,
        nums[3] as u8,
    ]))
}

/// `ssfilter.y:39 yyerror`, and the usage `exit(-1)` (255) that follows: grammar
/// failures (a HOSTCOND where the grammar has no rule) take this path.
fn bell_message() -> String {
    format!(
        "ss: bison bellows (while parsing filter): \"syntax error!\" Sorry.\n{}",
        // lint: allow(lossy) USAGE is this applet's own ASCII usage table
        String::from_utf8_lossy(crate::args::USAGE)
    )
}

/// [`word_error`] for a token's bytes. Nothing the lexer can accept is spelled in bytes
/// that are not ASCII text, so such a word is no keyword, no port and no address: the
/// text is only ever the word the error message quotes (04 §8's message exception).
fn word_error_bytes(w: &[u8], port_pos: bool, unix: bool) -> String {
    let shown = String::from_utf8_lossy(w).into_owned(); // lint: allow(lossy) an error message names the word as typed
    word_error(&shown, port_pos, unix)
}

/// ss's `parse_filter` failing is fatal for the filter; the second slot is set when the
/// failure is bison's (exit 255) rather than the lexer's inet-prefix error (exit 1).
pub fn parse<'a, W: AsRef<OsStr> + 'a, I: IntoIterator<Item = &'a W>>(
    words: I,
    unix: bool,
) -> Result<Option<Filter>, (String, bool)> {
    let toks = tokenize(words);
    if toks.is_empty() {
        return Ok(None);
    }
    let mut p = P {
        toks: &toks,
        i: 0,
        pcond: false,
        unix,
    };
    let f = match p.expr() {
        Ok(f) => f,
        Err(e) => {
            let bell = e.starts_with("ss: bison bellows");
            return Err((e, bell));
        }
    };
    if p.i != p.toks.len() {
        // bison meets the leftover token with the last rule's mode in hand, and
        // `end of file` where a term was wanted (measured: bellow, exit 255).
        let mode = p.pcond;
        let e = match p.toks.get(p.i) {
            Some(Tok::Word(w)) => word_error_bytes(w, mode, p.unix),
            Some(Tok::Op(o)) => word_error(o, mode, p.unix),
            Some(_) => bell_message(),
            None => bell_message(),
        };
        let bell = e.starts_with("ss: bison bellows");
        return Err((e, bell));
    }
    Ok(Some(f))
}

struct P<'a> {
    toks: &'a [Tok],
    i: usize,
    /// the mode ss's lexer was left in: the last condition parsed was a `PCOND`
    /// (`sport`/`dport`), so a following bare word is classified as a port value.
    pcond: bool,
    /// `-x` (`preferred_family == AF_UNIX`): every condition value is a path, and
    /// nothing fails to lex (ss.c:2244).
    unix: bool,
}

impl<'a> P<'a> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i)
    }

    /// The next token's bytes, consumed.
    fn eat_word_bytes(&mut self) -> Option<Vec<u8>> {
        match self.peek() {
            Some(Tok::Word(w)) => {
                let w = w.clone();
                self.i += 1;
                Some(w)
            }
            _ => None,
        }
    }

    fn eat_op(&mut self, ops: &[&str]) -> Option<String> {
        match self.peek() {
            Some(Tok::Op(o)) if ops.iter().any(|x| x == o) => {
                let o = o.clone();
                self.i += 1;
                Some(o)
            }
            _ => None,
        }
    }

    /// A token that the grammar wanted to be a `HOSTCOND` and that is not a word at all
    /// — `)` in `ss -t '( dport > )'`, measured to make bison bellow — or nothing where a
    /// term was wanted (bison sees `end of file` there).
    fn bad(&self, t: &Tok) -> String {
        match t {
            Tok::Word(w) => word_error_bytes(w, self.pcond, self.unix),
            Tok::Op(o) => word_error(o, self.pcond, self.unix),
            _ => bell_message(),
        }
    }

    fn expr(&mut self) -> Result<Filter, String> {
        let mut l = self.and_term()?;
        while self.eat_op(&["or", "||", "|"]).is_some() {
            let r = self.and_term()?;
            l = Filter::Or(Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn is_connective(&self) -> bool {
        matches!(
            self.peek(),
            Some(Tok::Op(o)) if matches!(o.as_str(), "and" | "&&" | "&" | "or" | "||" | "|")
        )
    }

    fn and_term(&mut self) -> Result<Filter, String> {
        let mut l = self.unary()?;
        loop {
            if self.eat_op(&["and", "&&", "&"]).is_some() {
                // explicit
            } else if matches!(self.peek(), Some(Tok::Word(_)) | Some(Tok::Open))
                && !self.is_connective()
            {
                // ss's grammar joins juxtaposed terms with `and`.
            } else {
                break;
            }
            let r = self.unary()?;
            l = Filter::And(Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn unary(&mut self) -> Result<Filter, String> {
        if self.eat_op(&["not", "!"]).is_some() {
            return Ok(Filter::Not(Box::new(self.unary()?)));
        }
        if self.peek() == Some(&Tok::Open) {
            self.i += 1;
            let e = self.expr()?;
            if self.peek() != Some(&Tok::Close) {
                return Err(self.bad(self.peek().unwrap_or(&Tok::Word(Vec::new()))));
            }
            self.i += 1;
            return Ok(e);
        }
        self.primary()
    }

    /// yylex's comparison. Only `sport`/`dport` have the full six: ssfilter.y gives each of
    /// them a symbolic AND a word spelling (`=`/`==`/`eq`, `!=`/`ne`/`neq`, `<`/`lt`,
    /// `<=`/`le`/`leq`, `>`/`gt`, `>=`/`ge`/`geq`). `src`/`dst` — an inet address or, under
    /// `-x`, a path — have EQUALITY and nothing else: every other operator, spelled either
    /// way, meets a rule bison has no production for (`ss -t src != 127.0.0.1`,
    /// `ss -x dst ne /tmp/u.sock`: measured, both bellow). A keyword with no comparison
    /// token after it is still `=` (`ss -t src 127.0.0.1`).
    fn cmp(&mut self, port: bool) -> Result<Cmp, String> {
        let Some(op) = self.eat_op(if port {
            &[
                "=", "==", "eq", "!=", "ne", "neq", "<", "lt", "<=", "le", "leq", ">", "gt", ">=",
                "ge", "geq",
            ]
        } else {
            &["=", "==", "eq"]
        }) else {
            return Ok(Cmp::Eq);
        };
        if !port && !matches!(op.as_str(), "=" | "==" | "eq") {
            return Err(bell_message());
        }
        let c = match op.as_str() {
            "=" | "==" | "eq" => Cmp::Eq,
            "!=" | "ne" | "neq" => Cmp::Ne,
            "<" | "lt" => Cmp::Lt,
            "<=" | "le" | "leq" => Cmp::Le,
            ">" | "gt" => Cmp::Gt,
            _ => Cmp::Ge,
        };
        if self.unix && c != Cmp::Eq {
            return Err(bell_message());
        }
        Ok(c)
    }

    fn primary(&mut self) -> Result<Filter, String> {
        let Some(bytes) = self.eat_word_bytes() else {
            return Err(self.bad(self.peek().unwrap_or(&Tok::Word(Vec::new()))));
        };
        // Every keyword, port, address and service name the grammar can take is spelled
        // in ASCII, so bytes that are not text are none of them: the word is a bare
        // HOSTCOND, and the message names it with the bytes as typed.
        let Some(low) = std::str::from_utf8(&bytes)
            .ok()
            .map(str::to_ascii_lowercase)
        else {
            return Err(word_error_bytes(&bytes, self.pcond, self.unix));
        };
        if self.unix && matches!(low.as_str(), "sport" | "dport" | "src" | "dst") {
            // ss.c:2244: under `-x` the value is a path condition on that end,
            // whatever keyword asked for it (`sport` and `dport` included).
            let local = matches!(low.as_str(), "sport" | "src");
            self.cmp(false)?;
            let Some(v) = self.eat_word_bytes() else {
                return Err(self.bad(self.peek().unwrap_or(&Tok::Word(Vec::new()))));
            };
            self.pcond = false;
            // the socket name stays bytes: it is compared with the kernel's path
            let path = match v.strip_prefix(b"unix:") {
                Some(p) => p.to_vec(),
                None => v,
            };
            return Ok(Filter::Addr {
                local: Some(local),
                op: Cmp::Eq,
                addr: AddrValue::Path(path),
            });
        }
        match low.as_str() {
            "sport" | "dport" => {
                let local = low == "sport";
                let op = self.cmp(true)?;
                let value = self.port_value()?;
                self.pcond = true;
                Ok(Filter::Port { local, op, value })
            }
            "src" | "dst" => {
                let local = low == "src";
                let op = self.cmp(false)?;
                // `src`/`dst` take a numeric HOSTCOND; the word after the comparison
                // decides whether a failure is the lexer's or bison's (`addr_value`).
                let a = self.addr_value()?;
                self.pcond = false;
                Ok(Filter::Addr {
                    local: Some(local),
                    op,
                    addr: a,
                })
            }
            "not" => Ok(Filter::Not(Box::new(self.primary()?))),
            _ => {
                // A bare word is only ever a `HOSTCOND`, and the grammar has no rule for
                // one that is not the value of `src`/`dst`/`sport`/`dport`: one that
                // lexes (`ss 127.0.0.1`, `ss 22`, `ss :22`) makes bison bellow, and one
                // that does not (`ss bogusfilter`, `ss ssh`) is the lexer's own —
                // `get_prefix_1`/`get_dns_host` fail, ssfilter_check.c:348's caller
                // prints `Cannot parse dst/src address.` over ss's `inet prefix` line.
                Err(word_error_bytes(&bytes, self.pcond, self.unix))
            }
        }
    }

    /// The value of `sport`/`dport`: ss's lexer builds it with `parse_hostcond(..,
    /// is_port = 1)`, which accepts a decimal number or a service name (`get_port`),
    /// with or without the `:`/`%` prefix — and nothing else. A name resolves through
    /// the service table at match time (`PortValue::Name`, ss's deferred `match_inetconn
    /// = 2` lookup).
    fn port_value_opt(&mut self) -> Option<PortValue> {
        let w = self.peek_word()?;
        // ss's lexer builds the value with `parse_hostcond(curtok, is_port = 1)`:
        // the `:port`/`%port` form, a bare decimal, or a name the service table
        // knows (`sport = ssh`) all lex. What bison then does with a value the
        // rule did not need (the juxtaposed tail of `sport 22 22`) is the
        // trailing arm's and `word_error`'s business.
        let spec = w.trim_start_matches([':', '%']);
        if spec.is_empty() {
            return None;
        }
        if let Ok(n) = spec.parse::<u16>() {
            self.i += 1;
            return Some(PortValue::Num(n));
        }
        // A name of either form lexes here and resolves in `run()`, where `/etc/services`
        // can be opened: iproute2 asks `getservbyname` in the lexer itself, but the applet
        // has no filesystem at parse time (the core keeps `parse()` pure), so a name the
        // table does not know is refused there with the very same message (NOTES.md).
        if spec.contains(['.', ':', '/']) {
            return None;
        }
        self.i += 1;
        Some(PortValue::Name(spec.to_string()))
    }

    fn port_value(&mut self) -> Result<PortValue, String> {
        match self.port_value_opt() {
            Some(v) => Ok(v),
            None => {
                // The port position's failures are `word_error(.., true)`; a token
                // that is no value at all (a `)` in `( dport > )`, an `and`, the `!`
                // of `dport ! :22`) meets bison with no rule and makes it bellow.
                let t = self.peek().cloned().unwrap_or(Tok::Word(Vec::new()));
                Err(match &t {
                    Tok::Word(w) => word_error_bytes(w, true, self.unix),
                    Tok::Open | Tok::Close => bell_message(),
                    Tok::Op(o) if matches!(o.as_str(), "(" | ")") => bell_message(),
                    Tok::Op(o) => word_error(o, true, self.unix),
                })
            }
        }
    }

    fn addr_value(&mut self) -> Result<AddrValue, String> {
        if let Some(w) = self.peek_word_bytes()
            && matches!(w.first(), Some(b':' | b'%'))
        {
            // `:22` after `src =`/`dst =` lexes (port mode) and the rule accepts
            // the HOSTCOND; the value matches a port in this applet (NOTES.md).
            return match self.colon_spec(&w) {
                Some(v) => Ok(v),
                None => Err(word_error_bytes(&w, true, self.unix)),
            };
        }
        match self.addr_value_or_none() {
            Some(a) => Ok(a),
            None => {
                // the mode of the last condition decides which failure a bad word is;
                // a token that is not a word at all makes bison bellow.
                let t = self.peek().cloned().unwrap_or(Tok::Word(Vec::new()));
                let port_pos = self.pcond;
                Err(match &t {
                    Tok::Word(w) => word_error_bytes(w, port_pos, self.unix),
                    _ => bell_message(),
                })
            }
        }
    }

    fn addr_value_or_none(&mut self) -> Option<AddrValue> {
        let w = self.peek_word()?;
        let plain = w
            .trim_start_matches(['[', '%'])
            .trim_end_matches(']')
            .to_string();
        if plain.starts_with([':', '%']) {
            // a pure `:port`/`%port` in the address slot (ss.c:2330's split leaves no
            // address); matched against the port of the end the rule picked.
            return self.colon_spec(plain.as_bytes());
        }
        let v = addr_of(&plain)?;
        self.i += 1;
        Some(v)
    }

    fn colon_spec(&mut self, w: &[u8]) -> Option<AddrValue> {
        let spec = match w.first() {
            Some(b':' | b'%') => &w[1..],
            _ => return None,
        };
        // a port number and a service name are both ASCII; bytes that are not text are
        // neither, and the caller answers with the lexer's failure for the word
        let spec = std::str::from_utf8(spec).ok()?;
        let n = spec.parse::<u16>().ok().or_else(|| service_port(spec))?;
        self.i += 1;
        Some(AddrValue::Port(n))
    }

    /// The next token's bytes, unconsumed.
    fn peek_word_bytes(&self) -> Option<Vec<u8>> {
        match self.peek() {
            Some(Tok::Word(w)) => Some(w.clone()),
            _ => None,
        }
    }

    /// The next token as text: `None` for bytes no value of this grammar can be, which
    /// is how the value rules below refuse a word that is not text.
    fn peek_word(&self) -> Option<String> {
        String::from_utf8(self.peek_word_bytes()?).ok()
    }
}

#[cfg(test)]
mod split_tests {
    use super::split_host_port;

    #[test]
    fn the_port_is_cut_after_the_slash_in_the_whole_word() {
        assert_eq!(split_host_port("10.0.0.0/8:80"), ("10.0.0.0/8", Some("80")));
        assert_eq!(split_host_port("1.2.3.4:22"), ("1.2.3.4", Some("22")));
        assert_eq!(split_host_port(":ssh"), ("", Some("ssh")));
        // the fuzzer's input (G9, a80ee45a): no panic, the cut on a character boundary
        assert_eq!(split_host_port("\u{FFFD}/:"), ("\u{FFFD}/", Some("")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::Services;

    /// `parse`'s outcome for a filter, as a comparable string: the filter itself, or
    /// `LEX <message>` / `BELL` for the two failure classes (exit 1 / exit 255).
    fn outcome(words: &[&str]) -> String {
        outcome_fam(words, false)
    }

    fn outcome_fam(words: &[&str], unix: bool) -> String {
        match parse(words, unix) {
            Ok(f) => format!("{f:?}"),
            Err((e, false)) => format!("LEX {}", e.lines().next().unwrap_or("")),
            Err((_, true)) => "BELL".to_string(),
        }
    }

    #[test]
    fn a_bare_address_is_a_hostcond_the_grammar_has_no_rule_for() {
        // Measured against iproute2 6.1.0: bison bellows, exit 255.
        for w in ["127.0.0.1", "10.0.0.0/8", "22", ":22"] {
            assert_eq!(outcome(&[w]), "BELL", "{w}");
        }
    }

    #[test]
    fn the_lexer_quoting_follows_parse_hostcond() {
        // `get_prefix_1` reads a 1..=3 part address, so `1.2.3` parses; the quoted
        // part is the token up to the last `:` after any `/` (ss.c:2330).
        assert_eq!(
            outcome(&["bogusfilter"]),
            "LEX Error: an inet prefix is expected rather than \"bogusfilter\"."
        );
        assert_eq!(
            outcome(&["src", "=", "bogus"]),
            "LEX Error: an inet prefix is expected rather than \"bogus\"."
        );
        assert_eq!(
            outcome(&["fe80::1"]),
            "LEX Error: an inet prefix is expected rather than \"fe80:\"."
        );
        assert_eq!(
            outcome(&["sport=:22"]),
            "LEX Error: an inet prefix is expected rather than \"sport=\"."
        );
    }

    #[test]
    fn the_port_slot_quotes_the_token_from_the_colon_on() {
        // An address-shaped token, or an operator glued into the value's place, is the
        // lexer's own failure: no service name can be shaped like that.
        assert_eq!(
            outcome(&["dport", "=:22"]),
            "LEX Error: \"=:22\" does not look like a port."
        );
        assert_eq!(
            outcome(&["dport", "=", "8.8.8.8"]),
            "LEX Error: \"8.8.8.8\" does not look like a port."
        );
    }

    #[test]
    fn a_service_name_in_the_port_slot_resolves_when_the_file_is_open() {
        // iproute2 asks `getservbyname` inside its lexer and answers a name the table does
        // not know with `Error: "x" does not look like a port.` and exit 1. `parse()` is
        // pure (no filesystem), so the name is carried and `run()` refuses it with those
        // same two lines before a row is printed (NOTES.md).
        for w in ["nosuchsvc", ":nosuchsvc", ">=80"] {
            let f = parse(&["dport", "=", w], false).unwrap().unwrap();
            assert!(
                matches!(
                    &f,
                    Filter::Port {
                        value: PortValue::Name(_),
                        ..
                    }
                ),
                "{w}"
            );
            let n = unknown_port(&f, &Services::default()).unwrap_or_else(|| panic!("{w}"));
            assert_eq!(
                word_error(&n, true, false)
                    .lines()
                    .next()
                    .unwrap()
                    .to_string(),
                format!("Error: \"{n}\" does not look like a port.")
            );
        }
        // A name the built-in list knows is a port: nothing to refuse.
        let f = parse(&["dport", "=", ":ssh"], false).unwrap().unwrap();
        assert_eq!(unknown_port(&f, &Services::default()), None);
    }

    #[test]
    fn only_equality_reaches_an_address() {
        // ssfilter.y has no other rule for a HOSTCOND, spelled either way (measured:
        // `ss -t src != 127.0.0.1` and `ss -x dst ne /tmp/u.sock` both bellow), while a
        // PORTCOND has all six.
        for op in [
            "!=", "ne", "neq", "<", "lt", "<=", "le", "leq", ">", "gt", ">=", "ge",
        ] {
            assert_eq!(outcome(&["src", op, "127.0.0.1"]), "BELL", "{op}");
            assert_eq!(
                outcome_fam(&["dst", op, "/tmp/u.sock"], true),
                "BELL",
                "-x {op}"
            );
        }
        for op in ["=", "==", "eq"] {
            assert!(
                parse(&["src", op, "127.0.0.1"], false).unwrap().is_some(),
                "{op}"
            );
        }
        for op in [
            "=", "!=", "ne", "<", "lt", "<=", "le", ">", "gt", ">=", "ge",
        ] {
            assert!(
                parse(&["dport", op, ":22"], false).unwrap().is_some(),
                "{op}"
            );
        }
    }

    #[test]
    fn values_that_lex_but_meet_no_rule_bellow() {
        // `sport = 22` itself parses; it is the SECOND one (`sport 22 22`) that bellow.
        assert_eq!(outcome(&["sport", "22", "22"]), "BELL");
        assert_eq!(outcome(&["src", "=", "127.0.0.1", "127.0.0.1"]), "BELL");
        assert_eq!(outcome(&["dport", "!", ":22"]), "BELL");
        assert_eq!(outcome(&["sport", "&&", "dport"]), "BELL");
        assert_eq!(outcome(&["("]), "BELL");
        assert_eq!(outcome(&["sport", "="]), "BELL");
    }

    #[test]
    fn filters_that_parse() {
        assert!(parse(&["sport", "=", ":22"], false).unwrap().is_some());
        assert!(parse(&["sport", "22"], false).unwrap().is_some());
        assert!(parse(&["dport", "=", ":ssh"], false).unwrap().is_some());
        assert!(parse(&["src", "=", "10.0.0.0/8"], false).unwrap().is_some());
        assert!(parse(&["src", "=", ":22"], false).unwrap().is_some());
        assert!(
            parse(&["not", "dport", "=", ":22"], false)
                .unwrap()
                .is_some()
        );
        assert!(parse(&["dport", "=", ":22", "or", "sport", "=", ":80"], false).is_ok());
        assert!(parse(&["dport", "=", ":22", "|", "sport", "=", ":80"], false).is_ok());
    }

    #[test]
    fn under_x_every_value_is_a_path() {
        // ss.c:2244's AF_UNIX branch runs before the address rules.
        assert!(parse(&["src", "=", "/tmp/u.sock"], true).unwrap().is_some());
        assert_eq!(
            outcome_fam(&["src", "=", "/tmp/u.sock"], true).find("LEX"),
            None
        );
        // even a `dport` value is a path there, so nothing can fail to lex
        assert_eq!(
            parse(&["dport", "=", "nosuchsvc"], true).unwrap(),
            Some(Filter::Addr {
                local: Some(false),
                op: Cmp::Eq,
                addr: AddrValue::Path("nosuchsvc".as_bytes().to_vec()),
            })
        );
    }

    #[test]
    fn a_classful_number_widens_like_get_prefix_1() {
        assert_eq!(
            parse(&["src", "=", "10"], false).unwrap(),
            Some(Filter::Addr {
                local: Some(true),
                op: Cmp::Eq,
                addr: AddrValue::Classful(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)), 8),
            })
        );
        assert_eq!(
            parse(&["src", "=", "10.0"], false).unwrap(),
            Some(Filter::Addr {
                local: Some(true),
                op: Cmp::Eq,
                addr: AddrValue::Net(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)), 16),
            })
        );
    }
}
