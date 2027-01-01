// Small inline icons (no icon font, nothing from other sites: the server's CSP).

import type { FileKind } from "./fileKind";
import { t } from "./i18n";

type P = { size?: number; className?: string };

function Svg({ size = 16, className, children }: P & { children: React.ReactNode }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.8}
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

const shapes: Record<string, React.ReactNode> = {
  // a disk drive
  disk: (
    <>
      <rect x="3" y="6" width="18" height="12" rx="2" />
      <path d="M3 13h18" />
      <circle cx="17" cy="15.5" r="0.6" fill="currentColor" />
    </>
  ),
  // a folder
  files: <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />,
  // a pulse line
  processes: <path d="M3 12h4l2-6 4 12 2-6h6" />,
  // lines of text
  text: <path d="M4 6h16M4 10h16M4 14h10M4 18h12" />,
  // a magnifier
  locate: (
    <>
      <circle cx="11" cy="11" r="6" />
      <path d="M20 20l-4.5-4.5" />
    </>
  ),
  // a globe
  network: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M3.5 12h17M12 3.5c2.5 2.5 3.5 5.5 3.5 8.5s-1 6-3.5 8.5c-2.5-2.5-3.5-5.5-3.5-8.5s1-6 3.5-8.5z" />
    </>
  ),
  // a camera
  snapshots: (
    <>
      <path d="M4 8h3.5l1.5-2.5h6L16.5 8H20v11H4z" />
      <circle cx="12" cy="13" r="3.2" />
    </>
  ),
  // a clock turned back
  changes: (
    <>
      <path d="M4.5 12a7.5 7.5 0 1 0 2.4-5.5L4 9.2" />
      <path d="M4 4.5v4.7h4.7M12 8v4.3l3 1.8" />
    </>
  ),
  // lines that come in, the newest marked
  logs: (
    <>
      <path d="M8 6h12M8 11h12M8 16h7" />
      <path d="M4 6h.01M4 11h.01M4 16h.01" />
      <circle cx="19" cy="17.5" r="2" fill="currentColor" />
    </>
  ),
  // three sliders
  settings: (
    <>
      <path d="M4 7h9M17 7h3M4 12h3M11 12h9M4 17h7M15 17h5" />
      <circle cx="15" cy="7" r="2" />
      <circle cx="9" cy="12" r="2" />
      <circle cx="13" cy="17" r="2" />
    </>
  ),
  // angle brackets
  code: <path d="M8 7l-5 5 5 5M16 7l5 5-5 5M13.5 5l-3 14" />,
  // a shield
  security: <path d="M12 3l7.5 3v5.5c0 4.5-3 7.7-7.5 9.5-4.5-1.8-7.5-5-7.5-9.5V6zM9 12l2.2 2.2L15.5 10" />,
  // a gauge
  system: (
    <>
      <path d="M4 17a8 8 0 1 1 16 0" />
      <path d="M12 17l4-5" />
    </>
  ),
  // a terminal prompt
  command: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2" />
      <path d="M7 10l3 2-3 2M12 15h5" />
    </>
  ),
  other: (
    <>
      <circle cx="6" cy="12" r="1" fill="currentColor" />
      <circle cx="12" cy="12" r="1" fill="currentColor" />
      <circle cx="18" cy="12" r="1" fill="currentColor" />
    </>
  ),
};

export function CategoryIcon({ category, ...p }: P & { category: string }) {
  return <Svg {...p}>{shapes[category] ?? shapes.other}</Svg>;
}

// a sheet of paper, on which most kinds of files draw their sign
const sheet = <path d="M6 3h8l5 5v13H6zM14 3v5h5" />;
const files: Record<FileKind, React.ReactNode> = {
  folder: shapes.files,
  // an arrow to somewhere else
  link: (
    <>
      <path d="M11 5H5v14h14v-6" />
      <path d="M14 4h6v6M20 4l-9 9" />
    </>
  ),
  file: sheet,
  // a sheet in dots
  unknown: <path d="M6 3h8l5 5v13H6zM14 3v5h5" strokeDasharray="2 3" />,
  picture: (
    <>
      <rect x="3" y="5" width="18" height="14" rx="2" />
      <circle cx="8.5" cy="10" r="1.5" />
      <path d="M4 17.5l5-4 3 2.5 4-4.5 5 5" />
    </>
  ),
  video: (
    <>
      <rect x="3" y="5" width="18" height="14" rx="2" />
      <path d="M10 9l5 3-5 3z" fill="currentColor" />
    </>
  ),
  // a note
  sound: (
    <>
      <path d="M9 18V6l10-2v12" />
      <circle cx="6.5" cy="18" r="2.5" />
      <circle cx="16.5" cy="16" r="2.5" />
    </>
  ),
  // a box with a lid
  archive: (
    <>
      <rect x="3" y="4" width="18" height="5" rx="1" />
      <path d="M5 9v11h14V9M10 13h4" />
    </>
  ),
  document: (
    <>
      {sheet}
      <path d="M9 12h7M9 15h7M9 18h4" />
    </>
  ),
  table: (
    <>
      <rect x="3" y="5" width="18" height="14" rx="1.5" />
      <path d="M3 10h18M3 14.5h18M10 5v14" />
    </>
  ),
  code: shapes.code,
  text: shapes.text,
  // a cylinder
  database: (
    <>
      <ellipse cx="12" cy="6" rx="7.5" ry="2.8" />
      <path d="M4.5 6v12c0 1.5 3.3 2.8 7.5 2.8s7.5-1.3 7.5-2.8V6M4.5 12c0 1.5 3.3 2.8 7.5 2.8s7.5-1.3 7.5-2.8" />
    </>
  ),
  key: (
    <>
      <circle cx="8" cy="15.5" r="4" />
      <path d="M11 12.5L20 4M16 7.5l3 3" />
    </>
  ),
  // a round disk
  image: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <circle cx="12" cy="12" r="2.3" />
    </>
  ),
  program: shapes.command,
  // a chip
  device: (
    <>
      <rect x="7" y="7" width="10" height="10" rx="1" />
      <path d="M10 3v4M14 3v4M10 17v4M14 17v4M3 10h4M3 14h4M17 10h4M17 14h4" />
    </>
  ),
  // two ends and what goes between them
  channel: (
    <>
      <circle cx="5.5" cy="12" r="2.5" />
      <circle cx="18.5" cy="12" r="2.5" />
      <path d="M8 12h8" />
    </>
  ),
};

/** A picture of what a file is. Its word is an attribute, not text: it is not copied with the name. */
export function FileIcon({ kind }: { kind: FileKind }) {
  const word = t(`icon.${kind}`);
  return (
    <span className={"file-icon " + kind} role="img" aria-label={word} title={word}>
      <Svg size={15}>{files[kind]}</Svg>
    </span>
  );
}

export const Close = (p: P) => (
  <Svg {...p}>
    <path d="M6 6l12 12M18 6L6 18" />
  </Svg>
);
export const Play = (p: P) => (
  <Svg {...p}>
    <path d="M7 5l12 7-12 7z" fill="currentColor" />
  </Svg>
);
export const Stop = (p: P) => (
  <Svg {...p}>
    <rect x="6" y="6" width="12" height="12" rx="1.5" fill="currentColor" />
  </Svg>
);
export const Chevron = ({ open, ...p }: P & { open: boolean }) => (
  <Svg {...p} className={"chev" + (open ? " open" : "")}>
    <path d="M9 6l6 6-6 6" />
  </Svg>
);
export const Search = (p: P) => <Svg {...p}>{shapes.locate}</Svg>;
export const Sun = (p: P) => (
  <Svg {...p}>
    <circle cx="12" cy="12" r="4" />
    <path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" />
  </Svg>
);
export const Moon = (p: P) => (
  <Svg {...p}>
    <path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z" />
  </Svg>
);
export const Auto = (p: P) => (
  <Svg {...p}>
    <circle cx="12" cy="12" r="8" />
    <path d="M12 4a8 8 0 0 1 0 16z" fill="currentColor" />
  </Svg>
);
export const Menu = (p: P) => (
  <Svg {...p}>
    <path d="M4 7h16M4 12h16M4 17h16" />
  </Svg>
);
export const Plus = (p: P) => (
  <Svg {...p}>
    <path d="M12 5v14M5 12h14" />
  </Svg>
);
export const Download = (p: P) => (
  <Svg {...p}>
    <path d="M12 4v11M7 10l5 5 5-5M5 20h14" />
  </Svg>
);
export const Save = (p: P) => (
  <Svg {...p}>
    <path d="M6 4h10l4 4v12H4V4z" />
    <path d="M8 4v5h7M8 20v-6h8v6" />
  </Svg>
);
export const Trash = (p: P) => (
  <Svg {...p}>
    <path d="M4 7h16M10 7V4h4v3M6 7l1 13h10l1-13" />
  </Svg>
);
export const Logo = (p: P) => (
  <Svg {...p}>
    <rect x="2.5" y="3.5" width="19" height="17" rx="4" />
    <path d="M7 9l3 3-3 3M12.5 15H17" />
  </Svg>
);
export const Lock = ({ open, ...p }: P & { open?: boolean }) => (
  <Svg {...p}>
    <rect x="5" y="11" width="14" height="9" rx="2" />
    <path d={open ? "M8 11V8a4 4 0 0 1 7.5-2" : "M8 11V8a4 4 0 0 1 8 0v3"} />
  </Svg>
);
export const Book = (p: P) => (
  <Svg {...p}>
    <path d="M4 5a2 2 0 0 1 2-2h13v15H6a2 2 0 0 0-2 2z" />
    <path d="M4 20a2 2 0 0 0 2 1h13" />
  </Svg>
);
export const Funnel = (p: P) => (
  <Svg {...p}>
    <path d="M3 5h18l-7 8.5V20l-4-2v-4.5z" />
  </Svg>
);
export const Columns = (p: P) => (
  <Svg {...p}>
    <rect x="3" y="4" width="18" height="16" rx="2" />
    <path d="M3 9h18M9 9v11" />
  </Svg>
);
export const Camera = (p: P) => (
  <Svg {...p}>
    <path d="M4 8h3.5l1.5-2.5h6L16.5 8H20v11H4z" />
    <circle cx="12" cy="13" r="3.2" />
  </Svg>
);
export const Pencil = (p: P) => (
  <Svg {...p}>
    <path d="M4 20h4L19 9l-4-4L4 16z" />
  </Svg>
);
