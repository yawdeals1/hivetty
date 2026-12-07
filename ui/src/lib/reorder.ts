// Drag-to-reorder with pointer events. HTML5 drag and drop is unusable here: on Windows the
// Tauri webview's native file-drop handler (used for dropping files onto terminals) swallows
// in-page dragover/drop events.

import { useCallback, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";

const THRESHOLD = 5;

export interface ReorderState {
  /** Index being dragged, once the pointer has moved past the threshold. */
  from: number | null;
  /** Insertion slot 0..=count under the pointer. */
  slot: number | null;
}

/**
 * Items carry `data-reorder-index={i}` inside the container `ref`. `onMove(from, to)` gets the
 * final index for the moved item (already adjusted for its removal).
 */
export function useReorder(axis: "x" | "y", onMove: (from: number, to: number) => void) {
  const container = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<ReorderState>({ from: null, slot: null });

  const slotAt = useCallback(
    (clientX: number, clientY: number): number => {
      const items = [...(container.current?.querySelectorAll<HTMLElement>("[data-reorder-index]") ?? [])];
      for (let i = 0; i < items.length; i++) {
        const r = items[i].getBoundingClientRect();
        const mid = axis === "x" ? r.left + r.width / 2 : r.top + r.height / 2;
        if ((axis === "x" ? clientX : clientY) < mid) return i;
      }
      return items.length;
    },
    [axis],
  );

  const onPointerDown = useCallback(
    (index: number, e: ReactPointerEvent<HTMLElement>) => {
      if (e.button !== 0) return;
      const t = e.target as HTMLElement;
      if (t.closest("button, input, textarea, select, a")) return;
      const el = e.currentTarget;
      const sx = e.clientX;
      const sy = e.clientY;
      let dragging = false;
      let slot = index;

      const move = (ev: PointerEvent) => {
        if (!dragging) {
          if (Math.abs(ev.clientX - sx) < THRESHOLD && Math.abs(ev.clientY - sy) < THRESHOLD) return;
          dragging = true;
          try {
            el.setPointerCapture(ev.pointerId);
          } catch {
            /* pointer already released */
          }
          document.body.classList.add("reordering");
        }
        slot = slotAt(ev.clientX, ev.clientY);
        setState({ from: index, slot });
      };
      const end = (ev: PointerEvent) => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", end);
        window.removeEventListener("pointercancel", end);
        document.body.classList.remove("reordering");
        setState({ from: null, slot: null });
        if (!dragging) return;
        // The click that follows a drag must not activate the item.
        const swallow = (c: MouseEvent) => c.stopPropagation();
        window.addEventListener("click", swallow, { capture: true, once: true });
        setTimeout(() => window.removeEventListener("click", swallow, true), 0);
        if (ev.type === "pointercancel") return;
        const to = slot > index ? slot - 1 : slot;
        if (to !== index) onMove(index, to);
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", end);
      window.addEventListener("pointercancel", end);
    },
    [onMove, slotAt],
  );

  /** Class for item `i`: the dragged item, and the drop marker before/after it. */
  const itemClass = (i: number, count: number): string => {
    const { from, slot } = state;
    if (from === null || slot === null) return "";
    const cls: string[] = [];
    if (i === from) cls.push("reorder-dragging");
    const noop = slot === from || slot === from + 1;
    if (!noop && slot === i) cls.push("drop-before");
    if (!noop && slot === count && i === count - 1) cls.push("drop-after");
    return cls.join(" ");
  };

  return { container, onPointerDown, itemClass, active: state.from !== null };
}
