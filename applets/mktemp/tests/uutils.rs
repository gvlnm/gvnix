// upstream: tests/by-util/test_mktemp.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name; none is excluded (see UPSTREAM.md, "Excluded upstream
//! tests").
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`, no `tempfile`
//! dev-dependency, 04 §1) and the places where upstream's expectation is not the pinned
//! GNU's. Each such place carries `// gvnix:` with the measured reference behaviour
//! (`cargo xtask gnu-run mktemp -- …`, or the container command quoted in the comment),
//! and the list of those differences is in UPSTREAM.md, "Upstream bugs found".
//!
//! Run with `cargo xtask uutils-tests mktemp` (it sets `GVNIX_TEST_BIN` to a binary that
//! links every applet in the tree, which is what `TestScenario` runs as `mktemp`).

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;
#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::util_name;

static TEST_TEMPLATE1: &str = "tempXXXXXX";
static TEST_TEMPLATE2: &str = "temp";
static TEST_TEMPLATE3: &str = "tempX";
static TEST_TEMPLATE4: &str = "tempXX";
static TEST_TEMPLATE5: &str = "tempXXX";
static TEST_TEMPLATE6: &str = "tempXXXlate";
static TEST_TEMPLATE7: &str = "XXXtemplate";
#[cfg(unix)]
static TEST_TEMPLATE8: &str = "tempXXXl/ate";
#[cfg(windows)]
static TEST_TEMPLATE8: &str = "tempXXXl\\ate";
static TEST_TEMPLATE9: &str = "XXX_XX";

#[cfg(not(windows))]
const TMPDIR: &str = "TMPDIR";
#[cfg(windows)]
const TMPDIR: &str = "TMP";

/// An assertion that uses [`matches_template`] and adds a helpful error message.
macro_rules! assert_matches_template {
    ($template:expr, $s:expr) => {{
        assert!(
            matches_template($template, $s),
            "\"{}\" != \"{}\"",
            $template,
            $s
        );
    }};
}

/// upstream: the same helper (`test_mktemp.rs`).
fn matches_template(template: &str, s: &str) -> bool {
    if template.len() != s.len() {
        return false;
    }
    for (a, b) in template.chars().zip(s.chars()) {
        if !(a == 'X' || a == b) {
            return false;
        }
    }
    true
}

/// gvnix: upstream's `tempfile::tempdir()`; a dev-dependency outside 04 §1 is not allowed,
/// so the extra directory is a subdirectory of the test scenario's own temporary one.
fn subdir(scene: &TestScenario, name: &str) -> std::path::PathBuf {
    let d = std::path::PathBuf::from(scene.fixtures.as_string()).join(name);
    std::fs::create_dir_all(&d).expect("subdir");
    d
}

#[test]
fn test_mktemp_mktemp() {
    let scene = TestScenario::new(util_name!());

    let pathname = scene.fixtures.as_string();

    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg(TEST_TEMPLATE1)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg(TEST_TEMPLATE2)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg(TEST_TEMPLATE3)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg(TEST_TEMPLATE4)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg(TEST_TEMPLATE5)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg(TEST_TEMPLATE6)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg(TEST_TEMPLATE7)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg(TEST_TEMPLATE8)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg(TEST_TEMPLATE9)
        .fails();
}

#[test]
fn test_mktemp_mktemp_t() {
    let scene = TestScenario::new(util_name!());

    let pathname = scene.fixtures.as_string();

    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-t")
        .arg(TEST_TEMPLATE1)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-t")
        .arg(TEST_TEMPLATE2)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-t")
        .arg(TEST_TEMPLATE3)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-t")
        .arg(TEST_TEMPLATE4)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-t")
        .arg(TEST_TEMPLATE5)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-t")
        .arg(TEST_TEMPLATE6)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-t")
        .arg(TEST_TEMPLATE7)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-t")
        .arg(TEST_TEMPLATE8)
        .fails()
        .no_stdout()
        // gvnix: the reference reports the *suffix* here, because `src/mktemp.c:250-255`
        // checks it before the template (`mktemp: invalid suffix ‘/ate’, contains directory
        // separator`); measured with `cargo xtask gnu-run mktemp -- -t tempXXXl/ate`.
        .stderr_contains("invalid suffix")
        .stderr_contains("contains directory separator");
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-t")
        .arg(TEST_TEMPLATE9)
        .fails();
}

#[test]
fn test_mktemp_make_temp_dir() {
    let scene = TestScenario::new(util_name!());

    let pathname = scene.fixtures.as_string();

    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-d")
        .arg(TEST_TEMPLATE1)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-d")
        .arg(TEST_TEMPLATE2)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-d")
        .arg(TEST_TEMPLATE3)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-d")
        .arg(TEST_TEMPLATE4)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-d")
        .arg(TEST_TEMPLATE5)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-d")
        .arg(TEST_TEMPLATE6)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-d")
        .arg(TEST_TEMPLATE7)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-d")
        .arg(TEST_TEMPLATE8)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-d")
        .arg(TEST_TEMPLATE9)
        .fails();
}

#[test]
fn test_mktemp_dry_run() {
    let scene = TestScenario::new(util_name!());

    let pathname = scene.fixtures.as_string();

    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-u")
        .arg(TEST_TEMPLATE1)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-u")
        .arg(TEST_TEMPLATE2)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-u")
        .arg(TEST_TEMPLATE3)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-u")
        .arg(TEST_TEMPLATE4)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-u")
        .arg(TEST_TEMPLATE5)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-u")
        .arg(TEST_TEMPLATE6)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-u")
        .arg(TEST_TEMPLATE7)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-u")
        .arg(TEST_TEMPLATE8)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-u")
        .arg(TEST_TEMPLATE9)
        .fails();
}

#[test]
fn test_mktemp_quiet() {
    let scene = TestScenario::new(util_name!());

    scene
        .ucmd()
        .arg("-p")
        .arg("/definitely/not/exist/I/promise")
        .arg("-q")
        .fails()
        .no_output();
    scene
        .ucmd()
        .arg("-d")
        .arg("-p")
        .arg("/definitely/not/exist/I/promise")
        .arg("-q")
        .fails()
        .no_output();
}

#[test]
fn test_mktemp_suffix() {
    let scene = TestScenario::new(util_name!());

    let pathname = scene.fixtures.as_string();

    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("--suffix")
        .arg("suf")
        .arg(TEST_TEMPLATE1)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("--suffix")
        .arg("suf")
        .arg(TEST_TEMPLATE2)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("--suffix")
        .arg("suf")
        .arg(TEST_TEMPLATE3)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("--suffix")
        .arg("suf")
        .arg(TEST_TEMPLATE4)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("--suffix")
        .arg("suf")
        .arg(TEST_TEMPLATE5)
        .succeeds();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("--suffix")
        .arg("suf")
        .arg(TEST_TEMPLATE6)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("--suffix")
        .arg("suf")
        .arg(TEST_TEMPLATE7)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("--suffix")
        .arg("suf")
        .arg(TEST_TEMPLATE8)
        .fails();
    scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("--suffix")
        .arg("suf")
        .arg(TEST_TEMPLATE9)
        .fails();
}

#[test]
fn test_mktemp_tmpdir() {
    let scene = TestScenario::new(util_name!());
    let dir = subdir(&scene, "t");
    let path = dir.join(scene.fixtures.as_string());
    let pathname = path.as_os_str();

    scene
        .ucmd()
        .arg("-p")
        .arg(pathname)
        .arg(TEST_TEMPLATE1)
        .succeeds();
    scene
        .ucmd()
        .arg("-p")
        .arg(pathname)
        .arg(TEST_TEMPLATE2)
        .fails();
    scene
        .ucmd()
        .arg("-p")
        .arg(pathname)
        .arg(TEST_TEMPLATE3)
        .fails();
    scene
        .ucmd()
        .arg("-p")
        .arg(pathname)
        .arg(TEST_TEMPLATE4)
        .fails();
    scene
        .ucmd()
        .arg("-p")
        .arg(pathname)
        .arg(TEST_TEMPLATE5)
        .succeeds();
    scene
        .ucmd()
        .arg("-p")
        .arg(pathname)
        .arg(TEST_TEMPLATE6)
        .succeeds();
    scene
        .ucmd()
        .arg("-p")
        .arg(pathname)
        .arg(TEST_TEMPLATE7)
        .succeeds();
    scene
        .ucmd()
        .arg("-p")
        .arg(pathname)
        .arg(TEST_TEMPLATE8)
        .fails();
    scene
        .ucmd()
        .arg("-p")
        .arg(pathname)
        .arg(TEST_TEMPLATE9)
        .fails();
}

#[test]
fn test_mktemp_empty_tmpdir() {
    let scene = TestScenario::new(util_name!());
    let pathname = scene.fixtures.as_string();

    let result = scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .args(&["-p", ""])
        .succeeds();
    assert!(result.stdout_str().trim().starts_with(&pathname));

    let result = scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("--tmpdir=")
        .succeeds();
    assert!(result.stdout_str().trim().starts_with(&pathname));
}

#[test]
fn test_mktemp_tmpdir_one_arg() {
    let scene = TestScenario::new(util_name!());

    let result = scene
        .ucmd()
        .arg("--tmpdir")
        .arg("apt-key-gpghome.XXXXXXXXXX")
        .succeeds();
    result.no_stderr().stdout_contains("apt-key-gpghome.");
    assert!(std::path::PathBuf::from(result.stdout_str().trim()).is_file());
}

#[test]
fn test_mktemp_directory_tmpdir() {
    let scene = TestScenario::new(util_name!());

    let result = scene
        .ucmd()
        .arg("--directory")
        .arg("--tmpdir")
        .arg("apt-key-gpghome.XXXXXXXXXX")
        .succeeds();
    result.no_stderr().stdout_contains("apt-key-gpghome.");
    assert!(std::path::PathBuf::from(result.stdout_str().trim()).is_dir());
}

/// Test for combining `--tmpdir` and a template with a subdirectory.
#[test]
fn test_tmpdir_template_has_subdirectory() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("a");
    #[cfg(not(windows))]
    let (template, joined) = ("a/bXXXX", "./a/bXXXX");
    #[cfg(windows)]
    let (template, joined) = (r"a\bXXXX", r".\a\bXXXX");
    let result = ucmd.args(&["--tmpdir=.", template]).succeeds();
    let filename = result.no_stderr().stdout_str().trim_end();
    assert_matches_template!(joined, filename);
    assert!(at.file_exists(filename));
}

/// Test that an absolute path is disallowed when --tmpdir is provided.
#[test]
fn test_tmpdir_absolute_path() {
    #[cfg(windows)]
    let path = r"C:\XXX";
    #[cfg(not(windows))]
    let path = "/XXX";
    // gvnix: the reference quotes with `quote()` — ‘…’ in a UTF- locale, not uucore's
    // `'…'` (`src/mktemp.c:287-290`); recorded as `mktemp-err-absolute-with-tmpdir-long`.
    new_ucmd!()
        .args(&["--tmpdir=a", path])
        .fails()
        .stderr_only(format!(
            "mktemp: invalid template, ‘{path}’; with --tmpdir, it may not be absolute\n"
        ));
}

/// Test that the file is created in the directory given by the template.
#[test]
fn test_respect_template() {
    let (at, mut ucmd) = at_and_ucmd!();
    let template = "XXX";
    let result = ucmd.arg(template).succeeds();
    let filename = result.no_stderr().stdout_str().trim_end();
    assert_matches_template!(template, filename);
    assert!(at.file_exists(filename));
}

/// Test that the file is created in the directory given by the template.
#[test]
fn test_respect_template_directory() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("d");
    #[cfg(not(windows))]
    let template = "d/XXX";
    #[cfg(windows)]
    let template = r"d\XXX";
    let result = ucmd.arg(template).succeeds();
    let filename = result.no_stderr().stdout_str().trim_end();
    assert_matches_template!(template, filename);
    assert!(at.file_exists(filename));
}

#[cfg(unix)]
#[test]
fn test_directory_permissions() {
    let (at, mut ucmd) = at_and_ucmd!();
    let result = ucmd.args(&["-d", "XXX"]).succeeds();
    let dirname = result.no_stderr().stdout_str().trim_end();
    assert_matches_template!("XXX", dirname);
    let metadata = at.metadata(dirname);
    assert!(metadata.is_dir());
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(metadata.permissions().mode(), 0o40700);
}

/// Test that a template with a path separator is invalid.
#[test]
fn test_template_path_separator() {
    // gvnix: GNU's quoting (‘…'), and the message is the template one because the
    // suffix here is empty — `mktemp.c:262-276`. Measured:
    // `cargo xtask gnu-run mktemp -- -t a/bXXX`.
    #[cfg(not(windows))]
    new_ucmd!()
        .args(&["-t", "a/bXXX"])
        .fails()
        .stderr_only("mktemp: invalid template, ‘a/bXXX’, contains directory separator\n");
    #[cfg(windows)]
    new_ucmd!()
        .args(&["-t", r"a\bXXX"])
        .fails()
        .stderr_only("mktemp: invalid template, ‘a\\bXXX’, contains directory separator\n");
}

/// Test that a prefix with a point is valid.
#[test]
fn test_prefix_template_separator() {
    new_ucmd!().args(&["-p", ".", "-t", "a.XXXX"]).succeeds();
}

#[test]
fn test_prefix_template_with_path_separator() {
    // gvnix: GNU's quoting, as above (measured: `-t a/XXX`).
    #[cfg(not(windows))]
    new_ucmd!()
        .args(&["-t", "a/XXX"])
        .fails()
        .stderr_only("mktemp: invalid template, ‘a/XXX’, contains directory separator\n");
    #[cfg(windows)]
    new_ucmd!()
        .args(&["-t", r"a\XXX"])
        .fails()
        .stderr_only("mktemp: invalid template, ‘a\\XXX’, contains directory separator\n");
}

/// Test that a suffix with a path separator is invalid.
#[test]
fn test_suffix_path_separator() {
    // gvnix: the reference quotes the suffix with `quote()` (`mktemp.c:252-254`).
    #[cfg(not(windows))]
    new_ucmd!()
        .arg("aXXX/b")
        .fails()
        .stderr_only("mktemp: invalid suffix ‘/b’, contains directory separator\n");
    #[cfg(windows)]
    new_ucmd!()
        .arg(r"aXXX\b")
        .fails()
        .stderr_only("mktemp: invalid suffix ‘\\b’, contains directory separator\n");
    #[cfg(not(windows))]
    new_ucmd!()
        .arg("XXX/..")
        .fails()
        .stderr_only("mktemp: invalid suffix ‘/..’, contains directory separator\n");
    #[cfg(windows)]
    new_ucmd!()
        .arg(r"XXX\..")
        .fails()
        .stderr_only("mktemp: invalid suffix ‘\\..’, contains directory separator\n");
}

#[test]
fn test_too_few_xs_suffix() {
    // gvnix: the reference names the TEMPLATE *after* appending the suffix, because that is
    // the string it checks (`mktemp.c:231-236` builds it, `:258` quotes it):
    // `mktemp: too few X's in template ‘aXXX’`. Measured:
    // `cargo xtask gnu-run mktemp -- --suffix=X aXX`; recorded as `mktemp-err-suffix-count`.
    new_ucmd!()
        .args(&["--suffix=X", "aXX"])
        .fails()
        .stderr_only("mktemp: too few X's in template ‘aXXX’\n");
}

#[test]
fn test_too_few_xs_suffix_directory() {
    // gvnix: same reference message as `test_too_few_xs_suffix`.
    new_ucmd!()
        .args(&["-d", "--suffix=X", "aXX"])
        .fails()
        .stderr_only("mktemp: too few X's in template ‘aXXX’\n");
}

#[test]
fn test_too_few_xs_quiet() {
    // `-q` suppresses only the file-creation diagnostics (`mktemp.c:308`, `:319`).
    new_ucmd!()
        .args(&["-q", "aXX"])
        .fails()
        .stderr_only("mktemp: too few X's in template ‘aXX’\n");
}

#[test]
fn test_too_many_arguments() {
    new_ucmd!()
        .args(&["-q", "a", "b"])
        .fails_with_code(1)
        .usage_error("too many templates");
}

#[test]
fn test_two_contiguous_wildcard_blocks() {
    let (at, mut ucmd) = at_and_ucmd!();
    let template = "XXX_XXX";
    let result = ucmd.arg(template).succeeds();
    let filename = result.no_stderr().stdout_str().trim_end();
    assert_eq!(&filename[..4], "XXX_");
    assert_matches_template!(template, filename);
    assert!(at.file_exists(filename));
}

#[test]
fn test_three_contiguous_wildcard_blocks() {
    let (at, mut ucmd) = at_and_ucmd!();
    let template = "XXX_XXX_XXX";
    let result = ucmd.arg(template).succeeds();
    let filename = result.no_stderr().stdout_str().trim_end();
    assert_eq!(&filename[..8], "XXX_XXX_");
    assert_matches_template!(template, filename);
    assert!(at.file_exists(filename));
}

/// Test that template must end in X even if `--suffix` is the empty string.
#[test]
fn test_suffix_must_end_in_x() {
    // gvnix: GNU's quoting (‘…'), `mktemp.c:224-230`.
    new_ucmd!()
        .args(&["--suffix=", "aXXXb"])
        .fails()
        .stderr_is("mktemp: with --suffix, template ‘aXXXb’ must end in X\n");
}

#[test]
fn test_suffix_empty_template() {
    // gvnix: GNU quotes the empty TEMPLATE as ‘’ (`mktemp.c:224-230`).
    new_ucmd!()
        .args(&["--suffix=aXXXb", ""])
        .fails()
        .stderr_is("mktemp: with --suffix, template ‘’ must end in X\n");

    new_ucmd!()
        .args(&["-d", "--suffix=aXXXb", ""])
        .fails()
        .stderr_is("mktemp: with --suffix, template ‘’ must end in X\n");
}

#[test]
fn test_mktemp_with_posixly_correct() {
    let scene = TestScenario::new(util_name!());

    scene
        .ucmd()
        .env("POSIXLY_CORRECT", "1")
        .args(&["aXXXX", "--suffix=b"])
        .fails()
        .usage_error("too many templates");

    scene
        .ucmd()
        .env("POSIXLY_CORRECT", "1")
        .args(&["--suffix=b", "aXXXX"])
        .succeeds();
}

/// Test that files are created relative to `TMPDIR` environment variable.
#[test]
fn test_tmpdir_env_var() {
    // `TMPDIR=. mktemp`
    let (at, mut ucmd) = at_and_ucmd!();
    let result = ucmd.env(TMPDIR, ".").succeeds();
    let filename = result.no_stderr().stdout_str().trim_end();
    #[cfg(not(windows))]
    {
        let template = format!(".{}tmp.XXXXXXXXXX", std::path::MAIN_SEPARATOR);
        assert_matches_template!(&template, filename);
    }
    #[cfg(windows)]
    assert_suffix_matches_template!("tmp.XXXXXXXXXX", filename);
    assert!(at.file_exists(filename));

    // `TMPDIR=. mktemp --tmpdir`
    let (at, mut ucmd) = at_and_ucmd!();
    let result = ucmd.env(TMPDIR, ".").arg("--tmpdir").succeeds();
    let filename = result.no_stderr().stdout_str().trim_end();
    #[cfg(not(windows))]
    {
        let template = format!(".{}tmp.XXXXXXXXXX", std::path::MAIN_SEPARATOR);
        assert_matches_template!(&template, filename);
    }
    #[cfg(windows)]
    assert_suffix_matches_template!("tmp.XXXXXXXXXX", filename);
    assert!(at.file_exists(filename));

    // `TMPDIR=. mktemp --tmpdir XXX`
    let (at, mut ucmd) = at_and_ucmd!();
    let result = ucmd.env(TMPDIR, ".").args(&["--tmpdir", "XXX"]).succeeds();
    let filename = result.no_stderr().stdout_str().trim_end();
    #[cfg(not(windows))]
    {
        let template = format!(".{}XXX", std::path::MAIN_SEPARATOR);
        assert_matches_template!(&template, filename);
    }
    #[cfg(windows)]
    assert_suffix_matches_template!("XXX", filename);
    assert!(at.file_exists(filename));

    // `TMPDIR=. mktemp XXX` - in this case `TMPDIR` is ignored.
    let (at, mut ucmd) = at_and_ucmd!();
    let result = ucmd.env(TMPDIR, ".").arg("XXX").succeeds();
    let filename = result.no_stderr().stdout_str().trim_end();
    let template = "XXX";
    assert_matches_template!(template, filename);
    assert!(at.file_exists(filename));
}

#[cfg(windows)]
/// Like [`assert_matches_template`] but for the suffix of a string.
macro_rules! assert_suffix_matches_template {
    ($template:expr, $s:expr) => {{
        let n = ($s).len();
        let m = ($template).len();
        let suffix = &$s[n - m..n];
        assert!(
            matches_template($template, suffix),
            "\"{}\" does not end with \"{suffix}\"",
            $template,
        );
    }};
}

#[test]
fn test_nonexistent_tmpdir_env_var() {
    // gvnix: the reference's message, with `quote()` (‘…') — `mktemp.c:309-310`/`:320-321`.
    #[cfg(not(windows))]
    new_ucmd!().env(TMPDIR, "no/such/dir").fails().stderr_only("mktemp: failed to create file via template ‘no/such/dir/tmp.XXXXXXXXXX’: No such file or directory\n");
    #[cfg(windows)]
    {
        let result = new_ucmd!().env(TMPDIR, r"no\such\dir").fails();
        result.no_stdout();
        let stderr = result.stderr_str();
        assert!(
            stderr.starts_with("mktemp: failed to create file via template"),
            "{stderr}"
        );
        assert!(
            stderr.ends_with("no\\such\\dir\\tmp.XXXXXXXXXX’: No such file or directory\n"),
            "{stderr}"
        );
    }

    #[cfg(not(windows))]
    new_ucmd!().env(TMPDIR, "no/such/dir").arg("-d").fails().stderr_only("mktemp: failed to create directory via template ‘no/such/dir/tmp.XXXXXXXXXX’: No such file or directory\n");
    #[cfg(windows)]
    {
        let result = new_ucmd!().env(TMPDIR, r"no\such\dir").arg("-d").fails();
        result.no_stdout();
        let stderr = result.stderr_str();
        assert!(
            stderr.starts_with("mktemp: failed to create directory via template"),
            "{stderr}",
        );
        assert!(
            stderr.ends_with("no\\such\\dir\\tmp.XXXXXXXXXX’: No such file or directory\n"),
            "{stderr}",
        );
    }
}

#[test]
fn test_empty_tmpdir_env_var() {
    #[cfg(not(any(windows, target_os = "android")))]
    {
        // gvnix: an empty `TMPDIR` is the point of the test, so these two runs answer the
        // host's `/tmp` fallback and the scenario directory of api-0.51 does not hold what
        // they create (docs/CHANGELOG.md, api-0.51: "Tests that set TMPDIR=\"\" to reach
        // the /tmp fallback must remove what they create"). Each run takes back the name it
        // printed; without this a gate run leaves two `tmp.XXXXXXXXXX` entries in /tmp
        // (review round 2, Finding 3).
        let result = new_ucmd!().env(TMPDIR, "").succeeds();
        let name = result.stdout_str().trim_end().to_owned();
        assert!(name.starts_with("/tmp"), "{name}");
        std::fs::remove_file(&name).expect("remove the file the run left in /tmp");
        assert!(!std::path::Path::new(&name).exists(), "{name}");
    }

    #[cfg(any(windows, target_os = "android"))]
    {
        let result = new_ucmd!().env(TMPDIR, "").fails();
        result.no_stdout();
        let stderr = result.stderr_str();
        assert!(
            stderr.starts_with("mktemp: failed to create file via template"),
            "{stderr}"
        );
        #[cfg(windows)]
        assert!(
            stderr.ends_with("/tmp\\tmp.XXXXXXXXXX’: No such file or directory\n"),
            "{stderr}"
        );
        #[cfg(target_os = "android")]
        assert!(
            stderr.ends_with("/tmp/tmp.XXXXXXXXXX’: No such file or directory\n"),
            "{stderr}",
        );
    }

    #[cfg(not(any(windows, target_os = "android")))]
    {
        // gvnix: as above — the directory it made in /tmp is removed by this test.
        let result = new_ucmd!().env(TMPDIR, "").arg("-d").succeeds();
        let name = result.stdout_str().trim_end().to_owned();
        assert!(name.starts_with("/tmp"), "{name}");
        std::fs::remove_dir(&name).expect("remove the directory the run left in /tmp");
        assert!(!std::path::Path::new(&name).exists(), "{name}");
    }

    #[cfg(any(windows, target_os = "android"))]
    {
        let result = new_ucmd!().env(TMPDIR, "").arg("-d").fails();
        result.no_stdout();
        let stderr = result.stderr_str();
        assert!(
            stderr.starts_with("mktemp: failed to create directory via template"),
            "{stderr}"
        );
        #[cfg(windows)]
        assert!(
            stderr.ends_with("/tmp\\tmp.XXXXXXXXXX’: No such file or directory\n"),
            "{stderr}",
        );
        #[cfg(target_os = "android")]
        assert!(
            stderr.ends_with("/tmp/tmp.XXXXXXXXXX’: No such file or directory\n"),
            "{stderr}",
        );
    }
}

#[test]
fn test_nonexistent_dir_prefix() {
    // gvnix: the reference's quoting, as above.
    #[cfg(not(windows))]
    new_ucmd!().arg("d/XXX").fails().stderr_only(
        "mktemp: failed to create file via template ‘d/XXX’: No such file or directory\n",
    );
    #[cfg(windows)]
    {
        let result = new_ucmd!().arg(r"d\XXX").fails();
        result.no_stdout();
        let stderr = result.stderr_str();
        assert!(
            stderr.starts_with("mktemp: failed to create file via template"),
            "{stderr}",
        );
        assert!(
            stderr.ends_with("d\\XXX’: No such file or directory\n"),
            "{stderr}",
        );
    }

    #[cfg(not(windows))]
    new_ucmd!().arg("-d").arg("d/XXX").fails().stderr_only(
        "mktemp: failed to create directory via template ‘d/XXX’: No such file or directory\n",
    );
    #[cfg(windows)]
    {
        let result = new_ucmd!().arg("-d").arg(r"d\XXX").fails();
        result.no_stdout();
        let stderr = result.stderr_str();
        assert!(
            stderr.starts_with("mktemp: failed to create directory via template"),
            "{stderr}",
        );
        assert!(
            stderr.ends_with("d\\XXX’: No such file or directory\n"),
            "{stderr}",
        );
    }
}

#[test]
fn test_default_missing_value() {
    new_ucmd!().arg("-d").arg("--tmpdir").succeeds();
}

#[test]
fn test_default_issue_4821_t_tmpdir() {
    let scene = TestScenario::new(util_name!());
    let pathname = scene.fixtures.as_string();
    let result = scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-t")
        .arg("foo.XXXX")
        .succeeds();
    let stdout = result.stdout_str();
    println!("stdout = {stdout}");
    assert!(stdout.contains(&pathname));
}

#[test]
fn test_default_issue_4821_t_tmpdir_p() {
    let scene = TestScenario::new(util_name!());
    let pathname = scene.fixtures.as_string();
    let result = scene
        .ucmd()
        .arg("-t")
        .arg("-p")
        .arg(&pathname)
        .arg("foo.XXXX")
        .succeeds();
    let stdout = result.stdout_str();
    println!("stdout = {stdout}");
    assert!(stdout.contains(&pathname));
}

#[test]
fn test_t_ensure_tmpdir_has_higher_priority_than_p() {
    let scene = TestScenario::new(util_name!());
    let pathname = scene.fixtures.as_string();
    let result = scene
        .ucmd()
        .env(TMPDIR, &pathname)
        .arg("-t")
        .arg("-p")
        .arg("should_not_attempt_to_write_in_this_nonexisting_dir")
        .arg("foo.XXXX")
        .succeeds();
    let stdout = result.stdout_str();
    println!("stdout = {stdout}");
    assert!(stdout.contains(&pathname));
}

#[test]
fn test_missing_xs_tmpdir_template() {
    let scene = TestScenario::new(util_name!());
    scene
        .ucmd()
        .arg("--tmpdir")
        .arg(TEST_TEMPLATE3)
        .fails()
        .no_stdout()
        .stderr_contains("too few X's in template");
    scene
        .ucmd()
        .arg("--tmpdir=foobar")
        .fails()
        .no_stdout()
        .stderr_contains("failed to create file via template");
}

#[test]
fn test_both_tmpdir_flags_present() {
    let scene = TestScenario::new(util_name!());

    #[cfg(not(windows))]
    let template = format!(".{}foobarXXXX", std::path::MAIN_SEPARATOR);

    let (at, mut ucmd) = at_and_ucmd!();
    let result = ucmd
        .env(TMPDIR, ".")
        .arg("-p")
        .arg("nonsense")
        .arg("--tmpdir")
        .arg("foobarXXXX")
        .succeeds();
    let filename = result.no_stderr().stdout_str().trim_end();

    #[cfg(not(windows))]
    assert_matches_template!(&template, filename);
    #[cfg(windows)]
    assert_suffix_matches_template!("foobarXXXX", filename);

    assert!(at.file_exists(filename));

    scene
        .ucmd()
        .arg("-p")
        .arg(".")
        .arg("--tmpdir=does_not_exist")
        .fails()
        .no_stdout()
        .stderr_contains("failed to create file via template");

    let (at, mut ucmd) = at_and_ucmd!();
    let result = ucmd
        .arg("--tmpdir")
        .arg("foobarXXXX")
        .arg("-p")
        .arg(".")
        .succeeds();
    let filename = result.no_stderr().stdout_str().trim_end();

    #[cfg(not(windows))]
    assert_matches_template!(&template, filename);
    #[cfg(windows)]
    assert_suffix_matches_template!("foobarXXXX", filename);

    assert!(at.file_exists(filename));
}

#[test]
fn test_missing_short_tmpdir_flag() {
    // gvnix: the reference answers glibc's message, not clap's, because the core checks
    // the option table the way `getopt_long` does (04 §2). Measured:
    // `cargo xtask gnu-run mktemp -- -p` → `option requires an argument -- 'p'` plus the
    // Try line; recorded as `mktemp-err-usage-p-no-value`.
    let scene = TestScenario::new(util_name!());
    scene
        .ucmd()
        .arg("-p")
        .fails()
        .no_stdout()
        .stderr_contains("option requires an argument -- 'p'");
}

#[test]
#[cfg(unix)]
fn test_non_utf8_template() {
    use std::os::unix::ffi::OsStrExt;

    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    // gvnix: the reference *creates* the file. `mktemp.c` works on bytes throughout
    // (`count_consecutive_X_s`, `gen_tempname_len`), so a TEMPLATE that is not valid
    // UTF-8 is an ordinary name: measured with
    // `docker run … gvnix-gnu-ref sh -c 'mktemp $'"'"'a\377bXXX'"'"''` → `a\377b7Gf`
    // (the byte shown by `od -c` as `377`), exit 0. Upstream refuses it with
    // "template contains invalid UTF-8" — see UPSTREAM.md.
    let template = std::ffi::OsStr::from_bytes(b"test_\xFF\xFE_XXXXXX");
    let result = ts.ucmd().arg(template).succeeds();
    let name = result.no_stderr().stdout().to_vec();
    let name = name.trim_ascii_end();
    assert!(name.starts_with(b"test_\xFF\xFE_"));
    assert_eq!(name.len(), b"test_\xFF\xFE_XXXXXX".len());
    assert!(at.file_exists(std::ffi::OsStr::from_bytes(name)));
}

#[test]
#[cfg(unix)]
fn test_non_utf8_tmpdir_path() {
    use std::os::unix::ffi::OsStrExt;
    let (at, mut ucmd) = at_and_ucmd!();

    // Create a directory with non-UTF8 bytes
    let dir_name = std::ffi::OsStr::from_bytes(b"test_dir_\xFF\xFE");
    std::fs::create_dir(at.plus(dir_name)).expect("mkdir");

    // Test that mktemp can handle non-UTF8 directory paths with -p option
    ucmd.arg("-p").arg(at.plus(dir_name)).succeeds();
}

#[test]
#[cfg(unix)]
fn test_non_utf8_tmpdir_long_option() {
    use std::os::unix::ffi::OsStrExt;
    let (at, mut ucmd) = at_and_ucmd!();

    // Create a directory with non-UTF8 bytes
    let dir_name = std::ffi::OsStr::from_bytes(b"test_dir_\xFF\xFE");
    std::fs::create_dir(at.plus(dir_name)).expect("mkdir");

    // Test mktemp with non-UTF8 directory paths and the -p option
    ucmd.arg("-p")
        .arg(at.plus(dir_name))
        .arg("tmpXXXXXX")
        .succeeds();
}

#[test]
#[cfg(unix)]
fn test_invalid_utf8_suffix() {
    use std::os::unix::ffi::OsStrExt;
    let (at, mut ucmd) = at_and_ucmd!();

    // Create invalid UTF-8 bytes for suffix
    let invalid_utf8 = std::ffi::OsStr::from_bytes(b"\xC3|\xED\xBA\xAD");

    // Test that mktemp handles invalid UTF-8 in suffix: the bytes are name bytes, and the
    // file carries them (measured in the reference: `mktemp --suffix $'a\303|\355\272\255'
    // aXXX` → `a7Gfa\303|\355\272\255`).
    let result = ucmd
        .arg("-p")
        .arg(at.as_string())
        .arg("--suffix")
        .arg(invalid_utf8)
        .arg("tmpXXXXXX")
        .succeeds();
    let name = result.stdout().to_vec();
    assert!(name.ends_with(b"\xC3|\xED\xBA\xAD\n"));
    assert!(at.file_exists(std::ffi::OsStr::from_bytes(name.trim_ascii_end())));
}

#[test]
#[cfg(unix)]
fn test_non_utf8_tmpdir_directory_creation() {
    use std::os::unix::ffi::OsStrExt;
    let (at, mut ucmd) = at_and_ucmd!();

    // Create a directory with non-UTF8 bytes
    let dir_name = std::ffi::OsStr::from_bytes(b"test_dir_\xFF\xFE");
    std::fs::create_dir(at.plus(dir_name)).expect("mkdir");

    // Test directory creation (-d flag) with non-UTF8 directory paths
    ucmd.arg("-d").arg("-p").arg(at.plus(dir_name)).succeeds();
}

#[test]
#[cfg(unix)]
fn test_mktemp_hidden_file_single_dot() {
    let scene = TestScenario::new(util_name!());
    let dir = subdir(&scene, "hidden");
    let template_name = ".XXXXXX";
    let template = dir.join(template_name);

    let result = scene.ucmd().arg(&template).succeeds();

    let path = result.stdout_str().trim();
    let filename = std::path::Path::new(path)
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();

    assert!(
        filename.starts_with('.'),
        "expected hidden file, got {path}"
    );
    assert_eq!(
        filename.len(),
        template_name.len(),
        "expected filename of length {}, got {filename}",
        template_name.len()
    );
    let _ = template;
}

// When the name cannot be printed the caller never learns it, so the file must
// not be left behind for nothing to clean up.
#[test]
#[cfg(target_os = "linux")]
fn test_write_error_removes_the_temporary_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg("keep-none-XXXX")
        .set_stdout(std::fs::File::create("/dev/full").expect("/dev/full"))
        .fails()
        .stderr_is("mktemp: write error: No space left on device\n");

    let leftovers: Vec<_> = std::fs::read_dir(at.as_string())
        .expect("read_dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("keep-none-"))
        .collect();
    assert!(leftovers.is_empty(), "left behind: {leftovers:?}");
}

#[test]
#[cfg(target_os = "linux")]
fn test_write_error_removes_the_temporary_directory() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.args(&["-d", "keep-none-XXXX"])
        .set_stdout(std::fs::File::create("/dev/full").expect("/dev/full"))
        .fails()
        .stderr_is("mktemp: write error: No space left on device\n");

    let leftovers: Vec<_> = std::fs::read_dir(at.as_string())
        .expect("read_dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("keep-none-"))
        .collect();
    assert!(leftovers.is_empty(), "left behind: {leftovers:?}");
}
