//! One name of a family, and the actions every family has.

use gvnix_applet_api::prelude::*;

/// One command: `gunzip` is a name of `gzip`.
#[derive(Clone, Copy, Debug)]
pub struct Program {
    pub name: &'static str,
    /// It unpacks without being asked (`gunzip`, `zcat`).
    pub decompress: bool,
    /// It writes to the standard output without being asked (`zcat`).
    pub to_stdout: bool,
    /// The text of `NAME --help` where it is not the family's: `gunzip` and `zcat`, which are
    /// scripts of their own. Empty otherwise.
    pub help: &'static str,
    /// The `--version` text.
    pub version: fn() -> String,
    /// The names of its actions: read, write, remove the source, replace a file.
    pub actions: [&'static str; 4],
}

/// What an invocation does to its operands.
#[derive(Clone, Copy, Debug)]
pub struct Plan<'a> {
    pub operands: &'a [OsString],
    pub recursive: bool,
    /// Each file is replaced by another one; nothing goes to the standard output.
    pub in_place: bool,
    pub keep: bool,
    pub force: bool,
}

impl Plan<'_> {
    /// The actions (the cards' §5). `made` is the name of the output for an operand.
    pub fn actions(&self, p: &Program, made: impl Fn(&OsString) -> OsString) -> Vec<Action> {
        let [read, write, remove, overwrite] = p.actions;
        let mut r = Action::new(read).paths(self.operands);
        if self.recursive {
            r = r.attr("recursive", true);
        }
        let mut v = vec![r];
        let sources: Vec<OsString> = self
            .operands
            .iter()
            .filter(|o| *o != "-")
            .cloned()
            .collect();
        if !self.in_place || sources.is_empty() {
            return v;
        }
        let made: Vec<OsString> = sources.iter().map(made).collect();
        v.push(Action::new(write).paths(&made));
        if !self.keep {
            v.push(Action::new(remove).paths(&sources));
        }
        if self.force {
            v.push(Action::new(overwrite).paths(&made));
        }
        v
    }
}

/// The output of a command, or of an invocation, without rows.
pub fn bytes() -> Described {
    Described {
        schema: Schema::text(),
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Bytes,
    }
}
