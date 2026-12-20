// The expression evaluator (spec card §7: GNU 9.4 semantics).
//
// Ported from vendor/uutils-coreutils/src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (parser, operator tables, `is_truthy`, evaluation) and .../locale_aware.rs (the locale-aware
// index/length/substr/comparison), with the GNU differences UPSTREAM.md records:
//
// - evaluation is eager, like GNU's: an operator's value is computed as its operands are
//   parsed, so `2 - - 1` is a non-integer argument before a trailing junk is seen. The one
//   exception is the right side of `|`/`&`, which GNU does not evaluate when the left side
//   decides the result (pitfall 6); that side is parsed into a deferred tree instead.
// - integers follow GNU's rule (an optional `-`, then digits — `+1` is not an integer), not
//   Rust's `BigInt` parser, which also accepts `+1`.
// - `:` goes through the core's `gnu::posix_regex` (a leftmost-longest BRE engine); the
//   upstream BRE→fancy-regex transpiler is the fallback for back-references only (§11).
// - `locale_aware_length` counts a character per valid UTF-8 sequence and per invalid byte,
//   as glibc does, where upstream fell back to the byte count for the whole string.

use std::collections::HashSet;
use std::fmt;

use gvnix_applet_api::collate::Collation;
use gvnix_applet_api::gnu::posix_regex::{Dialect, PosixOptions, PosixRegex, PosixRegexError};
use gvnix_applet_api::locale::Codeset;
use num_bigint::BigInt;

use crate::platform;
use crate::upstream::bre::{BreError, check_posix_regex_errors, transpile_bre_to_ere};

pub type ExprResult<T> = Result<T, ExprError>;

/// An error of evaluation. The [`fmt::Display`] text is what GNU prints after `expr: `
/// (spec card §7.2, §7.8): the syntax errors and `non-integer argument`/`division by zero`
/// are gvnix's own, the regex texts are glibc's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprError {
    /// `syntax error: unexpected argument ‘x’`
    UnexpectedArgument(Vec<u8>),
    /// `syntax error: missing argument after ‘x’`
    MissingArgument(Vec<u8>),
    /// `syntax error: unexpected ')'`
    UnexpectedCloseParen,
    /// `syntax error: expecting ')' after ‘x’`
    ExpectCloseAfter(Vec<u8>),
    /// `syntax error: expecting ')' instead of ‘x’`
    ExpectCloseInsteadOf(Vec<u8>),
    /// `non-integer argument`
    NonIntegerArgument,
    /// `division by zero`
    DivisionByZero,
    /// A regular-expression error; the string is glibc's text, unquoted.
    Regex(String),
    /// An internal invariant was violated. Never surfaces: 04 §7 forbids panicking, and
    /// every site is a structural impossibility (a leaf has no children, an arity the
    /// parser checked is missing).
    Internal,
}

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedArgument(a) => {
                write!(f, "syntax error: unexpected argument {}", quote(a))
            }
            Self::MissingArgument(a) => {
                write!(f, "syntax error: missing argument after {}", quote(a))
            }
            Self::UnexpectedCloseParen => f.write_str("syntax error: unexpected ')'"),
            Self::ExpectCloseAfter(a) => {
                write!(f, "syntax error: expecting ')' after {}", quote(a))
            }
            Self::ExpectCloseInsteadOf(a) => {
                write!(f, "syntax error: expecting ')' instead of {}", quote(a))
            }
            Self::NonIntegerArgument => f.write_str("non-integer argument"),
            Self::DivisionByZero => f.write_str("division by zero"),
            Self::Regex(text) => f.write_str(text),
            Self::Internal => f.write_str("internal error"),
        }
    }
}

/// GNU quotes the offending token in ‘…’, in the locale's style (spec card §7.2).
fn quote(b: &[u8]) -> String {
    platform::quote_bytes(b)
}

// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`BinOp`, `RelationOp`, `NumericOp`, `StringOp`), same variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Relation(RelationOp),
    Numeric(NumericOp),
    String(StringOp),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationOp {
    Lt,
    Leq,
    Eq,
    Neq,
    Gt,
    Geq,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumericOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringOp {
    Match,
    Index,
    And,
    Or,
}

/// The environment the evaluator needs beyond its operands: the stage's collation for
/// string comparison (spec card §7.5). The codeset comes from `Codeset::current()`,
/// which `run()` has pinned with [`gvnix_applet_api::locale::CodesetScope`].
pub struct Env<'a> {
    pub coll: &'a Collation,
}

// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`NumOrStr`)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NumOrStr {
    Num(BigInt),
    Str(Vec<u8>),
}

impl NumOrStr {
    /// GNU's integer rule (spec card §7.4): an optional `-`, then decimal digits, nothing
    /// else. Upstream's `to_bigint` used `BigInt::from_str`, which also accepts `+1`.
    fn as_gnu_bigint(&self) -> Option<BigInt> {
        match self {
            Self::Num(num) => Some(num.clone()),
            Self::Str(bytes) => {
                let s = std::str::from_utf8(bytes).ok()?;
                if s.starts_with('+') {
                    return None;
                }
                s.parse::<BigInt>().ok()
            }
        }
    }

    fn eval_as_bigint(self) -> ExprResult<BigInt> {
        match self.as_gnu_bigint() {
            Some(num) => Ok(num),
            None => Err(ExprError::NonIntegerArgument),
        }
    }

    fn eval_as_string(self) -> Vec<u8> {
        match self {
            Self::Num(num) => num.to_string().into_bytes(),
            Self::Str(bytes) => bytes,
        }
    }
}

impl From<usize> for NumOrStr {
    fn from(num: usize) -> Self {
        Self::Num(BigInt::from(num))
    }
}

// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`is_truthy`)
/// Determine whether `expr` should evaluate the string as "truthy"
///
/// Truthy strings are either empty or match the regex "-?0+".
pub fn is_truthy(s: &NumOrStr) -> bool {
    match s {
        NumOrStr::Num(num) => *num != BigInt::from(0),
        NumOrStr::Str(bytes) => {
            // Edge case: `-` followed by nothing is truthy
            if bytes == b"-" {
                return true;
            }

            let mut rest = bytes.iter().copied();

            // Empty string is falsy
            let Some(first) = rest.next() else {
                return false;
            };

            let is_zero = (first == b'-' || first == b'0') && rest.all(|b| b == b'0');
            !is_zero
        }
    }
}

impl BinOp {
    fn eval(
        self,
        env: &Env,
        left: ExprResult<NumOrStr>,
        right: ExprResult<NumOrStr>,
    ) -> ExprResult<NumOrStr> {
        match self {
            Self::Relation(op) => op.eval(env, left, right),
            Self::Numeric(op) => op.eval(env, left, right),
            Self::String(op) => op.eval(env, left, right),
        }
    }

    fn is_shortcircuit(self) -> bool {
        matches!(self, Self::String(StringOp::Or | StringOp::And))
    }
}

impl RelationOp {
    // upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`RelationOp::eval`),
    // adapted: the locale comparison is the core's `Collation` instead of uucore's collator.
    fn eval(
        self,
        env: &Env,
        a: ExprResult<NumOrStr>,
        b: ExprResult<NumOrStr>,
    ) -> ExprResult<NumOrStr> {
        // Make sure that the given comparison validates the relational operator.
        let check_cmp = |cmp| {
            use RelationOp::{Eq, Geq, Gt, Leq, Lt, Neq};
            use std::cmp::Ordering::{Equal, Greater, Less};
            matches!(
                (self, cmp),
                (Lt | Leq | Neq, Less) | (Leq | Eq | Geq, Equal) | (Gt | Geq | Neq, Greater)
            )
        };

        let a = a?;
        let b = b?;
        let b = if let (Some(a), Some(b)) = (a.as_gnu_bigint(), b.as_gnu_bigint()) {
            check_cmp(a.cmp(&b))
        } else {
            // These comparisons should be using locale settings
            let a = a.eval_as_string();
            let b = b.eval_as_string();
            check_cmp(env.coll.compare(&a, &b))
        };
        if b { Ok(1.into()) } else { Ok(0.into()) }
    }
}

impl NumericOp {
    // upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`NumericOp::eval`)
    fn eval(
        self,
        env: &Env,
        left: ExprResult<NumOrStr>,
        right: ExprResult<NumOrStr>,
    ) -> ExprResult<NumOrStr> {
        let _ = env;
        let a = left?.eval_as_bigint()?;
        let b = right?.eval_as_bigint()?;
        Ok(NumOrStr::Num(match self {
            Self::Add => a + b,
            Self::Sub => a - b,
            Self::Mul => a * b,
            Self::Div => match a.checked_div(&b) {
                Some(x) => x,
                None => return Err(ExprError::DivisionByZero),
            },
            Self::Mod => {
                if a.checked_div(&b).is_none() {
                    return Err(ExprError::DivisionByZero);
                }
                a % b
            }
        }))
    }
}

impl StringOp {
    // upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`StringOp::eval`)
    fn eval(
        self,
        env: &Env,
        left: ExprResult<NumOrStr>,
        right: ExprResult<NumOrStr>,
    ) -> ExprResult<NumOrStr> {
        let _ = env; // the locale-aware ops read `Codeset::current()`
        match self {
            Self::Or => {
                let left = left?;
                if is_truthy(&left) {
                    return Ok(left);
                }
                let right = right?;
                if is_truthy(&right) {
                    return Ok(right);
                }
                Ok(0.into())
            }
            Self::And => {
                let left = left?;
                if !is_truthy(&left) {
                    return Ok(0.into());
                }
                let right = right?;
                if !is_truthy(&right) {
                    return Ok(0.into());
                }
                Ok(left)
            }
            Self::Match => {
                let left_bytes = left?.eval_as_string();
                let right_bytes = right?.eval_as_string();
                match_expr(&left_bytes, &right_bytes)
            }
            Self::Index => {
                let left = left?.eval_as_string();
                let right = right?.eval_as_string();
                Ok(locale_aware_index(&left, &right).into())
            }
        }
    }
}

/// Apply `op` to an operand whose value is known and a right side that is a
/// not-yet-evaluated tree: the short-circuit of `|` and `&` (spec card §7.6), as GNU
/// evaluates them — the unused side is never evaluated, so its errors never surface.
fn shortcircuit(op: BinOp, env: &Env, left: NumOrStr, right: Node) -> ExprResult<NumOrStr> {
    match op {
        BinOp::String(StringOp::Or) => {
            if is_truthy(&left) {
                Ok(left)
            } else {
                let right = right.eval(env)?;
                // `'' | ''` is `0`, not the empty string (spec card §7.6).
                if is_truthy(&right) {
                    Ok(right)
                } else {
                    Ok(0.into())
                }
            }
        }
        BinOp::String(StringOp::And) => {
            if !is_truthy(&left) {
                Ok(0.into())
            } else {
                let right = right.eval(env)?;
                if is_truthy(&right) {
                    Ok(left)
                } else {
                    Ok(0.into())
                }
            }
        }
        // Only `|` and `&` short-circuit; the caller picks the arm (spec card §7.6).
        _ => Err(ExprError::Internal),
    }
}

// ---------------------------------------------------------------------------
// The deferred right-hand side of `|`/`&`: a small tree, evaluated on demand.
// ---------------------------------------------------------------------------

/// A node of the deferred tree. Upstream built the whole AST and evaluated it with an
/// explicit stack (to survive deeply nested input); here only the right side of `|`/`&`
/// is a tree, but the same rules apply: evaluation and `Drop` are iterative so a deeply
/// nested operand cannot overflow the stack (the fuzz corpus generates them).
///
/// The inner enum is separate from the `Drop` impl the way upstream split `AstNode`
/// from `AstNodeInner`: the wrapper's `drop` can then replace its field with an empty
/// inner and move the detached children out of the inner, which has no `Drop` of its
/// own.
pub struct Node {
    inner: NodeInner,
}

// Hand-written Clone and Debug for the inner enum: `Box<Node>` is neither Clone nor
// Debug by derive (the wrapper has a hand-written `Drop`), and only the deferred tree
// needs either.
enum NodeInner {
    Leaf(NumOrStr),
    Bin(BinOp, Box<Node>, Box<Node>),
    Substr(Box<Node>, Box<Node>, Box<Node>),
    Length(Box<Node>),
}

impl Clone for NodeInner {
    fn clone(&self) -> Self {
        match self {
            Self::Leaf(v) => Self::Leaf(v.clone()),
            Self::Bin(op, l, r) => Self::Bin(*op, l.clone(), r.clone()),
            Self::Substr(s, p, l) => Self::Substr(s.clone(), p.clone(), l.clone()),
            Self::Length(s) => Self::Length(s.clone()),
        }
    }
}

impl fmt::Debug for NodeInner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Leaf(v) => f.debug_tuple("Leaf").field(v).finish(),
            Self::Bin(op, l, r) => f.debug_tuple("Bin").field(op).field(l).field(r).finish(),
            Self::Substr(s, p, l) => f.debug_tuple("Substr").field(s).field(p).field(l).finish(),
            Self::Length(s) => f.debug_tuple("Length").field(s).finish(),
        }
    }
}

impl Clone for Node {
    fn clone(&self) -> Node {
        Node {
            inner: self.inner.clone(),
        }
    }
}

impl fmt::Debug for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Node").field(&self.inner).finish()
    }
}

impl Node {
    fn leaf(value: NumOrStr) -> Node {
        Node {
            inner: NodeInner::Leaf(value),
        }
    }

    fn children(&self) -> Option<Vec<&Node>> {
        match &self.inner {
            NodeInner::Leaf(_) => None,
            NodeInner::Bin(_, l, r) => Some(vec![l, r]),
            NodeInner::Substr(s, p, l) => Some(vec![s, p, l]),
            NodeInner::Length(s) => Some(vec![s]),
        }
    }

    /// Evaluate, GNU's way: children first (their errors are values here, so a
    /// short-circuiting operator can discard them), then this node.
    fn eval(&self, env: &Env) -> ExprResult<NumOrStr> {
        let mut stack: Vec<(&Node, bool)> = vec![(self, false)];
        let mut results: Vec<ExprResult<NumOrStr>> = Vec::new();
        while let Some((node, expanded)) = stack.pop() {
            match node.children() {
                None => match &node.inner {
                    // children() is None only for a leaf; anything else is a bug.
                    NodeInner::Leaf(value) => results.push(Ok(value.clone())),
                    _ => results.push(Err(ExprError::Internal)),
                },
                Some(children) => {
                    if expanded {
                        let args: Vec<ExprResult<NumOrStr>> =
                            results.split_off(results.len() - children.len());
                        results.push(apply_node(&node.inner, env, args));
                    } else {
                        stack.push((node, true));
                        for child in children.into_iter().rev() {
                            stack.push((child, false));
                        }
                    }
                }
            }
        }
        // Evaluating a non-empty tree pushes one result; the fallback is a bug.
        results.pop().unwrap_or(Err(ExprError::Internal))
    }
}

/// Combine already-evaluated child results into this node's value.
fn apply_node(
    node: &NodeInner,
    env: &Env,
    args: Vec<ExprResult<NumOrStr>>,
) -> ExprResult<NumOrStr> {
    match node {
        NodeInner::Bin(op, _, _) => op.eval(env, args[0].clone(), args[1].clone()),
        NodeInner::Substr(..) => {
            let mut args = args.into_iter();
            let string = args
                .next()
                .ok_or(ExprError::Internal)?
                .map(|v| v.eval_as_string())?;
            // The GNU docs say:
            //
            // > If either position or length is negative, zero, or
            // > non-numeric, returns the null string.
            //
            // So we coerce errors into 0 to make that the only case we
            // have to care about.
            let pos = args
                .next()
                .and_then(|r| r.ok())
                .and_then(|v| v.eval_as_bigint().ok())
                .and_then(|n| as_position(&n))
                .unwrap_or(0);
            let length = args
                .next()
                .and_then(|r| r.ok())
                .and_then(|v| v.eval_as_bigint().ok())
                .and_then(|n| as_position(&n))
                .unwrap_or(0);
            if let (Some(pos), Some(_)) = (pos.checked_sub(1), length.checked_sub(1)) {
                Ok(NumOrStr::Str(locale_aware_substr(string, pos, length)))
            } else {
                Ok(NumOrStr::Str(Vec::new()))
            }
        }
        NodeInner::Length(..) => {
            let string = args
                .into_iter()
                .next()
                .ok_or(ExprError::Internal)?
                .map(|v| v.eval_as_string())?;
            Ok(locale_aware_length(&string).into())
        }
        // A leaf is evaluated as its value, never through apply_node.
        NodeInner::Leaf(..) => Err(ExprError::Internal),
    }
}

/// A `substr`/`index` position: `num-bigint`'s own `TryFrom`, then the platform's `usize`,
/// with anything else (negative or past `usize`) the `0` the callers `unwrap_or`.
fn as_position(n: &num_bigint::BigInt) -> Option<usize> {
    u64::try_from(n).ok().and_then(|v| usize::try_from(v).ok())
}

impl Drop for Node {
    // A tree-walking evaluation, so like `eval` this uses an explicit stack instead of
    // native recursion to avoid a stack overflow when dropping a deeply nested tree
    // (upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69,
    // `impl Drop for AstNode`).
    fn drop(&mut self) {
        fn detach(node: &mut Node, stack: &mut Vec<Node>) {
            let empty = NodeInner::Leaf(NumOrStr::Str(Vec::new()));
            match std::mem::replace(&mut node.inner, empty) {
                NodeInner::Leaf(_) => {}
                NodeInner::Bin(_, left, right) => {
                    stack.push(*left);
                    stack.push(*right);
                }
                NodeInner::Substr(string, pos, length) => {
                    stack.push(*string);
                    stack.push(*pos);
                    stack.push(*length);
                }
                NodeInner::Length(string) => stack.push(*string),
            }
        }

        let mut stack = Vec::new();
        detach(self, &mut stack);
        // Each popped node is detached to a leaf, so dropping it at the end of an
        // iteration does not recurse.
        while let Some(mut node) = stack.pop() {
            detach(&mut node, &mut stack);
        }
    }
}

// ---------------------------------------------------------------------------
// The parser: upstream's iterative precedence-climbing machine
// (src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69, `Parser`),
// with GNU's eager evaluation folded in and the `defer` flag for the right side of
// `|`/`&`.
// ---------------------------------------------------------------------------

/// What the parser has next: a value, or a tree to evaluate on demand.
enum Operand {
    Val(NumOrStr),
    Tree(Node),
}

impl Operand {
    fn into_val(self) -> Option<NumOrStr> {
        match self {
            Self::Val(v) => Some(v),
            // A tree only appears as a deferred right side, never as an immediate value.
            Self::Tree(_) => None,
        }
    }
    fn into_node(self) -> Node {
        match self {
            Self::Val(v) => Node::leaf(v),
            Self::Tree(t) => t,
        }
    }
}

/// What the parser has to parse next
enum ParseState {
    /// An expression containing operators of at least `min_prec` precedence
    Expression { min_prec: usize, defer: bool },
    /// A simple expression: a leaf token, or a keyword/parenthesized expression
    Simple { defer: bool },
    /// A sub-expression has been fully parsed
    Value(Operand),
}

/// Work to resume once the pending sub-expression is parsed
enum ParseFrame {
    /// Use the value as the left operand of the operator loop at `min_prec`
    ContinueExpression { min_prec: usize, defer: bool },
    /// Use the value as the right operand of `op`, then continue at `min_prec`
    CombineBinOp {
        min_prec: usize,
        op: BinOp,
        left: Operand,
        defer: bool,
    },
    /// Use the value as the next argument of `keyword`
    KeywordArg {
        keyword: Keyword,
        args: Vec<Operand>,
        defer: bool,
    },
    /// The value is a parenthesized expression; a closing parenthesis must follow
    CloseParen,
}

// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`Keyword`),
// same arities; `build` makes deferred-tree nodes, `eval_immediate` applies GNU's eager rule.
#[derive(Clone, Copy, Debug)]
enum Keyword {
    Match,
    Substr,
    Index,
    Length,
}

impl Keyword {
    fn arity(self) -> usize {
        match self {
            Self::Length => 1,
            Self::Match | Self::Index => 2,
            Self::Substr => 3,
        }
    }

    fn build(self, args: Vec<Operand>) -> Node {
        let mut args = args.into_iter();
        // The parser checks every keyword's arity (Keyword::arity); a missing argument is
        // a bug, and a zero leaf is GNU's null value.
        let mut next = || match args.next() {
            Some(a) => Box::new(a.into_node()),
            None => Box::new(Node::leaf(NumOrStr::Num(BigInt::from(0)))),
        };
        match self {
            Self::Match => Node {
                inner: NodeInner::Bin(BinOp::String(StringOp::Match), next(), next()),
            },
            Self::Substr => Node {
                inner: NodeInner::Substr(next(), next(), next()),
            },
            Self::Index => Node {
                inner: NodeInner::Bin(BinOp::String(StringOp::Index), next(), next()),
            },
            Self::Length => Node {
                inner: NodeInner::Length(next()),
            },
        }
    }

    fn eval_immediate(self, env: &Env, args: Vec<Operand>) -> ExprResult<NumOrStr> {
        let mut args = args
            .into_iter()
            .map(|a| a.into_val().ok_or(ExprError::Internal));
        match self {
            Self::Match | Self::Index => {
                let left = args.next().ok_or(ExprError::Internal)??;
                let right = args.next().ok_or(ExprError::Internal)??;
                let op = if matches!(self, Self::Match) {
                    BinOp::String(StringOp::Match)
                } else {
                    BinOp::String(StringOp::Index)
                };
                op.eval(env, Ok(left), Ok(right))
            }
            Self::Length => {
                let string = args
                    .next()
                    .ok_or(ExprError::Internal)?
                    .map(|v| v.eval_as_string())?;
                Ok(locale_aware_length(&string).into())
            }
            Self::Substr => {
                let string = args
                    .next()
                    .ok_or(ExprError::Internal)?
                    .map(|v| v.eval_as_string())?;
                let pos = args
                    .next()
                    .and_then(|r| r.ok())
                    .and_then(|v| v.eval_as_bigint().ok())
                    .and_then(|n| as_position(&n))
                    .unwrap_or(0);
                let length = args
                    .next()
                    .and_then(|r| r.ok())
                    .and_then(|v| v.eval_as_bigint().ok())
                    .and_then(|n| as_position(&n))
                    .unwrap_or(0);
                if let (Some(pos), Some(_)) = (pos.checked_sub(1), length.checked_sub(1)) {
                    Ok(NumOrStr::Str(locale_aware_substr(string, pos, length)))
                } else {
                    Ok(NumOrStr::Str(Vec::new()))
                }
            }
        }
    }
}

// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`PRECEDENCE`),
// with `==` added: GNU accepts it as a synonym of `=` (spec card §7.5, §7.10).
const PRECEDENCE: &[&[(&[u8], BinOp)]] = &[
    &[(b"|", BinOp::String(StringOp::Or))],
    &[(b"&", BinOp::String(StringOp::And))],
    &[
        (b"<", BinOp::Relation(RelationOp::Lt)),
        (b"<=", BinOp::Relation(RelationOp::Leq)),
        (b"=", BinOp::Relation(RelationOp::Eq)),
        (b"==", BinOp::Relation(RelationOp::Eq)),
        (b"!=", BinOp::Relation(RelationOp::Neq)),
        (b">=", BinOp::Relation(RelationOp::Geq)),
        (b">", BinOp::Relation(RelationOp::Gt)),
    ],
    &[
        (b"+", BinOp::Numeric(NumericOp::Add)),
        (b"-", BinOp::Numeric(NumericOp::Sub)),
    ],
    &[
        (b"*", BinOp::Numeric(NumericOp::Mul)),
        (b"/", BinOp::Numeric(NumericOp::Div)),
        (b"%", BinOp::Numeric(NumericOp::Mod)),
    ],
    &[(b":", BinOp::String(StringOp::Match))],
];

struct Parser<'a, 'e> {
    input: &'a [Vec<u8>],
    index: usize,
    env: &'e Env<'e>,
}

impl<'a, 'e> Parser<'a, 'e> {
    fn next(&mut self) -> ExprResult<&'a [u8]> {
        let next = self.input.get(self.index);
        if let Some(next) = next {
            self.index += 1;
            Ok(next)
        } else {
            // The indexing won't panic, because we know that the input size is
            // greater than zero.
            Err(ExprError::MissingArgument(
                self.input[self.index - 1].clone(),
            ))
        }
    }

    /// The token consumed last, for GNU's `expecting ')' after ‘x’`.
    fn last_token(&self) -> Vec<u8> {
        self.input[self.index - 1].clone()
    }

    /// Accept the next token if it is an operator of at least `min_prec` precedence,
    /// returning the operator and its precedence
    fn parse_op(&mut self, min_prec: usize) -> Option<(usize, BinOp)> {
        let next = self.input.get(self.index)?;
        for (prec, ops) in PRECEDENCE.iter().enumerate().skip(min_prec) {
            for (op_string, op) in *ops {
                if next == op_string {
                    self.index += 1;
                    return Some((prec, *op));
                }
            }
        }
        None
    }

    fn parse_expression(&mut self, min_prec: usize, defer: bool) -> ExprResult<Operand> {
        let mut stack: Vec<ParseFrame> = Vec::new();
        let mut state = ParseState::Expression { min_prec, defer };
        loop {
            state = match state {
                ParseState::Expression { min_prec, defer } => {
                    stack.push(ParseFrame::ContinueExpression { min_prec, defer });
                    ParseState::Simple { defer }
                }
                ParseState::Simple { defer } => match self.next()? {
                    // GNU: `expr: syntax error: unexpected ')'` — a `)` where an operand
                    // belongs (upstream had no such case; its parser reported the stray
                    // `)` as an unexpected argument instead).
                    b")" => return Err(ExprError::UnexpectedCloseParen),
                    b"(" => {
                        stack.push(ParseFrame::CloseParen);
                        ParseState::Expression { min_prec: 0, defer }
                    }
                    b"match" => {
                        stack.push(ParseFrame::KeywordArg {
                            keyword: Keyword::Match,
                            args: Vec::new(),
                            defer,
                        });
                        ParseState::Simple { defer }
                    }
                    b"substr" => {
                        stack.push(ParseFrame::KeywordArg {
                            keyword: Keyword::Substr,
                            args: Vec::new(),
                            defer,
                        });
                        ParseState::Simple { defer }
                    }
                    b"index" => {
                        stack.push(ParseFrame::KeywordArg {
                            keyword: Keyword::Index,
                            args: Vec::new(),
                            defer,
                        });
                        ParseState::Simple { defer }
                    }
                    b"length" => {
                        stack.push(ParseFrame::KeywordArg {
                            keyword: Keyword::Length,
                            args: Vec::new(),
                            defer,
                        });
                        ParseState::Simple { defer }
                    }
                    // `+ TOKEN`: the next token is a string, even a keyword (spec card §7.10)
                    b"+" => ParseState::Value(Operand::Val(NumOrStr::Str(self.next()?.to_vec()))),
                    s => ParseState::Value(Operand::Val(NumOrStr::Str(s.to_vec()))),
                },
                ParseState::Value(value) => match stack.pop() {
                    None => return Ok(value),
                    Some(ParseFrame::ContinueExpression { min_prec, defer }) => {
                        if let Some((prec, op)) = self.parse_op(min_prec) {
                            // GNU evaluates eagerly, but the right side of `|`/`&` is
                            // parsed into a deferred tree: it is not evaluated when the
                            // left side decides the result (spec card §7.6).
                            let rhs_defer = defer || op.is_shortcircuit();
                            stack.push(ParseFrame::CombineBinOp {
                                min_prec,
                                op,
                                left: value,
                                defer,
                            });
                            ParseState::Expression {
                                min_prec: prec + 1,
                                defer: rhs_defer,
                            }
                        } else {
                            ParseState::Value(value)
                        }
                    }
                    Some(ParseFrame::CombineBinOp {
                        min_prec,
                        op,
                        left,
                        defer,
                    }) => {
                        stack.push(ParseFrame::ContinueExpression { min_prec, defer });
                        if defer {
                            ParseState::Value(Operand::Tree(Node {
                                inner: NodeInner::Bin(
                                    op,
                                    Box::new(left.into_node()),
                                    Box::new(value.into_node()),
                                ),
                            }))
                        } else if op.is_shortcircuit() {
                            // `value` is the deferred right side: a leaf or a tree.
                            ParseState::Value(Operand::Val(shortcircuit(
                                op,
                                self.env,
                                left.into_val().ok_or(ExprError::Internal)?,
                                value.into_node(),
                            )?))
                        } else {
                            ParseState::Value(Operand::Val(op.eval(
                                self.env,
                                left.into_val().ok_or(ExprError::Internal).map(Ok)?,
                                value.into_val().ok_or(ExprError::Internal).map(Ok)?,
                            )?))
                        }
                    }
                    Some(ParseFrame::KeywordArg {
                        keyword,
                        mut args,
                        defer,
                    }) => {
                        args.push(value);
                        if args.len() < keyword.arity() {
                            stack.push(ParseFrame::KeywordArg {
                                keyword,
                                args,
                                defer,
                            });
                            ParseState::Simple { defer }
                        } else if defer {
                            ParseState::Value(Operand::Tree(keyword.build(args)))
                        } else {
                            ParseState::Value(Operand::Val(keyword.eval_immediate(self.env, args)?))
                        }
                    }
                    Some(ParseFrame::CloseParen) => match self.next() {
                        Ok(b")") => ParseState::Value(value),
                        Ok(other) => {
                            return Err(ExprError::ExpectCloseInsteadOf(other.to_vec()));
                        }
                        Err(ExprError::MissingArgument(_)) => {
                            return Err(ExprError::ExpectCloseAfter(self.last_token()));
                        }
                        Err(e) => return Err(e),
                    },
                },
            };
        }
    }
}

/// Parse and evaluate `input` (the operands, one token each). An empty input is the
/// caller's `missing operand` usage error, not evaluated here.
pub fn eval(input: &[Vec<u8>], env: &Env) -> ExprResult<NumOrStr> {
    if input.is_empty() {
        // `run()` rejects empty operands with GNU's `missing operand` usage error
        // before evaluating; this is a backstop only.
        return Err(ExprError::MissingArgument(Vec::new()));
    }
    let mut parser = Parser {
        input,
        index: 0,
        env,
    };
    let value = parser.parse_expression(0, false)?;
    if parser.index < parser.input.len() {
        return Err(ExprError::UnexpectedArgument(
            parser.input[parser.index].clone(),
        ));
    }
    value.into_val().ok_or(ExprError::Internal)
}

// ---------------------------------------------------------------------------
// Locale-aware string operations
// (port of vendor/uutils-coreutils/src/uu/expr/src/locale_aware.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69)
// ---------------------------------------------------------------------------

/// One character of a string in a possibly-invalid UTF-8 byte slice: a decoded
/// character, or a single byte that is not part of a valid sequence (uucore's
/// `CharByte`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CharByte {
    Char(char),
    Byte(u8),
}

/// Split `s` the way glibc decodes it: every valid UTF-8 sequence is one character,
/// every invalid byte (including an incomplete sequence at the end) is one byte.
fn char_bytes(s: &[u8]) -> Vec<CharByte> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        match std::str::from_utf8(&s[i..]) {
            Ok(rest) => {
                out.extend(rest.chars().map(CharByte::Char));
                i = s.len();
            }
            Err(e) => {
                let valid = e.valid_up_to();
                if valid > 0 {
                    // `valid` bytes are valid UTF-8 by the contract of `Utf8Error::
                    // valid_up_to`; were that ever false, they would count one each.
                    match std::str::from_utf8(&s[i..i + valid]) {
                        Ok(chunk) => {
                            out.extend(chunk.chars().map(CharByte::Char));
                            i += valid;
                        }
                        Err(_) => {
                            out.extend(s[i..i + valid].iter().copied().map(CharByte::Byte));
                            i += valid;
                        }
                    }
                }
                match e.error_len() {
                    Some(n) => {
                        out.extend(s[i..i + n].iter().copied().map(CharByte::Byte));
                        i += n;
                    }
                    None => {
                        // An incomplete sequence at the end: glibc counts it as one byte.
                        out.extend(s[i..].iter().copied().map(CharByte::Byte));
                        i = s.len();
                    }
                }
            }
        }
    }
    out
}

// upstream: src/uu/expr/src/locale_aware.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`locale_aware_index`), with the codeset from the core's `Codeset`.
/// Perform an index search with an approach that differs with regard to the
/// current locale.
pub fn locale_aware_index(left: &[u8], right: &[u8]) -> usize {
    match Codeset::current() {
        Codeset::Utf8 => {
            // In the UTF-8 case, we try to decode the strings on the fly. We
            // compare UTF-8 characters as long as the stream is valid, and
            // switch to byte comparison when the byte is an invalid sequence.
            // Collect the needle chars into a set first so the search is
            // O(N + M) rather than O(N * M).
            let needles: HashSet<CharByte> = char_bytes(right).into_iter().collect();
            char_bytes(left)
                .iter()
                .position(|ch_h| needles.contains(ch_h))
                .map_or(0, |idx| idx + 1)
        }
        Codeset::SingleByte => {
            // In the default case, we just perform byte-wise comparison on the
            // arrays. A 256-entry lookup table keeps this O(N + M).
            let mut needles = [false; 256];
            for &b in right {
                needles[b as usize] = true;
            }
            left.iter()
                .position(|&ch_h| needles[ch_h as usize])
                .map_or(0, |idx| idx + 1)
        }
    }
}

// upstream: src/uu/expr/src/locale_aware.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`locale_aware_length`), improved: glibc counts one unit per valid sequence and per
// invalid byte, where upstream fell back to the whole byte count when the input had
// any invalid byte. Both agree on upstream's tests; this also agrees on inputs that
// mix valid and invalid bytes.
/// Perform a string length calculation depending on the current locale. In
/// UTF-8 locale, it will count characters and invalid bytes one by one;
/// in a non UTF-8 locale, directly return input byte length.
pub fn locale_aware_length(input: &[u8]) -> usize {
    match Codeset::current() {
        Codeset::Utf8 => char_bytes(input).len(),
        Codeset::SingleByte => input.len(),
    }
}

// upstream: src/uu/expr/src/locale_aware.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`locale_aware_substr`)
/// Given a byte sequence, a position and a length, return the corresponding
/// substring depending on the current locale.
pub fn locale_aware_substr(s: Vec<u8>, pos: usize, len: usize) -> Vec<u8> {
    match Codeset::current() {
        Codeset::Utf8 => {
            // Create a buffer with the heuristic that all the chars are ASCII
            // and are 1-byte long.
            let mut string = Vec::with_capacity(len);
            let mut buf = [0; 4];

            // Iterate on char-bytes, and skip them accordingly.
            // For each character (or byte) in the right range,
            // push it to the string.
            for cb in char_bytes(&s).into_iter().skip(pos).take(len) {
                match cb {
                    CharByte::Char(c) => {
                        let len = c.encode_utf8(&mut buf).len();
                        string.extend(&buf[..len]);
                    }
                    CharByte::Byte(b) => string.push(b),
                }
            }
            string
        }
        Codeset::SingleByte => s.into_iter().skip(pos).take(len).collect(),
    }
}

// ---------------------------------------------------------------------------
// `STRING : REGEX` — the core's POSIX regex engine, with the upstream
// BRE→fancy-regex transpiler as the back-reference fallback (spec card §11).
// ---------------------------------------------------------------------------

// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`evaluate_match_expression`, `build_regex`, `find_match`), restructured: the main
// path is the core's `gnu::posix_regex` (leftmost-longest BRE, glibc error texts),
// and the transpiler path runs only when the core rejects a pattern as containing a
// back-reference. GNU anchors every pattern at the start with an implicit `^`, and a
// leading `^` of the pattern is an anchor too, not a literal (spec card §7.7): the
// core's translation anchors `^` only at the pattern start, so leading literal
// carets are folded into the single anchor here.
/// Evaluate `STRING : REGEX`: the match value of `left` against the BRE `pattern`.
fn match_expr(left: &[u8], pattern: &[u8]) -> ExprResult<NumOrStr> {
    let utf8 = matches!(Codeset::current(), Codeset::Utf8);
    let prepared = glibc_pattern(pattern)?;
    let options = PosixOptions {
        dialect: Dialect::Basic,
        utf8,
        ..PosixOptions::default()
    };
    match PosixRegex::new(&prepared, &options) {
        Err(PosixRegexError::BackReference) => fancy_match(left, pattern, utf8),
        Err(e) => Err(ExprError::Regex(e.to_string())),
        Ok(re) => {
            let groups = re.groups();
            // GNU takes glibc's answer only when the match starts at the beginning of the
            // string (`abc : b` is 0); a leading `^` in the pattern anchors, any later one
            // is a literal, exactly as the core's BRE reads them.
            match re.captures_at(left, 0).filter(|m| m.start == 0) {
                None => Ok(if groups > 0 {
                    NumOrStr::Str(Vec::new())
                } else {
                    NumOrStr::Num(0.into())
                }),
                Some(m) => {
                    if groups > 0 {
                        // The first group's text; a group that took part in no match is
                        // empty (spec card §7.7).
                        match m.groups.first().and_then(|g| *g) {
                            Some((start, end)) => Ok(NumOrStr::Str(left[start..end].to_vec())),
                            None => Ok(NumOrStr::Str(Vec::new())),
                        }
                    } else {
                        // The number of characters matched (bytes in a single-byte
                        // codeset), as glibc counts them.
                        let span = &left[m.start..m.end];
                        Ok(NumOrStr::Num(match_count(span, utf8).into()))
                    }
                }
            }
        }
    }
}

/// glibc's regex is more lenient than POSIX where `\{…\}` is concerned: an interval only
/// where a repeatable atom precedes it and the body is digits and commas; anywhere else the
/// whole `\{…\}` is literal text, and a `\{` without its `\}` after an atom is glibc's
/// `Unmatched \{`. The core's engine keeps POSIX's strictness, so the lenient shapes are
/// folded into what the core understands before compiling. The order and size checks stay
/// ours, in glibc's order: `a\{40000,1\}` is "Invalid content of \{\}" (the order is wrong
/// before the size), `a\{1,40000\}` is "Regular expression too big" over RE_DUP_MAX 32767,
/// and `a\{2,\}` is an open-ended interval without a size complaint (all measured against
/// GNU 9.4 in the reference image, 2026-12-06).
fn glibc_pattern(pattern: &[u8]) -> Result<Vec<u8>, ExprError> {
    let err = |text: &str| ExprError::Regex(text.to_string());
    let mut out: Vec<u8> = Vec::with_capacity(pattern.len() + 1);
    let mut i = 0;
    // Whether a repeatable unit (a character, a bracket expression, a group) ends right
    // before the scan position.
    let mut atom = false;
    while i < pattern.len() {
        let c = pattern[i];
        if c == b'\\' && i + 1 < pattern.len() {
            let n = pattern[i + 1];
            if n == b'{' {
                let close = closing_brace(pattern, i + 2);
                let Some(end) = close else {
                    if atom {
                        return Err(err("Unmatched \\{"));
                    }
                    out.push(b'{');
                    atom = true;
                    i += 2;
                    continue;
                };
                let body = &pattern[i + 2..end - 1];
                match (atom, interval_bounds(body)) {
                    (true, Some((min, max))) => {
                        let (lo, hi) = (min.unwrap_or(0), max.unwrap_or(u64::MAX));
                        if lo > hi {
                            return Err(err("Invalid content of \\{\\}"));
                        }
                        if min.is_some_and(|v| v > 32767) || max.is_some_and(|v| v > 32767) {
                            return Err(err("Regular expression too big"));
                        }
                        if body == b"," {
                            // the shape the core reads for glibc's `\{,\}`
                            out.extend_from_slice(b"\\{0,\\}");
                        } else {
                            out.extend_from_slice(&pattern[i..=end]);
                        }
                    }
                    // after an atom an interval must be an interval; elsewhere the whole
                    // `\{…\}` is the text it looks like
                    (true, None) => return Err(err("Invalid content of \\{\\}")),
                    _ => push_literal(&mut out, body),
                }
                atom = true;
                i = end + 1;
                continue;
            }
            atom = n != b'(' && n != b'|';
            out.push(c);
            out.push(n);
            i += 2;
            continue;
        }
        if c == b'[' {
            // A bracket expression to its closing `]` (a first `]` or `[^]`'s is a member).
            let mut j = i + 1;
            if pattern.get(j) == Some(&b'^') {
                j += 1;
            }
            if pattern.get(j) == Some(&b']') {
                j += 1;
            }
            while j < pattern.len() && pattern[j] != b']' {
                j += 1;
            }
            let end = if j < pattern.len() { j } else { pattern.len() };
            out.extend_from_slice(&pattern[i..end]);
            atom = true;
            i = end;
            continue;
        }
        out.push(c);
        atom = true;
        i += 1;
    }
    Ok(out)
}

/// The index of the `\}` closing a `\{` whose body starts at `from`, skipping escaped
/// characters.
fn closing_brace(pattern: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 1 < pattern.len() {
        if pattern[i] == b'\\' {
            if pattern[i + 1] == b'}' {
                return Some(i + 1);
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    None
}

/// The bounds of a `\{…\}` body that is an interval: digits and commas only, at most one
/// comma, and at least one digit — except the lone `,`, which glibc reads as `0` up to
/// unlimited (`a\{,\}` of "aaaa" is 4, measured against GNU 9.4).
fn interval_bounds(body: &[u8]) -> Option<(Option<u64>, Option<u64>)> {
    if body == b"," {
        return Some((Some(0), None));
    }
    if body.is_empty() || !body.iter().all(|b| b.is_ascii_digit() || *b == b',') {
        return None;
    }
    let mut parts = body.split(|&b| b == b',');
    let mut bounds: Vec<Option<u64>> = Vec::new();
    for part in &mut parts {
        bounds.push(if part.is_empty() {
            None
        } else {
            Some(saturating_parse(part))
        });
    }
    if parts.next().is_some() || bounds.len() > 2 || bounds.iter().all(Option::is_none) {
        return None;
    }
    Some((bounds[0], bounds.get(1).copied().flatten()))
}

/// A digit run that cannot overflow: past `u64` it saturates, and every bound above
/// RE_DUP_MAX was already refused as "Regular expression too big".
fn saturating_parse(s: &[u8]) -> u64 {
    let mut v = 0u64;
    for &b in s {
        v = v.saturating_mul(10).saturating_add(u64::from(b - b'0'));
    }
    v
}

/// A `\{…\}` body as literal text the core's BRE reads as the same characters: escapes are
/// decoded (`\(` is the character `(`), and the characters the core's BRE would read as an
/// operator (`[`, `\` and the GNU repetition `*`) are escaped again; a bare `(`, `{`, `|`,
/// `^`, `$` or `.` is already literal there.
fn push_literal(out: &mut Vec<u8>, body: &[u8]) {
    out.push(b'{');
    let mut i = 0;
    while i < body.len() {
        let mut c = body[i];
        if c == b'\\' && i + 1 < body.len() {
            c = body[i + 1];
            i += 1;
        }
        if matches!(c, b'[' | b'\\' | b'*') {
            out.push(b'\\');
        }
        out.push(c);
        i += 1;
    }
    out.push(b'}');
}

/// The number of characters in a matched span: UTF-8 characters in a UTF-8 codeset
/// (invalid bytes count one each), bytes otherwise.
fn match_count(span: &[u8], utf8: bool) -> usize {
    if utf8 {
        char_bytes(span).len()
    } else {
        span.len()
    }
}

/// The character that stands in for one invalid byte in the back-reference fallback in a
/// UTF-8 codeset (G12 review 1, measured against GNU 9.4 under `LC_ALL=C.UTF-8`): every
/// invalid byte maps to its own private-use character (`BAD_BYTE_BASE + byte`, always
/// U+10FF80..U+10FFFF, since only a byte of 0x80 or more can be invalid), so a literal
/// invalid byte in the pattern still matches only that byte in the subject, and
/// [`exclude_bad_bytes`] keeps `.` and negated classes off the range. A capture prints
/// the original bytes again ([`unmap_bad_bytes`]).
const BAD_BYTE_BASE: u32 = 0x10_FF00;

/// [`bytes`] split into text with each invalid byte standing for itself as a
/// private-use character; the flag says whether any byte was invalid. An invalid run
/// (`error_len`, or the rest when the input ends mid-sequence) contributes one character
/// per byte, as glibc counts each invalid byte as one character.
fn map_bad_bytes(bytes: &[u8]) -> (String, bool) {
    let mut out = String::with_capacity(bytes.len());
    let mut mapped = false;
    let mut rest = bytes;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                out.push_str(text);
                break;
            }
            Err(e) => {
                let valid = e.valid_up_to();
                // The valid prefix is UTF-8 by definition.
                out.push_str(std::str::from_utf8(&rest[..valid]).unwrap_or(""));
                let run = e.error_len().unwrap_or(rest.len() - valid);
                for &b in &rest[valid..valid + run] {
                    if let Some(c) = char::from_u32(BAD_BYTE_BASE + u32::from(b)) {
                        out.push(c);
                        mapped = true;
                    }
                }
                rest = &rest[valid + run..];
            }
        }
    }
    (out, mapped)
}

/// The reverse of [`map_bad_bytes`] over a matched span: the private-use characters that
/// stand for invalid bytes become their bytes again; every other character is its UTF-8.
fn unmap_bad_bytes(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut buf = [0; 4];
    for c in s.chars() {
        match u32::from(c).checked_sub(BAD_BYTE_BASE) {
            Some(b) if (0x80..=0xFF).contains(&b) => out.push(b as u8),
            _ => {
                let len = c.encode_utf8(&mut buf).len();
                out.extend_from_slice(&buf[..len]);
            }
        }
    }
    out
}

/// GNU's invalid-byte rules for a UTF-8 codeset, applied to the transpiled ERE (G12
/// review 1, measured against GNU 9.4): `.` and a negated class never match an invalid
/// byte. After [`map_bad_bytes`] those are the private-use characters, so the edits are:
/// every bare `.` becomes `(?!<range>).`, and every negated class `[^body]` becomes
/// `(?![body])(?![range]).` — the same language as the class, minus the range. A `]`
/// first in a body is a literal and `[:…:]` is a POSIX class, as in GNU's own reading.
///
/// G12 review round 2, finding 2: when a quantifier (`*`, `+`, `?` or `{n,m}`)
/// follows, the unit is wrapped — `(?:<unit>)` before the quantifier — because
/// the lookaheads must guard only the characters the repetition *consumes*.
/// GNU's `.` never consumes an invalid byte, but a quantified `.` may stop
/// where an invalid byte begins (`.*` after a back-reference ending before
/// one still matches); an unwrapped lookahead is evaluated at that stop
/// position too and fails there, which no GNU pattern does.
fn exclude_bad_bytes(re: &str) -> String {
    const FIRST: char = '\u{10FF80}';
    const LAST: char = '\u{10FFFF}';
    let chars: Vec<char> = re.chars().collect();
    let mut out = String::with_capacity(re.len() + 32);
    let push_range = |out: &mut String| {
        out.push_str("(?![");
        out.push(FIRST);
        out.push('-');
        out.push(LAST);
        out.push_str("])");
        out.push('.');
    };
    // Does a quantifier start at `i`? `*`, `+`, `?`, or `{n}`, `{n,}`, `{n,m}`.
    let quantified_at = |i: usize| -> bool {
        match chars.get(i) {
            Some('*') | Some('+') | Some('?') => true,
            Some('{') => {
                let mut t = i + 1;
                let mut digits = 0;
                while chars.get(t).is_some_and(|c| c.is_ascii_digit()) {
                    t += 1;
                    digits += 1;
                }
                if digits == 0 {
                    return false;
                }
                if chars.get(t) == Some(&',') {
                    t += 1;
                    while chars.get(t).is_some_and(|c| c.is_ascii_digit()) {
                        t += 1;
                    }
                }
                chars.get(t) == Some(&'}')
            }
            _ => false,
        }
    };
    let mut k = 0;
    while k < chars.len() {
        match chars[k] {
            '\\' if k + 1 < chars.len() => {
                out.push(chars[k]);
                out.push(chars[k + 1]);
                k += 2;
            }
            '.' => {
                if quantified_at(k + 1) {
                    out.push_str("(?:");
                }
                push_range(&mut out);
                if quantified_at(k + 1) {
                    out.push(')');
                }
                k += 1;
            }
            '[' => {
                // The class as the transpiler wrote it: an optional `^`, then the body
                // up to the `]` that closes it.
                let mut m = k + 1;
                let mut negated = false;
                if m < chars.len() && chars[m] == '^' {
                    negated = true;
                    m += 1;
                }
                let body_start = m;
                let mut body = String::new();
                let mut closed = false;
                while m < chars.len() {
                    let d = chars[m];
                    if d == '\\' && m + 1 < chars.len() {
                        body.push(d);
                        body.push(chars[m + 1]);
                        m += 2;
                    } else if d == '[' && m + 1 < chars.len() && chars[m + 1] == ':' {
                        // A POSIX class `[:…:]`, copied verbatim: its `]` is no closer.
                        body.push('[');
                        body.push(':');
                        m += 2;
                        while m < chars.len() {
                            if chars[m] == ':' && m + 1 < chars.len() && chars[m + 1] == ']' {
                                body.push_str(":]");
                                m += 2;
                                break;
                            }
                            body.push(chars[m]);
                            m += 1;
                        }
                    } else if d == ']' && m > body_start {
                        closed = true;
                        break;
                    } else {
                        body.push(d);
                        m += 1;
                    }
                }
                if !closed {
                    // No closing `]`: the build reports it, as it did before.
                    out.push('[');
                    if negated {
                        out.push('^');
                    }
                    out.push_str(&body);
                    break;
                }
                if negated {
                    // A quantifier after the `]` wraps the whole unit (finding 2):
                    // `(?:(?![body])(?![range]).)*` may stop before an excluded
                    // byte, while a bare unit must still consume a valid character.
                    let wrapped = quantified_at(m + 1);
                    if wrapped {
                        out.push_str("(?:");
                    }
                    out.push_str("(?![");
                    out.push_str(&body);
                    out.push_str("])");
                    push_range(&mut out);
                    if wrapped {
                        out.push(')');
                    }
                } else {
                    out.push('[');
                    out.push_str(&body);
                    out.push(']');
                }
                k = m + 1;
            }
            c => {
                out.push(c);
                k += 1;
            }
        }
    }
    out
}

/// How a capture's text is read back into bytes.
#[derive(Clone, Copy)]
enum ReadBack {
    /// Upstream's Latin-1 mapping of a single-byte codeset.
    Latin1,
    /// The mapped invalid bytes go back to their original bytes.
    Unmap,
    /// The text is its own UTF-8.
    Plain,
}

/// The back-reference fallback (spec card §11): upstream's transpiler and
/// fancy-regex, with upstream's Latin-1 handling of a single-byte codeset. Reached
/// only when the core's engine rejected the pattern with
/// [`PosixRegexError::BackReference`]. In a UTF-8 codeset an invalid byte is mapped to
/// its own private-use character first (G12 review 1): it matches only itself, `.` and
/// a negated class do not match it, and a capture prints the original bytes.
// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`build_regex`,
// `find_match`, `evaluate_match_expression`), adapted: `uucore::i18n::get_locale_encoding`
// becomes the core's `Codeset`, the transpiler errors keep glibc's texts, and the
// invalid-byte handling of a UTF-8 codeset is this port's own (upstream has none).
fn fancy_match(left: &[u8], pattern: &[u8], utf8: bool) -> ExprResult<NumOrStr> {
    use fancy_regex::RegexBuilder;

    // For pattern processing, we need to handle it based on locale
    let (pattern_str, pattern_mapped) = if utf8 {
        map_bad_bytes(pattern)
    } else {
        (pattern.iter().map(|&b| b as char).collect(), false)
    };
    check_posix_regex_errors(&pattern_str).map_err(|e| ExprError::Regex(e.to_string()))?;
    let re_string = transpile_bre_to_ere(&pattern_str)
        .map_err(|e: BreError| ExprError::Regex(e.to_string()))?;
    // The subject the regex runs on, and GNU's invalid-byte rules (G12 review 1) when
    // the pattern or the subject carried an invalid byte.
    let (subject_str, subject_mapped) = if utf8 {
        map_bad_bytes(left)
    } else {
        (left.iter().map(|&b| b as char).collect(), false)
    };
    let mapped = utf8 && (pattern_mapped || subject_mapped);
    let re_string = if mapped {
        exclude_bad_bytes(&re_string)
    } else {
        re_string
    };

    let regex = RegexBuilder::new(&format!("(?s){re_string}"))
        .oniguruma_mode(true)
        .leftmost_longest(true)
        .build()
        // We are only here because the pattern has a back-reference, so a build
        // failure is GNU's "Invalid back reference" (spec card §7.8).
        .map_err(|_| ExprError::Regex("Invalid back reference".into()))?;

    let has_captures = regex.captures_len() > 1;
    let read_back = if !utf8 {
        ReadBack::Latin1
    } else if mapped {
        ReadBack::Unmap
    } else {
        ReadBack::Plain
    };

    // Match against the mapped subject. `Captures` borrows the subject it was matched
    // against, so the result is produced here.
    fn caps_result(
        caps: Option<fancy_regex::Captures<'_, str>>,
        has_captures: bool,
        read_back: ReadBack,
    ) -> ExprResult<NumOrStr> {
        match caps {
            Some(caps) => {
                if has_captures {
                    match caps.get(1) {
                        Some(m) => Ok(NumOrStr::Str(match read_back {
                            ReadBack::Latin1 => m.as_str().chars().map(|c| c as u8).collect(),
                            ReadBack::Unmap => unmap_bad_bytes(m.as_str()),
                            ReadBack::Plain => m.as_str().as_bytes().to_vec(),
                        })),
                        None => Ok(NumOrStr::Str(Vec::new())),
                    }
                } else {
                    // Count characters in the match (each invalid byte stands for
                    // itself, as glibc counts it)
                    Ok(NumOrStr::Num(
                        caps.get(0).map_or(0, |m| m.as_str().chars().count()).into(),
                    ))
                }
            }
            None => Ok(if has_captures {
                NumOrStr::Str(Vec::new())
            } else {
                NumOrStr::Num(0.into())
            }),
        }
    }

    caps_result(
        regex.captures(subject_str.as_str()).ok().flatten(),
        has_captures,
        read_back,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::locale::CodesetScope;

    fn eval_cs(args: &[&[u8]], codeset: Codeset) -> ExprResult<NumOrStr> {
        let _scope = CodesetScope::set(codeset);
        let coll = gvnix_applet_api::collate::Collation::bytes();
        let env = Env { coll: &coll };
        let args: Vec<Vec<u8>> = args.iter().map(|a| a.to_vec()).collect();
        eval(&args, &env)
    }

    fn num(s: &str) -> NumOrStr {
        NumOrStr::Num(s.parse().unwrap())
    }

    fn strv(s: &str) -> NumOrStr {
        NumOrStr::Str(s.as_bytes().to_vec())
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(
            eval_cs(&[b"1", b"+", b"2"], Codeset::SingleByte),
            Ok(num("3"))
        );
        assert_eq!(
            eval_cs(&[b"1", b"+", b"2", b"*", b"3"], Codeset::SingleByte),
            Ok(num("7"))
        );
        assert_eq!(
            eval_cs(&[b"2", b"*", b"3", b":", b"6"], Codeset::SingleByte),
            Ok(num("0"))
        );
        assert_eq!(
            eval_cs(&[b"-7", b"/", b"2"], Codeset::SingleByte),
            Ok(num("-3"))
        );
        assert_eq!(
            eval_cs(&[b"-7", b"%", b"2"], Codeset::SingleByte),
            Ok(num("-1"))
        );
        assert_eq!(
            eval_cs(&[b"9223372036854775807", b"+", b"1"], Codeset::SingleByte),
            Ok(num("9223372036854775808"))
        );
    }

    #[test]
    fn eager_evaluation_before_trailing_junk() {
        // GNU evaluates as it parses: the non-integer comes first (spec card header,
        // UPSTREAM.md), where upstream would report the parse error.
        assert_eq!(
            eval_cs(&[b"2", b"-", b"-", b"1", b"x"], Codeset::SingleByte),
            Err(ExprError::NonIntegerArgument)
        );
    }

    #[test]
    fn shortcircuit_skips_errors() {
        assert_eq!(
            eval_cs(&[b"3", b"|", b"1", b"/", b"0"], Codeset::SingleByte),
            Ok(strv("3"))
        );
        assert_eq!(
            eval_cs(&[b"0", b"&", b"1", b"/", b"0"], Codeset::SingleByte),
            Ok(num("0"))
        );
        assert_eq!(
            eval_cs(&[b"0", b"|", b"1", b"/", b"0"], Codeset::SingleByte),
            Err(ExprError::DivisionByZero)
        );
        assert_eq!(
            eval_cs(
                &[b"0", b"|", b"(", b"1", b"/", b"0", b")"],
                Codeset::SingleByte
            ),
            Err(ExprError::DivisionByZero)
        );
        assert_eq!(
            eval_cs(
                &[b"5", b"|", b"(", b"1", b"/", b"0", b")"],
                Codeset::SingleByte
            ),
            Ok(strv("5"))
        );
    }

    #[test]
    fn syntax_errors() {
        // spec card §7.2
        assert_eq!(
            eval_cs(&[b"1", b"+"], Codeset::SingleByte),
            Err(ExprError::MissingArgument(b"+".to_vec()))
        );
        assert_eq!(
            eval_cs(&[b"(", b"1", b"+", b"2"], Codeset::SingleByte),
            Err(ExprError::ExpectCloseAfter(b"2".to_vec()))
        );
        assert_eq!(
            eval_cs(&[b"(", b")"], Codeset::SingleByte),
            Err(ExprError::UnexpectedCloseParen)
        );
        assert_eq!(
            eval_cs(&[b")"], Codeset::SingleByte),
            Err(ExprError::UnexpectedCloseParen)
        );
        assert_eq!(
            eval_cs(&[b"("], Codeset::SingleByte),
            Err(ExprError::MissingArgument(b"(".to_vec()))
        );
        assert_eq!(
            eval_cs(&[b"1", b"2"], Codeset::SingleByte),
            Err(ExprError::UnexpectedArgument(b"2".to_vec()))
        );
        // GNU: `-` alone is not an integer (unary minus is not supported, §7.4).
        assert_eq!(
            eval_cs(&[b"1", b"-", b"-", b"1"], Codeset::SingleByte),
            Err(ExprError::NonIntegerArgument)
        );
        assert_eq!(
            eval_cs(&[b"1", b"-", b"-1"], Codeset::SingleByte),
            Ok(num("2"))
        );
    }

    #[test]
    fn non_integer_and_zero() {
        assert_eq!(
            eval_cs(&[b"+1", b"+", b"1"], Codeset::SingleByte),
            Err(ExprError::NonIntegerArgument)
        );
        assert_eq!(
            eval_cs(&[b"010", b"+", b"1"], Codeset::SingleByte),
            Ok(num("11"))
        );
    }

    #[test]
    fn keywords_bind_tightest() {
        assert_eq!(
            eval_cs(&[b"length", b"12", b"+", b"1"], Codeset::SingleByte),
            Ok(num("3"))
        );
        assert_eq!(
            eval_cs(
                &[b"1", b"+", b"substr", b"23", b"1", b"1"],
                Codeset::SingleByte
            ),
            Ok(num("3"))
        );
        assert_eq!(
            eval_cs(&[b"length", b"+", b"1"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"+", b"length"], Codeset::SingleByte),
            Ok(strv("length"))
        );
    }

    #[test]
    fn regex_anchoring_and_groups() {
        // spec card §7.7
        assert_eq!(
            eval_cs(&[b"abc", b":", b"a"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"abc", b":", b"b"], Codeset::SingleByte),
            Ok(num("0"))
        );
        assert_eq!(
            eval_cs(&[b"abcabc", b":", b".*"], Codeset::SingleByte),
            Ok(num("6"))
        );
        assert_eq!(
            eval_cs(&[b"hello", b":", b"\\(h\\)"], Codeset::SingleByte),
            Ok(strv("h"))
        );
        assert_eq!(
            eval_cs(&[b"abc", b":", b"a\\(b\\)"], Codeset::SingleByte),
            Ok(strv("b"))
        );
        assert_eq!(
            eval_cs(&[b"abc", b":", b"^b"], Codeset::SingleByte),
            Ok(num("0"))
        );
        assert_eq!(
            eval_cs(&[b"^a", b":", b"a"], Codeset::SingleByte),
            Ok(num("0"))
        );
        assert_eq!(
            eval_cs(&[b"a^b", b":", b"^a"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"ab", b":", b"a\\|ab"], Codeset::SingleByte),
            Ok(num("2"))
        );
        assert_eq!(
            eval_cs(&[b"ab", b":", b"\\(a\\|ab\\)"], Codeset::SingleByte),
            Ok(strv("ab"))
        );
    }

    #[test]
    fn glibc_interval_leniency() {
        // glibc's `\{…\}` outside an interval is literal text (measured against GNU 9.4,
        // 2026-12-06); the card's §7.7 extensions still work after an atom.
        assert_eq!(
            eval_cs(&[b"{abc}", b":", b"\\{abc\\}"], Codeset::SingleByte),
            Ok(num("5"))
        );
        assert_eq!(
            eval_cs(&[b"{1}", b":", b"\\{1\\}"], Codeset::SingleByte),
            Ok(num("3"))
        );
        assert_eq!(
            eval_cs(&[b"{", b":", b"a\\|\\{"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"{}}}", b":", b"\\{\\}\\}\\}"], Codeset::SingleByte),
            Ok(num("4"))
        );
        assert_eq!(
            eval_cs(&[b"aaa", b":", b"a\\{2\\}"], Codeset::SingleByte),
            Ok(num("2"))
        );
        assert_eq!(
            eval_cs(&[b"aay", b":", b"\\(a\\)\\{2\\}"], Codeset::SingleByte),
            Ok(strv("a"))
        );
        // after an atom the strictness returns, in glibc's order of checks
        assert_eq!(
            eval_cs(&[b"aaa", b":", b"a\\{2,1\\}"], Codeset::SingleByte),
            Err(ExprError::Regex("Invalid content of \\{\\}".into()))
        );
        assert_eq!(
            eval_cs(
                &[b"x", b":", b"a\\{,12345678901234567890\\}"],
                Codeset::SingleByte
            ),
            Err(ExprError::Regex("Regular expression too big".into()))
        );
        assert_eq!(
            eval_cs(&[b"xa{a", b":", b"a\\{"], Codeset::SingleByte),
            Err(ExprError::Regex("Unmatched \\{".into()))
        );
        // a `^` anchors only at the pattern's start; later ones are the character
        assert_eq!(
            eval_cs(&[b"^abc", b":", b"^^abc"], Codeset::SingleByte),
            Ok(num("4"))
        );
        assert_eq!(
            eval_cs(&[b"^^^^^^^^^", b":", b"^^^"], Codeset::SingleByte),
            Ok(num("2"))
        );
        assert_eq!(
            eval_cs(&[b"^a", b":", b"^a"], Codeset::SingleByte),
            Ok(num("0"))
        );
    }

    #[test]
    fn back_reference_fallback() {
        // spec card §7.8, §11: the core rejects `\1`, the fancy-regex path takes it.
        assert_eq!(
            eval_cs(&[b"aa", b":", b"\\(a\\)\\1"], Codeset::SingleByte),
            Ok(strv("a"))
        );
        assert_eq!(
            eval_cs(&[b"a", b":", b"\\(a\\)\\2"], Codeset::SingleByte),
            Err(ExprError::Regex("Invalid back reference".into()))
        );
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        // The fuzz corpus generates deep nesting; the parser and the deferred-tree
        // evaluation and drop are iterative.
        let deep: Vec<Vec<u8>> = std::iter::repeat_n("(".as_bytes(), 20_000)
            .chain(std::iter::once("1".as_bytes()))
            .chain(std::iter::repeat_n(")".as_bytes(), 20_000))
            .map(Vec::from)
            .collect();
        assert_eq!(eval_cs_args(&deep, Codeset::SingleByte), Ok(strv("1")));
    }

    fn eval_cs_args(args: &[Vec<u8>], codeset: Codeset) -> ExprResult<NumOrStr> {
        let _scope = CodesetScope::set(codeset);
        let coll = gvnix_applet_api::collate::Collation::bytes();
        let env = Env { coll: &coll };
        eval(args, &env)
    }

    #[test]
    fn error_messages_name_the_case() {
        // Display renders every variant; GNU's exact texts are pinned by the errors suite.
        assert!(
            ExprError::UnexpectedArgument(b"x".to_vec())
                .to_string()
                .contains("unexpected argument")
        );
        assert!(
            ExprError::MissingArgument(b"+".to_vec())
                .to_string()
                .contains("missing argument after")
        );
        assert_eq!(
            ExprError::UnexpectedCloseParen.to_string(),
            "syntax error: unexpected ')'"
        );
        assert!(
            ExprError::ExpectCloseAfter(b"0".to_vec())
                .to_string()
                .contains("expecting ')' after")
        );
        assert!(
            ExprError::ExpectCloseInsteadOf(b"(".to_vec())
                .to_string()
                .contains("expecting ')' instead of")
        );
        assert_eq!(
            ExprError::NonIntegerArgument.to_string(),
            "non-integer argument"
        );
        assert_eq!(ExprError::DivisionByZero.to_string(), "division by zero");
        assert_eq!(
            ExprError::Regex("Regular expression too big".into()).to_string(),
            "Regular expression too big"
        );
        assert_eq!(ExprError::Internal.to_string(), "internal error");
    }

    #[test]
    fn gnu_integer_rule() {
        // as_gnu_bigint / eval_as_string / eval_as_bigint (spec card §7.4): an optional
        // `-` then digits; `+1` is not an integer.
        assert_eq!(num("1").eval_as_string(), b"1".to_vec());
        assert_eq!(strv("ab").eval_as_string(), b"ab".to_vec());
        assert_eq!(NumOrStr::Str(b"+1".to_vec()).as_gnu_bigint(), None);
        assert!(NumOrStr::Str(b"-1".to_vec()).as_gnu_bigint().is_some());
        assert_eq!(
            NumOrStr::Str(b"+1".to_vec()).eval_as_bigint().unwrap_err(),
            ExprError::NonIntegerArgument
        );
    }

    #[test]
    fn truthiness_follows_gnu() {
        assert!(!is_truthy(&strv("")));
        assert!(is_truthy(&strv("-")));
        assert!(!is_truthy(&strv("0")));
        assert!(!is_truthy(&strv("-0")));
        assert!(!is_truthy(&strv("000")));
        assert!(is_truthy(&strv("01")));
        assert!(!is_truthy(&num("0")));
        assert!(is_truthy(&num("7")));
    }

    #[test]
    fn relations_compare_numbers_then_strings() {
        assert_eq!(
            eval_cs(&[b"3", b"<", b"5"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"5", b"<=", b"5"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"3", b"!=", b"4"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"5", b">=", b"5"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"5", b">", b"3"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"3", b"==", b"3"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"2", b">", b"10"], Codeset::SingleByte),
            Ok(num("0"))
        );
        assert_eq!(
            eval_cs(&[b"abc", b"<", b"abd"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"a", b">=", b"a"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"a", b"!=", b"b"], Codeset::SingleByte),
            Ok(num("1"))
        );
    }

    #[test]
    fn keyword_operators_through_eval() {
        // `match`, `index`, `substr`, `length` and `:` (immediate and deferred paths).
        assert_eq!(
            eval_cs(&[b"match", b"abc", b"a"], Codeset::SingleByte),
            Ok(num("1"))
        );
        assert_eq!(
            eval_cs(&[b"index", b"abc", b"c"], Codeset::SingleByte),
            Ok(num("3"))
        );
        assert_eq!(
            eval_cs(&[b"index", b"abc", b"z"], Codeset::SingleByte),
            Ok(num("0"))
        );
        assert_eq!(
            eval_cs(&[b"substr", b"abcdef", b"2", b"3"], Codeset::SingleByte),
            Ok(strv("bcd"))
        );
        assert_eq!(
            eval_cs(&[b"length", b"abc"], Codeset::SingleByte),
            Ok(num("3"))
        );
        assert_eq!(
            eval_cs(&[b"abc", b":", b"a"], Codeset::SingleByte),
            Ok(num("1"))
        );
        // The deferred right side of `|` takes the keyword's build() path.
        assert_eq!(
            eval_cs(&[b"0", b"|", b"length", b"abc"], Codeset::SingleByte),
            Ok(num("3"))
        );
    }

    #[test]
    fn substr_positions_coerce_errors_to_zero() {
        // GNU's rule (upstream's own comment): a bad position or length is coerced to 0,
        // which is out of range, so the result is the empty string.
        let coll = gvnix_applet_api::collate::Collation::bytes();
        let env = Env { coll: &coll };
        let _scope = CodesetScope::set(Codeset::SingleByte);
        assert_eq!(
            Keyword::Substr.eval_immediate(
                &env,
                vec![
                    Operand::Val(strv("abc")),
                    Operand::Val(strv("x")),
                    Operand::Val(num("2")),
                ],
            ),
            Ok(strv(""))
        );
        assert_eq!(as_position(&num_bigint::BigInt::from(-1)), None);
        assert_eq!(as_position(&num_bigint::BigInt::from(5)), Some(5));
    }

    #[test]
    fn shortcircuit_discards_the_dead_side() {
        // `|`/`&` defer the right side: its errors never surface (spec card §7.6).
        let coll = gvnix_applet_api::collate::Collation::bytes();
        let env = Env { coll: &coll };
        assert_eq!(
            shortcircuit(
                BinOp::String(StringOp::Or),
                &env,
                num("1"),
                Node::leaf(num("0"))
            ),
            Ok(num("1"))
        );
        assert_eq!(
            shortcircuit(
                BinOp::String(StringOp::Or),
                &env,
                num("0"),
                Node::leaf(num("2"))
            ),
            Ok(num("2"))
        );
        assert_eq!(
            shortcircuit(
                BinOp::String(StringOp::Or),
                &env,
                num("0"),
                Node::leaf(num("0"))
            ),
            Ok(num("0"))
        );
        assert_eq!(
            shortcircuit(
                BinOp::String(StringOp::And),
                &env,
                num("3"),
                Node::leaf(num("4"))
            ),
            Ok(num("3"))
        );
        assert_eq!(
            shortcircuit(
                BinOp::String(StringOp::And),
                &env,
                num("3"),
                Node::leaf(num("0"))
            ),
            Ok(num("0"))
        );
        // Only `|` and `&` short-circuit; anything else is a bug the typed error covers.
        assert_eq!(
            shortcircuit(
                BinOp::Numeric(NumericOp::Add),
                &env,
                num("1"),
                Node::leaf(num("1"))
            ),
            Err(ExprError::Internal)
        );
    }

    #[test]
    fn operand_value_conversion() {
        assert_eq!(Operand::Val(num("1")).into_val(), Some(num("1")));
        // A tree only appears as a deferred right side, never as an immediate value.
        assert!(Operand::Tree(Node::leaf(num("1"))).into_val().is_none());
    }

    #[test]
    fn nodes_debug_clone_and_zero_arity() {
        let coll = gvnix_applet_api::collate::Collation::bytes();
        let env = Env { coll: &coll };
        assert!(format!("{:?}", Node::leaf(num("1"))).contains("Leaf"));
        let substr = Keyword::Substr.build(vec![
            Operand::Val(strv("abc")),
            Operand::Val(num("2")),
            Operand::Val(num("3")),
        ]);
        assert!(format!("{substr:?}").contains("Substr"));
        assert_eq!(substr.clone().eval(&env), Ok(strv("bc")));
        let length = Keyword::Length.build(vec![Operand::Val(strv("abc"))]);
        assert!(format!("{length:?}").contains("Length"));
        let bin = Keyword::Match.build(vec![Operand::Val(strv("abc")), Operand::Val(strv("a"))]);
        assert!(format!("{bin:?}").contains("Bin"));
        // The parser checks every keyword's arity; a missing argument would be a bug,
        // and build() answers with GNU's null value.
        let missing = Keyword::Substr.build(vec![]);
        assert_eq!(missing.eval(&env), Ok(strv("")));
    }

    #[test]
    fn char_bytes_counts_sequences_and_bytes() {
        let _scope = CodesetScope::set(Codeset::Utf8);
        assert_eq!(
            char_bytes("abc".as_bytes()),
            vec![
                CharByte::Char('a'),
                CharByte::Char('b'),
                CharByte::Char('c')
            ]
        );
        assert_eq!(char_bytes("é".as_bytes()), vec![CharByte::Char('é')]);
        // One invalid byte counts one; an incomplete sequence at the end counts one.
        assert!(char_bytes(&[0xff, b'a']).contains(&CharByte::Byte(0xff)));
        assert_eq!(char_bytes(&[0xc3]), vec![CharByte::Byte(0xc3)]);
    }

    #[test]
    fn locale_aware_ops_count_utf8_characters() {
        let _scope = CodesetScope::set(Codeset::Utf8);
        assert_eq!(locale_aware_length("éx".as_bytes()), 2);
        assert_eq!(locale_aware_index("xéy".as_bytes(), "é".as_bytes()), 2);
        assert_eq!(locale_aware_index("abc".as_bytes(), b"z"), 0);
        assert_eq!(
            locale_aware_substr("aéb".as_bytes().to_vec(), 1, 1),
            "é".as_bytes()
        );
    }

    #[test]
    fn locale_aware_ops_count_bytes_in_a_single_byte_codeset() {
        let _scope = CodesetScope::set(Codeset::SingleByte);
        assert_eq!(locale_aware_length("éx".as_bytes()), 3);
        assert_eq!(locale_aware_index("é".as_bytes(), &[0xa9]), 2);
        assert_eq!(
            locale_aware_substr("abcdef".as_bytes().to_vec(), 0, 2),
            b"ab"
        );
    }

    #[test]
    fn match_returns_group_text_or_count() {
        // The first group's text; a group that took part in no match is empty (spec card §7.7).
        assert_eq!(
            eval_cs(&[b"cdef", b":", b"\\(cd\\)"], Codeset::SingleByte),
            Ok(strv("cd"))
        );
        assert_eq!(
            eval_cs(&[b"xcdef", b":", b"\\(x\\)\\(cd\\)"], Codeset::SingleByte),
            Ok(strv("x"))
        );
        // A later group that cannot match makes the whole pattern fail to match, and a
        // pattern with groups answers the empty string then (measured against GNU 9.4:
        // `expr xcdef : '\(x\)\(cd\)\(z\)'` is empty, exit 1).
        assert_eq!(
            eval_cs(
                &[b"xcdef", b":", b"\\(x\\)\\(cd\\)\\(z\\)"],
                Codeset::SingleByte
            ),
            Ok(strv(""))
        );
        // No match: 0 without groups, the empty string with.
        assert_eq!(
            eval_cs(&[b"abcdef", b":", b"x"], Codeset::SingleByte),
            Ok(num("0"))
        );
        assert_eq!(
            eval_cs(&[b"abcdef", b":", b"\\(x\\)"], Codeset::SingleByte),
            Ok(strv(""))
        );
        // A broken pattern is glibc's text (trailing backslash).
        assert!(matches!(
            eval_cs(&[b"a", b":", b"\\"], Codeset::SingleByte),
            Err(ExprError::Regex(_))
        ));
    }

    #[test]
    fn glibc_pattern_escapes_and_rewrites() {
        // `\{…\}` with no atom before it is literal text with its escapes decoded.
        assert_eq!(glibc_pattern(br"\{2,3\}").unwrap(), br"{2,3}".to_vec());
        assert_eq!(glibc_pattern(br"a\{,\}").unwrap(), br"a\{0,\}".to_vec());
        assert_eq!(glibc_pattern(br"plain").unwrap(), b"plain".to_vec());
        // After an atom the body must be an interval: glibc's own texts, in glibc's order.
        assert_eq!(
            glibc_pattern(br"a\{2,1\}").unwrap_err().to_string(),
            "Invalid content of \\{\\}"
        );
        assert_eq!(
            glibc_pattern(br"a\{32768\}").unwrap_err().to_string(),
            "Regular expression too big"
        );
        assert_eq!(
            glibc_pattern(br"a\{").unwrap_err().to_string(),
            "Unmatched \\{"
        );
        // Helper edges: no closing brace, empty and garbage bodies.
        assert_eq!(closing_brace(b"a\\{b\\}c", 0), Some(5));
        assert_eq!(closing_brace(b"a\\{b", 0), None);
        assert_eq!(interval_bounds(b"2,3"), Some((Some(2), Some(3))));
        assert_eq!(interval_bounds(b","), Some((Some(0), None)));
        assert_eq!(interval_bounds(b"x"), None);
        assert_eq!(saturating_parse(b"99999999999999999999"), u64::MAX);
        assert_eq!(saturating_parse(b"12"), 12);
    }

    #[test]
    fn match_count_counts_as_glibc_does() {
        let _scope = CodesetScope::set(Codeset::Utf8);
        assert_eq!(match_count("é".as_bytes(), true), 1);
        assert_eq!(match_count("abc".as_bytes(), true), 3);
        assert_eq!(match_count("é".as_bytes(), false), 2);
        assert_eq!(match_count(&[0xff], true), 1);
    }

    /// G12 review 1: invalid bytes in the back-reference fallback in a UTF-8 codeset,
    /// every answer measured against GNU 9.4 under `LC_ALL=C.UTF-8` (the cases in
    /// `tests/golden/edge.yaml` measure the same through the applet). Each of these
    /// failed before the fix: the lossy mapping matched U+FFFD against anything, and the
    /// old Latin-1 path let `.` and `[^a]` match an invalid byte.
    #[test]
    fn fallback_invalid_bytes_match_only_themselves() {
        // A literal invalid byte in the pattern matches only that byte in the subject:
        // `expr $'\xff\xff' : '\(\xff\)\1'` is `\xff`, exit 0.
        assert_eq!(
            eval_cs(&[b"\xff\xff", b":", b"\\(\xff\\)\\1"], Codeset::Utf8),
            Ok(NumOrStr::Str(vec![0xff]))
        );
        // Not another invalid byte: `\xfe\xfe` answers the same pattern empty, exit 1.
        assert_eq!(
            eval_cs(&[b"\xfe\xfe", b":", b"\\(\xff\\)\\1"], Codeset::Utf8),
            Ok(strv(""))
        );
        // `.` does not match an invalid byte, so the back-reference cannot complete:
        // `expr a\xffa : '\(a\).\1'` is empty, exit 1.
        assert_eq!(
            eval_cs(&[b"a\xffa", b":", b"\\(a\\).\\1"], Codeset::Utf8),
            Ok(strv(""))
        );
        // Nor does a negated class: `\xff : '\([^a]\)\1'` is empty, exit 1 — while the
        // class itself works on real bytes (`bb` gives `b`).
        assert_eq!(
            eval_cs(&[b"\xff", b":", b"\\([^a]\\)\\1"], Codeset::Utf8),
            Ok(strv(""))
        );
        assert_eq!(
            eval_cs(&[b"bb", b":", b"\\([^a]\\)\\1"], Codeset::Utf8),
            Ok(strv("b"))
        );
        // Nor a negated range: `\xff : '\([^a-z]\)\1'` is empty (GNU 9.4: `out=0`).
        assert_eq!(
            eval_cs(&[b"\xff", b":", b"\\([^a-z]\\)\\1"], Codeset::Utf8),
            Ok(strv(""))
        );
        // A captured group prints the original bytes: `\xffa : '\(\xffa\)'` is `\xffa`.
        assert_eq!(
            eval_cs(&[b"\xffa", b":", b"\\(\xffa\\)"], Codeset::Utf8),
            Ok(NumOrStr::Str(vec![0xff, b'a']))
        );
        // A capture over a valid byte in a subject with an invalid one is plain text:
        // `a\xff : '\(a\)'` is `a`.
        assert_eq!(
            eval_cs(&[b"a\xff", b":", b"\\(a\\)"], Codeset::Utf8),
            Ok(strv("a"))
        );
        // The mapping is byte-exact in both directions.
        assert_eq!(
            map_bad_bytes(b"a\xff\xc3\xff"),
            ("a\u{10ffff}\u{10ffc3}\u{10ffff}".to_string(), true)
        );
        assert_eq!(map_bad_bytes(b"ok"), ("ok".to_string(), false));
        assert_eq!(unmap_bad_bytes("a\u{10ffff}"), b"a\xff".to_vec());
        assert_eq!(unmap_bad_bytes("a\u{10ff80}"), b"a\x80".to_vec());
    }

    /// G12 review round 2, finding 2: after a back-reference, `.*` (or any
    /// quantified `.`) stops before an invalid byte instead of failing. Every
    /// expectation measured against GNU 9.4 in the reference container under
    /// `LC_ALL=C.UTF-8` with bounded `sh -c printf` runs, as in round 1; the
    /// same cases run through the applet in `tests/g12_review.rs`. `expr`'s
    /// `:` prints the first parenthesised group, so `\(a\)` prints `a`.
    #[test]
    fn fallback_dot_star_after_backref_stops_before_invalid_byte() {
        // `aa\xff : '\(a\)\1.*'` is `a`, exit 0: the `.*` ends where the
        // invalid byte begins; GNU's `.` does not consume it, and the match
        // need not reach the end.
        assert_eq!(
            eval_cs(&[b"aa\xff", b":", b"\\(a\\)\\1.*"], Codeset::Utf8),
            Ok(strv("a"))
        );
        assert_eq!(
            eval_cs(&[b"aa\xffb", b":", b"\\(a\\)\\1.*"], Codeset::Utf8),
            Ok(strv("a"))
        );
        // `aa\xff : '\(a\)\1\(.*\)'` is `a`, exit 0.
        assert_eq!(
            eval_cs(&[b"aa\xff", b":", b"\\(a\\)\\1\\(.*\\)"], Codeset::Utf8),
            Ok(strv("a"))
        );
        // `aa\xff : '\(a*\)\1\(.*\)'` is `a`, exit 0.
        assert_eq!(
            eval_cs(&[b"aa\xff", b":", b"\\(a*\\)\\1\\(.*\\)"], Codeset::Utf8),
            Ok(strv("a"))
        );
        // `aa\xff : '\(a*\)\1'` (no `.*`) is `a`, exit 0 — unchanged by the fix.
        assert_eq!(
            eval_cs(&[b"aa\xff", b":", b"\\(a*\\)\\1"], Codeset::Utf8),
            Ok(strv("a"))
        );
        // No back-reference: the core engine, and GNU agrees (in the
        // fallback the same rule holds once the fix is in).
        assert_eq!(
            eval_cs(&[b"a\xff", b":", b"\\(a\\).*"], Codeset::Utf8),
            Ok(strv("a"))
        );
        // The round-1 rule still holds: a `.` that must consume a character
        // never consumes an invalid byte, so `a\xffa : '\(a\).\1'` is empty.
        assert_eq!(
            eval_cs(&[b"a\xffa", b":", b"\\(a\\).\\1"], Codeset::Utf8),
            Ok(strv(""))
        );
        // And a quantified `.` still skips the invalid byte rather than
        // matching it: `a\xffa : '\(a\).*\1'` needs the second `a` after the
        // group, but `.` stopped at \xff, so it cannot complete (GNU: same).
        assert_eq!(
            eval_cs(&[b"a\xffa", b":", b"\\(a\\).*\\1"], Codeset::Utf8),
            Ok(strv(""))
        );
    }

    #[test]
    fn eval_rejects_an_empty_input() {
        // `run()` rejects empty operands before evaluating; this is a backstop.
        let coll = gvnix_applet_api::collate::Collation::bytes();
        let env = Env { coll: &coll };
        assert_eq!(eval(&[], &env), Err(ExprError::MissingArgument(Vec::new())));
    }
}
