/// <reference path="./depth.d.ts" />
// Delta and CVD — TypeScript port of the Pine Script v6 indicator "Delta and CVD" (Alpha_Wizard).
// Delta bars and a CVD line share one sub-pane. Like the Pine, the CVD line is mapped onto the delta
// bars' range (±span, span = 0.96 · max |delta|), so it never buries the bars.
//
// The Pine's inputs are the constants below: edit and save, Depth reloads the script.
const DELTA_SOURCE = "Taker";   // "Taker" (Depth's buy - sell, what the Pine's Intrabar asks for) | "Candle geometry"
const ANCHOR = "Visible range"; // "Visible range" (last LOOK bars) | "Session" (UTC day) | "Continuous"
const LOOK = 120;               // bars the "Visible range" anchor and the CVD scale look at (about a screenful)
const SHOW_CVD = true;          // the Pine's "Show CVD line"

const C_GOLD = "#ffd23f";
const DAY_MS = 86_400_000;

export const meta = { name: "Delta and CVD" };

export default function (d: Data): Plot[] {
  const n = d.close.length;
  if (n === 0) return [];
  const delta = new Float64Array(n);
  for (let i = 0; i < n; i++) {
    const hi = d.high[i], lo = d.low[i], c = d.close[i];
    // Depth carries the taker split: buy - sell is the bar's delta directly. Bars without it (history
    // where the venue publishes no aggressor side) use the Pine's Candle geometry fallback.
    let v = NaN;
    if (DELTA_SOURCE === "Taker" && d.buy[i] + d.sell[i] > 0) v = d.buy[i] - d.sell[i];
    if (!Number.isFinite(v)) {
      const vol = Number.isFinite(d.vol[i]) ? d.vol[i] : 0;
      const frac = Number.isFinite(hi) && Number.isFinite(lo) && hi > lo ? (c - lo) / (hi - lo) : 0.5;
      v = vol * (2 * frac - 1);
    }
    delta[i] = Number.isFinite(v) ? v : 0;
  }

  // Anchored running CVD. The Pine's "Visible range" resets at the first visible bar; a script cannot
  // see the chart's viewport, so the last LOOK bars stand in for it.
  const w0 = Math.max(0, n - LOOK);
  const cvd = new Float64Array(n);
  let run = 0;
  for (let i = 0; i < n; i++) {
    const reset = ANCHOR === "Session" ? i === 0 || Math.floor(d.t[i] / DAY_MS) !== Math.floor(d.t[i - 1] / DAY_MS)
      : ANCHOR === "Visible range" ? i === w0 : false;
    if (reset) run = 0;
    run += delta[i];
    cvd[i] = run;
  }

  // The window's delta scale and the CVD line mapped into it (NaN before the window).
  let mad = 0, cmin = Infinity, cmax = -Infinity;
  for (let i = w0; i < n; i++) {
    mad = Math.max(mad, Math.abs(delta[i]));
    cmin = Math.min(cmin, cvd[i]);
    cmax = Math.max(cmax, cvd[i]);
  }
  if (!(mad > 0)) mad = 1e-9;
  if (!(cmax - cmin > 1e-9)) { cmax += 1; cmin -= 1; }
  const span = mad * 0.96;
  const line = new Float64Array(n).fill(NaN);
  const shown = new Float64Array(n).fill(NaN);
  for (let i = w0; i < n; i++) {
    shown[i] = cvd[i];
    if (SHOW_CVD) line[i] = (cvd[i] - cmin) / (cmax - cmin) * 2 * span - span;
  }

  // Delta bars use the pane's up / down colouring (the Pine's translucent Buy / Sell colours are not
  // available to a scripted histogram). CVD stays in the legend and data window via NODRAW.
  const out: Plot[] = [plot(delta, { title: "Delta", style: "hist" , barWidth: 2 })];
  if (SHOW_CVD) out.push(plot(line, { title: "CVD 线", color: C_GOLD, width: 2 }));
  out.push(plot(shown, { title: "CVD", color: C_GOLD, nodraw: true }));
  return out;
}
