//! Version texts (owner 2026-12-08, option A; 08 §2, 04 §2.6).
//!
//! `--version` (and `-V` where the reference tool has it) speaks in the reference's terms: its
//! first line keeps the shape of the reference tool's first line and ends with the reference
//! version gvnix is tested against, so a script that reads the version (`ls --version | head
//! -1 | awk '{print $NF}'`, `grep -q GNU`, `grep -q procps`) keeps working, while the text
//! never claims to *be* the reference program. gvnix's own versions (the applet's, gvnix's,
//! the applet API's) are the core option `--gvnix-version`, which every applet has.
//!
//! Applets never write these texts: they call [`version_text`] (or [`version_text_with`]),
//! and an applet on clap's default version flag gets it from the core without asking.

use crate::AppletMeta;

/// The reference tool an applet is tested against, read from `AppletMeta.gnu_ref`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reference<'a> {
    /// `GNU coreutils`, `procps-ng`, `curl`.
    pub package: &'a str,
    /// `9.4`, `4.0.4`.
    pub version: &'a str,
}

/// `gnu_ref` read as `PACKAGE VERSION`, up to its first ` (` or `;` (notes after them are
/// for people). `n/a in the reference image: PACKAGE VERSION …` (curl: compared by hand, so
/// `gnu-diff` skips it, 05 §G5) names a reference too. `None` for a gvnix-native applet
/// (`n/a (gvnix-native)`) and for anything without a version that starts with a digit; the
/// registry test in `gvnix-cli` keeps every applet parseable.
pub fn reference(gnu_ref: &str) -> Option<Reference<'_>> {
    let gnu_ref = gnu_ref
        .strip_prefix("n/a in the reference image: ")
        .unwrap_or(gnu_ref);
    let head = gnu_ref.split(';').next()?.split(" (").next()?.trim();
    if head.starts_with("n/a") {
        return None;
    }
    let (package, version) = head.rsplit_once(' ')?;
    let package = package.trim();
    (!package.is_empty() && version.starts_with(|c: char| c.is_ascii_digit()))
        .then_some(Reference { package, version })
}

/// The reference tool's first-line shape.
fn first_line(name: &str, r: &Reference<'_>) -> String {
    let (p, v) = (r.package, r.version);
    if p.starts_with("GNU ") {
        // `ls (GNU coreutils) 9.4`
        format!("{name} (gvnix, {p} compatible) {v}")
    } else if matches!(p, "procps-ng" | "util-linux" | "iputils") {
        // `pgrep from procps-ng 4.0.4`, `rev from util-linux 2.39.3`, `ping from iputils …`
        format!("{name} from gvnix ({p} compatible) {v}")
    } else {
        // `curl 8.5.0 (…)`, `hostname 3.23`, `plocate 1.1.19`
        format!("{name} {v} (gvnix, {p} compatible)")
    }
}

const LICENCE: &str = "Copyright (C) 2026 gvnix authors.\n\
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\n\
This is free software: you are free to change and redistribute it.\n\
There is NO WARRANTY, to the extent permitted by law.\n";

/// The text of `NAME --version` (stdout, exit 0).
pub fn version_text(meta: &AppletMeta) -> String {
    version_text_with(meta, "")
}

/// [`version_text`] with lines of the reference's own that scripts read, after the first two
/// (`curl`'s `Protocols:` and `Features:`). `extra` ends with a newline, or is empty.
pub fn version_text_with(meta: &AppletMeta, extra: &str) -> String {
    let name = meta.name;
    let mut t = match reference(meta.gnu_ref) {
        Some(r) => format!(
            "{}\nTested against {} {}; gvnix's own version: {name} --gvnix-version\n",
            first_line(name, &r),
            r.package,
            r.version
        ),
        None => format!("{name} (gvnix) {}\n", meta.version),
    };
    t.push_str(extra);
    t.push_str(LICENCE);
    match meta.upstream.split('@').next() {
        Some(u) if u.starts_with("uutils/") => {
            t.push_str(&format!("\nWritten for gvnix, from {u}.\n"))
        }
        _ => t.push_str("\nWritten for gvnix.\n"),
    }
    t
}

/// The line of `NAME --gvnix-version`: the applet's version, gvnix's, the applet API's, and
/// the reference it is tested against.
pub fn gvnix_version_line(meta: &AppletMeta) -> String {
    let against = match reference(meta.gnu_ref) {
        Some(r) => format!("tested against {} {}", r.package, r.version),
        None => "gvnix-native".to_string(),
    };
    format!(
        "{} {} (gvnix {}, applet API {}; {against})\n",
        meta.name,
        meta.version,
        env!("CARGO_PKG_VERSION"),
        crate::API_VERSION
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppletKind, InputKind};
    use gvnix_core::PlatformSet;

    fn meta(name: &'static str, gnu_ref: &'static str, upstream: &'static str) -> AppletMeta {
        AppletMeta {
            name,
            version: "0.1.2",
            gnu_ref,
            upstream,
            kind: AppletKind::Transform,
            input: InputKind::None,
            platforms: PlatformSet::LINUX,
            bounded_memory: true,
            inputs: &[],
            outputs: &[],
        }
    }

    #[test]
    fn a_reference_is_its_package_and_version() {
        let r = |s| reference(s).map(|r| (r.package, r.version));
        assert_eq!(r("GNU coreutils 9.4"), Some(("GNU coreutils", "9.4")));
        assert_eq!(
            r("GNU coreutils 9.4 (the GNU encodings); gvnix-native extras"),
            Some(("GNU coreutils", "9.4"))
        );
        assert_eq!(r("procps-ng 4.0.4 (`free`)"), Some(("procps-ng", "4.0.4")));
        assert_eq!(r("iputils 20240117"), Some(("iputils", "20240117")));
        assert_eq!(
            r(
                "n/a in the reference image: curl 8.5.0 (Ubuntu 24.04, the host's), compared by hand"
            ),
            Some(("curl", "8.5.0"))
        );
        assert_eq!(r("n/a (gvnix-native)"), None);
        assert_eq!(r("fresh"), None);
        assert_eq!(r("GNU coreutils"), None);
    }

    #[test]
    fn version_speaks_in_the_reference_terms() {
        let t = version_text(&meta("ls", "GNU coreutils 9.4", "uutils/coreutils@dc1e"));
        assert!(
            t.starts_with(
                "ls (gvnix, GNU coreutils compatible) 9.4\n\
                 Tested against GNU coreutils 9.4; gvnix's own version: ls --gvnix-version\n\
                 Copyright (C) 2026 gvnix authors.\n"
            ),
            "{t}"
        );
        assert!(t.ends_with("NO WARRANTY, to the extent permitted by law.\n\nWritten for gvnix, from uutils/coreutils.\n"));
        // the applet's own version is --gvnix-version's, not --version's
        assert!(!t.contains("0.1.2"), "{t}");
        // what scripts read: the last field of the first line, and the package name
        let first = t.lines().next().unwrap();
        assert_eq!(first.split(' ').next_back(), Some("9.4"));
        let p = version_text(&meta("pgrep", "procps-ng 4.0.4", "fresh"));
        assert!(
            p.starts_with("pgrep from gvnix (procps-ng compatible) 4.0.4\n"),
            "{p}"
        );
        assert!(p.ends_with("\nWritten for gvnix.\n"));
        let c = version_text_with(
            &meta("curl", "curl 8.5.0 (the host's)", "fresh"),
            "Features: SSL\n",
        );
        assert!(c.starts_with("curl 8.5.0 (gvnix, curl compatible)\nTested against curl 8.5.0; gvnix's own version: curl --gvnix-version\nFeatures: SSL\nCopyright"), "{c}");
        // never the reference program's own words
        for t in [&t, &p, &c] {
            assert!(!t.contains("(GNU coreutils)") && !t.contains("from procps-ng"));
        }
    }

    #[test]
    fn a_native_applet_shows_its_own_version() {
        let t = version_text(&meta("retry", "n/a (gvnix-native)", "fresh"));
        assert!(t.starts_with("retry (gvnix) 0.1.2\nCopyright"), "{t}");
        assert_eq!(
            gvnix_version_line(&meta("retry", "n/a (gvnix-native)", "fresh")),
            format!(
                "retry 0.1.2 (gvnix {}, applet API {}; gvnix-native)\n",
                env!("CARGO_PKG_VERSION"),
                crate::API_VERSION
            )
        );
    }

    #[test]
    fn gvnix_version_has_the_applets_own_version() {
        let l = gvnix_version_line(&meta("ls", "GNU coreutils 9.4", "fresh"));
        assert!(l.starts_with("ls 0.1.2 (gvnix "), "{l}");
        assert!(l.ends_with("; tested against GNU coreutils 9.4)\n"), "{l}");
    }
}
