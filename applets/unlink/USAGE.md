# `unlink` usage

`gvnix unlink` removes one file exactly as GNU `unlink` 9.4 does: one operand, one
`unlink(2)` through the core, nothing else — no options beyond `--help`/`--version`, no
directories, no recursion. It produces no rows: the schema is the shared `gvnix.text@1`
with `line` present but no row ever emitted. The options every command shares (`--sql`,
`--emit`, routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md);
this page shows them on `unlink`.

## 1. As GNU `unlink`

```sh
$ echo hi > f
$ gvnix unlink f                # f is gone; nothing is printed, exit 0
$ gvnix unlink lk               # a symbolic link: the link goes, the target stays
$ ls
t                              # t remains, lk is gone
```

The errors are GNU's (all exit 1):

```sh
$ gvnix unlink nope   # nothing to remove: ENOENT, exit 1
unlink: cannot unlink 'nope': No such file or directory
$ gvnix unlink d      # a directory is never removed: EISDIR
unlink: cannot unlink 'd': Is a directory
$ gvnix unlink a b    # one operand only: extra operand
unlink: extra operand ‘b’
Try 'unlink --help' for more information.
$ gvnix unlink        # no operand at all
unlink: missing operand
Try 'unlink --help' for more information.
```

A directory is never removed (card §1): `unlink d` fails with EISDIR and `d` keeps its
entries. `-` names a file called `-`, not the stage input — `unlink` reads no port at
all — so `unlink -- -` removes the file `-` like any other name.

## 2. Fields

`unlink` has no fields: it prints nothing on success (spec card §4), so no query over it
ever sees a row. The schema it announces is the shared text one:

| Field | Type | Present |
|---|---|---|
| `line` | text | always (spec card §4.1) — but no row is ever emitted |
| `lineno` | u64 | never |

```sh
$ gvnix unlink f --emit jsonl    # f is removed; the row stream is empty
$ gvnix unlink f --sql "WHERE line = 'x'"   # no row ever, so nothing matches
$ gvnix unlink f --select line --emit jsonl   # still no rows: the stream is empty
$ gvnix explain 'unlink f'       # the plan: unlink.delete on f, a Delete
stage 1: unlink f
  runs: in process
  input: bytes
  output: text (gvnix.text {line, lineno})
  lowering: opaque
actions:
  unlink.delete (Delete) f
```

## 3. Route the errors

Error records (`applet`, `path`, `errno`, `code`, `message`) go to a port instead of
stderr; the exit status stays GNU's (1):

```sh
$ gvnix unlink nope --err_Missing="errno = 'ENOENT'" --port 'Missing=file:missing.jsonl?format=jsonl'   # the error goes to the file, status stays 1
$ cat missing.jsonl
{"applet":"unlink","path":"nope","errno":"ENOENT","code":2,"message":"cannot unlink 'nope': No such file or directory","lineno":null}
```

## 4. In pipelines

`unlink` reads no port and writes nothing, so as a pipeline stage the stage behind it
sees an empty stream — exactly what a shell does with `cat F | unlink g | cat`. Its only
effect is the removal:

```sh
$ gvnix run 'cat a.txt | unlink g | cat'    # prints nothing; g is removed
$ gvnix run 'unlink g | cat a.txt'          # unlink drops its input; a.txt still prints
A
```

## 5. Look before running

```sh
$ gvnix actions unlink g   # one Delete action, the file as its resource
{
  "actions": [
    {
      "class": "Delete",
      "name": "unlink.delete",
      "resources": [
        {
          "path": "g"
        }
      ]
    }
  ],
  "applet": "unlink"
}
```

The one action is `unlink.delete`, class `Delete`: an auth policy that denies `Delete`
refuses the run before anything is removed (exit 126 under `GVNIX_TEST_POLICY=deny`).

## 6. Planned

Every GNU `unlink` option is in scope and implemented (card §3: none out of scope).
Nothing else is planned for 0.1.0.