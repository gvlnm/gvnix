//! `cargo xtask <command>`: gvnix developer tooling (docs/04 §10, docs/03 §3).

mod catalog;
mod ci;
mod corpus;
mod diff;
mod edge;
mod exec;
mod gate;
mod golden;
mod ident;
mod lint;
mod locatediff;
mod netdiff;
#[cfg(target_os = "linux")]
mod packages;
mod platform;
mod platform_edge;
mod procdiff;
mod procrace;
mod scaffold;
mod scratch;
mod security;
#[cfg(target_os = "linux")]
mod security_box;
mod slots;
#[cfg(target_os = "linux")]
mod snippets;
mod spec;
mod tools;
mod upstream;
/// The rules `--examples` reads a USAGE.md with (api-0.140), shared with the binary.
#[path = "../../crates/gvnix-applet-api/src/usage_examples.rs"]
#[allow(dead_code)]
mod usage_examples;
mod ws;

use anyhow::{Context, Result, bail};
use std::process::ExitCode;

const HELP: &str = "\
cargo xtask <command>

Applets:
  new-applet <name> [--force]        scaffold applets/<name>/ from docs/applets/<name>.md
  lint-applet <name>|--all           forbidden APIs, cfg placement, platform layout, reserved options, manifest
  gate <name> [--only G<n>] [--quick] [--stage fast|deep] [--fuzz-secs N] [--sanitizer none|address]
                                     run G0-G12 in order; writes target/gates/<name>.md
  golden <name> [--suite text|structured|pipeline|errors|edge|all] [--case <id>]... [--force-rows] [--store memory|spill|sqlite|auto]
         [--record-from-gnu <id>|all]... [--update]
                                     run golden cases; record from GNU; --update re-baselines (Claude only)
  gnu-run <name> -- <args...>        run the pinned GNU tool in the reference container (cwd at /work)
  gvnix-run <name> -- <args...>       run the applet the same way
  gnu-diff <name> [--store BACKEND]  differential test against GNU (tests/gnu-diff.yaml)
  upstream <name> [--tests]          vendored upstream files, uu_app(), upstream test names
  uutils-tests <name>                ported upstream tests; fails on unaccounted upstream tests
  coverage <name>                    line coverage (cargo llvm-cov), minimum 85%
  fuzz <name> [--secs N] [--sanitizer none|address]   cargo-fuzz both targets (nightly)
  bench <name>                       hyperfine vs GNU in the reference container (benches/bench.yaml)

Workspace:
  catalog-check                      registered applets vs docs/applets/CATALOG.md
  sync-applets [--check]             link every applets/* crate into crates/gvnix-cli (Claude, on merge)
  schema-dump [--out PATH]           applet metadata/options/manifests as JSON
  corpus [--large]                   generate the test corpus into target/ubox-corpus
  gnu-ref                            build and verify the GNU reference image
  procdiff <applet> [--self-check]   procps and gvnix on the same processes (M5.5)
  proc-race [--tries N]              the pkill race test in the container (M5.5, 10000 tries)
  security <applet> [--case ID] [--show] [--gnu] | --self-check
                                     races, other users, other file systems (tests/security.yaml), in rootless Podman
  netdiff <applet> [--self-check]    iproute2 and gvnix on the same network (M5.6)
  scratch-check                      gvnix with no distribution: the gvnix-distro image and a bare /gvnix root (podman)
  locatediff <applet> [--self-check] plocate and gvnix on the same files (M5.7)
  net-record <file> [--expect APPLET --cases F --out DIR]  the fixture network as a recording (M5.6);
                                     --expect: iproute2's outputs for F's `ID|ARGS` lines, same run
  vendor-check [--update]            vendor/ must match vendor/CHECKSUMS.sha256
  snippets keygen <id> --out DIR     a key pair for the Public snippets (the owner's, kept offline)
  snippets sign --key FILE --id ID [BUNDLE]   sign the Public bundle (default snippets/public/public.snippets.yml)
  snippets check                     gvnix serve --check --run on a small home: every snippet loads and runs
  packages keygen <id> --out DIR     a key pair for packages (kept outside the repository)
  packages build --out DIR           the folders of our own packages (packages/), for linux x86_64 and aarch64
                                     (needs cargo-zigbuild and zig)
  packages make --key FILE|- --id ID --out DIR [FOLDER...]
                                     the packages and the signed list of this release: our own, or those in the
                                     folders
  selftest                           committed demo scaffold == generator output
  ci-full                            everything main must pass
";

fn main() -> ExitCode {
    let r = real_main();
    ws::finish_test_tmpdir();
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("xtask: {e:#}");
            ExitCode::FAILURE
        }
    }
}

struct Args {
    v: Vec<String>,
}

impl Args {
    fn flag(&mut self, f: &str) -> bool {
        if let Some(i) = self.v.iter().position(|a| a == f) {
            self.v.remove(i);
            true
        } else {
            false
        }
    }
    fn opt(&mut self, f: &str) -> Result<Option<String>> {
        if let Some(i) = self.v.iter().position(|a| a == f) {
            if i + 1 >= self.v.len() {
                bail!("{f} needs a value");
            }
            let val = self.v.remove(i + 1);
            self.v.remove(i);
            return Ok(Some(val));
        }
        Ok(None)
    }
    fn opts(&mut self, f: &str) -> Result<Vec<String>> {
        let mut out = Vec::new();
        while let Some(v) = self.opt(f)? {
            out.push(v);
        }
        Ok(out)
    }
    fn after_dashdash(&mut self) -> Vec<String> {
        match self.v.iter().position(|a| a == "--") {
            Some(i) => {
                let rest = self.v.split_off(i + 1);
                self.v.pop();
                rest
            }
            None => Vec::new(),
        }
    }
    fn name(&mut self) -> Result<String> {
        let n = self
            .v
            .iter()
            .position(|a| !a.starts_with('-'))
            .context("missing <name>")?;
        Ok(self.v.remove(n))
    }
    fn done(&self) -> Result<()> {
        if !self.v.is_empty() {
            bail!(
                "unexpected arguments: {:?} (see `cargo xtask help`)",
                self.v
            );
        }
        Ok(())
    }
}

fn real_main() -> Result<bool> {
    // Golden YAML, gnu-diff rows and `Job.argv` are UTF-8 text, so non-UTF-8 arguments
    // cannot be expressed; say so instead of panicking in `std::env::args()`. Such operands
    // are covered by ported uutils tests (which pass `OsString`s) and the edge suite.
    let mut all = Vec::new();
    for a in std::env::args_os().skip(1) {
        match a.into_string() {
            Ok(s) => all.push(s),
            Err(a) => bail!(
                "argument {a:?} is not valid UTF-8: xtask cases are UTF-8 text; cover non-UTF-8 \
                 operands with a ported uutils test (OsString arguments) or a unit test"
            ),
        }
    }
    if all.is_empty() {
        print!("{HELP}");
        return Ok(false);
    }
    let cmd = all.remove(0);
    #[cfg(target_os = "linux")]
    if cmd == "__rss" {
        // Internal: the RSS-measuring spawner of exec::run_host.
        std::process::exit(exec::rss_wrapper(&all)?);
    }
    // The heavy commands run in a CPU slot of this host (see slots.rs). A quick gate
    // (G0-G4) is light enough to run anywhere.
    if slots::HEAVY.contains(&cmd.as_str())
        && !all.iter().any(|x| x == "--quick")
        && let Some(code) = slots::run_in_slot(&cmd, &all)?
    {
        std::process::exit(code);
    }
    let mut a = Args { v: all };
    Ok(match cmd.as_str() {
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            true
        }
        "new-applet" => {
            let force = a.flag("--force");
            let n = a.name()?;
            a.done()?;
            scaffold::new_applet(&n, force)?;
            true
        }
        "sync-applets" => {
            let check = a.flag("--check");
            a.done()?;
            if !check {
                ws::refuse_for_qwen("sync-applets")?;
            }
            scaffold::sync_applets(check)?;
            true
        }
        "lint-applet" => {
            let names = if a.flag("--all") {
                ws::applet_names()?
            } else {
                vec![a.name()?]
            };
            a.done()?;
            let mut ok = true;
            for n in names {
                let f = lint::lint_applet(&n)?;
                for x in &f {
                    println!("applets/{n}/{x}");
                }
                println!("lint-applet {n}: {} findings", f.len());
                ok &= f.is_empty();
            }
            ok
        }
        "gate" => {
            let only = a.opt("--only")?;
            let quick = a.flag("--quick");
            let stage = gate::Stage::parse(&a.opt("--stage")?.unwrap_or_else(|| "all".into()))?;
            let secs = a
                .opt("--fuzz-secs")?
                .map(|s| s.parse())
                .transpose()?
                .unwrap_or(600);
            let san = a.opt("--sanitizer")?.unwrap_or_else(|| "none".into());
            let n = a.name()?;
            a.done()?;
            gate::gate(
                &n,
                only.as_deref(),
                quick,
                stage,
                &gate::Opts {
                    fuzz_secs: secs,
                    sanitizer: san,
                },
            )?
        }
        "golden" => {
            let update = a.flag("--update");
            let record = a.opts("--record-from-gnu")?;
            let cases = a.opts("--case")?;
            let force_rows = a.flag("--force-rows");
            let suite = a.opt("--suite")?.unwrap_or_else(|| "text".into());
            // F16: run the gvnix side with this store backend and a 64 KiB budget, so every
            // sort, group and distinct of the suite goes through it on disk
            if let Some(store) = a.opt("--store")? {
                anyhow::ensure!(
                    ["memory", "spill", "sqlite", "auto"].contains(&store.as_str()),
                    "--store: memory, spill, sqlite or auto"
                );
                let _ = exec::STORE.set(store);
            }
            let n = a.name()?;
            a.done()?;
            let suites: Vec<&str> = if suite == "all" {
                golden::SUITES.to_vec()
            } else {
                vec![suite.as_str()]
            };
            if update {
                for s in &suites {
                    golden::update(&n, s, &cases)?;
                }
                return Ok(true);
            }
            if !record.is_empty() {
                for s in &suites {
                    golden::record_from_gnu(&n, s, &record)?;
                }
                return Ok(true);
            }
            let mut ok = true;
            for s in suites {
                let r = golden::run_suite(
                    &n,
                    s,
                    &golden::RunOpts {
                        only: cases.clone(),
                        env: if force_rows {
                            vec![("GVNIX_TEST_FORCE_ROWS".into(), "1".into())]
                        } else {
                            Vec::new()
                        },
                    },
                )?;
                let missing = if cases.is_empty() {
                    golden::missing_required(&n, s)?
                } else {
                    Vec::new()
                };
                ok &= golden::print_results(&n, s, &r, &missing);
            }
            ok
        }
        "gnu-run" | "gvnix-run" => {
            let rest = a.after_dashdash();
            let n = a.name()?;
            a.done()?;
            let side = if cmd == "gnu-run" {
                exec::Side::Gnu
            } else {
                exec::Side::Gvnix
            };
            let code = diff::run_one(&n, side, &rest)?;
            eprintln!("[exit {code}]");
            code == 0
        }
        "gnu-diff" => {
            // F16: the gvnix side with this store backend and a 64 KiB budget
            if let Some(store) = a.opt("--store")? {
                anyhow::ensure!(
                    ["memory", "spill", "sqlite", "auto"].contains(&store.as_str()),
                    "--store: memory, spill, sqlite or auto"
                );
                let _ = exec::STORE.set(store);
            }
            let n = a.name()?;
            a.done()?;
            diff::report(&n)?
        }
        "upstream" => {
            let tests = a.flag("--tests");
            let n = a.name()?;
            a.done()?;
            upstream::show(&n, tests)?;
            true
        }
        "uutils-tests" => {
            let n = a.name()?;
            a.done()?;
            upstream::uutils_tests(&n)?
        }
        "coverage" => {
            let n = a.name()?;
            a.done()?;
            tools::coverage(&n)? >= tools::COVERAGE_MIN
        }
        "fuzz" => {
            let secs = a
                .opt("--secs")?
                .map(|s| s.parse())
                .transpose()?
                .unwrap_or(600);
            let san = a.opt("--sanitizer")?.unwrap_or_else(|| "none".into());
            let n = a.name()?;
            a.done()?;
            tools::fuzz(&n, secs, &san)?
        }
        "bench" => {
            let n = a.name()?;
            a.done()?;
            tools::bench(&n)?
        }
        "test-workspace" => {
            a.done()?;
            let b = ws::gvnix_bin()?;
            ci::test_workspace(&[("GVNIX_TEST_BIN", b.as_os_str())])?
        }
        #[cfg(target_os = "linux")]
        "snippets" => {
            let sub = a.name()?;
            match sub.as_str() {
                "keygen" => {
                    let out = a
                        .opt("--out")?
                        .context("--out DIR is needed (outside the repository)")?;
                    let id = a.name()?;
                    a.done()?;
                    snippets::keygen(&id, std::path::Path::new(&out))?;
                    true
                }
                "sign" => {
                    let key = a.opt("--key")?.context("--key FILE is needed")?;
                    let id = a.opt("--id")?.context("--id ID is needed")?;
                    let bundle = a
                        .name()
                        .ok()
                        .map(std::path::PathBuf::from)
                        .unwrap_or_else(snippets::default_bundle);
                    a.done()?;
                    snippets::sign(std::path::Path::new(&key), &id, &bundle)?;
                    true
                }
                "check" => {
                    a.done()?;
                    snippets::check()?
                }
                s => bail!("snippets {s}: keygen, sign or check"),
            }
        }
        #[cfg(target_os = "linux")]
        "packages" => {
            let sub = a.name()?;
            let out = a.opt("--out")?.context("--out DIR is needed")?;
            let out = std::path::Path::new(&out);
            match sub.as_str() {
                "keygen" => {
                    let id = a.name()?;
                    a.done()?;
                    packages::keygen(&id, out)?;
                }
                "build" => {
                    a.done()?;
                    for d in packages::build(out)? {
                        println!("{}", d.display());
                    }
                }
                "make" => {
                    let key = a.opt("--key")?.context("--key FILE is needed")?;
                    let id = a.opt("--id")?.context("--id ID is needed")?;
                    let folders: Vec<_> = std::iter::from_fn(|| a.name().ok())
                        .map(std::path::PathBuf::from)
                        .collect();
                    a.done()?;
                    packages::make(&key, &id, out, &folders)?;
                }
                s => bail!("packages {s}: keygen, build or make"),
            }
            true
        }
        "catalog-check" => {
            a.done()?;
            catalog::catalog_check()?
        }
        "schema-dump" => {
            let out = a.opt("--out")?;
            a.done()?;
            ci::schema_dump(out.as_deref())?;
            true
        }
        "corpus" => {
            let large = a.flag("--large");
            a.done()?;
            corpus::generate_all(large)?;
            true
        }
        "procdiff" => {
            let self_check = a.flag("--self-check");
            let name = a.name()?;
            a.done()?;
            procdiff::run(&name, self_check)?
        }
        "locatediff" => {
            let self_check = a.flag("--self-check");
            let name = a.name()?;
            a.done()?;
            locatediff::run(&name, self_check)?
        }
        "scratch-check" => {
            a.done()?;
            scratch::scratch_check()?
        }
        "netdiff" => {
            let self_check = a.flag("--self-check");
            let name = a.name()?;
            a.done()?;
            netdiff::run(&name, self_check)?
        }
        "net-record" => {
            let file = a.name()?;
            let applet = a.opt("--expect")?;
            let cases = a.opt("--cases")?;
            let out = a.opt("--out")?;
            a.done()?;
            match (applet, cases, out) {
                (None, None, None) => netdiff::record(std::path::Path::new(&file), None)?,
                (Some(ap), Some(c), Some(o)) => netdiff::record(
                    std::path::Path::new(&file),
                    Some((&ap, std::path::Path::new(&c), std::path::Path::new(&o))),
                )?,
                _ => anyhow::bail!("net-record FILE [--expect APPLET --cases FILE --out DIR]"),
            }
            true
        }
        "proc-race" => {
            let tries = a
                .opt("--tries")?
                .map(|t| t.parse())
                .transpose()?
                .unwrap_or(10_000);
            a.done()?;
            procrace::run(tries)?
        }
        "security" => {
            let show = a.flag("--show");
            if a.flag("--self-check") {
                a.done()?;
                return security::self_check(show);
            }
            let gnu = a.flag("--gnu");
            let case = a.opt("--case")?;
            let name = a.name()?;
            a.done()?;
            security::run(&name, case.as_deref(), show, gnu)?
        }
        #[cfg(target_os = "linux")]
        "__security" => {
            let (show, gnu) = (a.flag("--show"), a.flag("--gnu"));
            let case = a.opt("--case")?;
            let name = a.name()?;
            a.done()?;
            security_box::main(&name, case.as_deref(), show, gnu)?
        }
        #[cfg(target_os = "linux")]
        "__xattr" => {
            // `__xattr FILE NAME [VALUE]`: the reference image has no setfattr
            let v = std::mem::take(&mut a.v);
            security_box::xattr(&v)?;
            true
        }
        "gnu-ref" => {
            a.done()?;
            println!(
                "GNU reference image {} ok (versions match tests/gnu-ref/VERSIONS.md)",
                exec::ensure_image()?
            );
            true
        }
        "vendor-check" => {
            let update = a.flag("--update");
            a.done()?;
            ci::vendor_check(update)?
        }
        "selftest" => {
            a.done()?;
            ci::selftest()?
        }
        "ci-full" => {
            a.done()?;
            ci::ci_full()?;
            true
        }
        other => bail!("unknown command `{other}` (see `cargo xtask help`)"),
    })
}
