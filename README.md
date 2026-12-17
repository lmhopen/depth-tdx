<p align="center"><img src="assets/appicon/icon-1024.png" width="128" alt="Depth icon"></p>

# Depth

[![build](https://github.com/ChloePike/depth/actions/workflows/build.yml/badge.svg)](https://github.com/ChloePike/depth/actions/workflows/build.yml)
[![license](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)


  关于作者,本人在中国A股摸爬滚打了近三十年,一直亏损,近几年才开始赢利,我从几十年收集的上万条通达信指标公式里精选出了近千条通达信指标公式加到程序中,开箱即用,直接就可以用来炒加密货币.还支持添加和使用TradingView 指标.经历过地狱般的A股之后,来到国外玩加密货币发现简直就是天堂,可以做多做空没有门槛,这样不管市场怎么样只要你判断正确都能赚钱.不像国内只允许散户做多,然后大部分时间市场熊长牛短,这么变态的规则注定大部分人都是亏损.
> **关于本仓库 / About this repository**
>
> 本仓库是 [Depth](https://github.com/ChloePike/depth) v0.5.1 的修改版，在原版基础上加入了**通达信（TDX）公式解析**：
> 纯文本 `.tdx` 指标公式由内置解释器直接解析运行，可以画在主图或副图，支持参数、条件画线、文字 / 图标 / 色带等绘图函数。
> 用法与支持范围见 [docs/SCRIPTS.md](docs/SCRIPTS.md)。
>
> This is a modified build of [Depth](https://github.com/ChloePike/depth) v0.5.1 that adds a
> **Tongdaxin (TDX) formula engine**: plain-text `.tdx` indicator formulas are parsed and evaluated
> locally, in their own pane or overlaid on the candles, with parameters, conditional plots, text / icon /
> band drawings. See [docs/SCRIPTS.md](docs/SCRIPTS.md) for usage and the supported subset.

A local, multi-exchange crypto trading terminal for macOS, Windows and Linux. Twelve venues streamed side by side,
aggregated into one book, one tape and one chart, with order entry on the venues you hold keys for.
Everything runs on your machine: no relay, no server, no account.

![Depth: BTC perpetual across every venue, with the liquidation map, book heatmap and demo positions](docs/screenshot.png)

## What it does

**Market data, twelve venues at once**: Binance, Bybit, Bitget, OKX, MEXC, Coinbase, Kraken, Gate,
Hyperliquid, Lighter, Bitfinex, Bitstamp, plus the Deribit BTC / ETH option chains. Spot, margin,
perpetuals and options (where the venue lists them).

- Composite index price (venue mids weighted by recent volume), aggregated candles, CVD
- Aggregated order book (mid-aligned per venue), individual orders per level where known (L3),
  book heatmap, liquidity walls
- Stocks and commodities matched across venues under their own names (XAU = Hyperliquid
  `xyz:GOLD`, BZ = Lighter `BRENTOIL`, ...)
- Trades tape, liquidations, open interest, funding (hourly-normalized, with countdown), basis,
  long/short ratios, option chains with greeks
- Per-venue share of volume and resting depth

**Chart**: candles from 1m to 1W in one to four cells, MA, Bollinger, session VWAP with ±1σ/±2σ
bands, visible-range volume profile (POC, value area, high-volume nodes), breakouts, mark price,
liquidation heatmap over time (Coinglass-style, estimated across every venue), footprint, whale
bubbles, RSI / MACD / delta panes, expected-move cone, drawing tools with alerts, bar replay, and
trading on the chart (drag orders and TP / SL).

**Custom indicators**: write your own panes in TypeScript over every column the chart has (price, CVD, OI,
funding, order flow, liquidations), reloaded on save, sandboxed; see [docs/SCRIPTS.md](docs/SCRIPTS.md).

**Tongdaxin (通达信) formulas**: `.tdx` files in the same indicators folder are run by a built-in
interpreter — `MA` / `EMA` / `SMA`, `REF`, `HHV` / `LLV`, `CROSS`, `IF`, `STICKLINE`, `DRAWTEXT`,
`DRAWBAND`, parameters, `COLOR*` / `LINETHICK` / `NODRAW`, main-chart overlay — so indicators copied
from Tongdaxin work without writing TypeScript. See [docs/SCRIPTS.md](docs/SCRIPTS.md).

**Signals and models** (all thresholds relative to the instrument's own history):
volume spikes, liquidation cascades, OI vs price divergence, crowded funding, spot vs perp flow,
basis extremes, whale prints, cross-venue dislocations; EWMA volatility forecast, book/flow
pressure, carry table.

**Hunter**: a page that scans every perp and spot market of Binance, Bybit, OKX, Bitget, Gate, MEXC and
Hyperliquid at once for operator-run alts: 15m / 1h moves, volume multiple, the most extreme funding, OI change,
liquidations, the largest cross-venue spot / perp gap, and an operator-type score from 30 days of hourly bars (it
names the kind of coin, not when it moves). Majors and tokenized stocks / commodities are left out; alerts land in
the page's log, system notifications only if you turn them on.

**Trading** (Bybit and Binance verified on live accounts; OKX, Bitget, Gate, Kraken, Hyperliquid
and Lighter implemented and marked untested): limit / market / post-only / BBO orders, smart order
routing across venues, whole-position and staged TP/SL, close / reverse / close-all, positions with
funding estimates and funding paid since open, account-wide liquidation estimates for unified /
portfolio-margin accounts, order / trade / position history, wallets and transfers between a venue's accounts.
Open orders edit in place (price, size or value), TP / SL typed as a price or as PnL % (ROE), pre-trade risk
limits, a daily loss stop and a kill switch, and a demo account that trades every venue's live book without keys.
Options on Bybit and Deribit (coin-settled BTC / ETH; both marked untested): limit orders from the chain and
position insurance bought on the venue's real asks, held options with greeks.
Private data arrives over WebSocket pushes, never REST polling.

## Getting started

1. Download `Depth-macos-arm64.zip` from the [latest release](https://github.com/ChloePike/depth/releases/latest),
   move Depth.app to Applications, right-click it and choose **Open** the first time.
2. Pick a pair in the toolbar and a market (Spot / Margin / Perpetual / Options). Market data needs no account.
3. To see positions or trade: Settings (⌘,) → API Keys. Start with a read-only key.

The full walkthrough (window layout, every indicator, order entry, smart routing, positions, transfers,
troubleshooting) is in **[docs/GUIDE.md](docs/GUIDE.md)** ([中文](docs/GUIDE.zh-CN.md)).

## Security

- API keys live in the macOS Keychain (service `depth`), never in files or process arguments.
- Use read-only keys first; never enable withdrawal permission.
- Every order goes through a confirmation sheet (configurable); destructive actions ask twice.

## Download

Each [release](https://github.com/ChloePike/depth/releases) has macOS (Apple silicon), Windows x64 and
Linux x64 builds. macOS builds are ad-hoc signed, not notarized: on first launch, right-click Depth.app
and choose Open. Windows builds are unsigned.

## Build

Requirements: Rust (stable, edition 2024). The app bundle needs macOS 26; the binary builds on any OS.

```sh
scripts/bundle.sh                 # builds and installs /Applications/Depth.app (macOS)
APP=dist/Depth.app scripts/bundle.sh   # build into another location
```

Development:

```sh
cargo test --workspace                                   # unit tests
cargo run --bin probe -- binance perp BTC USDT 20        # live check of one connector
scripts/probe-all.sh 20                                  # every exchange x market
cargo run --release -p t1-ui                             # run the app (any platform)
```

## Layout

```
src/        data layer: exchange connectors (src/ex), aggregation (agg.rs), trading (trade/),
            routing (route.rs), signals and models (quant.rs), WebSocket / REST plumbing (ws.rs)
ui/         the app (eframe / egui): chart, book, options, order panel, account tables, settings
scripts/    bundling, icon, live regression
```

## Disclaimer

This is a personal tool, not financial advice. Signals and models are descriptive and unvalidated.
Trading on leverage can lose more than the margin you put up. Test every venue with the minimum size.

## Contributing

Bug reports and feature requests: [open an issue](https://github.com/ChloePike/depth/issues/new/choose).
Pull requests are welcome, see [CONTRIBUTING.md](CONTRIBUTING.md). Security problems: see [SECURITY.md](SECURITY.md),
not a public issue.

## Support

If Depth is useful to you, donations are welcome:

| Chain | Address |
|---|---|
| EVM (Ethereum, Arbitrum, Base, BSC, ...) | `0x26560E832f3a012c2Bacab54e813A32bD31CA50C` |
| Solana | `AVtNTi7AJiax7m17jWMRvEYLR2Ab9WyqqrUmriLVHnoq` |
| Bitcoin | `bc1qq23vdqqjd32dw0887n4t5h06sxsr9dsg5ar4hx` |

## License

Licensed under the [GNU General Public License v3.0](LICENSE) or (at your option) any later version.
Derivative works must be released under the same license.
Exchange logos in `assets/icons` are trademarks of their owners and are used only to identify the venues.

## Local changes (this checkout)

This copy is not vanilla upstream:

- **Tongdaxin (`.tdx`) formula engine** (`ui/src/tdx.rs`, wired into `ui/src/script.rs`): formula manager,
  in-place editor with parameter tab, main-chart overlay, and a GBK paste repair for formulas copied out of
  Tongdaxin. The supported subset is documented in [docs/SCRIPTS.md](docs/SCRIPTS.md).
- The bottom account strip (positions, open orders, TP / SL, assets) is hidden so the window works as a
  chart / book terminal. It is one flag, `SHOW_ACCOUNT_STRIP` in `ui/src/lib.rs`, not a fork of
  `ui/src/account.rs`. Read [修改说明.md](修改说明.md) (Chinese) before changing `ui/src/lib.rs`: it has the
  exact diff, how to restore the panel, and how to build on Windows (`cargo +1.98.1`, failing `aws-lc`
  workaround).
- Smaller additions: indicator templates (78 layouts bundled in `assets/templates.json` and synced on
  upgrade), a built-in TradingView indicator editor (Scripts menu, formula manager and pane context
  menu; TypeScript/JavaScript with test-run, syntax check, auto meta rewrite, save to
  `%APPDATA%\Depth\indicators\<name>.ts` and immediate chart reload), a panic / fear-and-greed pane,
  UI skins, and a Windows program icon (`assets/depth.ico`, embedded by `ui/build.rs`).
