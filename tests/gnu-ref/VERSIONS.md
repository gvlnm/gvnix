# GNU reference versions

Built from `tests/gnu-ref/Dockerfile` (base `ubuntu:24.04@sha256:fe81560990fae86dc4743202b2cb4d3df98d0bcf949173cecef15ce1127ef852`).
`cargo xtask gnu-ref` builds the image and fails if `dpkg-query` in it disagrees with this table.
Every spec card's `gnu_ref` must name the upstream version here.

| Package | Debian version | Upstream (`gnu_ref`) |
|---|---|---|
| coreutils | 9.4-3ubuntu6.3 | GNU coreutils 9.4 |
| findutils | 4.9.0-5build1 | GNU findutils 4.9.0 |
| grep | 3.11-4build1 | GNU grep 3.11 |
| sed | 4.9-2ubuntu0.24.04.1 | GNU sed 4.9 |
| gzip | 1.12-1ubuntu3.2 | GNU gzip 1.12 (part of the base image) |
| tar | 1.35+dfsg-3ubuntu0.4 | GNU tar 1.35 (part of the base image) |
| util-linux | 2.39.3-9ubuntu6.6 | util-linux 2.39 |
| procps | 2:4.0.4-4ubuntu3.3 | procps-ng 4.0.4 (M5.5: `ps`, `pgrep`, `pkill`) |
| iproute2 | 6.1.0-1ubuntu6.4 | iproute2 6.1.0 (M5.6: `ss`, `ip`) |
| net-tools | 2.10-0.1ubuntu4.4 | net-tools 2.10 (M5.6: `netstat`, a front end over `ss`'s rows) |
| iputils-ping | 3:20240117-1ubuntu0.1 | iputils 20240117 (M6: `ping`) |
| socat | 1.8.0.0-4ubuntu0.1 | (M5.6: the network fixture's listeners and connections) |
| sysvinit-utils | 3.08-6ubuntu3 | sysvinit 3.08 (M5.5: `pidof`, Ubuntu's `killall5`) |
| plocate | 1.1.19-2ubuntu2 | plocate 1.1.19 (M5.7: `locate`, `updatedb`; Ubuntu 24.04's `locate`) |
| faketime | 0.9.10-2.1 | (pins `date`/time for GNU runs) |
| libfaketime | 0.9.10-2.1 | |
| hyperfine | 1.18.0-2build1 | (G10 benchmarks) |
| time | 1.9-0.2build1 | (G10 peak RSS) |
