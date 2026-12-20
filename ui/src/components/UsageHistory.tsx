import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/api";
import { addTokens, fmtCost, fmtTokens, tokensTitle, totalTokens, ZERO } from "../lib/agents";
import type { HistoryAccount, Tokens, UsageHistory as History } from "../types";

const RANGES = [7, 14, 30, 90] as const;
type Metric = "tokens" | "cost";

/** Fixed categorical order (validated default slots); color follows the account, never its rank. */
const SERIES = 8;
const seriesVar = (i: number) => `var(--series-${(i % SERIES) + 1})`;

const value = (t: Tokens | undefined, m: Metric) => (!t ? 0 : m === "tokens" ? totalTokens(t) : t.cost);
const fmt = (n: number, m: Metric) => (m === "tokens" ? fmtTokens(Math.round(n)) : fmtCost(n));

function fmtDate(date: string, long = false): string {
  const [y, mo, d] = date.split("-").map(Number);
  const dt = new Date(y, mo - 1, d);
  return dt.toLocaleDateString(undefined, long ? { weekday: "short", month: "short", day: "numeric" } : { month: "short", day: "numeric" });
}

/** "+12%" / "−30%" / "new" against a previous value. */
function delta(cur: number, prev: number): { text: string; dir: "up" | "down" | "flat" } {
  if (prev <= 0) return cur > 0 ? { text: "new", dir: "up" } : { text: "—", dir: "flat" };
  const p = ((cur - prev) / prev) * 100;
  if (Math.abs(p) < 0.5) return { text: "±0%", dir: "flat" };
  return { text: `${p > 0 ? "+" : "−"}${Math.abs(p) < 10 ? Math.abs(p).toFixed(1) : Math.round(Math.abs(p))}%`, dir: p > 0 ? "up" : "down" };
}

/** Round a max up to a friendly axis top, with ~4 gridlines. */
function niceTicks(max: number): number[] {
  if (max <= 0) return [0];
  const raw = max / 4;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((f) => f * mag).find((s) => s >= raw) ?? raw;
  const out: number[] = [];
  for (let v = 0; v <= max + step * 0.999; v += step) out.push(v);
  return out;
}

/** Tokens per day, per account, with comparisons: the Agents board's History tab. */
export function UsageHistory() {
  const [hist, setHist] = useState<History | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [range, setRange] = useState<number>(14);
  const [metric, setMetric] = useState<Metric>("tokens");
  const [hidden, setHidden] = useState<Set<string>>(new Set());
  const [table, setTable] = useState(false);

  useEffect(() => {
    let live = true;
    const load = () =>
      api
        .usageHistory(90)
        .then((h) => live && setHist(h))
        .catch((e) => live && setErr(String(e)));
    void load();
    const t = setInterval(load, 60_000);
    return () => {
      live = false;
      clearInterval(t);
    };
  }, []);

  // accounts that used anything in the loaded history, in the backend's fixed order
  const accounts = useMemo(() => {
    if (!hist) return [] as (HistoryAccount & { color: string })[];
    const used = new Set(hist.days.flatMap((d) => Object.keys(d.accounts)));
    return hist.accounts.map((a, i) => ({ ...a, color: seriesVar(i) })).filter((a) => used.has(a.key));
  }, [hist]);
  const shown = accounts.filter((a) => !hidden.has(a.key));
  const days = useMemo(() => (hist ? hist.days.slice(-range) : []), [hist, range]);

  const sum = (from: number, to: number) => {
    // total of shown accounts over hist.days[from, to) counted from the end (0 = today)
    if (!hist) return ZERO;
    const all = hist.days;
    let t = ZERO;
    for (let i = Math.max(0, all.length - to); i < all.length - from; i++) for (const a of shown) if (all[i].accounts[a.key]) t = addTokens(t, all[i].accounts[a.key]);
    return t;
  };

  if (err) return <div className="board-empty"><p className="dim">Couldn't read usage history: {err}</p></div>;
  if (!hist) return <div className="board-empty"><p className="dim">Reading agent transcripts…</p></div>;
  if (accounts.length === 0)
    return (
      <div className="board-empty">
        <p>No token usage recorded yet.</p>
        <p className="dim">Usage is read from Claude Code and Codex transcripts on this computer.</p>
      </div>
    );

  const today = sum(0, 1);
  const yesterday = sum(1, 2);
  const week = sum(0, 7);
  const prevWeek = sum(7, 14);
  const rangeTotal = sum(0, range);
  const prevRange = sum(range, range * 2);
  const activeDays = days.filter((d) => shown.some((a) => value(d.accounts[a.key], metric) > 0)).length;
  const busiest = days.reduce<{ date: string; v: number } | null>((best, d) => {
    const v = shown.reduce((s, a) => s + value(d.accounts[a.key], metric), 0);
    return v > 0 && (!best || v > best.v) ? { date: d.date, v } : best;
  }, null);
  const hasPrevRange = hist.days.length >= range * 2;

  const tiles: { label: string; cur: Tokens; prev: Tokens | null; vs: string; title: string }[] = [
    { label: "Today", cur: today, prev: yesterday, vs: "vs yesterday", title: "Today" },
    { label: "Last 7 days", cur: week, prev: prevWeek, vs: "vs the 7 days before", title: "Last 7 days" },
    { label: `Last ${range} days`, cur: rangeTotal, prev: hasPrevRange ? prevRange : null, vs: `vs the ${range} days before`, title: `Last ${range} days` },
  ];

  return (
    <div className="hist">
      <div className="hist-controls">
        <div className="board-filters" role="tablist" aria-label="Range">
          {RANGES.map((r) => (
            <button key={r} role="tab" aria-selected={range === r} className={range === r ? "on" : ""} onClick={() => setRange(r)}>
              {r} days
            </button>
          ))}
        </div>
        <div className="board-filters" role="tablist" aria-label="Measure">
          <button role="tab" aria-selected={metric === "tokens"} className={metric === "tokens" ? "on" : ""} onClick={() => setMetric("tokens")}>Tokens</button>
          <button role="tab" aria-selected={metric === "cost"} className={metric === "cost" ? "on" : ""} onClick={() => setMetric("cost")} title="Estimate at API list prices">Est. cost</button>
        </div>
        <span className="spacer" />
        <button onClick={() => setTable((t) => !t)} aria-pressed={table}>{table ? "Show chart" : "Show table"}</button>
      </div>

      <div className="hist-tiles">
        {tiles.map((t) => {
          const cur = value(t.cur, metric);
          const d = t.prev ? delta(cur, value(t.prev, metric)) : null;
          return (
            <div key={t.label} className="hist-tile" title={tokensTitle(t.cur, t.title)}>
              <div className="lbl">{t.label}</div>
              <div className="big num">{fmt(cur, metric)}</div>
              {d && t.prev && (
                <div className="cmp">
                  <span className={`delta ${d.dir}`}>{d.dir === "up" ? "▲" : d.dir === "down" ? "▼" : ""} {d.text}</span> <span className="dim">{t.vs} ({fmt(value(t.prev, metric), metric)})</span>
                </div>
              )}
            </div>
          );
        })}
        <div className="hist-tile">
          <div className="lbl">Daily average</div>
          <div className="big num">{fmt(activeDays ? value(rangeTotal, metric) / activeDays : 0, metric)}</div>
          <div className="cmp dim">
            over {activeDays} active day{activeDays === 1 ? "" : "s"}
            {busiest && <> · busiest {fmtDate(busiest.date)} ({fmt(busiest.v, metric)})</>}
          </div>
        </div>
      </div>

      {accounts.length > 1 && (
        <div className="hist-legend" role="group" aria-label="Accounts">
          {accounts.map((a) => (
            <button
              key={a.key}
              className={hidden.has(a.key) ? "off" : ""}
              aria-pressed={!hidden.has(a.key)}
              title={hidden.has(a.key) ? "Show" : "Hide"}
              onClick={() =>
                setHidden((h) => {
                  const n = new Set(h);
                  if (n.has(a.key)) n.delete(a.key);
                  else if (n.size < accounts.length - 1) n.add(a.key);
                  return n;
                })
              }
            >
              <span className="sw" style={{ background: a.color }} />
              {a.name}
              <span className="dim">{a.tool === "codex" ? " · Codex" : ""}</span>
            </button>
          ))}
        </div>
      )}

      {table ? <HistoryTable days={days} accounts={shown} metric={metric} /> : <Chart days={days} accounts={shown} metric={metric} />}
    </div>
  );
}

function Chart({ days, accounts, metric }: { days: History["days"]; accounts: (HistoryAccount & { color: string })[]; metric: Metric }) {
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(800);
  const [hover, setHover] = useState<number | null>(null);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    setWidth(el.clientWidth);
    return () => ro.disconnect();
  }, []);

  const H = 240;
  const pad = { l: 52, r: 8, t: 10, b: 24 };
  const totals = days.map((d) => accounts.reduce((s, a) => s + value(d.accounts[a.key], metric), 0));
  const ticks = niceTicks(Math.max(...totals, 0));
  const top = ticks[ticks.length - 1] || 1;
  const plotW = Math.max(10, width - pad.l - pad.r);
  const plotH = H - pad.t - pad.b;
  const slot = plotW / Math.max(1, days.length);
  const barW = Math.max(3, Math.min(36, slot * 0.66));
  const y = (v: number) => pad.t + plotH - (v / top) * plotH;
  const labelEvery = Math.ceil(days.length / Math.max(1, Math.floor(plotW / 64)));

  return (
    <div className="hist-chart" ref={box} onMouseLeave={() => setHover(null)}>
      <svg width={width} height={H} role="img" aria-label={`Daily ${metric === "tokens" ? "tokens" : "estimated cost"}, last ${days.length} days`}>
        {ticks.map((t) => (
          <g key={t}>
            <line x1={pad.l} x2={width - pad.r} y1={y(t)} y2={y(t)} className={t === 0 ? "axis" : "grid"} />
            <text x={pad.l - 8} y={y(t)} dy="0.32em" textAnchor="end" className="tick">{fmt(t, metric)}</text>
          </g>
        ))}
        {days.map((d, i) => {
          const cx = pad.l + slot * i + slot / 2;
          let acc = 0;
          const segs = accounts
            .map((a) => ({ a, v: value(d.accounts[a.key], metric) }))
            .filter((s) => s.v > 0)
            .map((s, k, arr) => {
              const y0 = y(acc);
              acc += s.v;
              const y1 = y(acc);
              const last = k === arr.length - 1;
              // 2px surface gap between stacked segments; round only the data end
              const h = Math.max(0, y0 - y1 - (k > 0 ? 2 : 0));
              const r = last ? Math.min(4, barW / 2, h) : 0;
              const x0 = cx - barW / 2;
              const yTop = y1;
              const path = r > 0
                ? `M${x0},${yTop + h} V${yTop + r} Q${x0},${yTop} ${x0 + r},${yTop} H${x0 + barW - r} Q${x0 + barW},${yTop} ${x0 + barW},${yTop + r} V${yTop + h} Z`
                : `M${x0},${yTop} H${x0 + barW} V${yTop + h} H${x0} Z`;
              return <path key={s.a.key} d={path} fill={s.a.color} />;
            });
          return (
            <g key={d.date} className={hover === null || hover === i ? "" : "dimmed"}>
              {segs}
              {i % labelEvery === (days.length - 1) % labelEvery && (
                <text x={cx} y={H - 6} textAnchor="middle" className="tick">{i === days.length - 1 ? "Today" : fmtDate(d.date)}</text>
              )}
              {/* hit target: the whole column */}
              <rect x={pad.l + slot * i} y={pad.t} width={slot} height={plotH} fill="transparent" onMouseEnter={() => setHover(i)} />
            </g>
          );
        })}
      </svg>
      {hover !== null && days[hover] && (
        <Tip day={days[hover]} prev={hover > 0 ? days[hover - 1] : null} accounts={accounts} metric={metric} left={Math.min(width - 230, Math.max(0, pad.l + slot * hover + slot / 2 + 12))} />
      )}
    </div>
  );
}

function Tip({ day, prev, accounts, metric, left }: { day: History["days"][number]; prev: History["days"][number] | null; accounts: (HistoryAccount & { color: string })[]; metric: Metric; left: number }) {
  const total = accounts.reduce((s, a) => s + value(day.accounts[a.key], metric), 0);
  const prevTotal = prev ? accounts.reduce((s, a) => s + value(prev.accounts[a.key], metric), 0) : 0;
  const d = prev ? delta(total, prevTotal) : null;
  let all = ZERO;
  for (const a of accounts) if (day.accounts[a.key]) all = addTokens(all, day.accounts[a.key]);
  return (
    <div className="hist-tip" style={{ left }}>
      <div className="tip-head">{fmtDate(day.date, true)}</div>
      {accounts.map((a) => (
        <div key={a.key} className="tip-row">
          <span className="sw" style={{ background: a.color }} />
          <span className="name">{a.name}</span>
          <span className="num">{fmt(value(day.accounts[a.key], metric), metric)}</span>
        </div>
      ))}
      <div className="tip-row total">
        <span className="name">Total</span>
        <span className="num">{fmt(total, metric)}</span>
      </div>
      {d && <div className="dim">{d.text} vs the day before</div>}
      {all.messages > 0 && (
        <div className="dim">
          {all.messages} messages · in {fmtTokens(all.input)} · out {fmtTokens(all.output)} · cache {fmtTokens(all.cache_read + all.cache_write)}
        </div>
      )}
    </div>
  );
}

function HistoryTable({ days, accounts, metric }: { days: History["days"]; accounts: (HistoryAccount & { color: string })[]; metric: Metric }) {
  const rows = [...days].reverse();
  return (
    <div className="hist-table-wrap">
      <table className="hist-table">
        <thead>
          <tr>
            <th>Day</th>
            {accounts.map((a) => (
              <th key={a.key} className="num">{a.name}</th>
            ))}
            <th className="num">Total</th>
            <th className="num">vs day before</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((d, i) => {
            const total = accounts.reduce((s, a) => s + value(d.accounts[a.key], metric), 0);
            const prev = rows[i + 1];
            const prevTotal = prev ? accounts.reduce((s, a) => s + value(prev.accounts[a.key], metric), 0) : null;
            const dl = prevTotal === null ? null : delta(total, prevTotal);
            return (
              <tr key={d.date} className={total === 0 ? "dim" : ""}>
                <td>{i === 0 ? "Today" : fmtDate(d.date, true)}</td>
                {accounts.map((a) => (
                  <td key={a.key} className="num" title={d.accounts[a.key] ? tokensTitle(d.accounts[a.key], a.name) : undefined}>
                    {fmt(value(d.accounts[a.key], metric), metric)}
                  </td>
                ))}
                <td className="num strong">{fmt(total, metric)}</td>
                <td className={`num delta ${dl?.dir ?? ""}`}>{dl?.text ?? ""}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
