# `numfmt` usage

`gvnix numfmt` converts numbers to human-readable form (and back) exactly as GNU
`numfmt` 9.4 does. Its output is text rows (`line`, `lineno`) you can filter,
reformat and route; the options every command shares (`--sql`, `--emit`,
routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md).

Numbers are held exactly: the arithmetic is scaled-integer decimal with an
80-bit-style rounding step, so 19-digit inputs survive a round trip
(`gvnix numfmt --from=none 999999999999999999` prints them back digit for
digit, as GNU's `long double` does).

## 1. To a unit

```sh
gvnix numfmt --to=iec 2048          # 2.0K
gvnix numfmt --to=si 1000           # 1.0K      (si is decimal: K = 1000)
gvnix numfmt --to=iec-i 2048        # 2.0Ki     (iec-i spells the suffixes out)
gvnix numfmt --to=si --padding=8 1000            # '    1.0K'
gvnix numfmt --to=si --padding=-8 1000           # '1.0K    ' (negative = left)
gvnix numfmt --to=si --round=up 9001             # 9.1K  (default rounds from zero)
gvnix numfmt --to=iec --format=%.5f 1500         # 1.46500K
```

## 2. From a unit

```sh
gvnix numfmt --from=si 15K          # 15000
gvnix numfmt --from=iec 2K          # 2048
gvnix numfmt --from=iec-i 2Ki       # 2048  (iec-i wants the i)
gvnix numfmt --from=auto 10000000K  # 10000000000  (auto takes both bases)
gvnix numfmt --from-unit=512 2      # 1024
```

## 3. Fields and delimiters

```sh
gvnix numfmt --field=2 --to=iec-i "1024 2048 4096"   # 1024 2.0Ki 4096
gvnix numfmt --field=1,3 --to=si "1000000 2000000 3000000"   # several fields at once; the rest are padded to match
gvnix numfmt -d, --to=si "1234,56"                   # 1.3K,56
gvnix numfmt --field 3 --from=auto "1K 2K 3K"        # the number may be an argument
```

Invalid fields are printed as they are; `--invalid=warn|fail|ignore` says what
happens to them (`--invalid=fail` keeps converting the rest and exits 1 at the
end, as GNU does).

## 4. Header lines and debug

```sh
gvnix numfmt --header=1 --to=iec <<< $'size\n2048'   # 'size' passes through, '2.0K'
gvnix numfmt --debug 4096                            # warns: no conversion option specified
```

## 5. In a pipeline

`numfmt` reads the stage input when it has no operands, so it composes with
other commands as GNU's does:

```sh
gvnix ls -l | gvnix numfmt --field=5 --to=iec   # the sizes column in iec units, e.g. 2.0K
```

## 6. Filter, reformat, route

The converted numbers are rows (`line`, `lineno`), so the same options work on them:

```sh
gvnix help numfmt --schema   # line and lineno, whatever the conversion
gvnix numfmt --to=iec 2048 --emit jsonl   # the converted number as one JSON record
# {"line":"2.0K","lineno":1}
gvnix numfmt --to=si 1500 --select line --sql "WHERE length(line) > 3"   # filter the printed text
# 1.5K
gvnix numfmt --to=iec 2048 100 3072 --out_Big="line LIKE '%K%'" --port Big=file:kb.txt   # the KB ones to kb.txt, the rest to stdout
# 100
```
