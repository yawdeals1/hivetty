// asciicast (v2 and v3) parsing for the replay viewer.

export interface Cast {
  cols: number;
  rows: number;
  title?: string;
  /** [seconds from start, code, data] */
  events: [number, string, string][];
  duration: number;
}

export function parseCast(text: string): Cast {
  const lines = text.split(/\r?\n/).filter((l) => l.trim());
  if (!lines.length) throw new Error("empty recording");
  const h = JSON.parse(lines[0]);
  const v3 = h.version === 3;
  if (h.version !== 2 && !v3) throw new Error(`unsupported asciicast version ${h.version}`);
  const cols = v3 ? h.term?.cols : h.width;
  const rows = v3 ? h.term?.rows : h.height;
  const events: [number, string, string][] = [];
  let t = 0;
  for (const l of lines.slice(1)) {
    if (l.startsWith("#")) continue; // v3 comments
    let e: unknown;
    try {
      e = JSON.parse(l);
    } catch {
      continue; // a recording cut off mid-line
    }
    if (!Array.isArray(e) || e.length < 3) continue;
    t = v3 ? t + Number(e[0]) : Number(e[0]);
    events.push([t, String(e[1]), String(e[2])]);
  }
  return { cols: cols || 80, rows: rows || 24, title: h.title, events, duration: events.length ? events[events.length - 1][0] : 0 };
}

export const IDLE_CAP = 2; // seconds: long pauses play as this

/** Event times with idle gaps capped, so playback and the progress bar skip dead air. */
export function compressTimes(events: Cast["events"]): number[] {
  const out: number[] = [];
  let prev = 0;
  let acc = 0;
  for (const [t] of events) {
    acc += Math.min(IDLE_CAP, Math.max(0, t - prev));
    prev = t;
    out.push(acc);
  }
  return out;
}

