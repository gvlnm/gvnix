//! The values of options that take one of a few words. clap does not know them: the applets
//! check them as GNU does. A test runs every one.

/// applet (`*`: any with this option), option, values
type Row = (&'static str, &'static str, &'static [&'static str]);

const WHEN: &[&str] = &["always", "auto", "never"];
const BACKUP: &[&str] = &["none", "simple", "existing", "numbered"];

const VALUES: &[Row] = &[
    (
        "ls",
        "--sort",
        &["none", "size", "time", "version", "extension", "width"],
    ),
    (
        "ls",
        "--time",
        &[
            "atime",
            "access",
            "use",
            "ctime",
            "status",
            "birth",
            "creation",
            "mtime",
            "modification",
        ],
    ),
    (
        "ls",
        "--time-style",
        &["full-iso", "long-iso", "iso", "locale"],
    ),
    (
        "ls",
        "--format",
        &[
            "across",
            "commas",
            "horizontal",
            "long",
            "single-column",
            "verbose",
            "vertical",
        ],
    ),
    (
        "ls",
        "--indicator-style",
        &["none", "slash", "file-type", "classify"],
    ),
    (
        "ls",
        "--quoting-style",
        &[
            "literal",
            "locale",
            "shell",
            "shell-always",
            "shell-escape",
            "shell-escape-always",
            "c",
            "escape",
        ],
    ),
    ("ls", "--classify", WHEN),
    ("ls", "--hyperlink", WHEN),
    ("*", "--color", WHEN),
    ("*", "--colour", WHEN),
    ("cp", "--reflink", &["auto", "always", "never"]),
    ("cp", "--sparse", &["auto", "always", "never"]),
    (
        "cp",
        "--preserve",
        &["mode", "ownership", "timestamps", "links", "xattr", "all"],
    ),
    (
        "cp",
        "--no-preserve",
        &["mode", "ownership", "timestamps", "links", "xattr", "all"],
    ),
    ("*", "--backup", BACKUP),
    // tar's takes none
    ("cp", "--update", &["all", "none", "older"]),
    ("mv", "--update", &["all", "none", "older"]),
    ("tar", "--format", &["gnu", "pax", "posix", "ustar"]),
    ("tar", "--sort", &["none", "name"]),
    (
        "zip",
        "--compression-method",
        &["store", "deflate", "bzip2"],
    ),
    (
        "du",
        "--time",
        &["atime", "access", "use", "ctime", "status"],
    ),
    ("du", "--time-style", &["full-iso", "long-iso", "iso"]),
    (
        "sort",
        "--sort",
        &[
            "general-numeric",
            "human-numeric",
            "month",
            "numeric",
            "random",
            "version",
        ],
    ),
    ("sort", "--check", &["quiet", "silent", "diagnose-first"]),
    ("uniq", "--all-repeated", &["none", "prepend", "separate"]),
    (
        "uniq",
        "--group",
        &["separate", "prepend", "append", "both"],
    ),
    ("tail", "--follow", &["name", "descriptor"]),
    ("wc", "--total", &["auto", "always", "only", "never"]),
    ("date", "--rfc-3339", &["date", "seconds", "ns"]),
    (
        "date",
        "--iso-8601",
        &["date", "hours", "minutes", "seconds", "ns"],
    ),
    (
        "touch",
        "--time",
        &["access", "atime", "use", "modify", "mtime"],
    ),
    (
        "grep",
        "--binary-files",
        &["binary", "text", "without-match"],
    ),
    ("grep", "--directories", &["read", "recurse", "skip"]),
    ("grep", "--devices", &["read", "skip"]),
    ("od", "--endian", &["big", "little"]),
    ("rm", "--interactive", &["never", "once", "always"]),
    (
        "tee",
        "--output-error",
        &["warn", "warn-nopipe", "exit", "exit-nopipe"],
    ),
];

pub fn of(applet: &str, option: &str) -> Option<&'static [&'static str]> {
    let row = VALUES
        .iter()
        .find(|r| r.1 == option && (r.0 == applet || r.0 == "*"))?;
    Some(row.2)
}

#[cfg(test)]
pub fn all() -> &'static [Row] {
    VALUES
}
