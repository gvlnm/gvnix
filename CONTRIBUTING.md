# Contributing to gvnix

Bug reports, ideas and patches are welcome.

## Report a bug

The most useful report is one command that behaves differently from the original. Please
[open an issue](https://github.com/gvlnm/gvnix/issues) with:

- the command and a small input that shows it;
- what gvnix did, and what the original (GNU, procps-ng, …) does;
- `gvnix NAME --gvnix-version`, and your system.

Look in [LIMITATIONS](docs/LIMITATIONS.md) first: it may be known.

**A security problem:** please don't open a public issue. Use
[Report a vulnerability](https://github.com/gvlnm/gvnix/security/advisories/new), which only the
maintainers can read.

## Build and test

You need Linux and [rustup](https://rustup.rs); it installs the Rust version named in
`rust-toolchain.toml` by itself.

```bash
git clone https://github.com/gvlnm/gvnix && cd gvnix
make build          # target/release/gvnix
make test           # every test that needs no container
make lint           # format, clippy, generated tables
```

Run the tests on an ordinary Linux system, as an ordinary user. In a bare container about a dozen
of them fail, because they look at the machine itself: kernel processes, `/run/udev`, devices,
an init process, `$USER`.

`cargo xtask help` lists the developer commands.

Many tests compare gvnix with the real GNU tools, which run in a container built from
`tests/gnu-ref/Dockerfile`. For those you also need Docker:

```bash
cargo xtask gnu-ref                       # build the container, once
cargo xtask gnu-run seq -- 1 3      # what GNU prints
cargo xtask gvnix-run seq -- 1 3    # what gvnix prints
```

## Change a command

1. Read its card, `docs/applets/NAME.md`: what is in scope, and which version it follows.
2. Add a test that fails. Most are a few lines of YAML in `applets/NAME/tests/golden/`: arguments,
   input files, and an expectation recorded from GNU with
   `cargo xtask golden NAME --record-from-gnu CASE`, not written by hand.
   [Testing](docs/06-testing.md) explains the format.
3. Fix it.
4. Raise the version in `applets/NAME/Cargo.toml` and add an entry to `applets/NAME/CHANGELOG.md`.
5. Run the quick gates, then all of them if you can:

```bash
cargo xtask gate NAME --quick     # build, lint, unit tests, comparison with GNU
cargo xtask gate NAME             # everything; stops at the first failure
```

Both need `cargo-llvm-cov` (`cargo install cargo-llvm-cov`). The full run also needs a nightly Rust
with `cargo-fuzz`, and `hyperfine`. If you don't have them, send the change anyway: we run every gate before merging.
[The gates](docs/05-gates.md) says what each one checks. The review, G12, shows as pending on
your machine.

Two rules have no exceptions:

- **A failing test is not made to pass by weakening it.** No deleted cases, no raised limits. If
  you think the test is wrong, say why in the pull request.
- **GNU's behaviour wins** for GNU's options, even where it looks odd.

## A new command

Please open an issue first, so that we agree on the scope. Then:

1. Write its card, `docs/applets/NAME.md`; `docs/applets/seq.md` is a good model.
2. `cargo xtask new-applet NAME` creates `applets/NAME/` with every file in its place.
3. Fill it in: `args.rs` (options), `schema.rs` (the fields of a row), `actions.rs` (what it
   does to the system, for policies), `plan.rs`, `run.rs` and `text.rs`. `applets/cat` is the
   simplest example of a text command, `applets/ls` of one with rows. Code for one operating
   system goes in `src/platform/`.
4. An applet uses only the API described in [the contract](docs/04-linkage-contract.md). If
   something is missing there, ask in the issue.
5. Where the uutils source has the function, start from it and note that in `UPSTREAM.md`.
   `cargo xtask upstream NAME` shows the source and its tests.

[The architecture](docs/02-architecture.md) explains how the parts fit together.

## Send it

Open a pull request against `main`, with one topic in it.

- We read a pull request before anything in it runs on our machines, so the first answer can
  take some days.
- Then it goes through our own test system. There are no automatic checks on GitHub for now.
- It lands on `main` as one commit with you as its author. We add that commit ourselves, so
  GitHub shows the pull request as closed, not merged.

gvnix is GPL-3.0-or-later, and by sending a change you agree to publish it under that licence.
If you bring in code from another project, name the project, the file and its licence in the pull
request; it must be compatible.

Most of gvnix is written by AI agents and reviewed the same way as everyone's work
([CREDITS](CREDITS.md)). You may use such tools too; you answer for what you send.
