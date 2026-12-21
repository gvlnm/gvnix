#!/bin/sh
# Makes the small "project" tree the guides use, with fixed sizes, dates and log lines, so
# your output matches the guides'. Only gvnix commands: it runs in the gvnix image too.
#   sh make-demo-tree.sh [DIR]          (default: ./project)
#   docker run --rm -v "$PWD:/w" -w /w docker.io/gssmahadevan/gvnix gvnix sh make-demo-tree.sh
set -e
D=${1:-project}
g=gvnix
$g mkdir -p "$D/src/net" "$D/src/cli" "$D/target/debug/deps" "$D/logs/old" "$D/assets/img" \
            "$D/backups" "$D/notes" "$D/tmp"

# sources: small text files
for f in main lib config; do $g printf '// %s.rs\nfn %s() {}\n' "$f" "$f" > "$D/src/$f.rs"; done
for f in tcp udp dns; do $g printf '// net/%s.rs\n// TODO: timeouts\npub fn open() {}\n' "$f" > "$D/src/net/$f.rs"; done
$g printf '// cli/args.rs\npub fn parse() {}\n' > "$D/src/cli/args.rs"
$g printf '[package]\nname = "demo"\nversion = "0.1.0"\n' > "$D/Cargo.toml"

# build output: real bytes, fixed sizes
n=1
for s in 9500K 7200K 3100K 1800K 640K 210K; do
  $g yes 0123456789abcdef | $g head -c "$s" > "$D/target/debug/deps/libdemo_part$n.rlib"; n=$((n+1))
done
$g yes 0123456789abcdef | $g head -c 2400K > "$D/target/debug/demo"

# images
$g yes 0123456789abcdef | $g head -c 820K > "$D/assets/img/banner.png"
$g yes 0123456789abcdef | $g head -c 145K > "$D/assets/img/logo.png"
$g yes 0123456789abcdef | $g head -c 38K > "$D/assets/img/icon.png"
$g yes 0123456789abcdef | $g head -c 1300K > "$D/assets/demo.gif"

# a large backup that takes almost no disk (sparse): du and ls disagree, on purpose
$g truncate -s 2G "$D/backups/db-2026-12-01.dump"
$g yes 0123456789abcdef | $g head -c 5M > "$D/backups/db-2026-12-15.dump.gz"

# logs: 2000 lines, the same every time (--seed)
$g sql "SELECT 10 + value / 200 AS d, (value / 60) % 24 AS h, value % 60 AS m, (value * 7) % 60 AS s,
               CASE WHEN random() < 0.03 THEN 'ERROR' WHEN random() < 0.1 THEN 'WARN' ELSE 'INFO' END AS level,
               CASE random_int(1, 4) WHEN 1 THEN 'db: query took 12ms' WHEN 2 THEN 'http: GET /health 200'
                    WHEN 3 THEN 'cache: miss key=user:42' ELSE 'db: timeout after 3s' END AS msg
        FROM range(0, 2000)" --seed 7 --emit 'fmt:2026-12-{d:02} {h:02}:{m:02}:{s:02} {level} {msg}' > "$D/logs/app.log"
$g yes 0123456789abcdef | $g head -c 300K > "$D/logs/old/app-2026-11.log"
$g printf 'old\n' > "$D/tmp/scratch.txt"
$g printf '# Notes\nTODO: release notes\n' > "$D/notes/README.md"

# fixed dates: most files on 2026-12-15, a few older or newer
$g find "$D" -exec $g touch -d '2026-12-15 10:00:00' {} +
$g touch -d '2026-11-30 08:00:00' "$D/logs/old/app-2026-11.log" "$D/backups/db-2026-12-01.dump" "$D/tmp/scratch.txt"
$g touch -d '2026-12-19 17:30:00' "$D/logs/app.log" "$D/target/debug/demo"
echo "made $D"
