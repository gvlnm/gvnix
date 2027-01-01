use gvnix_core::Schema;
use std::sync::Arc;

/// What downstream needs from this stage (04 §2.2).
#[derive(Clone, Debug, Default)]
pub struct Requirements {
    /// The fields downstream reads. `None`: whatever this stage's arguments make present
    /// (its own text rendering, or a reader of everything). `Some(list)`: only these, plus
    /// whatever the stage's arguments need internally (`ls -S` needs `size` to sort; the
    /// fields its own text rendering prints, as `uname -m` prints `machine`). An applet
    /// with `projection_pushdown` makes those present and computes nothing else; a query
    /// that reads a field still absent is a plan error the core reports. Names the schema
    /// does not have are the core's to report, not the applet's.
    pub fields: Option<Vec<String>>,
    /// The `WHERE` terms the core pushes into this stage (predicate pushdown, api-0.28), as
    /// SQL text: only when `describe` declares `FilterSupport::Fields`, and only terms that
    /// read nothing but those fields. Informational for `describe` (it stays pure); `run()`
    /// tests them with `StageIo::early_filter()`. Empty otherwise.
    pub filters: Vec<String>,
    /// The rows end as this command's own text (api-0.168): no `--emit`, no routes, no
    /// snapshot. With `fields: None` an applet may then make fields present that only its
    /// text needs (`ls --color`), which a reader of its data never asked for. `gvnix
    /// describe` says `false`.
    pub text: bool,
}

/// GNU arguments expressed as plan operations (02 §4): `limit`, `project_fields`,
/// `filter_regex`, `aggregate_count`, `sort_within`, … (`gvnix_plan::PlanFragment`).
pub use gvnix_plan::{AggExpr, Cmp, EarlyFilter, EarlyRow, PlanFragment, SortKey};

/// Which predicates an applet can apply early (predicate pushdown, 04 §2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize)]
pub enum FilterSupport {
    #[default]
    None,
    /// The fields this stage knows *before* its expensive work for a row (`wc`'s `file`
    /// before it opens the file, `ls`'s `name` before `stat`). The core pushes the `WHERE`
    /// terms that read only these, and `run()` may skip any row they reject — without doing
    /// the work and without reporting an error about it (an operand that is not opened
    /// cannot fail to open). The query stage still applies the whole `WHERE`, so skipping
    /// is never required for correctness, only allowed. Rows computed from other rows (a
    /// total) must not change: see 04 §2.2.
    Fields(&'static [&'static str]),
}

/// Pushdown support declared by `describe()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize)]
pub struct Supports {
    pub projection_pushdown: bool,
    pub filter_pushdown: FilterSupport,
}

/// Whether the stage emits bytes or rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum OutputKind {
    Bytes,
    Rows,
}

/// Result of `describe()`.
#[derive(Clone, Debug)]
pub struct Described {
    pub schema: Arc<Schema>,
    pub lowering: PlanFragment,
    pub supports: Supports,
    pub output: OutputKind,
}

impl Described {
    /// Text in → text out, opaque lowering, no pushdown.
    pub fn text_transform() -> Described {
        Described {
            schema: Schema::text(),
            lowering: PlanFragment::Opaque,
            supports: Supports::default(),
            output: OutputKind::Rows,
        }
    }

    /// No input → text out.
    pub fn text_source() -> Described {
        Described::text_transform()
    }

    /// Rows of `schema` (with `present` set): `.lowering(..).supports(..).build()`.
    pub fn rows(schema: Arc<Schema>) -> DescribedBuilder {
        DescribedBuilder(Described {
            schema,
            lowering: PlanFragment::None,
            supports: Supports::default(),
            output: OutputKind::Rows,
        })
    }
}

/// See [`Described::rows`].
#[derive(Clone, Debug)]
pub struct DescribedBuilder(Described);

impl DescribedBuilder {
    pub fn lowering(mut self, f: PlanFragment) -> Self {
        self.0.lowering = f;
        self
    }

    pub fn supports(mut self, s: Supports) -> Self {
        self.0.supports = s;
        self
    }

    pub fn output(mut self, o: OutputKind) -> Self {
        self.0.output = o;
        self
    }

    pub fn build(self) -> Described {
        self.0
    }
}
