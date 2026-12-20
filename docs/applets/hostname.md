# `hostname` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | hostname 3.23 (Debian/Ubuntu `hostname` package) |
| Upstream (`upstream`) | uutils/coreutils `src/uu/hostname` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/hostname`, vendored 2026-12-07) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the host name and its parts. The name comes from `ctx.sys()` (`uname`'s nodename, as the `uname` applet reads it); `-f`, `-d`, `-i`, `-A`, `-I` resolve it with `RunCtx::net_resolve` (api-0.118) and read the interfaces through the `ip` applet's API, so `GVNIX_TEST_RESOLVE` and `GVNIX_TEST_NETLINK` make goldens deterministic. Compatible with Ubuntu's `hostname` 3.23, which is what containers ship, not coreutils' (Debian does not build coreutils' `hostname`).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/hostname/`. Reuse is the first choice; where it differs from hostname 3.23 (Debian/Ubuntu `hostname` package) on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_hostname.rs` (and `tests/fixtures/hostname/` when it exists): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| (none) | the name |
| `-s, --short` | up to the first dot |
| `-f, --fqdn, --long` | canonical name from the resolver |
| `-d, --domain` |  |
| `-i, --ip-address` | addresses of the name |
| `-I, --all-ip-addresses` | all interface addresses except loopback and link-local IPv6 |
| `-A, --all-fqdns` |  |
| `-a, --alias` | (empty with modern resolvers) |
| `-V, --version` | the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |
| `-h, --help` | its text |

## 3. Flags — out of scope (pilot)

Setting the name (`hostname NAME`, `-F FILE`, `-b`): the reference's message when not root (`hostname: you must be root to change the host name`, exit 1); as root, `hostname: setting the host name is not supported yet` exit 1 (an Admin action for later; NOTES.md). NIS (`-y`, `-n`, `domainname`): `hostname: NIS is not supported`, exit 1.

## 4. Schema

Text schema; rows mode: `{ name: Str }`, `{ address: Str }` per address for `-i`/`-I`.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |
| rows requested | name or address |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `hostname.read` | Read | None |
| `-f -d -i -A` | `hostname.resolve` | Read | net resolve of the name |

## 6. Platform notes

Windows: the computer name from the core; `-I` from the interface list.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with hostname 3.23 (Debian/Ubuntu `hostname` package) in the reference image, 2026-12-07)

1. In the reference run (`--hostname gref.example.lan`): plain `gref.example.lan`; `-s` `gref`.
2. `-f`, `-i`, `-d` when the name does not resolve: `hostname: Temporary failure in name resolution`, exit 1 (the resolver's message for EAI_AGAIN; `Name or service not known` for EAI_NONAME).
3. `-I`: addresses separated by a space, with a **trailing space** before the newline.
4. `-V`: the core's version text on stdout (first line `hostname 3.23 (gvnix, hostname compatible)`), exit 0.

When in doubt: `cargo xtask gnu-run hostname -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `hostname-plain` | pitfall 1 (the name from `GVNIX_TEST_UNAME`/the reference's `--hostname`) | text |
| `hostname-short` | pitfall 1 | text |
| `hostname-fqdn` | `-f` with `GVNIX_TEST_RESOLVE` (skip_gnu) | text |
| `hostname-all-ip` | pitfall 3 with `GVNIX_TEST_NETLINK` (skip_gnu) | text |
| `hostname-unresolved` | pitfall 2 | errors |
| `hostname-set-denied` | §3 | errors |
| `hostname-version` | pitfall 4 | text |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff hostname` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests hostname`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `hostname` (start-up bound).

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports.

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required | [ ] |
| G5 GNU & uutils compatibility (all upstream tests ported or excluded) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
