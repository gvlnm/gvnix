# `id` usage

Source: docs/applets/id.md (spec card) — the behaviour is settled there, not here.

`gvnix id` prints user and group identity exactly as GNU `id` 9.4 does, and reports each
subject it was asked about as typed fields you can filter, reformat, route and count. The
options every command shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`) are
explained once in [../USAGE.md](../USAGE.md); this page shows them on `id`. Everything below
was run against the host's real user database (user `alice`, uid 1000); the output shown is
the output it produced.

## 1. As GNU `id`

```sh
gvnix id                          # the default format, byte for byte as GNU writes it
gvnix id -u                       # only the user id
gvnix id -g                       # only the group id
gvnix id -G                       # only the group list
gvnix id -n                       # names instead of numbers — needs -u, -g or -G
gvnix id -un                      # the current user's name
gvnix id -gn                      # the current group's name
gvnix id -Gn                      # the group list by name
gvnix id -r                       # real ids instead of effective ones — needs -u, -g or -G
gvnix id -ur                      # the real user id
gvnix id -z -G                    # NUL between the ids instead of a space
gvnix id -a                       # accepted and ignored, as GNU's is
gvnix id root                     # a USER: one record for root, in the same format
gvnix id 0                        # the same user by number
gvnix id root daemon              # several USERs, one record each, in the order asked
gvnix id -u root daemon nouser-xyz  # a USER that does not exist is reported and skipped
gvnix id -- -u                    # a USER whose name looks like an option
gvnix id --user --name            # the long forms; `--use`/`--nam` abbreviate too
gvnix id -Z                       # refused: no security context here
```

The default format prints `uid=`, `gid=`, then `euid=`/`egid=` **only when they differ**, and
the `groups=` list is the effective group first, in the order the system gives:

```console
$ gvnix id   # uid=, gid=, groups= — the full default record
uid=1000(alice) gid=1000(staff) groups=1000(staff),4(adm),24(cdrom),27(sudo),30(dip),44(video),46(plugdev),101(lxd),113(docker),988(ollama),993(render)
```

A USER operand is asked about the *user*, not about this process: its record carries that
user's ids, and its group list comes from `getgrouplist` for that name — which is why the
number and the name are the same question:

```console
$ gvnix id 1000   # the same user asked about by number
uid=1000(alice) gid=1000(staff) groups=1000(staff),4(adm),24(cdrom),27(sudo),30(dip),44(video),46(plugdev),993(render),101(lxd),113(docker),988(ollama)
```

(The list order differs from the line above because `getgrouplist` walks the group database
while `getgroups()` returns this process's kernel list. Both are GNU's, and the differential
matrix pins both.)

`-z` replaces the separators with NULs, and with `-G` and several USERs it ends each record
with a second NUL, as GNU does:

```console
$ gvnix id -Gz root daemon | od -c   # -z: NUL between ids, one at each record's end
0000000   0  \0  \0   1  \0  \0
```

A name that the databases do not have is printed as its number. With `-n` GNU says so first,
and the run's status says it too; without `-n` the default format says nothing:

```console
$ export GVNIX_TEST_IDS="1000 1000 12345 12345"   # the stage's test fakes for the ids
$ gvnix id -gn   # no name for gid 12345: message, bare number, status 1
id: cannot find name for group ID 12345
12345
$ echo $?
1
$ gvnix id            # the default format asks the same question and says nothing
uid=1000(alice) gid=12345 groups=12345
```

The refusals are GNU's messages and GNU's status, including the ones that are not option
errors:

```console
$ gvnix id -n   # -n alone: refused after the option loop — no Try line
id: cannot print only names or real IDs in default format
$ gvnix id -z   # -z outside the only-formats: refused the same way
id: option --zero not permitted in default format
$ gvnix id -ug   # -u and -g together: only one "only" choice
id: cannot print "only" of more than one choice
$ gvnix id -x   # an unknown option: GNU's message and Try line
id: invalid option -- 'x'
Try 'id --help' for more information.
$ gvnix id --g   # an ambiguous abbreviation: GNU lists the choices
id: option '--g' is ambiguous; possibilities: '--group' '--groups'
Try 'id --help' for more information.
$ gvnix id -Z   # -Z: accepted, then refused — no security context here
id: option '-Z' is not supported by gvnix yet
Try 'id --help' for more information.
$ echo $?
1
```

The first three are printed with **no** `Try` line and status 1: GNU reaches them after its
option loop with `error (EXIT_FAILURE, 0, …)` (`id.c:187-205`), not through `usage`. An
unknown user is the same shape:

```console
$ gvnix id nouser-xyz   # an unknown user: GNU's message, status 1
id: ‘nouser-xyz’: no such user
$ echo $?
1
```

`id` reads no input, so a plain `id` in a pipeline ignores what comes in — like the shell's:

```console
$ gvnix run 'cat a.txt | id -u | cat'   # in a pipeline the input is ignored
1000
```

## 2. Fields

`gvnix help id --schema` prints this table:

```console
$ gvnix help id --schema   # this table: what each field carries
coreutils.id@1
  uid              U64        Lookup    linux,macos,other-unix       user id these arguments report, as `id -u` would print it
  user             Str        Lookup    linux,macos,other-unix       name of `uid`, null when the user database has none
  gid              U64        Lookup    linux,macos,other-unix       group id these arguments report, as `id -g` would print it
  group            Str        Lookup    linux,macos,other-unix       name of `gid`, null when the group database has none
  groups           List       Lookup    linux,macos,other-unix       the group list of the format in use, in its order (`-G`'s for `-G`, the default format's otherwise); each entry a map of this schema's `gid` and `group` fields
  euid             U64        Lookup    linux,macos,other-unix       effective user id (shown by the default format only when it differs from `uid`)
  egid             U64        Lookup    linux,macos,other-unix       effective group id (shown by the default format only when it differs from `gid`)
  euid_user        Str        Lookup    linux,macos,other-unix       name of `euid`, null when the user database has none
  egid_group       Str        Lookup    linux,macos,other-unix       name of `egid`, null when the user database has none
```

One row per subject: the current process when there is no USER operand, each USER operand that
resolves otherwise. Which fields exist is what the card's activation table says — the default
format all of them, `-u`/`-g`/`-G` the one they print, plus the name field for `-n`; `-r`
changes which id the same field carries, not which fields exist:

```console
$ gvnix id -G --emit jsonl   # the row as JSONL: groups is a list of maps
{"groups":[{"gid":1000,"group":"staff"},{"gid":4,"group":"adm"},{"gid":24,"group":"cdrom"},{"gid":27,"group":"sudo"},{"gid":30,"group":"dip"},{"gid":44,"group":"video"},{"gid":46,"group":"plugdev"},{"gid":101,"group":"lxd"},{"gid":113,"group":"docker"},{"gid":988,"group":"ollama"},{"gid":993,"group":"render"}]}
```

`euid` and `egid` are **always** carried by the default-format row even when the text leaves
them out, because the difference is a printing rule of the reference (`id.c:368, 376`), not a
reason the value does not exist. `euid_user`/`egid_group` hold the names the default format
writes after them — a setuid run has two user names, and one `user` field cannot hold both
(the review accepted those two fields; NOTES.md, "The review's answers").

A `groups` element carries the group id and its name, written as `{"gid":…,"group":…}`.
(`id`'s rows carry the element as a map keyed by this schema's `gid`/`group` fields, and the
formats spell those keys as names — since api-0.57 for the row's own schema, and since api-0.60
also through a projection: a `List` field records its producer's field list
(`FieldDef::keys`, crates/gvnix-core/src/schema.rs:94-100) and a projection copies the column
with it, so renaming or renumbering it changes nothing inside the value.)

```console
$ gvnix id -G --emit jsonl --select 'groups,gid,"group"'   # a projection keeps the list's gid/group keys
{"groups":[{"gid":1000,"group":"staff"},{"gid":4,"group":"adm"},{"gid":24,"group":"cdrom"},{"gid":27,"group":"sudo"},{"gid":30,"group":"dip"},{"gid":44,"group":"video"},{"gid":46,"group":"plugdev"},{"gid":101,"group":"lxd"},{"gid":113,"group":"docker"},{"gid":988,"group":"ollama"},{"gid":993,"group":"render"}],"gid":1000,"group":"staff"}
$ gvnix id --emit jsonl --sql 'SELECT groups AS g, user'   # an alias keeps them too: keys follow the field
{"g":[{"gid":1000,"group":"staff"},{"gid":4,"group":"adm"},{"gid":24,"group":"cdrom"},{"gid":27,"group":"sudo"},{"gid":30,"group":"dip"},{"gid":44,"group":"video"},{"gid":46,"group":"plugdev"},{"gid":101,"group":"lxd"},{"gid":113,"group":"docker"},{"gid":988,"group":"ollama"},{"gid":993,"group":"render"}],"user":"alice"}
$ gvnix id --emit jsonl | jq '.groups[] | .group'   # the group names, one per line
"staff"
"adm"
"cdrom"
"sudo"
"dip"
"video"
"plugdev"
"lxd"
"docker"
"ollama"
"render"
```

Only a column *computed* by an expression has no producer to name its keys by, and its nested
keys are numbers; `id` computes no list of records.

The numbers are numbers, never strings: `user`/`group` are `null` when the database has no
name, which is what the text formatter turns into GNU's bare number (§1).

## 3. Filter, sort, aggregate

```console
$ gvnix id root daemon --sql "WHERE uid = 0"   # the root row only: WHERE keeps the id text
uid=0(root) gid=0(root) groups=0(root)
$ gvnix id root daemon --sql 'SELECT uid, user WHERE uid > 0'   # daemon's uid and name, tab-separated
1       daemon
$ gvnix id root daemon --sql "SELECT count(*) AS n WHERE uid = 0"   # one number: how many rows passed
1
$ gvnix id root --select 'uid AS id,user AS name'   # renamed columns, tab-separated
0       root
$ gvnix id root --select user   # the one column
root
```

A bare `user` (and `uid`, `groups`, …) is the field — since api-0.59 a SQL keyword that names
no function is a field reference, so `user` needs no quotes. `group` is different: it is
`GROUP BY`'s word, so it stays quoted and a bare one is a parse error:

```console
$ gvnix id --sql 'SELECT user, "group"'   # "group" is quoted — GROUP BY's word
alice   staff
$ gvnix id --sql 'SELECT group'   # a bare group: parse error, status 1
id: --sql 'SELECT group': column 8: unexpected 'group'
$ echo $?
1
```

A `WHERE`/`ORDER BY`/`LIMIT` keeps the command's own fields, and the row is still printed as
`id` text; a projection prints its columns tab-separated (§2 of ../USAGE.md).

A field this schema does not have is answered before anything runs:

```console
$ gvnix id --sql "WHERE login = 'alice'"   # an unknown field: refused before anything runs
id: --sql "WHERE login = 'alice'": column 7: unknown field 'login' (fields: uid, user, gid, group, groups, euid, egid, euid_user, egid_group)
```

## 4. Other formats

```console
$ gvnix id root --emit jsonl   # the whole record as JSON, one line
{"uid":0,"user":"root","gid":0,"group":"root","groups":[{"gid":0,"group":"root"}],"euid":0,"egid":0,"euid_user":"root","egid_group":"root"}
$ gvnix id root --emit csv   # CSV: header, and the groups list quoted
uid,user,gid,group,groups,euid,egid,euid_user,egid_group
0,root,0,root,"[{""gid"":0,""group"":""root""}]",0,0,root,root
$ gvnix id -u root daemon --emit csv   # only the activated fields, header and all
uid
0
1
$ gvnix id root daemon --emit 'fmt:{uid} {user} {group}'   # your own template of field names
0 root root
1 daemon daemon
```

`--emit` takes `text` (the default, GNU's own output), `jsonl`, `ljsonl`, `csv`, `tsv`,
`msgpack`, `cbor`, `bson`, or `fmt:` with a template of field names (an expression like
`length(groups)` belongs in `--sql`, not in a template). The list of `id`'s records is short, so
`--emit jsonl` is the format that keeps their order meaningful: records come out in operand
order, one per USER.

## 5. Route in one pass

```console
$ gvnix id root daemon nouser-xyz --out_Root='uid = 0' --port 'Root=root.txt' \
    --err_Missing="message LIKE '%no such user%'" --port 'Missing=fd:3' 3>missing.txt   # root's row to a file, the error record to fd 3
uid=1(daemon) gid=1(daemon) groups=1(daemon)
$ cat root.txt
uid=0(root) gid=0(root) groups=0(root)
$ cat missing.txt
id: ‘nouser-xyz’: no such user
```

`daemon`'s record stayed on stdout, `root`'s went to a file, and the failed operand's error
record — `applet`, `path`, `errno`, `code`, `message`, `lineno` (04 §8) — went to descriptor
3 instead of stderr. The status still says the run failed (`rc=1`), because routing a record
does not cancel it. A numeric operand whose digits overflow carries that in its record:

```console
$ gvnix id 18446744073709551616 --err_Bad="errno = 'ERANGE'" --port 'Bad=bad.jsonl?format=jsonl'   # an overflowing number: the record carries ERANGE
$ cat bad.jsonl
{"applet":"id","path":null,"errno":"ERANGE","code":34,"message":"‘18446744073709551616’: no such user: Numerical result out of range","lineno":null}
```

The record carries the errno `strtoul` left behind (`xstrtol.c:113-117`) both by name and as
its number (`code: 34`) — `errno_name` has known `ERANGE` since api-0.58, so a route can ask
for it either way.

## 6. In pipelines

`id` reads no port: as a middle stage it drops its input and emits its own records — the same
as a shell pipeline with GNU `id` (the `pipeline` suite compares both, live, in the reference
container):

```console
$ gvnix run 'seq 1 3000000 | id -u | head -n 1'   # the input is dropped: 1000 either way
1000
$ gvnix id -u root daemon nouser-xyz --emit jsonl | gvnix from jsonl --select uid   # the next stage reads the JSONL rows
{"uid":0}
{"uid":1}
```

The second line is a shell pipe, not `gvnix run`: `id`'s records are JSONL, and the stage on
the other end reads them as fields. The failed operand's message is still on stderr, and with
`--pipefail` the pipeline's status is `id`'s.

## 7. Look before running

```console
$ gvnix explain 'id -un ubuntu'   # the plan: one id.read for the named user
stage 1: id -un ubuntu
  runs: in process
  input: bytes
  output: rows coreutils.id {uid, user}
  lowering: opaque
actions:
  id.read (Read) user ubuntu
$ gvnix id -G --dry-run   # the plan for this run: one id.read, allowed
stage 1: id -G --dry-run
  runs: in process
  input: bytes
  output: rows coreutils.id {groups}
  lowering: opaque
actions:
  id.read (Read)
authorization: allowed
```

The mask in that plan is the one the arguments activate, and the single action is
`id.read` (`Read`), whose resource is the current process (`id.read (Read)`, with no
resource) or each USER operand named. `gvnix actions id root ubuntu` prints the ask as JSON:

```console
$ gvnix actions id root ubuntu   # the ask as JSON, before anything is read
{
  "actions": [
    {
      "class": "Read",
      "name": "id.read",
      "resources": [
        {
          "user": "root"
        },
        {
          "user": "ubuntu"
        }
      ]
    }
  ],
  "applet": "id"
}
```

A policy that refuses it stops the run before any identity is read, with nothing on stdout and
status 126:

```console
$ GVNIX_TEST_POLICY=deny gvnix id root   # a denied read: nothing, exit 126
id: permission denied by policy: id.read on user root
$ echo $?
126
```

There is no filter pushdown to ask for: reading the ids *is* the work, so `describe` offers
projection only (04 §2.2, and the card's §4.3).

## 8. Planned, and not here

* `-Z`/`--context` is accepted far enough to say so and refused (card §3). Supporting it means
  a security-context service in the core, not a formatter change.
* `-p`, `-P` (BSD's pretty-print and password-style formats) and `-A` (audit) are **not GNU's
  options** — GNU's optstring is `"agnruzGZ"` (`id.c:137`) — so `id` does not offer them and
  answers glibc's `invalid option` message, exactly as the reference does.
* `--help`/`--version` are long-only, because GNU's optstring has no `h` or `V`: `id -h` is
  `invalid option -- 'h'` in the reference (measured), and the text of `--help`/`--version` is
  gvnix's, not GNU's, as in every applet.
* POSIX's `id -P` and the `logname`-based fields of BSD `id` are out of scope for the same
  reason: they are not in the card's §2.
* A field for the *login* name (`getlogin`) is not modelled: nothing in GNU's `id` prints one
  for these flags.
