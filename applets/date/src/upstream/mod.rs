// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
//
// `date` gets almost everything it needs from the core (`gnu::parse_gnu_date`,
// `gnu::format_gnu_time`, `Tz`), so what is reused is upstream's output-format table and
// its two format-selection enums. `format_modifiers.rs` and `locale.rs` are not copied:
// the first is uutils' own `strftime` port, which the core already has (and better:
// `gnu::strftime` is the gnulib `nstrftime` port every other applet uses), and the second
// asks the locale for its default format, which gvnix pins to C.UTF-8. See `UPSTREAM.md`.
mod format;

pub use format::{
    DEFAULT_FORMAT, Iso8601Format, RFC_EMAIL_FORMAT, Rfc3339Format, iso_8601_format,
    rfc_3339_format,
};
