#!/usr/bin/env python3
"""Generate applets/df/tests/golden_mirror.rs from the golden suites.

The mirror runs the same cases *in the test process* (`gvnix_applet_api::testing`), which is
what gives run.rs, text.rs and units.rs their line coverage: `cargo xtask coverage` measures
`cargo test`, while the golden suites run through xtask's own binary, so nothing of the
applet would be measured otherwise. Re-running them in process is also a second path through
the applet: same arguments, same fixtures, same expected bytes.

Cases that need the harness are left out and the script prints why: a case directory with
files in it, `describe:`/`actions:`/`pipeline:` cases, routed output, the core's reserved
options (`--emit`, `--sql`, `--select`, `--out_`, `--err_`, `--port` — `testing::run_env`
calls the applet's `main`, not the dispatcher), and the auth policy hook.

Run: python3 applets/df/tests/golden-mirror.py — it formats the file it writes (rustfmt), so G2
is as satisfied by a generated case as by a hand-written one.
"""
import json
import os
import re
import subprocess
import sys

import yaml

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
FIXTURE_DIR = "tests/fixtures/df"
FIXTURES = {"mountinfo", "statfs", "statfs-partial", "mountinfo-weird"}


def ident(cid):
    return re.sub(r"[^a-zA-Z0-9_]", "_", cid)


def rust(s):
    return json.dumps(s, ensure_ascii=False)


out = []
skipped = []
for suite in ["text", "structured", "errors", "edge"]:
    doc = yaml.safe_load(open(f"{ROOT}/tests/golden/{suite}.yaml"))
    for c in doc["cases"]:
        cid = c["id"]
        args = c.get("args", [])
        env = dict(c.get("env") or {})
        files = c.get("files") or {}
        exp = c.get("expect")

        why = None
        if "describe" in c or "actions" in c or "pipeline" in c:
            why = "describe/actions/pipeline case"
        elif not exp or "actions" in exp or "files" in exp or "max_ms" in exp:
            why = "expectation the harness checks (files, timings)"
        elif any(
            a.split("=")[0] in ("--emit", "--sql", "--select", "--port")
            or a.startswith(("--out_", "--err_"))
            for a in args
        ):
            why = "core options are not part of the in-process run"
        elif "GVNIX_TEST_POLICY" in env:
            why = "the auth policy is the dispatcher's"
        elif [k for k, v in files.items() if v != {"content": {"file": f"../fixtures/df/{k}"}}]:
            why = "a file the case directory holds, not a fixture"
        else:
            # Each fixture is named by one of the case's GVNIX_TEST_* variables.
            for k, v in list(env.items()):
                if k.startswith("GVNIX_TEST_") and v in files:
                    env[k] = f"{FIXTURE_DIR}/{v}"
            if [k for k, v in env.items() if v not in {f"{FIXTURE_DIR}/{n}" for n in FIXTURES}]:
                why = "an unknown fixture"
        if why:
            skipped.append((cid, why))
            continue

        envlist = ", ".join(f"({rust(k)}, {rust(v)})" for k, v in sorted(env.items()))
        body = (
            f'    check({rust(cid)}, &{json.dumps(args, ensure_ascii=False)}, &[{envlist}],\n'
            f'        {rust(exp.get("stdout", ""))},\n'
            f'        {rust((exp.get("stderr") or "").replace("<prog>", "df"))},\n'
            f'        {exp.get("code", 0)});\n'
        )
        out.append(
            f"/// The {suite} suite's `{cid}`, in process.\n"
            f"#[test]\n#[allow(non_snake_case)] // the case id, with `-` for `_`\nfn {ident(cid)}() {{\n{body}}}\n"
        )

hdr = '''//! The golden suites, run in this process. Generated from
//! `tests/golden/{text,errors,edge}.yaml` by `tests/golden-mirror.py`; do not edit by
//! hand — change the yaml and re-run the generator. Same arguments, same mount-table and
//! statfs fixtures (by path instead of copied into a case directory), same expected bytes.
//!
//! Not mirrored: the `structured` suite (its cases use the core's reserved options, which
//! `gvnix_applet_api::testing` does not process), `describe:`/`actions:` cases, the pipeline
//! suite, and the cases whose files live in a case directory — all of those are checked by
//! `cargo xtask golden df`, and the actions and describe behaviour by the unit tests in
//! `src/actions.rs` and `src/plan.rs`.

use applet_df::Df;
use gvnix_applet_api::testing::{RunOutput, run_env};

fn check(id: &str, args: &[&str], env: &[(&str, &str)], out: &str, err: &str, code: u8) {
    let o: RunOutput = run_env::<Df>(args, &[], env);
    assert_eq!(
        o.code,
        code,
        "{id}: exit code, stderr {}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&o.stdout), out, "{id}: stdout");
    assert_eq!(String::from_utf8_lossy(&o.stderr), err, "{id}: stderr");
}

'''
path = f"{ROOT}/tests/golden_mirror.rs"
open(path, "w").write(hdr + "\n".join(out))
# rustfmt, so that `cargo fmt --check` (G2) is happy with a generated file the same way it
# is with a hand-written one.
subprocess.run(["rustfmt", "--edition", "2024", path], check=True)
print(f"mirrored {len(out)} cases")
for s in skipped:
    print("skipped:", *s, file=sys.stderr)
