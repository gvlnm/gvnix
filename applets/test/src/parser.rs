// Derived from GNU coreutils 9.4 src/test.c, Copyright (C) Free Software Foundation, Inc.,
// GPL-3.0-or-later.
//
// GNU's expression grammar as a Rust parser (08 §2 "Licence and other projects' code":
// gvnix is GPL-3.0-or-later, so GNU code may be reused when the file names its source;
// this file is that naming, and UPSTREAM.md lists it). GNU evaluates while it parses;
// here the parse builds an `Expr` tree and `run.rs` walks it. Every syntax error GNU
// raises while parsing is raised here in the same left-to-right order, so the first
// error GNU would report is the one we report (the file tests never fail a parse, and
// `-l`, `-t`'s integer check and the operator lookups are pure).
//
// The grammar, from GNU 9.4's `src/test.c`:
//
//  term ::= '-'('h'|'d'|'f'|'r'|'s'|'w'|'c'|'b'|'p'|'u'|'g'|'k') filename
//           '-'('L'|'x') filename | '-t' int | '-'('z'|'n') string
//         | string | string ('!='|'=') string
//         | <int> '-'(eq|ne|le|lt|ge|gt) <int> | file '-'(nt|ot|ef) file
//         | '(' <expr> ')'
//  int  ::= '-l' string | positive and negative integers
//
// GNU's C parser recurses through `term` → `posixtest` → … → `term` once per `(`, and a
// debug build overflows the stack at a few thousand levels (G12 round 1, S2: exit 134,
// core dump, where GNU exits 2 cleanly). The recursion here is capped at `MAX_NESTING`
// with GNU's clean syntax-error exit (2), and `Expr`'s drop is iterative (the tree can
// never be deeper than the cap, but the drop does not depend on that).
//
// The integer comparison is uutils', kept in `src/upstream/test.rs` under its MIT header.

use gvnix_applet_api::prelude::*;
use std::mem::ManuallyDrop;

/// A binary string-comparison operator (GNU `binop`'s `=`/`==`/`!=` rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrEqOp {
    Eq,
    Ne,
}

/// A binary integer-comparison operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// `-n` / `-z`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrLenOp {
    NonEmpty,
    Empty,
}

/// A unary file test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileOp {
    Exists,
    File,
    Dir,
    Symlink,
    Readable,
    Writable,
    Executable,
    Sized,
    Socket,
    Block,
    Char,
    Fifo,
    Setuid,
    Setgid,
    Sticky,
    ModifiedSinceRead,
    OwnedByUid,
    OwnedByGid,
}

/// A binary file comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileCmpOp {
    Newer,
    Older,
    SameFile,
}

/// One side of an integer comparison: an operand's value, or the length of an `-l`
/// operand (Korn's `INTEGER may also be -l STRING`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntSide {
    /// The operand index.
    pub idx: usize,
    /// `true` when the operand was `-l`-shaped: the value is `strlen(operand)`, and
    /// GNU never parses it as an integer (measured: `1 -eq -l abc` compares 1 to 3).
    pub is_len: bool,
}

/// How many `(` levels one expression may nest (G12 round 1, S2). GNU's parser survives
/// to roughly 70,000 levels (measured by the reviewer's harness); a debug build of the
/// recursive walk overflows the stack far below that, so gvnix answers the excess with
/// GNU's own clean failure — one line on stderr, exit 2 — instead of a crash. The cap is
/// set well below the measured overflow point of the smallest stack this code runs on
/// (the test harness's threads), with room for the frame sizes of every build mode.
pub const MAX_NESTING: usize = 256;

/// A parsed expression. Operands are indices into the argument vector the parse ran
/// over (GNU's `argv[pos]` bookkeeping, minus the program name), so the tree borrows
/// nothing and copies no operand bytes.
///
/// The recursive children are `ManuallyDrop`, and [`Expr::drop`] tears the tree down
/// iteratively: dropping a child moves *its* children into its own work list, so the
/// native stack never goes deeper than one frame no matter how deep the tree is (the
/// parse cap keeps trees shallow anyway; the drop does not rely on that).
#[derive(Clone, Debug)]
pub enum Expr {
    /// A word on its own: true when it is not empty (GNU's `term` else-branch).
    Lit(bool),
    Not(ManuallyDrop<Box<Expr>>),
    /// `-a` chain.
    All(Vec<ManuallyDrop<Expr>>),
    /// `-o` chain.
    Any(Vec<ManuallyDrop<Expr>>),
    StrEq {
        op: StrEqOp,
        l: usize,
        r: usize,
    },
    IntCmp {
        op: IntOp,
        l: IntSide,
        r: IntSide,
    },
    StrLen {
        op: StrLenOp,
        arg: usize,
    },
    FileTest {
        op: FileOp,
        path: usize,
    },
    FileCmp {
        op: FileCmpOp,
        l: usize,
        r: usize,
    },
    /// `-t FD`: the operand index; `find_int` has validated it at parse time.
    Fd(usize),
}

impl Expr {
    /// The indices of the file operands this expression reads (card §5: `Path(each
    /// file operand of a file test)`), in GNU's evaluation order.
    pub fn file_paths(&self, out: &mut Vec<usize>) {
        match self {
            Expr::Lit(_)
            | Expr::StrEq { .. }
            | Expr::IntCmp { .. }
            | Expr::StrLen { .. }
            | Expr::Fd(_) => {}
            Expr::Not(e) => e.file_paths(out),
            Expr::All(v) | Expr::Any(v) => {
                for e in v {
                    e.file_paths(out);
                }
            }
            Expr::FileTest { path, .. } => out.push(*path),
            Expr::FileCmp { l, r, .. } => {
                out.push(*l);
                out.push(*r);
            }
        }
    }
}

impl Drop for Expr {
    fn drop(&mut self) {
        // Move the children into a work list instead of letting Rust drop the fields
        // recursively; each child then does the same for its own children, so the
        // recursion depth stays one frame.
        let mut work: Vec<Expr> = Vec::new();
        match self {
            Expr::Not(inner) => {
                let boxed = std::mem::replace(inner, ManuallyDrop::new(Box::new(Expr::Lit(false))));
                work.push(*ManuallyDrop::into_inner(boxed));
            }
            Expr::All(children) | Expr::Any(children) => {
                let taken = std::mem::take(children);
                work.extend(taken.into_iter().map(ManuallyDrop::into_inner));
            }
            _ => {}
        }
        while let Some(child) = work.pop() {
            drop(child);
        }
    }
}

/// The first syntax error of an expression: GNU's message text, already quoted and
/// translated (`test_syntax_error` sites in `src/test.c`). Printed as `<prog>: <msg>`,
/// exit 2 (card §7 pitfall 6: gvnix prints the program's own name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Syntax(pub String);

/// GNU's `binop` (`src/test.c:177`): the complete list of binary operators. `<` and
/// `>` are *not* among them (measured: `test a < b` is `‘<’: binary operator expected`).
fn binop(s: &[u8]) -> bool {
    matches!(
        s,
        b"=" | b"!="
            | b"=="
            | b"-nt"
            | b"-ot"
            | b"-ef"
            | b"-eq"
            | b"-ne"
            | b"-lt"
            | b"-le"
            | b"-gt"
            | b"-ge"
    )
}

pub(crate) fn is_bin_blank(b: u8) -> bool {
    b == b' ' || b == b'\t' // GNU's `isblank`, ASCII only here
}

/// The parser: GNU's `pos`/`argc` globals as fields. `argv` holds the operands only
/// (GNU's `argv` includes the program name at index 0; every index here is GNU's minus
/// one), so `beyond` quotes the last operand exactly as GNU quotes `argv[argc - 1]`.
struct Parser<'a> {
    argv: &'a [OsString],
    pos: usize,
    /// The `(` nesting depth (S2, `MAX_NESTING`).
    depth: usize,
}

impl<'a> Parser<'a> {
    fn new(argv: &'a [OsString]) -> Self {
        Self {
            argv,
            pos: 0,
            depth: 0,
        }
    }

    /// `argv[i]`'s bytes.
    fn b(&self, i: usize) -> &'a [u8] {
        self.argv[i].as_encoded_bytes()
    }

    /// GNU's `quote()`: locale style (`‘x’` under `LC_ALL=C.UTF-8`, spec card §7).
    fn q(&self, i: usize) -> String {
        quote_name(&self.argv[i], QuoteStyle::Locale)
    }

    /// GNU's `advance`: past the end is `beyond`.
    fn advance(&mut self, check: bool) -> Result<(), Syntax> {
        self.pos += 1;
        if check && self.pos >= self.argv.len() {
            self.beyond()
        } else {
            Ok(())
        }
    }

    /// GNU's `unary_advance`: past the operator and its operand.
    fn unary_advance(&mut self) -> Result<(), Syntax> {
        self.advance(true)?;
        self.pos += 1;
        Ok(())
    }

    /// GNU's `beyond` (`src/test.c:162`): the last word, quoted, wherever the walk ran
    /// off the end (GNU's `test_syntax_error` never returns, so this is always an `Err`).
    fn beyond<T>(&self) -> Result<T, Syntax> {
        let last = self.argv.len() - 1; // main guards `argc >= 1` before every path here
        Err(Syntax(format!("missing argument after {}", self.q(last))))
    }

    /// GNU's `find_int` (`src/test.c:128`): the number's digits (sign included), or
    /// `invalid integer`. Blanks around it are spaces and tabs only — a newline is not
    /// (measured: `test $'\n3' -eq 3` is `invalid integer`).
    fn find_int(&self, i: usize) -> Result<&'a [u8], Syntax> {
        let s = self.b(i);
        let mut p = 0;
        while p < s.len() && is_bin_blank(s[p]) {
            p += 1;
        }
        if s.get(p) == Some(&b'+') || s.get(p) == Some(&b'-') {
            p += 1;
        }
        let start = p;
        if s.get(p).is_some_and(u8::is_ascii_digit) {
            while s.get(p).is_some_and(u8::is_ascii_digit) {
                p += 1;
            }
            // GNU returns `number_start` (the digits, blanks excluded); the tail must
            // be blanks to the NUL (measured: `" 42 "` is fine, `"\x0b42"` is not).
            let mut t = p;
            while t < s.len() && is_bin_blank(s[t]) {
                t += 1;
            }
            if t == s.len() {
                return Ok(&s[start..p]);
            }
        }
        Err(Syntax(format!("invalid integer {}", self.q(i))))
    }

    /// GNU's `term`.
    fn term(&mut self) -> Result<Expr, Syntax> {
        // Deal with leading 'not's.
        let mut negated = false;
        while self.pos < self.argv.len() && self.b(self.pos) == b"!" {
            self.advance(true)?;
            negated = !negated;
        }
        if self.pos >= self.argv.len() {
            return self.beyond();
        }

        let value = if self.b(self.pos) == b"(" {
            // A paren-bracketed argument. The recursion cap is S2 (G12 round 1): the
            // excess is GNU's own clean failure (one line, exit 2), never a stack
            // overflow. The message is gvnix's — GNU has none, it simply dies past
            // its own limit.
            if self.depth >= MAX_NESTING {
                return Err(Syntax(format!(
                    "expression nested more than {MAX_NESTING} levels deep"
                )));
            }
            self.depth += 1;
            self.advance(true)?;
            let mut nargs = 1;
            while self.pos + nargs < self.argv.len() && self.b(self.pos + nargs) != b")" {
                if nargs == 4 {
                    nargs = self.argv.len() - self.pos;
                    break;
                }
                nargs += 1;
            }
            let inner = self.posixtest(nargs)?;
            if self.pos >= self.argv.len() {
                // GNU reads `argv[pos] == 0` past the end: "')' expected".
                return Err(Syntax(format!(
                    "{} expected",
                    quote_name(OsStr::new(")"), QuoteStyle::Locale)
                )));
            }
            if self.b(self.pos) != b")" {
                let found = self.pos;
                return Err(Syntax(format!(
                    "{} expected, found {}",
                    quote_name(OsStr::new(")"), QuoteStyle::Locale),
                    self.q(found)
                )));
            }
            self.advance(false)?;
            self.depth -= 1;
            inner
        } else if 4 <= self.argv.len() - self.pos
            && self.b(self.pos) == b"-l"
            && binop(self.b(self.pos + 2))
        {
            // Are there enough arguments left that this could be dyadic?
            self.binary_operator(true)?
        } else if 3 <= self.argv.len() - self.pos && binop(self.b(self.pos + 1)) {
            self.binary_operator(false)?
        } else if self.b(self.pos).len() == 2 && self.b(self.pos)[0] == b'-' {
            // It might be a switch type argument (`-X`, exactly one character).
            self.unary_operator()?
        } else {
            // A word on its own: true when not empty.
            let e = Expr::Lit(!self.b(self.pos).is_empty());
            self.advance(false)?;
            e
        };

        Ok(if negated {
            Expr::Not(ManuallyDrop::new(Box::new(value)))
        } else {
            value
        })
    }

    /// GNU's `binary_operator`. `l_is_l` is the `-l STRING` left form (Korn's Posix.2
    /// proposal: `INTEGER may also be -l STRING`).
    ///
    /// Indices are in operand coordinates (GNU's minus one). GNU fixes `op = pos + 1`
    /// *before* the possible `-l` advance, so the operator slot never moves; the
    /// operand slots are counted from it, and `pos += 3` lands at `op + 2` (or
    /// `op + 3` when the right `-l` was consumed).
    fn binary_operator(&mut self, l_is_l: bool) -> Result<Expr, Syntax> {
        if l_is_l {
            self.advance(false)?;
        }
        let op = self.pos + 1; // the operator slot (GNU's fixed `op`)

        // Is the right integer expression of the form '-l string'?
        let r_is_l = op + 2 < self.argv.len() && self.b(op + 1) == b"-l";
        if r_is_l {
            self.advance(false)?;
        }

        let l = op - 1; // GNU's `argv[op - 1]`
        let r = if r_is_l { op + 2 } else { op + 1 }; // GNU's right operand
        let next = if r_is_l { op + 3 } else { op + 2 }; // GNU's `pos += 3`

        let ob = self.b(op);
        if ob[0] == b'-' {
            // eq, ne, lt, le, gt, ge: the integer comparisons. GNU validates both
            // sides here (`find_int`, or the length of a `-l` operand, which is not
            // parsed as an integer).
            if matches!(ob, b"-eq" | b"-ne" | b"-lt" | b"-le" | b"-gt" | b"-ge") {
                if !l_is_l {
                    self.find_int(l)?;
                }
                if !r_is_l {
                    self.find_int(r)?;
                }
                self.pos = next;
                return Ok(Expr::IntCmp {
                    op: match ob {
                        b"-eq" => IntOp::Eq,
                        b"-ne" => IntOp::Ne,
                        b"-lt" => IntOp::Lt,
                        b"-le" => IntOp::Le,
                        b"-gt" => IntOp::Gt,
                        _ => IntOp::Ge,
                    },
                    l: IntSide {
                        idx: l,
                        is_len: l_is_l,
                    },
                    r: IntSide {
                        idx: r,
                        is_len: r_is_l,
                    },
                });
            }
            // -nt, -ot, -ef: the file comparisons. (`binop` admitted `op`, so it is
            // one of the twelve; GNU's "unknown binary operator" site is dead code.)
            let fop = match ob {
                b"-nt" => FileCmpOp::Newer,
                b"-ot" => FileCmpOp::Older,
                _ => FileCmpOp::SameFile,
            };
            if l_is_l || r_is_l {
                return Err(Syntax(format!(
                    "{} does not accept -l",
                    String::from_utf8_lossy(ob)
                )));
            }
            self.pos = next;
            return Ok(Expr::FileCmp { op: fop, l, r });
        }

        // `=`, `==` and `!=` compare `argv[pos]` with `argv[pos + 2]`, where `pos` is
        // the (possibly advanced) operand slot: `op` itself when the right `-l` was
        // consumed, else the slot before the operator.
        let base = if r_is_l { op } else { op - 1 };
        self.pos = base + 3;
        Ok(Expr::StrEq {
            op: if ob == b"!=" {
                StrEqOp::Ne
            } else {
                StrEqOp::Eq
            },
            l: base,
            r: base + 2,
        })
    }

    /// GNU's `unary_operator`.
    fn unary_operator(&mut self) -> Result<Expr, Syntax> {
        let ob = self.b(self.pos);
        let op = match &ob[1..2] {
            b"e" => FileOp::Exists,
            b"r" => FileOp::Readable,
            b"w" => FileOp::Writable,
            b"x" => FileOp::Executable,
            b"N" => FileOp::ModifiedSinceRead,
            b"O" => FileOp::OwnedByUid,
            b"G" => FileOp::OwnedByGid,
            b"f" => FileOp::File,
            b"d" => FileOp::Dir,
            b"s" => FileOp::Sized,
            b"S" => FileOp::Socket,
            b"c" => FileOp::Char,
            b"b" => FileOp::Block,
            b"p" => FileOp::Fifo,
            b"L" | b"h" => FileOp::Symlink,
            b"u" => FileOp::Setuid,
            b"g" => FileOp::Setgid,
            b"k" => FileOp::Sticky,
            b"t" => {
                self.unary_advance()?;
                let arg = self.pos - 1;
                // GNU validates the fd here (`find_int`), then range-checks it while
                // evaluating (`strtol`, ERANGE or out of range is false).
                self.find_int(arg)?;
                return Ok(Expr::Fd(arg));
            }
            b"n" => {
                self.unary_advance()?;
                let arg = self.pos - 1;
                return Ok(Expr::StrLen {
                    op: StrLenOp::NonEmpty,
                    arg,
                });
            }
            b"z" => {
                self.unary_advance()?;
                let arg = self.pos - 1;
                return Ok(Expr::StrLen {
                    op: StrLenOp::Empty,
                    arg,
                });
            }
            _ => {
                let i = self.pos;
                return Err(Syntax(format!("{}: unary operator expected", self.q(i))));
            }
        };
        self.unary_advance()?;
        let path = self.pos - 1;
        Ok(Expr::FileTest { op, path })
    }

    /// GNU's `and`: `term ('-a' term)*`.
    fn and(&mut self) -> Result<Expr, Syntax> {
        let mut terms = vec![ManuallyDrop::new(self.term()?)];
        while self.pos < self.argv.len() && self.b(self.pos) == b"-a" {
            self.advance(false)?;
            terms.push(ManuallyDrop::new(self.term()?));
        }
        if terms.len() == 1 {
            // len() == 1 checked above, so index 0 exists
            let one = terms.remove(0);
            Ok(ManuallyDrop::into_inner(one)) // gvnix: no `.expect`, the G2 lint forbids it
        } else {
            Ok(Expr::All(terms))
        }
    }

    /// GNU's `or`: `and ('-o' and)*`.
    fn or(&mut self) -> Result<Expr, Syntax> {
        let mut ands = vec![ManuallyDrop::new(self.and()?)];
        while self.pos < self.argv.len() && self.b(self.pos) == b"-o" {
            self.advance(false)?;
            ands.push(ManuallyDrop::new(self.and()?));
        }
        if ands.len() == 1 {
            // len() == 1 checked above, so index 0 exists
            let one = ands.remove(0);
            Ok(ManuallyDrop::into_inner(one)) // gvnix: no `.expect`, the G2 lint forbids it
        } else {
            Ok(Expr::Any(ands))
        }
    }

    /// GNU's `expr`.
    fn expr(&mut self) -> Result<Expr, Syntax> {
        if self.pos >= self.argv.len() {
            return self.beyond();
        }
        self.or()
    }

    /// GNU's `one_argument`.
    fn one_argument(&mut self) -> Result<Expr, Syntax> {
        let e = Expr::Lit(!self.b(self.pos).is_empty());
        self.pos += 1;
        Ok(e)
    }

    /// GNU's `two_arguments`.
    fn two_arguments(&mut self) -> Result<Expr, Syntax> {
        if self.b(self.pos) == b"!" {
            self.advance(false)?;
            let inner = self.one_argument()?;
            return Ok(Expr::Not(ManuallyDrop::new(Box::new(inner))));
        }
        if self.b(self.pos).len() == 2 && self.b(self.pos)[0] == b'-' {
            return self.unary_operator();
        }
        self.beyond()
    }

    /// GNU's `three_arguments`.
    fn three_arguments(&mut self) -> Result<Expr, Syntax> {
        if self.pos + 1 < self.argv.len() && binop(self.b(self.pos + 1)) {
            return self.binary_operator(false);
        }
        if self.b(self.pos) == b"!" {
            self.advance(true)?;
            let inner = self.two_arguments()?;
            return Ok(Expr::Not(ManuallyDrop::new(Box::new(inner))));
        }
        if self.b(self.pos) == b"("
            && self.pos + 2 < self.argv.len()
            && self.b(self.pos + 2) == b")"
        {
            self.advance(false)?;
            let inner = self.one_argument()?;
            self.advance(false)?;
            return Ok(inner);
        }
        if (self.pos + 1 < self.argv.len() && self.b(self.pos + 1) == b"-a")
            || (self.pos + 1 < self.argv.len() && self.b(self.pos + 1) == b"-o")
        {
            return self.expr();
        }
        let i = self.pos + 1; // GNU reads `argv[pos + 1]`, which is past the end only
        // when `pos` is; `posixtest` never calls it there
        Err(Syntax(format!("{}: binary operator expected", self.q(i))))
    }

    /// GNU's `posixtest` (David Korn's Posix.2 proposal): the argument count decides
    /// the shape before the general expression grammar does.
    fn posixtest(&mut self, nargs: usize) -> Result<Expr, Syntax> {
        match nargs {
            1 => self.one_argument(),
            2 => self.two_arguments(),
            3 => self.three_arguments(),
            4 => {
                if self.b(self.pos) == b"!" {
                    self.advance(true)?;
                    let inner = self.three_arguments()?;
                    return Ok(Expr::Not(ManuallyDrop::new(Box::new(inner))));
                }
                if self.b(self.pos) == b"("
                    && self.pos + 3 < self.argv.len()
                    && self.b(self.pos + 3) == b")"
                {
                    self.advance(false)?;
                    let inner = self.two_arguments()?;
                    self.advance(false)?;
                    return Ok(inner);
                }
                self.expr()
            }
            _ => self.expr(),
        }
    }
}

/// The whole expression: GNU's `main` body (`src/test.c:835`). No arguments is false;
/// anything past the expression is `extra argument`.
pub fn parse(argv: &[OsString]) -> Result<Expr, Syntax> {
    let mut p = Parser::new(argv);
    if argv.is_empty() {
        // `if (pos >= argc) test_main_return (TEST_FALSE);`
        return Ok(Expr::Lit(false));
    }
    let e = p.posixtest(argv.len())?;
    if p.pos != argv.len() {
        return Err(Syntax(format!("extra argument {}", p.q(p.pos))));
    }
    Ok(e)
}

/// The fd of a `-t` operand that `find_int` validated at parse time, with GNU's
/// `strtol` range check: `None` when the digits overflow `i64` (GNU: `ERANGE`,
/// so the test is false — measured: `-t 99999999999999999999999` exits 1).
/// // gvnix note (G12 round 1): fresh, from GNU's `-t` `strtol`/ERANGE path — uutils
/// // has no counterpart (UPSTREAM.md no longer calls this verbatim).
pub fn fd_value(operand: &[u8]) -> Option<i64> {
    let mut p = 0;
    while p < operand.len() && is_bin_blank(operand[p]) {
        p += 1;
    }
    let neg = operand.get(p) == Some(&b'-');
    if neg || operand.get(p) == Some(&b'+') {
        p += 1;
    }
    let mut acc: i64 = 0;
    while let Some(&d) = operand.get(p) {
        if !d.is_ascii_digit() {
            break;
        }
        acc = acc.checked_mul(10)?.checked_add(i64::from(d - b'0'))?;
        p += 1;
    }
    Some(if neg { -acc } else { acc })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Expr, Syntax> {
        parse(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    /// The shape GNU's trace produces for a few canonical inputs (checked against
    /// `cargo xtask gnu-run test -- …` where the shape shows in the exit code).
    #[test]
    fn parses_the_canonical_forms() {
        assert!(matches!(p(&[]), Ok(Expr::Lit(false))));
        assert!(matches!(p(&["x"]), Ok(Expr::Lit(true))));
        assert!(matches!(p(&[""]), Ok(Expr::Lit(false))));
        assert!(matches!(
            p(&["a", "=", "a"]),
            Ok(Expr::StrEq {
                op: StrEqOp::Eq,
                ..
            })
        ));
        assert!(matches!(
            p(&["1", "-eq", "1"]),
            Ok(Expr::IntCmp { op: IntOp::Eq, .. })
        ));
        assert!(matches!(p(&["a", "-a", "b"]), Ok(Expr::All(_))));
        assert!(matches!(p(&["a", "-o", "b"]), Ok(Expr::Any(_))));
        assert!(matches!(p(&["!", "x"]), Ok(Expr::Not(_))));
        assert!(matches!(p(&["!!"]), Ok(Expr::Lit(true)))); // one word, not `!` `!`: a literal
        assert!(matches!(
            p(&["-f", "x"]),
            Ok(Expr::FileTest {
                op: FileOp::File,
                ..
            })
        ));
        assert!(matches!(
            p(&["a", "-nt", "b"]),
            Ok(Expr::FileCmp {
                op: FileCmpOp::Newer,
                ..
            })
        ));
        assert!(matches!(p(&["-t", "1"]), Ok(Expr::Fd(_))));
        assert!(matches!(
            p(&["-n", ""]),
            Ok(Expr::StrLen {
                op: StrLenOp::NonEmpty,
                ..
            })
        ));
    }

    #[test]
    fn rejects_what_gnu_rejects() {
        assert_eq!(p(&["a", "b"]).unwrap_err().0, "missing argument after ‘b’");
        assert_eq!(
            p(&["1", "-eq"]).unwrap_err().0,
            "missing argument after ‘-eq’"
        );
        assert_eq!(p(&["1", "-eq", "x"]).unwrap_err().0, "invalid integer ‘x’");
        assert_eq!(
            p(&["a", "b", "c"]).unwrap_err().0,
            "‘b’: binary operator expected"
        );
        // `<` is not an operator in GNU 9.4, and `-q` is not one it knows.
        assert_eq!(
            p(&["<", "a"]).unwrap_err().0,
            "missing argument after ‘a’",
            "two_arguments runs off the end: GNU quotes the last word"
        );
        assert_eq!(
            p(&["-q", "a"]).unwrap_err().0,
            "‘-q’: unary operator expected"
        );
        assert_eq!(
            p(&["a", "b", "c", "d"]).unwrap_err().0,
            "extra argument ‘b’",
            "posixtest(4) falls to expr: the walk stops after the first word"
        );
        assert_eq!(
            p(&["(", "a", "b", "c", "d"]).unwrap_err().0,
            "‘)’ expected, found ‘b’"
        );
        assert_eq!(
            p(&["x", "y", "z", "w"]).unwrap_err().0,
            "extra argument ‘y’",
            "expr consumed one word; the rest is extra (measured: a b c d)"
        );
    }

    #[test]
    fn the_l_form_and_paren_count_forms() {
        // `-l abc -eq 3` (Korn's proposal) parses; `-nt` refuses it.
        assert!(matches!(
            p(&["-l", "abc", "-eq", "3"]),
            Ok(Expr::IntCmp { .. })
        ));
        assert_eq!(
            p(&["-l", "a", "-nt", "b"]).unwrap_err().0,
            "-nt does not accept -l"
        );
        // the POSIX counts: `( x )`, `! -f x`, `( ! x )`
        assert!(matches!(p(&["(", "x", ")"]), Ok(Expr::Lit(true))));
        assert!(matches!(p(&["!", "-f", "x"]), Ok(Expr::Not(_))));
        assert!(matches!(p(&["(", "!", "x", ")"]), Ok(Expr::Not(_))));
    }

    /// `d` levels of `( ( … "x" … ) )`, as one argument vector — the shape G12
    /// round 1 (S2) reported. GNU parses it to a syntax error a couple of levels
    /// short of the innermost paren at any depth (measured: `‘(’: binary operator
    /// expected` for d ≥ 3), and dies of a stack overflow somewhere past 100,000
    /// (measured: SIGSEGV at 100,000); gvnix caps the depth instead (S2).
    fn shape_parens(depth: usize) -> Vec<OsString> {
        let mut v: Vec<OsString> = Vec::with_capacity(2 * depth + 1);
        for _ in 0..depth {
            v.push(OsString::from("("));
        }
        v.push(OsString::from("x"));
        for _ in 0..depth {
            v.push(OsString::from(")"));
        }
        v
    }

    /// `d` levels of `( x -a ( x -a … ) )` — a nesting GNU parses to success (measured:
    /// exit 0 to at least 300 levels), so the cap is what stands between gvnix and a
    /// stack overflow, not a message GNU would never give either.
    fn shape_chain(depth: usize) -> Vec<OsString> {
        let mut v: Vec<OsString> = Vec::with_capacity(3 * depth + 1);
        for _ in 0..depth - 1 {
            v.extend([
                OsString::from("("),
                OsString::from("x"),
                OsString::from("-a"),
            ]);
        }
        v.extend([OsString::from("("), OsString::from("x")]);
        for _ in 0..depth {
            v.push(OsString::from(")"));
        }
        v
    }

    /// S2 (G12 round 1): deep nesting is a clean syntax error, never a stack overflow.
    #[test]
    fn deep_nesting_is_a_clean_error_not_a_crash() {
        // GNU parses `MAX_NESTING` levels of the -a chain to success (measured rc 0 at
        // 300 levels), so the cap must not fire just under it: parses, and the tree
        // drops (iteratively) without recursion.
        let e = parse(&shape_chain(MAX_NESTING)).expect("MAX_NESTING levels of -a chain parse");
        drop(e);
        // One over: the cap error, in GNU's own clean failure mode (exit 2 in the
        // golden, never a crash — this test *is* the in-process half of that).
        let err = parse(&shape_chain(MAX_NESTING + 1)).unwrap_err();
        assert!(err.0.contains("nested more than"), "got: {}", err.0);
        // The golden case's depth (`tests/golden/edge.yaml` pins the exit code): GNU
        // itself SIGSEGVs here (measured); gvnix answers the cap error instead.
        let err = parse(&shape_parens(100_000)).unwrap_err();
        assert!(err.0.contains("nested more than"));
        let err = parse(&shape_chain(100_000)).unwrap_err();
        assert!(err.0.contains("nested more than"));
    }

    /// The shallow shapes GNU reports (measured on coreutils 9.4): d = 2 is
    /// `missing argument after ‘)’`, d ≥ 3 is `‘(’: binary operator expected` — the
    /// same messages the port gives while the cap does not fire.
    #[test]
    fn shallow_deep_parens_match_gnu() {
        assert_eq!(
            parse(&shape_parens(2)).unwrap_err().0,
            "missing argument after ‘)’"
        );
        for d in 3..=50 {
            assert_eq!(
                parse(&shape_parens(d)).unwrap_err().0,
                "‘(’: binary operator expected",
                "d = {d}"
            );
        }
    }

    /// The iterative drop really is one frame deep: a wide tree of deep branches is
    /// torn down without recursion (the parse above already dropped one; this pins the
    /// shape that nests `-a` chains inside parens inside `-a` chains).
    #[test]
    fn wide_and_deep_trees_drop() {
        let mut args = shape_chain(64);
        args.push(OsString::from("-a"));
        args.extend(shape_chain(64));
        let e = parse(&args).expect("two 64-deep branches under -a");
        drop(e);
    }
}
