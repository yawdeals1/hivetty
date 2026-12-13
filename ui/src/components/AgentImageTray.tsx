import { useEffect, useState } from "react";
import type { AgentImage, Pane } from "../types";
import { api } from "../lib/api";
import { agentImagePath, agentImageUrl, claudeSession, useAgentImages } from "../lib/agentimages";
import { ImageIcon } from "./icons";

const SHOWN = 6;

/** How many images each pane's tray has already shown, so a remount (tab switch) doesn't
 * treat old images as new. Keyed by pane + session. */
const seen = new Map<string, number>();

/** Images Claude Code got in this pane (screenshots from tools, images you pasted), which the
 * terminal itself can only show as `[Image #N]`. A chip with the count; new images pop the
 * thumbnails open. Click one to open it in the media viewer beside the terminal. */
export function AgentImageTray({ pane }: { pane: Pane }) {
  const session = claudeSession(pane);
  const images = useAgentImages(session);
  const key = `${pane.id}/${session}`;
  const [open, setOpen] = useState(false);
  const [fresh, setFresh] = useState<number | null>(null);

  useEffect(() => {
    if (!images || !session) return;
    const before = seen.get(key);
    seen.set(key, images.length);
    // First look at this session (e.g. a resumed one): just the chip.
    if (before === undefined || images.length <= before) return;
    setOpen(true);
    setFresh(images.length - 1);
    const t = setTimeout(() => setFresh(null), 2500);
    return () => clearTimeout(t);
  }, [images, key, session]);

  if (!session || !images || images.length === 0) return null;
  const shown = images.slice(-SHOWN);
  const view = (img: AgentImage) => api.mediaOpen(agentImagePath(session, img.index), pane.id).catch((e) => console.warn("can't show image", e));

  return (
    <div className={`agent-tray ${open ? "open" : ""}`} onMouseDown={(e) => e.stopPropagation()}>
      {open && (
        <div className="agent-thumbs">
          {images.length > SHOWN && (
            <button className="agent-more" title="Open the viewer; ← → step through all of them" onClick={() => view(images[images.length - SHOWN - 1])}>
              +{images.length - SHOWN}
            </button>
          )}
          {shown.map((img) => (
            <Thumb key={img.index} session={session} img={img} fresh={fresh === img.index} onOpen={() => view(img)} />
          ))}
        </div>
      )}
      <button
        className="agent-chip"
        title={open ? "Hide images" : `${images.length} image${images.length === 1 ? "" : "s"} in this Claude session`}
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <ImageIcon size={13} />
        <span>{images.length}</span>
      </button>
    </div>
  );
}

function Thumb({ session, img, fresh, onOpen }: { session: string; img: AgentImage; fresh: boolean; onOpen: () => void }) {
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    agentImageUrl(session, img.index)
      .then((u) => live && setSrc(u))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [session, img.index]);
  const what = img.source === "pasted" ? img.label : `From ${img.label}`;
  return (
    <button className={`agent-thumb ${fresh ? "fresh" : ""}`} title={`${what} — click to view`} aria-label={`View ${what}`} onClick={onOpen}>
      {src ? <img src={src} alt="" draggable={false} /> : <span className="agent-thumb-wait" />}
      {src && (
        <span className="agent-peek" aria-hidden="true">
          <img src={src} alt="" draggable={false} />
          <span>{what}</span>
        </span>
      )}
    </button>
  );
}
