// upstream: tests/by-util/test_link.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), with the upstream function names.
//! Only the `uutests` imports change to `gvnix_test`; the two tests whose expected wording
//! is clap's ("2 values required") rather than GNU's are adapted line by line with a
//! `// gvnix:` comment — GNU prints `missing operand after …` / `extra operand …` there
//! (measured, spec card §7). Every upstream test is in scope: the card excludes nothing.
//! Run with `cargo xtask uutils-tests link`.

#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_link_existing_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_link_existing_file";
    let link = "test_link_existing_file_link";

    at.touch(file);
    at.write(file, "foobar");
    assert!(at.file_exists(file));

    ucmd.args(&[file, link]).succeeds().no_stderr();
    assert!(at.file_exists(file));
    assert!(at.file_exists(link));
    assert_eq!(at.read(file), at.read(link));
    // the two names are one file (spec card §7 pitfall 6), not a copy: same device and
    // inode, and the link count says so
    use std::os::unix::fs::MetadataExt;
    let fm = at.metadata(file);
    let lm = at.metadata(link);
    assert_eq!((fm.dev(), fm.ino()), (lm.dev(), lm.ino()));
    assert_eq!(fm.nlink(), 2);
}

#[test]
fn test_link_no_circular() {
    let (at, mut ucmd) = at_and_ucmd!();
    let link = "test_link_no_circular";

    // GNU's message quotes both names (`cannot create link 'x' to 'x'`, the new name
    // first — measured); upstream's expected text matches GNU here word for word.
    ucmd.args(&[link, link])
        .fails()
        .stderr_is("link: cannot create link 'test_link_no_circular' to 'test_link_no_circular': No such file or directory\n");
    assert!(!at.file_exists(link));
}

#[test]
fn test_link_nonexistent_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_link_nonexistent_file";
    let link = "test_link_nonexistent_file_link";

    ucmd.args(&[file, link])
        .fails()
        .stderr_only("link: cannot create link 'test_link_nonexistent_file_link' to 'test_link_nonexistent_file': No such file or directory\n");
    assert!(!at.file_exists(file));
    assert!(!at.file_exists(link));
}

#[test]
fn test_link_one_argument() {
    let (_, mut ucmd) = at_and_ucmd!();
    let file = "test_link_argument";
    // gvnix: upstream expects clap's `2 values required`; the pinned GNU prints its own
    // operand-count message with the "Try" line and exit 1 (measured, spec card §7
    // pitfall 1), which is what the ported expectation says.
    ucmd.args(&[file])
        .fails_with_code(1)
        .stderr_contains("missing operand after")
        .stderr_contains("Try 'link --help' for more information.");
}

#[test]
fn test_link_three_arguments() {
    let (_, mut ucmd) = at_and_ucmd!();
    let arguments = [
        "test_link_argument1",
        "test_link_argument2",
        "test_link_argument3",
    ];
    // gvnix: as above — GNU names the third operand: `extra operand 'test_link_argument3'`
    ucmd.args(&arguments[..])
        .fails_with_code(1)
        .stderr_contains("extra operand")
        .stderr_contains("Try 'link --help' for more information.");
}

#[test]
fn test_link_no_arguments() {
    // GNU: `missing operand` + the Try line, exit 1 (spec card §7 pitfall 1)
    new_ucmd!().fails_with_code(1);
}

#[test]
fn test_link_dest_exists() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_link_dest_exists_src";
    let dest = "test_link_dest_exists_dst";

    at.touch(file);
    at.touch(dest);

    // GNU's text: `File exists` — "exists" is contained, as upstream expects (spec card
    // §7 pitfall 4: the existing name is never replaced)
    ucmd.args(&[file, dest]).fails().stderr_contains("exists");
}
