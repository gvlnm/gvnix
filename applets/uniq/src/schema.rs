use gvnix_applet_api::prelude::*;

// The output schema, exactly as spec card §4 defines it: `coreutils.uniq@1`, these two
// fields in this order (append-only), both `Free` (a group and its size are what this
// stage computes from the stream it reads — nothing is looked up), on every platform.
//
// `line` is the text of one output line (spec card §4 row 1: "the line (first of its
// group)"; with `-D`/`--group` any line of a group is a row, in the order the reference
// prints them); `count` is the size of the group, which only `-c` makes present
// (spec card §4.1) and that a query may ask for by name (§4.3).
define_schema! {
    pub UNIQ = "coreutils.uniq" @ 1 {
        line  : Str [Free] "the line (first of its group)",
        count : U64 [Free] "group size",
    }
}

// Side rows (`Output::side_row`, 04 §4 — the mechanism `ls` uses for its directory
// groups and `comm` for its `--total` line): where a group SEPARATOR goes.
//
// `--group` and `--all-repeated` put a blank line between groups, and in GNU the question
// is answered by the lines READ, not by the lines PRINTED: "a group starts at every line
// that differs from the line before it" (`check_file`, uniq.c:344-346 and 431-443). Two
// groups of equal lines that a unique line separates (`a a b a a` with
// `--all-repeated=separate`) therefore get one even though the line between them is never
// printed. Four equal rows cannot say whether they came from that input or from `a a a a`,
// which gets no separator, so the rows do not carry the answer and the formatter cannot
// re-derive it: `run`, which is reading the input, answers it and hands it over as this
// one-field side row, in order with the rows. A query that keeps this stage's schema
// passes it through (its formatter renders the result); one that projects the schema away
// drops it, as it drops the text with it. `--emit jsonl` never shows it.
define_schema! {
    pub SEP = "coreutils.uniq.sep" @ 1 {
        before : Bool [Free] "write the delimiter before the next line",
    }
}

/// The fields the arguments make present on their own (spec card §4.1): the line always,
/// the count with `-c`. No other flag changes the mask — `-d`/`-D`/`-u`/`--group` decide
/// which lines are *emitted*, not which fields a row carries.
pub fn shown(count: bool) -> Vec<&'static str> {
    if count {
        vec!["line", "count"]
    } else {
        vec!["line"]
    }
}

/// The mask of one run (spec card §4.1 + §4.3): the flags' fields, plus a `count` named
/// by a query — projection pushdown computes the group size even without `-c`, and the
/// **text** stays what the flags select (`text.rs` builds its mask from the arguments
/// alone, as `applets/uname` does). Names this schema does not have are the core's to
/// report (04 §2.2), never an error here; `shown` returns schema order by construction.
pub fn present(count: bool, req: &Requirements) -> Vec<&'static str> {
    let ask = req.fields.iter().flatten().any(|f| f.as_str() == "count");
    shown(count || ask)
}

/// The schema of one run with that mask. `with_present` only fails on a name this file
/// invented, which would be a bug here.
pub fn schema(count: bool, req: &Requirements) -> Result<Arc<Schema>, PlanError> {
    UNIQ.with_present(&present(count, req))
        .map(Arc::new)
        .map_err(PlanError::new)
}

/// Whether this run must compute the group size: the settled mask of the output port
/// (`Output::schema()`, api-0.21). With `-c` the answer is yes whatever the projection
/// asked for; a projection that dropped `count` costs the run nothing (04 §2.2: a stage
/// that declares `projection_pushdown` computes nothing outside its mask).
pub fn counts_wanted(io_schema: &Arc<Schema>) -> bool {
    io_schema.is_present(UNIQ::COUNT)
}
