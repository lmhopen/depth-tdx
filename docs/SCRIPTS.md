# Custom indicators (scripts)

Write your own chart panes in TypeScript (or plain JavaScript). A script gets the chart's bars as whole columns
(price, volume, CVD, open interest, funding, order flow, liquidations, ...) and returns one or more series to plot.
Depth reloads a script as soon as you save it.

## Getting started

1. In the chart toolbar, open **Scripts** and click **Open folder**. The folder is
   - macOS: `~/Library/Application Support/Depth/indicators`
   - Windows: `%APPDATA%\Depth\indicators`
   - Linux: `~/.config/depth/indicators`

   Depth creates it on first use with five examples and `depth.d.ts` (the types).
2. Tick a script in the **Scripts** menu: it appears as a pane under the chart. The choice is kept per chart.
3. Edit the file in any editor and save. VS Code (or any TypeScript-aware editor) completes `d.`, `ta.` and
   `plot` from `depth.d.ts`; keep the `/// <reference path="./depth.d.ts" />` line at the top for that.

A new `.ts` or `.js` file in the folder shows up in the menu within a second; a deleted one drops out.

**Settings > Scripts** lists every script with its error, opens the folder, restores examples you deleted (edited
files are kept) and has the master switch **Run scripts**: off, no script runs and every script pane is hidden.
The command palette opens it with `scripts`.

## A script

```ts
/// <reference path="./depth.d.ts" />
export const meta = { name: "OFI strength" };            // the pane's title (default: the file name)

export default function (d: Data): Plot[] {
  const ofi = ta.ema(d.ofi, 20);
  const vol = ta.ema(d.vol, 20);
  return [plot(ofi.map((x, i) => (vol[i] > 0 ? x / vol[i] : NaN)), { title: "OFI / vol", style: "hist" })];
}
```

- The **default export** is called with `d`, the chart's bars, and returns a `Plot` or a list of them (at most 16).
- It runs over **whole columns**, not once per bar: `d.close` is a `Float64Array` with one value per bar, oldest
  first. Use ordinary array code (`map`, loops) and the `ta` helpers.
- It runs again when a new bar appears, and at most once a second while the last bar is forming.
- The bars are the chart's: its interval, and its source (one venue, or the cross-venue aggregate).

## Data

Every column has one value per bar. `NaN` means no data for that bar (and leaves a gap in a plot).

| Column | Meaning |
|---|---|
| `t` | Bar open time, ms since 1970 UTC |
| `open` `high` `low` `close` | Price (aggregate: the composite index) |
| `vol` `buy` `sell` | Traded volume, base units; `buy` / `sell` = taker side |
| `cvd` | Cumulative volume delta, base units |
| `oi` | Open interest, base units, one side (perpetuals) |
| `funding` | Predicted funding rate **per hour** (`0.0001` = 1 bp) |
| `funding_settled` | Last settled funding rate per hour |
| `basis` | Perpetual vs spot, bp |
| `ls` | Accounts long / short ratio |
| `ofi` | Top-of-book order flow imbalance, base units |
| `add_bid` `add_ask` `rm_bid` `rm_ask` | Liquidity added / removed within 0.25% of mid, base units |
| `liq_long` `liq_short` | Liquidated longs / shorts, base units |

Order flow (`ofi`, `add_*`, `rm_*`), liquidations and the predicted `funding` are recorded **live**: on bars from
before Depth was opened they are `0` or `NaN`, so those plots start at the right edge. `oi`, `funding_settled`,
`ls` and prices come with the venues' history.

## Helpers

| Function | Returns |
|---|---|
| `ta.sma(a, n)` `ta.ema(a, n)` | Simple / exponential moving average |
| `ta.rma(a, n)` | Wilder's moving average (as in RSI, ATR) |
| `ta.stdev(a, n)` | Rolling standard deviation |
| `ta.highest(a, n)` `ta.lowest(a, n)` | Rolling max / min |
| `ta.change(a, n = 1)` | `a[i] - a[i - n]` |
| `ta.cum(a)` | Running sum (`NaN` counted as 0) |
| `ta.rsi(a, n)` | RSI, 0..100 |
| `ta.zscore(a, n)` | `(a - sma) / stdev` over `n` bars |
| `plot(values, { title, color, style })` | A plot. `style`: `"line"` (default) or `"hist"` (bars from zero, green / red unless a color is set). `color`: `"#rrggbb"` or a theme color `"up"`, `"down"`, `"accent"`, `"warn"`, `"purple"`, `"fg"`, `"muted"` |

A rolling helper returns `NaN` until it has `n` values, and wherever its window holds a `NaN`. A plot shorter than
the bars is aligned to the last bar.

## Examples in the folder

| File | Shows |
|---|---|
| [`ofi_strength.ts`](../assets/indicators/ofi_strength.ts) | Order flow imbalance per unit of traded volume |
| [`funding_zscore.ts`](../assets/indicators/funding_zscore.ts) | Funding against its recent range, with ±2 lines |
| [`oi_vs_price.ts`](../assets/indicators/oi_vs_price.ts) | Open interest and price change over 24 bars, in % |
| [`liquidation_skew.ts`](../assets/indicators/liquidation_skew.ts) | Shorts minus longs liquidated over 10 bars |
| [`book_pressure.ts`](../assets/indicators/book_pressure.ts) | Net liquidity added near the price, bids minus asks |

The same files are in this repository under [assets/indicators](../assets/indicators), with
[depth.d.ts](../assets/indicators/depth.d.ts). They are yours to change; Depth writes them only when it creates the folder. `depth.d.ts` is Depth's and is
replaced when a new version changes it.

## Errors

A script that fails to compile or throws shows its error in its pane, as a `!` with the message in the chart's
**Scripts** menu, and in **Settings > Scripts**. Fix the file and save. An error that depends on the data (a
column that does not exist, a division you did not guard) appears once the script has run on a chart.

## Limits and safety

Scripts run inside an embedded JavaScript engine (QuickJS) with no access to anything but the bars:

- no network, files, processes, other modules (`import`), keys, account or orders;
- one run may take 50 ms, then it is stopped (`stopped: over 50 ms`);
- 64 MB of memory and a bounded stack per script: deep recursion or runaway arrays end in an error, not a frozen
  or crashed app.

Still, only run scripts you have read or trust: a script cannot trade or read your keys, but it can show you
misleading numbers.

## How it works

Depth strips the TypeScript types (oxc) and runs the module in QuickJS; nothing is type-checked at run time.
Modern JavaScript (ES2023) works; there is no DOM and no Node API.

## Tongdaxin formulas (`.tdx`)

The same folder takes Tongdaxin (TDX / 分析家) formula files: a `.tdx` file is parsed and run by Depth's own
interpreter, so common indicators and their drawings work without JavaScript. `DIF:EMA(CLOSE,12)-EMA(CLOSE,26);`
is a valid file; a new one shows in the menu within a second, like a script.

**Settings > Scripts > Tongdaxin indicators** is the manager: it lists every `.tdx` with its error, edits the source
in place, creates a new one, imports a formula text file, saves, copies the source, deletes, and ticks **Main chart**
to draw the formula over the candles instead of in its own pane.

A file's display name comes from a first comment `{名称: MACD}` (or `{name: ...}`); without one it is the file name.

### Main chart vs. its own pane

By default a formula gets its own pane under the chart. A line `{主图}` (or `{OVERLAY}` / `{主图叠加}`) anywhere in
the file draws it over the price instead: its plots use the price scale, and the pane is not created. The manager's
**Main chart** checkbox adds or removes that line.

### Syntax

- One statement per line, `;` optional; `{ ... }` is a comment.
- `X:=expr;` assigns, `X:expr;` assigns **and** plots (one pane line per plotted name).
- Names are case-insensitive; `C` / `CLOSE`, `O` / `OPEN`, `H` / `HIGH`, `L` / `LOW`, `V` / `VOL` are the bar's
  columns. Depth's own columns are available too: `CVD`, `OI`, `FUNDING`, `BASIS`, `BUYVOL`, `SELLVOL`, `AMOUNT`.
- Operators: `+ - * / > < >= <= = <> != AND OR NOT`, parentheses.
- A period argument may be a series; Depth uses its latest value, as a chart's constant period would.

### Functions

| Group | Functions |
|---|---|
| Moving averages | `MA` `EMA` `SMA(X,N,M)` `WMA` `DMA` |
| Reference | `REF` `HHV` `LLV` `HHVBARS` `LLVBARS` `BARSCOUNT` `BARSLAST` `BARSSINCE` `CURRBARSCOUNT` `TOTALBARSCOUNT` `BACKSET` |
| Statistics | `STD` `STDP` `VAR` `VARP` `AVEDEV` `SUM` `COUNT` `CONST` |
| Logic | `IF` `IFF` `CROSS` `LONGCROSS` `EVERY` `EXIST` `FILTER` `VALUEWHEN` `BETWEEN` `UPNDAY` `DOWNNDAY` `NDAY` `RANGE` |
| Math | `MAX` `MIN` `ABS` `SIGN` `SQRT` `POW` `LN` `LOG` `EXP` `MOD` `INTPART` `FLOOR` `CEILING` `ROUND` `SIN` `COS` `TAN` `DRAWNULL` |
| Bars | `ISLASTBAR` `CAPITAL` |

`CROSS(A,B)` is 1 on the bar A rises through B (it was at or below B on the previous bar). `REF` and every rolling
function never look at a later bar.

### Drawing functions

| Statement | Draws |
|---|---|
| `DRAWTEXT(cond, price, 'text')` | Text above `price` on every bar where `cond` is non-zero |
| `DRAWNUMBER(cond, price, number)` | That number, above `price` |
| `DRAWICON(cond, price, type)` | A glyph at `price` (`1` ▲, `2` ▼, `3` ●, other ◆) |
| `STICKLINE(cond, p1, p2, width, empty)` | A vertical bar between `p1` and `p2` (`width` 0..1 of the bar, `empty` 1 = outline) |
| `DRAWBAND(a, colorA, b, colorB)` | A filled band between `a` and `b` (the color under the upper line wins) |
| `FILLRGN(cond, a, b, color)` | The band between `a` and `b` where `cond` is non-zero |
| `DRAWLINE(c1, p1, c2, p2, expand)` | A line from the last `c1` bar at `p1` to the next `c2` bar at `p2`; `expand` 1 extends it to the right edge |
| `POLYLINE(cond, price)` | A line through the points where `cond` is non-zero |
| `DRAWTEXT_FIX(cond, x, y, align, 'text')` | Text at `x`,`y` (0..1 of the pane, `align` 0 = left / 1 = right) |
| `DRAWNUMBER_FIX(cond, x, y, align, number)` | That number, at the same place |

`DRAWKLINE` and `DRAWGBK` are accepted and ignored: the chart already paints the candles and the background.

### Colors and line styles

A plot or drawing may end with a color and a style, as in Tongdaxin:

- `COLORRED`, `COLORGREEN`, `COLORBLUE`, `COLORYELLOW`, `COLORMAGENTA`, `COLORCYAN`, `COLORWHITE`, `COLORORANGE`,
  `COLORBROWN`, `COLORGRAY`, and the `COLORLI...` light variants; or `COLORRRGGBB` (six hex digits, **BBGGRR** as
  Tongdaxin writes them); or `RGB(r,g,b)`.
- `COLORSTICK` draws the plot as bars from zero, green above and red below.
- `NODRAW` assigns the name without plotting it.

### Limits

- Cross-symbol functions (`STKINDI`, `CALLSTOCK`) are not available: a formula sees only the chart it is on.
- An unsupported function or drawing is an error that names the line, shown in the pane, the menu and the manager.
- The binary Tongdaxin files (`.tn6`, `.tne`, `.tni`, `T0002/PriGS.dat`) are not read: copy the formula's text out
  of Tongdaxin's editor and import it. Depth writes and reads the plain-text formula (`.tdx`) only.
