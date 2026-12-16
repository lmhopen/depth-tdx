/// <reference path="./depth.d.ts" />
// Volume profile of the last LOOKBACK bars on the price plot: POC, value-area edges (VAH / VAL)
// and high-volume nodes (HVN), a TypeScript port of the Pine v5 script
// "VP POC + VAH + VAL + HVN Lines".
//
// The Pine original draws each level with hline(price); TradingView only takes a constant there, so the
// script is converted to a flat plot per level. Values are the newest profile (the Pine's barstate.islast),
// repeated across the chart so they read as horizontal lines.
//
// The four tuning numbers below are this script's "inputs": edit and save, Depth reloads it.
const LOOKBACK = 120;   // bars in the profile
const BINS = 80;        // price bins
const VA_PCT = 70;      // value area, percent of the volume
const HVN_MULT = 1.6;   // HVN threshold over the average bin
const SHOW_HVN = true;
const SHOW_VA = true;
const SHOW_POC = true;
// POC + VAH + VAL and the HVN lines share the engine's 16-plot limit
const MAX_HVN = 12;

export const meta = { name: "VP POC VAH VAL HVN", overlay: true };

export default function (d: Data): Plot[] {
  const n = d.close.length;
  const lb = Math.min(LOOKBACK, n);
  if (lb < 2) return [];
  const start = n - lb;
  // the profile's price range: the highest high and lowest low of the window
  let hi = -Infinity, lo = Infinity;
  for (let i = start; i < n; i++) {
    if (Number.isFinite(d.high[i])) hi = Math.max(hi, d.high[i]);
    if (Number.isFinite(d.low[i])) lo = Math.min(lo, d.low[i]);
  }
  if (!(hi > lo)) return [];
  const step = (hi - lo) / BINS;
  // spread each bar's volume over the bins its high-low range covers, evenly
  const bins = new Float64Array(BINS);
  for (let i = start; i < n; i++) {
    const v = d.vol[i];
    if (!Number.isFinite(v) || v <= 0) continue;
    const blo = d.low[i], bhi = d.high[i];
    if (!Number.isFinite(blo) || !Number.isFinite(bhi)) continue;
    const a = Math.max(0, Math.min(BINS - 1, Math.floor((blo - lo) / step)));
    const b = Math.max(0, Math.min(BINS - 1, Math.floor((bhi - lo) / step)));
    const per = v / (b - a + 1);
    for (let k = a; k <= b; k++) bins[k] += per;
  }
  // POC: the fullest bin
  let poc = 0;
  for (let b = 1; b < BINS; b++) if (bins[b] > bins[poc]) poc = b;
  let total = 0;
  for (let b = 0; b < BINS; b++) total += bins[b];
  // value area: grow out from the POC toward the fuller neighbouring bin
  const target = total * VA_PCT / 100;
  let va = bins[poc], up = poc, dn = poc;
  while (va < target && (up < BINS - 1 || dn > 0)) {
    const vu = up < BINS - 1 ? bins[up + 1] : 0;
    const vd = dn > 0 ? bins[dn - 1] : 0;
    if (vu > vd) { up++; va += vu; } else { dn--; va += vd; }
  }
  const pocPrice = lo + (poc + 0.5) * step;
  const vah = lo + (up + 1) * step;
  const val = lo + dn * step;
  // one horizontal line, repeated over every bar
  const flat = (v: number) => {
    const o = new Float64Array(n).fill(NaN);
    for (let i = 0; i < n; i++) o[i] = v;
    return o;
  };
  const out: Plot[] = [];
  if (SHOW_POC) out.push(plot(flat(pocPrice), { title: "POC", tag: "成交密集峰 POC", color: "#e6c200", width: 2 }));
  if (SHOW_VA) {
    out.push(plot(flat(vah), { title: "VAH", tag: "价值区上沿 VAH", color: "#e2524d", style: "dash" }));
    out.push(plot(flat(val), { title: "VAL", tag: "价值区下沿 VAL", color: "#3bb273", style: "dash" }));
  }
  if (SHOW_HVN) {
    const avg = total / BINS;
    let k = 0;
    for (let b = 1; b < BINS - 1 && k < MAX_HVN; b++) {
      if (bins[b] > avg * HVN_MULT && bins[b] > bins[b - 1] && bins[b] > bins[b + 1]) {
        k++;
        out.push(plot(flat(lo + (b + 0.5) * step), { title: `HVN ${k}`, tag: `高成交量节点 HVN${k}`, color: "#f0a030", style: "dot" }));
      }
    }
  }
  return out;
}
