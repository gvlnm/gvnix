# `locate` changelog

## 0.1.1 — unreleased

- `--ignore-spaces` joined the long-option table, so `--i` and `--ignore` are ambiguous as
  in plocate (`locate: option '--i' is ambiguous; possibilities: '--ignore-case'
  '--ignore-spaces'`, exit 1 — release sweep 324/331). The option itself is refused with
  `option '--ignore-spaces' is not supported by gvnix yet`, like `-D` and `--flush-cache`:
  plocate keeps it undocumented and refuses it with `-r` (`ignore-spaces is not supported
  when using regexp`), and no gvnix matching behaviour to give it yet exists.

## 0.1.0 — unreleased

- Initial implementation.
