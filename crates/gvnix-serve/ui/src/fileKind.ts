// Which icon a result's file gets (pure; tested): by its kind, then by its name's ending. It is
// a guess from the name, never a look into the file.

import type { Field, Kind } from "./format";
import { notedKind, type Row } from "./ndjson.ts";

const ENDINGS = {
  picture: "jpg jpeg png gif webp svg bmp tif tiff ico heic heif avif psd xcf raw cr2 nef dng",
  video: "mp4 mkv mov avi webm wmv flv m4v mpg mpeg 3gp ogv",
  sound: "mp3 flac wav ogg oga opus m4a aac wma aiff aif mid midi",
  archive: "zip tar gz tgz bz2 tbz2 xz txz zst tzst 7z rar lz4 lzma br cpio jar war deb rpm apk whl crate",
  document: "pdf doc docx odt rtf ppt pptx odp epub mobi djvu ps pages",
  table: "csv tsv xls xlsx xlsm ods parquet numbers",
  code: "rs c h cc cpp cxx hpp hh m mm go py pyi ipynb js mjs cjs jsx ts mts cts tsx java kt kts scala rb pl pm php cs swift lua r jl hs ml ex exs erl clj dart zig asm s sh bash zsh fish ps1 bat cmd sql html htm css scss less vue svelte tf proto cmake mk gradle",
  text: "txt md markdown rst adoc tex log json jsonl ndjson json5 yaml yml toml ini cfg conf config properties env xml plist srt vtt diff patch lock service desktop",
  database: "db sqlite sqlite3 db3 mdb accdb dbf frm ibd mdf ldf rdb dump",
  key: "pem key pub crt cer csr der p12 pfx jks keystore gpg asc sig kdbx",
  image: "iso img dmg qcow2 vmdk vdi vhd vhdx wim squashfs",
  program: "exe msi msix com scr dll so dylib a lib o obj ko sys app appimage bin elf wasm class",
} as const;

const OTHERS = ["file", "folder", "link", "device", "channel", "unknown"] as const;
export type FileKind = keyof typeof ENDINGS | (typeof OTHERS)[number];
export const FILE_KINDS = [...(Object.keys(ENDINGS) as (keyof typeof ENDINGS)[]), ...OTHERS];

const byEnding = new Map<string, FileKind>(
  (Object.entries(ENDINGS) as [FileKind, string][]).flatMap(([kind, all]) => all.split(" ").map((e) => [e, kind] as [string, FileKind])),
);

const KINDS = new Map<unknown, FileKind>([
  ["dir", "folder"],
  ["symlink", "link"],
  ["block", "device"],
  ["char", "device"],
  ["fifo", "channel"],
  ["socket", "channel"],
]);

/** The group of a name's ending; `libc.so.6` is a program, `.bashrc` and `a.` have no ending. */
export function endingOf(path: string): FileKind | undefined {
  const name = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
  if (/.\.so(\.\d+)+$/i.test(name)) return "program";
  const dot = name.lastIndexOf(".");
  return dot > 0 ? byEnding.get(name.slice(dot + 1).toLowerCase()) : undefined;
}

/** The fields that name the row's own file; its `kind` and `mode` are about them. */
const OWN = new Set(["path", "name", "file"]);
const isFolderField = (f: Field) => /\b(mount point|directory)\b/i.test(f.doc ?? "");

/** The one column that gets icons: of those that hold paths, the first that names the row's file, or the first. */
export function iconColumn(columns: string[], kinds: Map<string, Kind>, fields: Map<string, Field>): string | undefined {
  const paths = columns.filter((c) => kinds.get(c) === "path" && fields.has(c));
  return paths.find((c) => OWN.has(c)) ?? paths[0];
}

/** What `find -type X` says about all its rows. */
function asked(argv: string[]): string | undefined {
  if (argv[0] !== "find") return undefined;
  const types = argv.flatMap((a, i) => (a === "-type" ? [argv[i + 1]] : []));
  if (types.length !== 1 || argv.some((a) => a === "-o" || a === "-or" || a === "-not" || a === "!" || a === ",")) return undefined;
  return { f: "file", d: "dir", l: "symlink", b: "block", c: "char", p: "fifo", s: "socket" }[types[0] ?? ""];
}

/** The icon of one row in that column; null for an empty cell. */
export function fileKindOf(row: Row, column: string, field: Field | undefined, argv: string[]): FileKind | null {
  const path = row[column];
  if (typeof path !== "string" || path === "") return null;
  if (!OWN.has(column)) return field && isFolderField(field) ? "folder" : (endingOf(path) ?? "unknown");
  const told = row.kind ?? notedKind(row);
  const kind = KINDS.has(told) || told === "file" ? told : asked(argv);
  const known = KINDS.get(kind);
  if (known) return known;
  if (/[/\\]$/.test(path)) return "folder";
  const ending = endingOf(path);
  if (ending) return ending;
  if (kind === "file" && typeof row.mode === "number" && (row.mode & 0o111) !== 0) return "program";
  // wc, grep and the checksums read files only
  return kind === "file" || column === "file" ? "file" : "unknown";
}
