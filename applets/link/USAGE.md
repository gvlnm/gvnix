# `link` usage

`gvnix link` makes a hard link: `gvnix link FILE1 FILE2` calls `link(2)` so that FILE2 is a
second name for the existing FILE1 — one file, two names, the link count up by one —
exactly as GNU coreutils 9.4's `link` does. There are no options; `link` prints nothing on
success.

Because the new name is a **Write** action the auth policy can see (`link.create`, with
FILE1 recorded as its `target` attribute), a policy can refuse or allow the link before it
is made, and `gvnix help link --actions` reports what it would do (`gvnix actions link a.txt
b.txt` as JSON):

```sh
$ gvnix help link --actions a.txt b.txt   # the action a policy sees: link.create, Write
#  link.create              Write   call link(2) to create FILE2 as a hard link to the existing FILE1; …
```

The examples below run in one directory:

```sh
$ printf 'x\n' > docs.txt
```

## 1. As GNU `link`

```sh
$ gvnix link docs.txt hard-docs     # quiet: two names, one file
$ ls -i docs.txt hard-docs
1234567 docs.txt
1234567 hard-docs                  # the same inode
$ ln docs.txt
ln: 'docs.txt' link count less than 2; try 'ln docs.txt <another-name>'
```

The errors are GNU's, the new name first:

```sh
$ gvnix link docs.txt docs.txt   # the same name twice: File exists
link: cannot create link 'docs.txt' to 'docs.txt': File exists
$ gvnix link nope hard-docs   # a missing source: No such file or directory
link: cannot create link 'hard-docs' to 'nope': No such file or directory
$ gvnix link docs.txt   # one operand: missing operand, Try line
link: missing operand after 'docs.txt'
Try 'link --help' for more information.
```

A source that is a symbolic link is linked as itself: the new name is a hard link to the
symlink, not to what it leads to (Linux `link(2)` does not follow) —

```sh
$ gvnix ln -s docs.txt cur   # set-up: a symlink to docs.txt
$ gvnix link cur hard-cur   # links the symlink itself, not its target
$ ls -lL hard-cur        # reads through to docs.txt
-rw-rw-r-- 1 alice staff 0 hard-cur   # …but the count below says it shares the symlink's
```

## 2. As a gvnix stage

`link` reads no input port and produces no rows: it is an Effect. In a pipeline it drops
its input like any middle stage:

```sh
$ printf 'a\nb\n' | gvnix link docs.txt hard-docs | wc -l   # a middle stage: no rows out
0
```

The gvnix options — `--sql`, `--select`, `--emit`, routing, ports, `explain` — are explained
once in [../USAGE.md](../USAGE.md); over `link` there is simply no row to work on, and
`gvnix help link --schema` reports the text schema's fields:

```sh
$ gvnix help link --schema docs.txt hard-docs   # the fields: line (lineno absent here)
# gvnix.text@1
#   line             StrOrBytes Free      … one text line without the terminator
```
