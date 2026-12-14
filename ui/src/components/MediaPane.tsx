import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Pane } from "../types";
import { api } from "../lib/api";
import { basename, useStore } from "../state/store";
import { CopyIcon, ExternalIcon, RevealIcon } from "./icons";
import { fileUrl, formatSize, mediaKind, parentDir } from "../lib/files";
import { disposePlayer, mountPlayer, parkPlayer } from "../lib/mediaplayers";
import { agentImagePath, agentImageUrl, copyAgentImage, parseAgentImagePath, useAgentImages } from "../lib/agentimages";

const ZOOMS = [0.1, 0.25, 0.5, 0.75, 1, 1.5, 2, 3, 4, 6, 8, 12, 16];
const POLL_MS = 1500;

/** Images, video and audio shown inside Hivetty. Reloads when the file changes on disk (an agent
 * re-rendering a screenshot), and steps through the other media files in the same folder.
 * Also shows images from a Claude Code transcript (`agent-image://`), straight from memory,
 * stepping through the other images of that session. */
export function MediaPane({ pane, focused, multi }: { pane: Pane; focused: boolean; multi: boolean }) {
  const path = pane.kind.type === "media" ? pane.kind.path : "";
  const agent = useMemo(() => parseAgentImagePath(path), [path]);
  const kind = agent ? "image" : mediaKind(path);
  const dir = agent ? null : parentDir(path);
  const agentImages = useAgentImages(agent?.session);
  const agentMeta = agent ? agentImages?.find((i) => i.index === agent.index) : undefined;
  const [agentSrc, setAgentSrc] = useState("");
  const overlay = useStore((s) => s.overlay);
  const flash = useStore((s) => s.flashPane === pane.id);
  const root = useRef<HTMLDivElement>(null);
  const view = useRef<HTMLDivElement>(null);
  const [version, setVersion] = useState(0);
  const [missing, setMissing] = useState(false);
  const [size, setSize] = useState<number | null>(null);
  const [dims, setDims] = useState<{ w: number; h: number } | null>(null);
  const [zoom, setZoom] = useState<number | "fit">("fit");
  const [siblings, setSiblings] = useState<string[]>([]);
  const [copied, setCopied] = useState(false);

  // New file: back to fit, forget the old dimensions.
  useEffect(() => {
    setZoom("fit");
    setDims(null);
    setMissing(false);
    setVersion(0);
  }, [path]);

  // Transcript image: decode it (cached) instead of loading a file.
  useEffect(() => {
    if (!agent) return;
    let live = true;
    setAgentSrc("");
    agentImageUrl(agent.session, agent.index)
      .then((u) => live && setAgentSrc(u))
      .catch(() => live && setMissing(true));
    return () => {
      live = false;
    };
  }, [agent]);

  // The session's other images, for previous/next.
  useEffect(() => {
    if (agent && agentImages) setSiblings(agentImages.map((i) => agentImagePath(agent.session, i.index)));
  }, [agent, agentImages]);

  // Other media in the folder, for previous/next.
  useEffect(() => {
    if (!dir) return;
    let live = true;
    api
      .fsList(dir)
      .then((list) => live && setSiblings(list.filter((e) => !e.dir && mediaKind(e.path)).map((e) => e.path)))
      .catch(() => live && setSiblings([]));
    return () => {
      live = false;
    };
  }, [dir, missing]);

  // Watch the file: reload when it changes, notice when it's gone.
  useEffect(() => {
    if (agent) return;
    let live = true;
    let last = -1;
    const check = () => {
      if (document.hidden) return;
      api.fsStat(path).then((s) => {
        if (!live) return;
        setMissing(!s.exists);
        setSize(s.exists ? s.size : null);
        if (s.exists && last !== -1 && s.mtime !== last) setVersion(s.mtime);
        last = s.exists ? s.mtime : last;
      });
    };
    check();
    const t = setInterval(check, POLL_MS);
    return () => {
      live = false;
      clearInterval(t);
    };
  }, [path, agent]);

  useEffect(() => {
    if (focused && !overlay) root.current?.focus({ preventScroll: true });
  }, [focused, overlay]);

  const index = siblings.findIndex((p) => p.toLowerCase() === path.toLowerCase());
  const step = (d: number) => {
    if (siblings.length < 2) return;
    const i = index < 0 ? 0 : (index + d + siblings.length) % siblings.length;
    api.mediaShow(pane.id, siblings[i]);
  };

  // zoom relative to the fitted scale so the steps feel even from "fit"
  const fitScale = () => {
    const el = view.current;
    if (!el || !dims) return 1;
    return Math.min(1, (el.clientWidth - 16) / dims.w, (el.clientHeight - 16) / dims.h);
  };
  const zoomBy = (dir: 1 | -1) => {
    const cur = zoom === "fit" ? fitScale() : zoom;
    const next = dir > 0 ? ZOOMS.find((z) => z > cur + 1e-3) : [...ZOOMS].reverse().find((z) => z < cur - 1e-3);
    if (next) setZoom(next);
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    const k = e.key;
    if (k === "ArrowRight" || k === "PageDown" || (k === " " && kind === "image")) step(1);
    else if (k === "ArrowLeft" || k === "PageUp") step(-1);
    else if (k === "Home" && siblings.length) api.mediaShow(pane.id, siblings[0]);
    else if (k === "End" && siblings.length) api.mediaShow(pane.id, siblings[siblings.length - 1]);
    else if ((k === "+" || k === "=") && kind === "image") zoomBy(1);
    else if (k === "-" && kind === "image") zoomBy(-1);
    else if (k === "0" && kind === "image") setZoom("fit");
    else if (k === "1" && kind === "image") setZoom(1);
    else return;
    e.preventDefault();
  };

  // drag to pan when zoomed in
  const onPointerDown = (e: React.PointerEvent) => {
    const el = view.current;
    if (!el || e.button !== 0 || kind !== "image" || zoom === "fit") return;
    const sx = e.clientX + el.scrollLeft;
    const sy = e.clientY + el.scrollTop;
    el.setPointerCapture(e.pointerId);
    el.classList.add("panning");
    const move = (ev: PointerEvent) => {
      el.scrollLeft = sx - ev.clientX;
      el.scrollTop = sy - ev.clientY;
    };
    const up = () => {
      el.classList.remove("panning");
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
  };

  const onWheel = (e: React.WheelEvent) => {
    if (kind !== "image" || !e.ctrlKey) return;
    e.preventDefault();
    zoomBy(e.deltaY < 0 ? 1 : -1);
  };

  const src = useMemo(() => (agent ? agentSrc : path ? fileUrl(path, version) : ""), [agent, agentSrc, path, version]);
  const player = useRef<HTMLDivElement>(null);
  const playable = !missing && (kind === "video" || kind === "audio") ? kind : null;

  // Video / audio: a long-lived element (see mediaplayers.ts), so leaving this workspace or tab
  // doesn't stop it or send it back to the start. A layout effect: the element must be parked
  // in the same task the view is removed in, or the browser pauses it.
  useLayoutEffect(() => {
    const box = player.current;
    if (!playable || !box || !src) return;
    const el = mountPlayer(pane.id, playable, src, box);
    const meta = () => {
      if (el instanceof HTMLVideoElement && el.videoWidth) setDims({ w: el.videoWidth, h: el.videoHeight });
    };
    meta();
    el.addEventListener("loadedmetadata", meta);
    return () => {
      el.removeEventListener("loadedmetadata", meta);
      parkPlayer(pane.id, box);
    };
  }, [pane.id, playable, src]);

  // Now showing an image (or nothing): let the old player go.
  useEffect(() => {
    if (!playable) disposePlayer(pane.id);
  }, [pane.id, playable]);
  const name = agent ? (agentMeta ? (agentMeta.source === "pasted" ? agentMeta.label : `From ${agentMeta.label}`) : "Claude image") : basename(path);
  const shownSize = agent ? (agentMeta?.size ?? null) : size;
  const pct = zoom === "fit" ? `Fit ${dims ? Math.round(fitScale() * 100) : 100}%` : `${Math.round(zoom * 100)}%`;
  const cls = ["pane", "media-pane", focused && multi ? "focused" : "", flash ? "flash" : ""].join(" ");

  return (
    <div
      ref={root}
      className={cls}
      data-pane-id={pane.id}
      tabIndex={0}
      aria-label={`Media viewer: ${name}`}
      onKeyDown={onKey}
      onMouseDown={() => {
        if (!focused) api.focusPane(pane.id);
      }}
    >
      <div className="media-bar">
        <button title="Previous (←)" aria-label="Previous file" disabled={siblings.length < 2} onClick={() => step(-1)}>‹</button>
        <button title="Next (→)" aria-label="Next file" disabled={siblings.length < 2} onClick={() => step(1)}>›</button>
        <span className="media-name" title={path}>{name}</span>
        <span className="media-meta">
          {index >= 0 && siblings.length > 1 && `${index + 1} / ${siblings.length}`}
          {dims && ` · ${dims.w}×${dims.h}`}
          {shownSize !== null && ` · ${formatSize(shownSize)}`}
        </span>
        <span className="media-spacer" />
        {kind === "image" && (
          <>
            <button title="Zoom out (-)" aria-label="Zoom out" onClick={() => zoomBy(-1)}>−</button>
            <button className="media-zoom" title="Fit to pane (0) / actual size (1)" onClick={() => setZoom(zoom === "fit" ? 1 : "fit")}>{pct}</button>
            <button title="Zoom in (+)" aria-label="Zoom in" onClick={() => zoomBy(1)}>+</button>
          </>
        )}
        {agent ? (
          <button
            title={copied ? "Copied" : "Copy image"}
            aria-label="Copy image"
            onClick={() =>
              copyAgentImage(agent.session, agent.index)
                .then(() => {
                  setCopied(true);
                  setTimeout(() => setCopied(false), 1200);
                })
                .catch((e) => console.warn("copy image failed", e))
            }
          >
            {copied ? "✓" : <CopyIcon />}
          </button>
        ) : (
          <>
            <button
              title={copied ? "Copied" : "Copy path"}
              aria-label="Copy path"
              onClick={() => {
                navigator.clipboard.writeText(path);
                setCopied(true);
                setTimeout(() => setCopied(false), 1200);
              }}
            >
              {copied ? "✓" : <CopyIcon />}
            </button>
            <button title="Show in File Explorer" aria-label="Show in File Explorer" onClick={() => api.revealPath(path)}><RevealIcon /></button>
            <button title="Open with the default app" aria-label="Open with the default app" onClick={() => api.openPath(path)}><ExternalIcon /></button>
          </>
        )}
        <button title="Close (Ctrl+Shift+W)" aria-label="Close media pane" onClick={() => api.closePane(pane.id)}>×</button>
      </div>
      <div
        ref={view}
        className={`media-view ${kind ?? ""} ${zoom === "fit" ? "fit" : "zoomed"}`}
        onPointerDown={onPointerDown}
        onWheel={onWheel}
        onDoubleClick={() => kind === "image" && setZoom(zoom === "fit" ? 1 : "fit")}
      >
        {missing ? (
          <div className="media-missing">
            <p>{name} isn't there anymore.</p>
            {!agent && <p className="dim">{path}</p>}
          </div>
        ) : kind === "image" ? (
          <img
            key={path}
            src={src || undefined}
            alt={name}
            draggable={false}
            style={zoom === "fit" || !dims ? undefined : { width: dims.w * zoom, height: dims.h * zoom }}
            onLoad={(e) => setDims({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })}
          />
        ) : kind === "video" ? (
          <div ref={player} className="media-player video" />
        ) : kind === "audio" ? (
          <div className="media-audio">
            <div className="media-audio-name">♪ {name}</div>
            <div ref={player} className="media-player audio" />
          </div>
        ) : (
          <div className="media-missing">Can't show this kind of file.</div>
        )}
      </div>
    </div>
  );
}
