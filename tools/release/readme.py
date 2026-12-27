#!/usr/bin/env python3
"""tools/release/readme.py — the README of a release (owner 2026-12-09, 01 "Release 0.1 /
Publishing"), generated from what the tree already says, so it cannot drift:

- the commands: every applets/NAME/ with a Cargo.toml; its version from there;
- what each does: the first sentence of applets/NAME/USAGE.md ("`gvnix ls` lists …");
- what it is compatible with: docs/applets/CATALOG.md's "Compatible with" column.

    readme.py --check [ROOT]      # is ROOT/README.md what this would write? exit 1 when not
    readme.py [--absolute] [--repo URL] [--ref TAG] [--image NAME] [--max-chars N] [ROOT]

Relative links (GitHub's README.md) by default; --absolute links every page to
REPO/blob/REF/… (Docker Hub's overview renders one Markdown page, no relative links, at most
25,000 characters: --max-chars fails the run when the page is longer). Writes to stdout.
"""
import argparse
import pathlib
import re
import sys

ap = argparse.ArgumentParser()
ap.add_argument("root", nargs="?", default=".")
ap.add_argument("--absolute", action="store_true")
ap.add_argument("--check", action="store_true")
# owner 2026-12-09: owner 2026-12-20: 0.1 on gvlnm/gvnix
ap.add_argument("--repo", default="https://github.com/gvlnm/gvnix")
ap.add_argument("--ref", default="main")
ap.add_argument("--image", default="docker.io/gssmahadevan/gvnix")
ap.add_argument("--max-chars", type=int, default=0)
a = ap.parse_args()
root = pathlib.Path(a.root)


def link(path: str) -> str:
    return f"{a.repo}/blob/{a.ref}/{path}" if a.absolute else path


def raw(path: str) -> str:
    """An image: the file itself (raw), so a page outside GitHub can show it."""
    return f"{a.repo}/raw/{a.ref}/{path}" if a.absolute else path


def version(name: str) -> str:
    m = re.search(r'^version\s*=\s*"([^"]+)"', (root / "applets" / name / "Cargo.toml").read_text(), re.M)
    return m.group(1) if m else "?"


# Pages whose first sentence says what the command *is* ("`gvnix ps` is procps-ng 4.0.4's
# `ps`: …") rather than what it does.
SUMMARY = {
    "pgrep": "Lists processes by name and other attributes",
    "pkill": "Signals processes by name and other attributes",
    "ps": "Reports a snapshot of the current processes",
    "pwdx": "Prints the current working directory of each named process",
    "uptime": "Tells how long the system has run, how many users, the load",
    "pidof": "Finds the process IDs of running programs",
    "ip": "Shows interfaces, addresses, routes and neighbours (read-only)",
    "ss": "Lists the sockets of the running kernel (read-only)",
    "netstat": "Prints network connections and socket tables",
    "od": "Dumps files in octal, hexadecimal and other formats",
    "tsort": "Sorts names topologically from pairs, or reports a loop",
    "triage": "Passes rows through and routes them to ports by condition",
    "to": "Writes rows as a file or byte stream: JSON lines, CSV, msgpack, …",
}


def summary(name: str) -> str:
    """The first sentence of the page, without the 'exactly as GNU … does' tail."""
    if name in SUMMARY:
        return SUMMARY[name]
    p = root / "applets" / name / "USAGE.md"
    if not p.exists():
        return ""
    para = []
    for line in p.read_text().splitlines():
        if line.startswith("#") or line.startswith("Source:"):
            if para:
                break
            continue
        if not line.strip():
            if para:
                break
            continue
        para.append(line.strip())
    t = " ".join(para)
    t = re.sub(rf"^`gvnix {re.escape(name)}(?: [^`]*)?`\s*", "", t)
    for stop in (" exactly as ", " as GNU ", ", and gives", ", and every", ": ", ". ", "; ", " (", ", with "):
        i = t.find(stop, 15)
        if 0 < i:
            t = t[:i]
    t = t.rstrip(".,;: ")
    if len(t) > 90:
        t = t[:90].rsplit(" ", 1)[0] + " …"
    return t[:1].upper() + t[1:]


def catalog() -> dict:
    rows = {}
    cat = root / "docs" / "applets" / "CATALOG.md"
    if not cat.exists():
        return rows
    for line in cat.read_text().splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) >= 6 and cells[0].isdigit():
            m = re.search(r"`([^`]+)`", cells[1])
            if m:
                rows[m.group(1)] = cells[5]
    return rows


def whats_new() -> list:
    """The registry shows no notes per tag, so its page has them: each version of CHANGELOG.md
    with its release page, and the headlines (the bold text) of the newest one's "Security"."""
    found, section = [], ""
    for line in re.sub(r"\n  +", " ", (root / "CHANGELOG.md").read_text()).splitlines():
        if m := re.match(r"## (\d[\d.]*) \((\d{4}-\d\d-\d\d)\)", line):
            found.append((m.group(1), m.group(2), []))
            section = ""
        elif line.startswith("### "):
            section = line[4:]
        elif found and section == "Security" and (m := re.match(r"- \*\*(.+?)\*\*", line)):
            found[-1][2].append(f"- {m.group(1).rstrip('.:')}")
    if not found:
        return []
    out = ["## What's new", "", "| Tag | Released | Changes |", "|---|---|---|"]
    for n, (v, date, _) in enumerate(found):
        tags = f"`{v}`, `latest`" if n == 0 else f"`{v}`"
        out.append(f"| {tags} | {date} | [release notes]({a.repo}/releases/tag/v{v}) |")
    out += ["", f"All changes: [CHANGELOG]({link('CHANGELOG.md')}). An image has the same gvnix as the",
            "downloads of its version.", ""]
    if found[0][2]:
        out += [f"Security problems fixed in {found[0][0]}, so please update:", "", *found[0][2], ""]
    return out


names = sorted(p.parent.name for p in (root / "applets").glob("*/Cargo.toml") if p.parent.name != "demo")
compat = catalog()


def family(name: str) -> str:
    c = compat.get(name, "")
    for key, label in (
        ("coreutils", "GNU coreutils"),
        ("findutils", "GNU findutils"),
        ("grep", "GNU grep"),
        ("sed", "GNU sed"),
        ("procps", "procps-ng"),
        ("iproute2", "iproute2"),
        ("util-linux", "util-linux"),
        ("iputils", "iputils"),
        ("net-tools", "net-tools"),
        ("plocate", "plocate / mlocate"),
        ("curl", "curl"),
        ("debianutils", "debianutils"),
    ):
        if key in c:
            return label
    return "gvnix's own"


groups: dict = {}
for n in names:
    groups.setdefault(family(n), []).append(n)
order = ["GNU coreutils", "GNU findutils", "GNU grep", "GNU sed", "procps-ng", "iproute2",
         "net-tools", "util-linux", "iputils", "plocate / mlocate", "curl", "debianutils", "gvnix's own"]

out = []
w = out.append
w("# gvnix")
w("")
w("GNU-compatible command-line tools in one static binary, where every command also gives")
w("**typed rows**: filter, sort and aggregate them with SQL (`--sql`), pick fields (`--select`),")
w("write JSON lines or CSV (`--emit`), and send them to files, S3, MQTT or NATS (`--port`),")
w("under one policy and audit log.")
w("")
w(f"**Rather click than type?** `gvnix serve --open` opens [the playground page]({link('docs/PLAYGROUND.md')}) in your")
w("browser: ready-made tasks (biggest files, full disks, memory per program), results as tables,")
w("nothing changed on your computer.")
w("")
w(f"![gvnix find --sql: space per file type, in MB]({raw('docs/demo/03-space-by-type.gif')})")
w("")
w(f"More short recordings: [gvnix in action]({link('docs/DEMO.md')}). Step by step, with real outputs: [the guides]({link('docs/guides/README.md')}).")
w("")
if a.absolute:  # the registry's page: its readers start from the image
    w("From this image, on Linux (then open the printed address in your browser):")
    w("")
    w("```sh")
    w(f'docker run --rm --user "$(id -u):$(id -g)" --network host -e HOME=/host$HOME -v /:/host:ro {a.image} gvnix serve')
    w("```")
    w("")
w("```sh")
w("gvnix ls -l                                   # GNU ls -l, byte for byte")
w("gvnix ls -l --sql \"WHERE size > 1M ORDER BY size DESC LIMIT 5\"")
w("gvnix ps --emit jsonl --select pid,comm,rss   # rows, not text to parse")
w("gvnix df --sql \"WHERE use_pct > 90\"            # only the full file systems")
w("gvnix ls --examples                           # commented examples of any command")
w("```")
w("")
w(f"Release 0.1 is a preview: {len(names)} commands, each checked against the tool it replaces")
w("(differential tests against the real GNU/procps/iproute2 tools, fuzzing, benchmarks).")
w(f"Where it differs, [LIMITATIONS]({link('docs/LIMITATIONS.md')}) says so.")
w("")
if a.absolute:
    out += whats_new()
w("## Try it")
w("")
w("```sh")
w(f"podman run --rm {a.image}                       # lists the commands")
w(f"podman run --rm {a.image} ls -l --sql \"WHERE size > 0\" /etc")
w(f"docker run --rm --user 1000 {a.image} ps --emit jsonl")
w("```")
w("")
w("Your own files, read-only (`:ro`: nothing in the container can change them). Linux:")
w("")
w("```sh")
w(f"docker run --rm --user \"$(id -u):$(id -g)\" -v /:/host:ro {a.image} du -d 1 -h /host/home")
w(f"podman run --rm -v /:/host:ro {a.image} find /host/var/log -type f --sql \"SELECT path, size ORDER BY size DESC LIMIT 5\"")
w("```")
w("")
w(f"Windows, WSL and macOS lines are in [Try gvnix on your own files]({link('docs/TRY.md')}). The image is")
w("built for x86-64 and arm64 (Apple silicon); Docker and Podman pick the right one.")
w("")
w("The image is `FROM scratch` plus gvnix: no libc, no package manager; `sh` is gvnix's own. Build from")
w("source with Rust (`rust-toolchain.toml` pins the version):")
w("")
w("```sh")
w("cargo build --release -p gvnix-cli    # target/release/gvnix")
w("./target/release/gvnix --list         # the commands; link one as its name to run it as `ls`, …")
w("```")
w("")
w("## Read more")
w("")
w(f"- [Guides]({link('docs/guides/README.md')}): ls, find, du, ps, snapshots, ports, policies, images, one topic each, with real outputs")
w(f"- [gvnix in action]({link('docs/DEMO.md')}): short recordings of real runs")
w(f"- [The playground page]({link('docs/PLAYGROUND.md')}): gvnix in your browser, no commands to learn")
w(f"- [Without a terminal]({link('docs/DESKTOP.md')}): an icon for Windows and macOS (a preview, no download yet)")
w(f"- [What every command can do]({link('applets/USAGE.md')}): rows, `--sql`, `--select`, `--emit`, ports, snapshots and diffs, `explain`")
w(f"- [Try gvnix on your own files]({link('docs/TRY.md')}): read-only mounts on Linux, WSL, Windows and macOS")
w(f"- [Known differences from the tools gvnix replaces]({link('docs/LIMITATIONS.md')})")
w(f"- [How gvnix compares]({link('docs/COMPARISON.md')}): sizes, start-up, containers")
w(f"- [Outputs and ports]({link('docs/OUTPUTS.md')})")
w(f"- [Architecture]({link('docs/02-architecture.md')}), [the applet contract]({link('docs/04-linkage-contract.md')}), [the gates]({link('docs/05-gates.md')}), [testing]({link('docs/06-testing.md')})")
w("")
w("## The commands")
w("")
w("Each links to its page: GNU's options and text, its row fields, and examples.")
for g in order:
    if g not in groups:
        continue
    w("")
    w(f"### {g}")
    w("")
    w("| Command | What it does | Version |")
    w("|---|---|---|")
    for n in groups[g]:
        w(f"| [`{n}`]({link(f'applets/{n}/USAGE.md')}) | {summary(n)} | {version(n)} |")
w("")
w("## Contributing")
w("")
w("Each command lives in `applets/NAME/` and must pass its gates before it merges:")
w("`cargo xtask gate NAME` runs them (build, lint, goldens recorded from the reference tool,")
w("ported upstream tests, fuzzing, benchmarks, docs). The reference tools run in a container")
w(f"(`localhost/gvnix-gnu-ref`). [CONTRIBUTING]({link('CONTRIBUTING.md')}) has the steps, for a bug")
w(f"report too; [ROADMAP]({link('ROADMAP.md')}) what comes next; [CHANGELOG]({link('CHANGELOG.md')}) what changed.")
w("")
w("## Credits")
w("")
w("Built by AI agents under the direction of GSS Mahadevan: **Claude** (Anthropic, Claude Code) as")
w("the master agent (architecture, core, review and merge of every command, release), and")
w("**Qwen3.8** and **Qwen4-35B** as worker agents (most of the commands, each under Claude's review")
w(f"and the same gates). See [CREDITS]({link('CREDITS.md')}).")
w("")
w("## Licence")
w("")
w(f"GPL-3.0-or-later ([COPYING]({link('COPYING')})). Code derived from GNU coreutils and other")
w(f"projects is credited in the files concerned and in [THIRD-PARTY]({link('THIRD-PARTY.md')}).")
w("")
text = "\n".join(out)
if a.max_chars and len(text) > a.max_chars:
    print(f"readme.py: {len(text)} characters, more than --max-chars {a.max_chars}", file=sys.stderr)
    sys.exit(1)
if a.check:
    f = root / "README.md"
    if not f.exists() or f.read_text() != text:
        print("readme.py: README.md is out of date: make readme", file=sys.stderr)
        sys.exit(1)
    sys.exit(0)
sys.stdout.write(text)
