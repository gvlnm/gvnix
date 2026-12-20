//! The parsed expression (GNU `struct predicate` tree), built by `parse.rs`, evaluated by
//! `run.rs`. Pure data: nothing here touches the file system.

use crate::glob::Glob;
use gvnix_applet_api::prelude::*;

/// How symbolic links are followed (`-P`, `-H`, `-L`/`-follow`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Follow {
    #[default]
    Never,
    /// Start points only.
    CommandLine,
    Always,
}

/// `+n`, `-n`, `n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Gt,
    Lt,
    Eq,
}

impl Cmp {
    pub fn test_u64(self, v: u64, n: u64) -> bool {
        match self {
            Cmp::Gt => v > n,
            Cmp::Lt => v < n,
            Cmp::Eq => v == n,
        }
    }
}

/// Which time of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeOf {
    A,
    B,
    C,
    M,
}

impl TimeOf {
    pub fn of(self, m: &FileMeta) -> Option<i64> {
        match self {
            TimeOf::A => m.atime,
            TimeOf::B => m.btime,
            TimeOf::C => m.ctime,
            TimeOf::M => m.mtime,
        }
    }
    pub fn letter(self) -> char {
        match self {
            TimeOf::A => 'a',
            TimeOf::B => 'B',
            TimeOf::C => 'c',
            TimeOf::M => 'm',
        }
    }
}

/// The reference of `-newer`, `-anewer`, `-cnewer`, `-newerXY`: a file's time, or a date
/// (`-newerXt`). Resolved once at the start of the run (GNU stats it while parsing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewerRef {
    File(OsString, TimeOf),
    Date(String),
}

/// A user or group given by name or number (`-user`, `-group`): names are looked up at the
/// start of the run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    Id(u32),
    Name(String),
}

/// `-perm` forms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermKind {
    Exact,
    /// `-mode`: all of these bits.
    All,
    /// `/mode`: any of these bits (none given: always true).
    Any,
}

pub use gvnix_applet_api::gnu::Dialect;

/// `-type`/`-xtype` letters.
pub type KindSet = [bool; 8];

pub fn kind_index(k: FileKind) -> usize {
    match k {
        FileKind::File => 0,
        FileKind::Dir => 1,
        FileKind::Symlink => 2,
        FileKind::Fifo => 3,
        FileKind::Socket => 4,
        FileKind::Block => 5,
        FileKind::Char => 6,
        FileKind::Other => 7,
    }
}

#[derive(Clone, Debug)]
pub enum Test {
    True,
    False,
    /// `-name`, `-iname`: the base name.
    Name(Glob),
    /// `-path`, `-ipath`, `-wholename`, `-iwholename`.
    Path(Glob),
    /// `-lname`, `-ilname`: the target of a symbolic link.
    LName(Glob),
    /// `-regex`, `-iregex`: the whole path.
    Regex(Arc<gvnix_applet_api::gnu::PosixRegex>),
    Type(KindSet),
    XType(KindSet),
    /// `-size`: units of `unit` bytes, rounded up.
    Size {
        cmp: Cmp,
        n: u64,
        unit: u64,
    },
    Empty,
    /// `-mtime` and friends: `n` units (days or minutes) relative to the origin.
    Age {
        of: TimeOf,
        cmp: Cmp,
        n: f64,
        minutes: bool,
        daystart: bool,
    },
    /// `-newer` and friends.
    Newer {
        of: TimeOf,
        reference: NewerRef,
        /// Index into the run's resolved references.
        slot: usize,
    },
    User(Who),
    Group(Who),
    Uid(Cmp, u64),
    Gid(Cmp, u64),
    NoUser,
    NoGroup,
    /// The bits for files and for directories (they differ with `X`).
    Perm(PermKind, u32, u32),
    Links(Cmp, u64),
    Inum(Cmp, u64),
    /// `-samefile`: resolved at the start of the run.
    SameFile(OsString, usize),
    Readable,
    Writable,
    Executable,
    /// `-used n`: days between the last access and the last status change.
    Used(Cmp, f64),
}

/// Where `-fprint` and friends write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dest {
    Stdout,
    Stderr,
    /// Index into the run's opened files.
    File(usize),
}

#[derive(Clone, Debug)]
pub enum Act {
    /// `-print` (`\n`) and `-print0` (`\0`), and their `-fprint` forms.
    Print(Dest, u8),
    Printf(Dest, Arc<crate::printf::Format>),
    Ls(Dest),
    Delete,
    Prune,
    Quit,
    /// `-exec`/`-execdir`: index into the run's command table.
    Exec(usize),
}

#[derive(Clone, Debug)]
pub enum Node {
    Test(Test),
    Act(Act),
    Not(Box<Node>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Comma(Box<Node>, Box<Node>),
}

/// One `-exec`/`-execdir` command.
#[derive(Clone, Debug)]
pub struct ExecSpec {
    pub argv: Vec<OsString>,
    /// `{} +`: batch the paths (the `{}` is the last argument).
    pub batch: bool,
    /// `-execdir`: run in the file's directory with `./name`.
    pub dir: bool,
}

impl Node {
    pub fn and(a: Node, b: Node) -> Node {
        Node::And(Box::new(a), Box::new(b))
    }

    /// Visits every leaf.
    pub fn each(&self, f: &mut dyn FnMut(&Node)) {
        match self {
            Node::Not(a) => a.each(f),
            Node::And(a, b) | Node::Or(a, b) | Node::Comma(a, b) => {
                a.each(f);
                b.each(f);
            }
            leaf => f(leaf),
        }
    }

    /// Whether any leaf satisfies `p`.
    pub fn any(&self, p: &dyn Fn(&Node) -> bool) -> bool {
        let mut hit = false;
        self.each(&mut |n| hit |= p(n));
        hit
    }
}
