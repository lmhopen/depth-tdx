/// <reference path="./depth.d.ts" />
// OBV relative strength, a TypeScript port of the Pine v5 script
// "OBV + OBV相对强弱对照". ST = OBV / MA(OBV) * 100: 100 means OBV sits at its own average.
//
// The Pine's two inputs are the constants below: edit and save, Depth reloads the script.
const LEN_MA = 20;   // OBV MA period
const LEN_ST = 5;    // EMA smoothing of ST

export const meta = { name: "OBV 相对强弱" };

export default function (d: Data): Plot[] {
  const n = d.close.length;
  // ta.obv: volume added on up bars, taken off on down bars, running sum
  const obv = new Float64Array(n);
  let sum = 0;
  for (let i = 0; i < n; i++) {
    const c = d.close[i], v = d.vol[i];
    if (i > 0 && Number.isFinite(c) && Number.isFinite(d.close[i - 1]) && Number.isFinite(v)) {
      sum += c > d.close[i - 1] ? v : c < d.close[i - 1] ? -v : 0;
    }
    obv[i] = sum;
  }
  const ma = ta.sma(obv, LEN_MA);
  const st = new Float64Array(n);
  for (let i = 0; i < n; i++) st[i] = Number.isFinite(ma[i]) && ma[i] !== 0 ? obv[i] * 100 / ma[i] : NaN;
  const base = new Float64Array(n).fill(100);
  return [
    // the Pine keeps these two off the plot and only in the data window; NODRAW is Depth's data window
    plot(obv, { title: "原始OBV", color: "#26a69a", width: 2, nodraw: true }),
    plot(ma, { title: "OBV MA", color: "#e6c200", nodraw: true }),
    plot(st, { title: "ST OBV/MA*100", color: "#22d3ee", style: "dot" }),
    plot(ta.ema(st, LEN_ST), { title: "ST均线", color: "#ffffff", width: 2 }),
    plot(base, { title: "基准100", color: "#808080", style: "dash" }),
  ];
}
