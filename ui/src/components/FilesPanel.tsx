import { useCallback, useEffect, useRef, useState } from "react";
import type { FsEntry } from "../types";
import { api } from "../lib/api";
import { activeWorkspace, basename, shortPath, useStore } from "../state/store";
import { CodeIcon, FileIcon as PlainFileIcon, FilmIcon, FolderIcon, FolderOpenIcon, ImageIcon, NoteIcon } from "./icons";
import { explorerRoot, extOf, mediaKind, openFile, openFolder, parentDir } from "../lib/files";

const REFRESH_MS = 3000;

type Menu = { x: number; y: number; entry: FsEntry } | null;

/** File explorer for the active workspace's folder. Images, video and audio open in a media
 * pane; other files open in the editor. */
export function FilesPanel() {
  const model = useStore((s) => s.model);
  const ws = activeWorkspace(model);
  const root = explorerRoot(model, ws);
  const [children, setChildren] = useState<Record<string, FsEntry[] | { error: string }>>({});
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [showHidden, setShowHidden] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
  const [menu, setMenu] = useState<Menu>(null);
  const expandedRef = useRef(expanded);
  expandedRef.current = expanded;

  const load = useCallback((dir: string) => {
    api
      .fsList(dir)
      .then((list) =>
        setChildren((c) => {
          const prev = c[dir];
          // skip the re-render when nothing changed (the poll runs every few seconds)
          if (Array.isArray(prev) && prev.length === list.length && prev.every((e, i) => e.path === list[i].path && e.mtime === list[i].mtime && e.size === list[i].size)) return c;
          return { ...c, [dir]: list };
        }),
      )
      .catch((e) => setChildren((c) => ({ ...c, [dir]: { error: String(e) } })));
  }, []);

  // New root: start collapsed.
  useEffect(() => {
    setExpanded(new Set());
    setChildren({});
    setSelected(null);
    if (root) load(root);
  }, [root, load]);

  // Keep what's on screen fresh (agents create and delete files all the time).
  useEffect(() => {
    if (!root) return;
    const t = setInterval(() => {
      if (document.hidden) return;
      load(root);
      expandedRef.current.forEach(load);
    }, REFRESH_MS);
    return () => clearInterval(t);
  }, [root, load]);

  // Native browser panes draw above HTML: hide them while our context menu is open.
  useEffect(() => {
    useStore.getState().set({ menuOpen: menu !== null });
    if (!menu) return;
    const close = () => setMenu(null);
    window.addEventListener("pointerdown", close);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("pointerdown", close);
      window.removeEventListener("blur", close);
      useStore.getState().set({ menuOpen: false });
    };
  }, [menu]);

  const toggle = (dir: string) => {
    setExpanded((s) => {
      const n = new Set(s);
      if (n.has(dir)) n.delete(dir);
      else {
        n.add(dir);
        load(dir);
      }
      return n;
    });
  };

  const setRoot = (path: string | null) => ws && api.workspaceSetFolder(ws.id, path).catch((e) => window.alert(String(e)));

  const changeFolder = async () => {
    if (!ws) return openFolder();
    const dir = await api.pickFolder("Show folder in explorer", root ?? undefined);
    if (dir) setRoot(dir);
  };

  const close = () => useStore.getState().set({ filesOpen: false });

  const renderDir = (dir: string, depth: number): React.ReactNode => {
    const list = children[dir];
    if (!list) return depth === 0 ? <div className="files-empty">Loading…</div> : null;
    if (!Array.isArray(list)) return <div className="files-error" style={{ paddingLeft: 10 + depth * 14 }}>{list.error}</div>;
    const shown = showHidden ? list : list.filter((e) => !e.hidden);
    if (!shown.length && depth === 0) return <div className="files-empty">This folder is empty.</div>;
    return shown.map((e) => {
      const open = e.dir && expanded.has(e.path);
      return (
        <div key={e.path}>
          <div
            className={`files-row ${selected === e.path ? "sel" : ""} ${e.hidden ? "hidden-file" : ""}`}
            style={{ paddingLeft: 6 + depth * 14 }}
            role="treeitem"
            aria-expanded={e.dir ? open : undefined}
            aria-selected={selected === e.path}
            tabIndex={0}
            title={e.path}
            onClick={() => {
              setSelected(e.path);
              if (e.dir) toggle(e.path);
              else void openFile(e.path);
            }}
            onKeyDown={(ev) => {
              if (ev.key === "Enter") {
                ev.preventDefault();
                if (e.dir) toggle(e.path);
                else void openFile(e.path);
              }
            }}
            onContextMenu={(ev) => {
              ev.preventDefault();
              setSelected(e.path);
              setMenu({ x: ev.clientX, y: ev.clientY, entry: e });
            }}
          >
            <span className="files-twisty">{e.dir ? (open ? "▾" : "▸") : ""}</span>
            <FileIcon entry={e} open={open} />
            <span className="files-name">{e.name}</span>
          </div>
          {open && renderDir(e.path, depth + 1)}
        </div>
      );
    });
  };

  const up = root ? parentDir(root) : null;

  return (
    <aside className="files-panel" aria-label="File explorer">
      <div className="files-head">
        <span className="files-title" title={root ?? ""}>{root ? basename(root) : "Files"}</span>
        <button title="Parent folder" aria-label="Parent folder" disabled={!up || !ws} onClick={() => up && setRoot(up)}>↑</button>
        <button title="Show another folder here" aria-label="Change folder" onClick={changeFolder}><FolderOpenIcon /></button>
        <button title="Refresh" aria-label="Refresh" disabled={!root} onClick={() => { if (root) { load(root); expanded.forEach(load); } }}>⟳</button>
        <button title={showHidden ? "Hide hidden files" : "Show hidden files"} aria-label="Toggle hidden files" aria-pressed={showHidden} className={showHidden ? "on" : ""} onClick={() => setShowHidden((v) => !v)}>.*</button>
        <button title="Close (Ctrl+Shift+E)" aria-label="Close file explorer" onClick={close}>×</button>
      </div>
      {root && <div className="files-path" title={root}><bdi dir="ltr">{shortPath(root)}</bdi></div>}
      <div className="files-tree" role="tree">
        {root ? (
          renderDir(root, 0)
        ) : (
          <div className="files-empty">
            <p>No folder for this workspace yet.</p>
            <button className="files-open" onClick={() => openFolder()}>Open folder…</button>
          </div>
        )}
      </div>
      {menu && <EntryMenu menu={menu} root={root} onClose={() => setMenu(null)} onSetRoot={setRoot} />}
    </aside>
  );
}

function EntryMenu({ menu, root, onClose, onSetRoot }: { menu: NonNullable<Menu>; root: string | null; onClose: () => void; onSetRoot: (p: string) => void }) {
  const e = menu.entry;
  const dir = e.dir ? e.path : parentDir(e.path);
  const rel = root && e.path.toLowerCase().startsWith(root.toLowerCase()) ? e.path.slice(root.length).replace(/^[\\/]/, "") : e.path;
  const item = (label: string, run: () => unknown) => (
    <div
      className="menu-item"
      onPointerDown={(ev) => ev.stopPropagation()}
      onClick={() => {
        onClose();
        void run();
      }}
    >
      {label}
    </div>
  );
  // keep the menu inside the window
  const style = { left: Math.min(menu.x, window.innerWidth - 230), top: Math.min(menu.y, window.innerHeight - 260) };
  return (
    <div className="menu files-menu" style={style} onPointerDown={(ev) => ev.stopPropagation()}>
      {!e.dir && item(mediaKind(e.path) ? "View" : "Open in editor", () => openFile(e.path))}
      {!e.dir && item("Open with default app", () => api.openPath(e.path))}
      {dir && item("New terminal here", () => api.terminalHere(dir))}
      {e.dir && item("Open as workspace", () => api.openFolderWorkspace(e.path))}
      {e.dir && item("Show this folder in explorer", () => onSetRoot(e.path))}
      {item("Show in File Explorer", () => api.revealPath(e.path))}
      {item("Copy path", () => navigator.clipboard.writeText(e.path))}
      {rel !== e.path && item("Copy relative path", () => navigator.clipboard.writeText(rel))}
    </div>
  );
}

const CODE = ["ts", "tsx", "js", "jsx", "mjs", "cjs", "rs", "py", "go", "java", "kt", "c", "h", "cpp", "hpp", "cs", "rb", "php", "swift", "lua", "sh", "ps1", "bat", "cmd", "css", "scss", "html", "vue", "svelte", "sql", "json", "jsonc", "toml", "yaml", "yml", "xml"];

function FileIcon({ entry, open }: { entry: FsEntry; open?: boolean }) {
  if (entry.dir) return <span className="files-icon dir">{open ? <FolderOpenIcon /> : <FolderIcon />}</span>;
  const m = mediaKind(entry.path);
  if (m === "image") return <span className="files-icon image"><ImageIcon /></span>;
  if (m === "video") return <span className="files-icon video"><FilmIcon /></span>;
  if (m === "audio") return <span className="files-icon audio"><NoteIcon /></span>;
  if (CODE.includes(extOf(entry.path))) return <span className="files-icon code"><CodeIcon /></span>;
  return <span className="files-icon file"><PlainFileIcon /></span>;
}
