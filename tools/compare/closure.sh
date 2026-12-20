#!/bin/sh
# closure.sh LABEL PATH...: the ELF executables named (links resolved, each file once) and
# every shared library ldd resolves for them, each once; bytes on disk (stat -c %s).
label=$1; shift
t=$(mktemp -d)
: > "$t/exe"; : > "$t/libs"
for f in "$@"; do
  r=$(readlink -f "$f" 2>/dev/null) || continue
  [ -f "$r" ] || continue
  [ "$(head -c 4 "$r" | tr -d '\177')" = ELF ] || continue
  echo "$r" >> "$t/exe"
  ldd "$r" 2>/dev/null | awk '{for (i = 1; i <= NF; i++) if ($i ~ /^\//) print $i}' >> "$t/libs"
done
sort -u "$t/exe" > "$t/exe.u"
while read -r l; do readlink -f "$l"; done < "$t/libs" | sort -u | grep -vxF -f "$t/exe.u" > "$t/libs.u"
sum() { n=0; while read -r p; do n=$((n + $(stat -c %s "$p"))); done; echo $n; }
e=$(sum < "$t/exe.u"); l=$(sum < "$t/libs.u")
printf '%s|%s|%s|%s|%s|%s\n' "$label" "$(wc -l < "$t/exe.u")" "$e" "$(wc -l < "$t/libs.u")" "$l" "$((e + l))"
if [ -n "$SHOWLIBS" ]; then while read -r p; do echo "    lib $(stat -c %s "$p") $p"; done < "$t/libs.u"; fi
rm -rf "$t"
