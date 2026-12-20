# `groups` usage

`gvnix groups` prints the group memberships of the current process, or of each USERNAME you
name, exactly as GNU `groups` 9.4 does — and gives every line typed fields you can filter,
sort, aggregate, route and reformat. The options every command shares (`--sql`, `--emit`,
routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows
them on `groups`.

## 1. As GNU `groups`

```sh
gvnix groups              # the process's own groups, names space-separated
gvnix groups root         # one USERNAME: its login group first, then the database's order
gvnix groups root ubuntu  # one line per USERNAME, in the order given
gvnix groups --help       # GNU's usage text
gvnix groups --version          # GNU's version line
```

An operand is a **user name**, exactly as GNU reads it: `groups 1000` looks for a user
*named* `1000`, not for uid 1000 — `groups` has no numeric operand form (`id` does; that is
`lib/userspec.c`, which `groups` never reads). An unknown name says
`groups: ‘nosuchuser’: no such user` and exits 1; the other operands are still printed.
A group whose id the database has no name for is printed as its number, with
`cannot find name for group ID N` on stderr, and the run exits 1.

GNU `groups` has no other options: its optstring is empty, so `-u`, `-n`, `-G` and friends
are `invalid option` errors — use `gvnix id` for those.

## 2. Fields

`gvnix help groups --schema -l` shows them; both can be used in `--sql`, `--select`, routes
and templates.

| Field | Type | |
|---|---|---|
| `user` | text | the USERNAME operand as typed; absent when no operand was given |
| `groups` | list of `{gid, name}` | the group list, in the order the text prints it: the real gid, the effective one when it differs, then the list without those two. A name the database has none of is `null`, and the text prints the number |

```sh
gvnix groups --emit jsonl                       # the current process, as records
gvnix groups root --emit jsonl                  # one record per USERNAME
gvnix groups --emit jsonl --select groups       # the list alone
gvnix groups root ubuntu --sql "WHERE user = 'root'"   # only the root row survives
gvnix groups root --select 'user AS name'       # renames the column, the values stay
```

## 3. Route in one pass

The rows route like everywhere else: a matched row goes to the port, the rest print as
GNU prints them.

    gvnix groups root --out_R="user = 'root'" --port R=file:root.txt   # root's row to root.txt, nothing on stdout
    gvnix help groups --schema   # the two fields, and when each is present

## 4. Planned

Nothing beyond GNU: the utility has no gvnix-specific options, and the core's shared options
(`--sql`, `--emit`, `--select`, routing, ports) are already all of it.