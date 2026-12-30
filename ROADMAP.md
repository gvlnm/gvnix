# Roadmap

What we plan, in the order we expect to do it. There are no dates: a release comes out when its
items pass their tests. Ideas and priorities are welcome in
[Discussions](https://github.com/gvlnm/gvnix/discussions).

## Next: the desktop, after its first preview (0.1.3)

| | Item | State |
|---|---|---|
| Windows | In the Microsoft Store, which signs it | started |
| macOS | The app as a download, checked by Apple | planned |
| Page | Build a filter by clicking, without writing SQL | in 0.1.5; next, choosing columns and adding up |
| Page | Other languages than English | planned |
| Linux | The icon in the system tray | to be designed |

## After that

| | Item | State |
|---|---|---|
| Security | The race tests on macOS | planned |
| NATS | A reader continues where it stopped, and says so when events were lost meanwhile | designed |
| NATS | Read and watch keys of the key-value store | designed |
| Shell | Completion for bash, zsh and fish, and in `gvnix sh` | designed |
| Commands | `basenc --num` and `--alphabet` | designed |
| macOS | `free`, `vmstat`, `sysctl`, `pmap`, `pwdx`, `ip`, and threads in `ps`, as far as macOS lets a normal user read them | planned |
| `gvnix serve` | A certificate per user when the page is opened from another computer | to be designed |
| Measurements | One command that repeats the comparison with GNU, BusyBox and uutils | planned |

What is finished is in the [CHANGELOG](CHANGELOG.md).

## Later

Wanted, not scheduled:

- `tac -r`.
- A condition on `path` in `--sql` that skips whole directories instead of filtering afterwards.
- Snapshots signed with a key in the computer's security chip.
- One web page for several computers.
- `which`, as a small program beside `gvnix`: whether gvnix's command or the system's runs, and its version,
  in `gvnix sh` and in other shells. Until then, `type` in `gvnix sh`.

## Not planned

- Different results from GNU for the same options. Where gvnix adds something, it is a new
  option or a new command.
- Features listed as out of scope in a command's page.
