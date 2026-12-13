// Small 16px line icons for the file explorer and media viewer (currentColor).

type P = { size?: number; className?: string };

function Svg({ size = 14, className, children }: P & { children: React.ReactNode }) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      {children}
    </svg>
  );
}

export const FolderIcon = (p: P) => (
  <Svg {...p}>
    <path d="M1.75 4.25c0-.69.56-1.25 1.25-1.25h3l1.5 1.5H13c.69 0 1.25.56 1.25 1.25v6.5c0 .69-.56 1.25-1.25 1.25H3c-.69 0-1.25-.56-1.25-1.25v-8Z" />
  </Svg>
);

export const FolderOpenIcon = (p: P) => (
  <Svg {...p}>
    <path d="M1.75 12V4.25C1.75 3.56 2.31 3 3 3h3l1.5 1.5H12c.69 0 1.25.56 1.25 1.25V7" />
    <path d="M1.75 12 3.6 7.6c.2-.36.58-.6 1-.6h9.4c.5 0 .83.52.62.97L12.9 12.3c-.2.43-.63.7-1.1.7H2.75a1 1 0 0 1-1-1Z" />
  </Svg>
);

export const ImageIcon = (p: P) => (
  <Svg {...p}>
    <rect x="2" y="2.75" width="12" height="10.5" rx="1.25" />
    <circle cx="5.75" cy="6.25" r="1.1" />
    <path d="m2.5 12 3.6-3.4 2.4 2.2 2.2-2 2.8 2.7" />
  </Svg>
);

export const FilmIcon = (p: P) => (
  <Svg {...p}>
    <rect x="2" y="2.75" width="12" height="10.5" rx="1.25" />
    <path d="M5 2.75v10.5M11 2.75v10.5M2 6h3M2 10h3M11 6h3M11 10h3" />
  </Svg>
);

export const NoteIcon = (p: P) => (
  <Svg {...p}>
    <path d="M6 12V3.5l7-1.25V10.5" />
    <circle cx="4.25" cy="12" r="1.75" />
    <circle cx="11.25" cy="10.5" r="1.75" />
  </Svg>
);

export const FileIcon = (p: P) => (
  <Svg {...p}>
    <path d="M4 1.75h5L12.25 5v8c0 .69-.56 1.25-1.25 1.25H4c-.69 0-1.25-.56-1.25-1.25V3c0-.69.56-1.25 1.25-1.25Z" />
    <path d="M9 1.75V5h3.25" />
  </Svg>
);

export const CodeIcon = (p: P) => (
  <Svg {...p}>
    <path d="M5.5 4.5 2 8l3.5 3.5M10.5 4.5 14 8l-3.5 3.5" />
  </Svg>
);

export const RevealIcon = (p: P) => (
  <Svg {...p}>
    <path d="M1.75 4.25c0-.69.56-1.25 1.25-1.25h3l1.5 1.5H13c.69 0 1.25.56 1.25 1.25v6.5c0 .69-.56 1.25-1.25 1.25H3c-.69 0-1.25-.56-1.25-1.25v-8Z" />
    <path d="M6.5 9.5h4M9 7.75l1.75 1.75L9 11.25" />
  </Svg>
);

export const ExternalIcon = (p: P) => (
  <Svg {...p}>
    <path d="M9.5 2.25h4.25V6.5M13.5 2.5 7.5 8.5" />
    <path d="M12 9.5v3.25c0 .55-.45 1-1 1H3.25c-.55 0-1-.45-1-1V5c0-.55.45-1 1-1H6.5" />
  </Svg>
);

export const CopyIcon = (p: P) => (
  <Svg {...p}>
    <rect x="5.25" y="5.25" width="8.5" height="8.5" rx="1.25" />
    <path d="M10.75 5.25V3.5c0-.69-.56-1.25-1.25-1.25H3.5c-.69 0-1.25.56-1.25 1.25v6c0 .69.56 1.25 1.25 1.25h1.75" />
  </Svg>
);

export const FilesIcon = (p: P) => (
  <Svg {...p}>
    <path d="M5.25 1.75h4.5l3 3v6.5c0 .55-.45 1-1 1h-6.5c-.55 0-1-.45-1-1v-8.5c0-.55.45-1 1-1Z" />
    <path d="M9.75 1.75v3h3M2.25 4.75v8.5c0 .55.45 1 1 1h6.5" />
  </Svg>
);
