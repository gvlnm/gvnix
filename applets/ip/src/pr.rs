//! iproute2's output layer (`lib/json_print.c`, `lib/json_writer.c` of iproute2 6.1.0),
//! ported so that one printing path gives ip's text, `-j` and `-j -p`, as in ip itself:
//! every `print_*(PRINT_ANY, key, fmt, value)` is [`P::any`] here, which writes `fmt`'s text
//! in text mode and `"key": value` in JSON mode.

/// A JSON value as iproute2 prints it.
#[derive(Clone, Debug)]
pub enum J<'a> {
    Str(&'a str),
    U(u64),
    I(i64),
    Bool(bool),
    Null,
}

/// The printer: text (`_SL_` is `\n`, or `\` under `-oneline`) or JSON.
pub struct P {
    pub out: String,
    json: bool,
    pretty: bool,
    /// `_SL_`
    pub sl: &'static str,
    depth: u32,
    sep: bool,
}

impl P {
    pub fn new(json: bool, pretty: bool, oneline: bool) -> P {
        P {
            out: String::new(),
            json,
            pretty: json && pretty,
            sl: if oneline { "\\" } else { "\n" },
            depth: 0,
            sep: false,
        }
    }

    pub fn is_json(&self) -> bool {
        self.json
    }

    pub fn take(&mut self) -> String {
        std::mem::take(&mut self.out)
    }

    // ---- json_writer.c ----
    fn indent(&mut self) {
        for _ in 0..self.depth {
            self.out.push_str("    ");
        }
    }
    fn eol(&mut self) {
        if self.pretty {
            self.out.push('\n');
            self.indent();
        }
    }
    fn eor(&mut self) {
        if self.sep {
            self.out.push(',');
        }
        self.sep = true;
    }
    fn puts(&mut self, s: &str) {
        self.out.push('"');
        for c in s.chars() {
            match c {
                '\t' => self.out.push_str("\\t"),
                '\n' => self.out.push_str("\\n"),
                '\r' => self.out.push_str("\\r"),
                '\u{c}' => self.out.push_str("\\f"),
                '\u{8}' => self.out.push_str("\\b"),
                '\\' => self.out.push_str("\\\\"),
                '"' => self.out.push_str("\\\""),
                c => self.out.push(c),
            }
        }
        self.out.push('"');
    }
    fn begin(&mut self, c: char) {
        self.eor();
        self.out.push(c);
        self.depth += 1;
        self.sep = false;
    }
    fn end(&mut self, c: char) {
        self.depth -= 1;
        if self.sep {
            self.eol();
        }
        self.out.push(c);
        self.sep = true;
    }
    fn name(&mut self, n: &str) {
        self.eor();
        self.eol();
        self.sep = false;
        self.puts(n);
        self.out.push(':');
        if self.pretty {
            self.out.push(' ');
        }
    }
    fn value(&mut self, v: &J) {
        match v {
            J::Str(s) => {
                self.eor();
                self.puts(s);
            }
            J::U(n) => {
                self.eor();
                self.out.push_str(&n.to_string());
            }
            J::I(n) => {
                self.eor();
                self.out.push_str(&n.to_string());
            }
            J::Bool(b) => {
                self.eor();
                self.out.push_str(if *b { "true" } else { "false" });
            }
            J::Null => {
                self.eor();
                self.out.push_str("null");
            }
        }
    }

    // ---- json_print.c ----
    /// `new_json_obj`: the outer array of a JSON run.
    pub fn start(&mut self) {
        if self.json {
            self.begin('[');
            if self.pretty {
                self.out.push(' ');
            }
        }
    }
    /// `delete_json_obj`: closes the outer array, then a newline.
    pub fn finish(&mut self) {
        if self.json {
            self.close_array_json();
            self.out.push('\n');
        }
    }

    /// `print_*(PRINT_ANY, key, …)`: `text` in text mode, `key: v` (or `v` in an array) in
    /// JSON.
    pub fn any(&mut self, key: Option<&str>, text: &str, v: J) {
        if self.json {
            if let Some(k) = key {
                self.name(k);
            }
            self.value(&v);
        } else {
            self.out.push_str(text);
        }
    }
    /// `PRINT_FP` only.
    pub fn text(&mut self, t: &str) {
        if !self.json {
            self.out.push_str(t);
        }
    }
    /// `PRINT_JSON` only.
    pub fn json(&mut self, key: Option<&str>, v: J) {
        if self.json {
            if let Some(k) = key {
                self.name(k);
            }
            self.value(&v);
        }
    }
    /// `print_nl`.
    pub fn nl(&mut self) {
        if !self.json {
            self.out.push_str(self.sl);
        }
    }
    /// `open_json_object(key)` (JSON only).
    pub fn open_obj(&mut self, key: Option<&str>) {
        if self.json {
            if let Some(k) = key {
                self.name(k);
            }
            self.begin('{');
        }
    }
    pub fn close_obj(&mut self) {
        if self.json {
            self.end('}');
        }
    }
    /// `open_json_array(PRINT_ANY|PRINT_JSON, key)`: in text mode `text` (iproute2 passes
    /// `"<"` for link flags, nothing elsewhere).
    pub fn open_array(&mut self, key: Option<&str>, text: &str) {
        if self.json {
            if let Some(k) = key {
                self.name(k);
            }
            self.begin('[');
            if self.pretty {
                self.out.push(' ');
            }
        } else {
            self.out.push_str(text);
        }
    }
    fn close_array_json(&mut self) {
        if self.pretty && self.sep {
            self.out.push(' ');
        }
        self.sep = false;
        self.end(']');
    }
    /// `close_json_array(…, text)`.
    pub fn close_array(&mut self, text: &str) {
        if self.json {
            self.close_array_json();
        } else {
            self.out.push_str(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link_like(p: &mut P) {
        p.start();
        p.open_obj(None);
        p.any(Some("ifindex"), "2: ", J::U(2));
        p.open_array(Some("flags"), "<");
        p.any(None, "UP,", J::Str("UP"));
        p.any(None, "LOWER_UP", J::Str("LOWER_UP"));
        p.close_array("> ");
        p.open_array(Some("addr_info"), "");
        p.open_obj(None);
        p.any(Some("local"), "10.0.0.1", J::Str("10.0.0.1"));
        p.close_obj();
        p.close_array("");
        p.open_array(Some("none"), "");
        p.close_array("");
        p.close_obj();
        p.finish();
    }

    #[test]
    fn json_compact_and_pretty_match_iproute2s_writer() {
        let mut p = P::new(true, false, false);
        link_like(&mut p);
        assert_eq!(
            p.out,
            "[{\"ifindex\":2,\"flags\":[\"UP\",\"LOWER_UP\"],\"addr_info\":[{\"local\":\"10.0.0.1\"}],\"none\":[]}]\n"
        );
        let mut p = P::new(true, true, false);
        link_like(&mut p);
        assert_eq!(
            p.out,
            "[ {\n        \"ifindex\": 2,\n        \"flags\": [ \"UP\",\"LOWER_UP\" ],\n        \"addr_info\": [ {\n                \"local\": \"10.0.0.1\"\n            } ],\n        \"none\": [ ]\n    } ]\n"
        );
        let mut p = P::new(false, false, false);
        link_like(&mut p);
        assert_eq!(p.out, "2: <UP,LOWER_UP> 10.0.0.1");
    }
}
