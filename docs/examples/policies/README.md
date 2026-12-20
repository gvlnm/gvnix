# Example policies (02 §9.4a)

gvnix reads every `/etc/gvnix/policies/*.policy.json` on every run. The files, that directory
and `/etc/gvnix` must be owned by root and not writable by group or others, or gvnix refuses
to run at all. A policy file can only refuse things; it never grants more than the user has.

- `default.policy.json`: what gvnix-distro ships. It refuses nothing (allow-all).
- `restricted.policy.json`: a starting point for a container that runs as a normal user.
  Non-root users cannot list or signal processes or sockets (`ps`, `ss`, `netstat`, …), read
  `/proc` or `/sys`, use admin actions (`date -s`, …) or write links with `gvnix
  install-links`. Nobody can delete under `/etc`,
  `/usr` or `/var/lib/gvnix`, or connect to link-local (cloud metadata), private, CGNAT or
  loopback addresses. Every check goes to `/var/log/gvnix/audit-<uid>.jsonl`, one file per
  user: create `/var/log/gvnix` root-owned with mode `1733` (anyone may create a file there,
  nobody may list, read or delete another user's), or remove the `audit` line. A log that
  cannot be opened refuses every command.
  Copy it to `/etc/gvnix/policies/`, root-owned, mode 0644.

**What these rules cover.** gvnix's own commands. They cover everything run in the container
only when all of these hold (02 §9.4a):
1. gvnix is the only executable in the image, besides your application (gvnix-distro);
2. nothing else can become executable: `docker run --read-only --tmpfs /tmp:rw,noexec,nosuid`
   (Kubernetes: `readOnlyRootFilesystem: true`, and an `emptyDir` cannot be `noexec`, so a
   writable volume needs a seccomp or AppArmor profile that refuses starting files from it);
3. no interpreter (Python, Perl, Node.js, Ruby, Java, a second shell) is installed;
4. your application starts no program but gvnix;
5. the files cannot be changed: run as a non-root user (`--user 1000:1000`) or keep the
   read-only root.

If one fails, gvnix governs gvnix alone: `docker exec … /usr/bin/python3` or a copied binary
runs outside these rules and the log. To stop `gvnix sh`, `env` and `find -exec` from starting
any other program, add `{ "class": "exec" }` to `deny`; `{ "class": "exec", "paths":
["/usr/bin/python*"] }` refuses one program however it is named, but not a copy elsewhere.
Rule fields, matching and the audit record: docs/02-architecture.md §9.4a.
