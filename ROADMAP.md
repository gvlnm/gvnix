# Roadmap

What we plan, in the order we expect to do it. There are no dates: a release comes out when its
items pass their tests. Ideas and priorities are welcome in
[Discussions](https://github.com/gvlnm/gvnix/discussions).

## 0.1.2: next

| | Item | State |
|---|---|---|
| Security | `mv`, `cp -R` and `install -D` create files relative to an open directory, so that a directory swapped for a link cannot redirect them (GNU's can be redirected) | next |
| Security | The race tests on macOS | planned |
| Waiting | A guide: wait for a build, a deployment or a migration | planned |
| NATS | A reader continues where it stopped, and says so when events were lost meanwhile | designed |
| NATS | Read and watch keys of the key-value store | designed |
| Shell | Completion for bash, zsh and fish, and in `gvnix sh` | designed |
| Commands | `basenc --num` and `--alphabet` | designed |
| macOS | `free`, `vmstat`, `sysctl`, `pmap`, `pwdx`, `ss`, `netstat`, `ip`, and threads in `ps`, as far as macOS lets a normal user read them | planned |
| `gvnix serve` | A certificate per user when the page is opened from another computer | to be designed |
| `gvnix serve` | A small tray program: start, stop, open the page | to be designed |
| Measurements | One command that repeats the comparison with GNU, BusyBox and uutils | planned |

What is finished is in the [CHANGELOG](CHANGELOG.md).

## Later

Wanted, not scheduled:

- `tac -r`.
- A condition on `path` in `--sql` that skips whole directories instead of filtering afterwards.
- Snapshots signed with a key in the computer's security chip.
- One web page for several computers.

## Not planned

- Different results from GNU for the same options. Where gvnix adds something, it is a new
  option or a new command.
- Features listed as out of scope in a command's page.
