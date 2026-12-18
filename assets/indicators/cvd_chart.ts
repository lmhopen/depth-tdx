/// <reference path="./depth.d.ts" />
// CVD - Cumulative Volume Delta (Chart) — TypeScript port of the TradingView Pine Script v6
// indicator of the same name (overlay). Depth offers no lower-timeframe request; its bars already
// carry the taker split (d.buy / d.sell), which is what the Pine's intrabar up/down volume
// estimates. This port keeps what a scripted overlay can draw: the anchored CVD curve (one colour;
// Depth plots have a single colour, the Pine switches lime / fuchsia at zero), cumulative or
// per-bar, in volume delta or delta percent, with the reset rules.
//
// An overlay plot must speak prices, so the curve is mapped into the bottom ZONE_PCT of the last
// LOOK bars' price range (the Pine's zone scaling, fitted on the chart instead of below it).
//
// The Pine's inputs are the constants below: edit and save, Depth reloads the script.
const RESET = "Stepped higher timeframe"; // "None" | "Stepped higher timeframe" | "Beginning of session" | "First visible bar" | "Fixed higher timeframe" | "Fixed time" ("On trend changes" is not supported)
const FIXED_TF = "D";          // for "Fixed higher timeframe": "60" (minutes) | "4H" | "1D" | "1W" | "1M" | "12M"
const FIXED_TIME = "09:30";    // for "Fixed time": UTC HH:MM, intraday charts only
const CALC = "Volume delta";   // "Volume delta" | "Volume delta percent"
const CUMULATIVE = true;       // false: each bar's own delta instead of the running CVD
const LOOK = 120;              // bars in the display window (stands in for the Pine's visible range)
const ZONE_PCT = 60;           // % of the window's price range the CVD curve may cover, from the bottom
const LINE_COLOR = "#ffd23f";
const DAY_MS = 86_400_000;
const WEEK_MS = 7 * DAY_MS;

export const meta = { name: "CVD - Cumulative Volume Delta (Chart)", overlay: true };

export default function (d: Data): Plot[] {
  const n = d.close.length;
  if (n < 2) return [];

  // per-bar delta and total volume: taker split when Depth has it, else the Pine's candle geometry
  const delta = new Float64Array(n);
  const total = new Float64Array(n);
  for (let i = 0; i < n; i++) {
    const buy = d.buy[i], sell = d.sell[i], vol = d.vol[i];
    if (Number.isFinite(buy) && Number.isFinite(sell) && buy + sell > 0) {
      delta[i] = buy - sell;
      total[i] = Number.isFinite(vol) && vol > 0 ? vol : buy + sell;
      continue;
    }
    const hi = d.high[i], lo = d.low[i], c = d.close[i];
    const frac = Number.isFinite(hi) && Number.isFinite(lo) && hi > lo && Number.isFinite(c) ? (c - lo) / (hi - lo) : 0.5;
    const v = Number.isFinite(vol) ? vol : 0;
    delta[i] = v * (2 * frac - 1);
    total[i] = v;
  }
  const usePct = CALC === "Volume delta percent";
  const barDelta = new Float64Array(n);
  for (let i = 0; i < n; i++) barDelta[i] = usePct ? (total[i] > 0 ? delta[i] / total[i] : 0) : delta[i];

  // chart timeframe: median gap between consecutive bars
  const gaps: number[] = [];
  for (let i = 1; i < n; i++) {
    const g = d.t[i] - d.t[i - 1];
    if (Number.isFinite(g) && g > 0) gaps.push(g);
  }
  gaps.sort((a, b) => a - b);
  const tfMs = gaps.length ? gaps[gaps.length >> 1] : 0;

  const parseTf = (spec: string): { unit: string; k: number } | null => {
    const s = spec.trim().toUpperCase();
    if (/^\d+$/.test(s)) return { unit: "min", k: parseInt(s, 10) };
    const m = /^(\d*)([HDWMY])$/.exec(s);
    if (!m) return null;
    const k = m[1] ? parseInt(m[1], 10) : 1;
    if (m[2] === "H") return { unit: "min", k: k * 60 };
    if (m[2] === "D") return { unit: "day", k };
    if (m[2] === "W") return { unit: "week", k };
    if (m[2] === "M") return k % 12 === 0 ? { unit: "year", k: k / 12 } : { unit: "month", k };
    return { unit: "year", k };
  };
  const bucketOf = (t: number, unit: string, k: number): number => {
    if (unit === "min") return Math.floor(t / (k * 60_000));
    if (unit === "day") return Math.floor(t / (k * DAY_MS));
    if (unit === "week") return Math.floor((t + 3 * DAY_MS) / (k * WEEK_MS)); // weeks start on Monday, UTC
    const dt = new Date(t);
    if (unit === "month") return Math.floor((dt.getUTCFullYear() * 12 + dt.getUTCMonth()) / k);
    return Math.floor(dt.getUTCFullYear() / k);
  };
  const htfStep = (ms: number): string => {
    if (ms <= 60_000) return "60";
    if (ms < 3 * 3_600_000) return "1D";
    if (ms <= 12 * 3_600_000) return "1W";
    if (ms < 7 * DAY_MS) return "1M";
    return "12M";
  };

  // reset bars (the first bar of each segment; bar 0 opens the first segment)
  const reset = new Uint8Array(n);
  if (RESET === "Stepped higher timeframe" || RESET === "Fixed higher timeframe") {
    const spec = RESET === "Stepped higher timeframe" ? (tfMs > 0 ? htfStep(tfMs) : "") : FIXED_TF;
    const p = spec ? parseTf(spec) : null;
    if (p) {
      let prev = NaN;
      for (let i = 0; i < n; i++) {
        const t = d.t[i];
        if (!Number.isFinite(t)) continue;
        const key = bucketOf(t, p.unit, p.k);
        if (i > 0 && Number.isFinite(prev) && key !== prev) reset[i] = 1;
        prev = key;
      }
    }
  } else if (RESET === "Beginning of session") {
    // regular sessions are not exposed: intraday bars reset at the UTC day boundary
    if (tfMs > 0 && tfMs < DAY_MS) {
      let prev = NaN;
      for (let i = 0; i < n; i++) {
        const t = d.t[i];
        if (!Number.isFinite(t)) continue;
        const key = Math.floor(t / DAY_MS);
        if (i > 0 && Number.isFinite(prev) && key !== prev) reset[i] = 1;
        prev = key;
      }
    }
  } else if (RESET === "First visible bar") {
    if (n > LOOK) reset[n - LOOK] = 1;
  } else if (RESET === "Fixed time") {
    const m = /^(\d{1,2}):(\d{2})$/.exec(FIXED_TIME.trim());
    if (m && tfMs > 0 && tfMs < DAY_MS) {
      const off = (parseInt(m[1], 10) * 60 + parseInt(m[2], 10)) * 60_000;
      for (let i = 0; i < n; i++) {
        const t = d.t[i];
        if (!Number.isFinite(t)) continue;
        // the bar [t, t + tfMs) holds the day's reset moment (Pine's timeReset)
        const next = Math.ceil((t - off) / DAY_MS) * DAY_MS + off;
        if (next < t + tfMs) reset[i] = 1;
      }
    }
  }

  // anchored CVD (or each bar's own delta when not cumulative)
  const cvd = new Float64Array(n);
  let run = 0;
  for (let i = 0; i < n; i++) {
    if (reset[i]) run = 0;
    run += barDelta[i];
    cvd[i] = CUMULATIVE ? run : barDelta[i];
  }

  // map the window's CVD into the bottom ZONE_PCT of its price range
  const w0 = Math.max(0, n - LOOK);
  let plo = Infinity, phi = -Infinity, vmin = 0, vmax = 0;
  for (let i = w0; i < n; i++) {
    if (Number.isFinite(d.low[i])) plo = Math.min(plo, d.low[i]);
    if (Number.isFinite(d.high[i])) phi = Math.max(phi, d.high[i]);
    if (Number.isFinite(cvd[i])) { vmin = Math.min(vmin, cvd[i]); vmax = Math.max(vmax, cvd[i]); }
  }
  if (!Number.isFinite(plo) || !Number.isFinite(phi)) { plo = 0; phi = 1; }
  if (!(phi > plo)) phi = plo + 1;
  const zone = (phi - plo) * Math.min(100, Math.max(0, ZONE_PCT)) / 100;
  const spanV = vmax > vmin ? vmax - vmin : 1;
  const py = (v: number): number => plo + ((v - vmin) / spanV) * zone;

  const line = new Float64Array(n).fill(NaN);
  const raw = new Float64Array(n).fill(NaN);
  for (let i = 0; i < n; i++) {
    const v = cvd[i];
    if (!Number.isFinite(v)) continue;
    raw[i] = v;
    if (i >= w0) line[i] = py(v);
  }
  // NODRAW carries the true CVD in the legend; the drawn line is the mapped position on the price scale
  return [
    plot(line, { title: "CVD线", color: LINE_COLOR, width: 2 }),
    plot(raw, { title: "CVD", color: "#dddddd", nodraw: true }),
  ];
}
