//! Candle chart painted with egui: heatmap background, candles, liquidation bubbles, and
//! stacked sub-panes (volume, CVD, OI, funding predicted + settled, basis, long/short).
use super::{fmt_dp, fmt_px, kit, l, local_offset_ms, t, theme};
// colours, fonts and radius from the style the app sets each frame (`charting::style::set`)
use charting::style::*;
// venue colours and logos stay the app's
use theme::{ex_color, icon};
use eframe::egui::{self, pos2, vec2, Align2, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui};
use charting::Z;
use depth::agg::{Agg, Bar};
use depth::{Exchange, Market};

mod chrome;
mod draw;
mod fmt;
mod heat;
// leaf code lives in the `charting` crate; the old module paths stay as aliases
use charting::ta as ind;
use charting::coords::{bucket, nice, BarAxis as Frame, PriceScale as PScale};
use charting::layout::{place, try_place};
mod levels;
mod liq;
mod main_ind;
mod notes;
mod pane;
mod plot;
mod toolbar;
pub(crate) mod tpl;

use draw::{Drawing, Menu, Tool, LOCKED};
pub(crate) use fmt::fmt_usd_short;
pub use fmt::local_date;
use heat::HeatCache;
use liq::LiqCache;
use pane::Pane;

pub(crate) const AXIS_W: f32 = 74.0;
pub(crate) const TIME_H: f32 = 20.0;
const SUB_H: f32 = 70.0;
/// The shortest a sub-pane may be made by dragging its divider (its legend row still fits).
const MIN_PANE: f32 = 28.0;
/// Every chart interval (minutes), shortest first; the last two sit in the toolbar's menu.
const TFS: [(i64, &str); 16] = [(1, "1m"), (3, "3m"), (5, "5m"), (15, "15m"), (30, "30m"), (60, "1H"), (120, "2H"),
    (240, "4H"), (360, "6H"), (720, "12H"), (1440, "1D"), (10080, "1W"), (43200, "1MO"), (129600, "3MO"),
    (259200, "6MO"), (525600, "1Y")];
const TF_QUICK: usize = 14;

/// The venue-native history interval an interval is built from (venues serve 1/5/15/60/240m;
/// everything else is resampled from the largest of those that divides it).
pub fn native_tf(tf: i64) -> i64 { [240, 60, 15, 5, 1].into_iter().find(|n| tf % n == 0).unwrap_or(1) }

// the widget's scale serializes as the app's own enum did ("Linear", "Log", "Percent"): settings.json loads as before
use charting::Scale;


/// Native-period history up to the first full live bucket, then bars resampled from the live
/// 1m series; history CVD is shifted to meet the live curve.
fn stitch(hist: &[Bar], live: Vec<Bar>, first_live_1m: i64, tf: i64) -> Vec<Bar> {
    if hist.is_empty() { return live; }
    // first bucket the live series covers completely
    let b = bucket(first_live_1m, tf);
    let cut = if b == first_live_1m { b } else { b + tf * 60_000 };
    let live: Vec<Bar> = live.into_iter().filter(|b| b.t >= cut).collect();
    let mut out: Vec<Bar> = hist.iter().filter(|b| b.t < cut).cloned().collect();
    if let (Some(h), Some(l)) = (out.last(), live.first()) {
        let off = (l.cvd - (l.buy - l.sell)) - h.cvd;
        for b in &mut out { b.cvd += off; }
    }
    out.extend(live);
    out
}

/// Bar replay: bars after `at` are hidden (None = picking the start bar); while playing it steps
/// `SPEEDS[speed]` bars per second.
#[derive(Clone, Copy)]
struct Replay { at: Option<i64>, playing: bool, speed: usize, last: f64 }
const SPEEDS: [f64; 4] = [1.0, 3.0, 10.0, 30.0];
impl Replay { fn new(at: Option<i64>, now: f64) -> Self { Replay { at, playing: false, speed: 0, last: now } } }

/// Indicator inputs (TradingView defaults).
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Ind { pub rsi: usize, pub macd: [usize; 3], pub bb_n: usize, pub bb_k: f64 }
impl Default for Ind { fn default() -> Self { Ind { rsi: 14, macd: [12, 26, 9], bb_n: 20, bb_k: 2.0 } } }

/// A price line from the account: entry of a position or a resting order.
/// Drawn dashed with a tag at the left edge ("tag | sub") and the price on the axis.
/// Banner on top of the chart for 8 s with a coloured dot.
impl Chart { pub fn toast(&mut self, msg: String, dot: Color32) { self.toast = Some((msg, std::time::Instant::now() + std::time::Duration::from_secs(8), dot)); } }

#[derive(Clone)]
pub struct ChartLine { pub price: f64, pub ex: Option<Exchange>, pub tag: String, pub sub: String, pub col: Color32, pub act: Option<LineAct> }

/// What dragging an account line changes: a resting limit order, a TP / SL trigger (venue, id), or a
/// field of the order being typed in the panel.
#[derive(Clone, PartialEq, Debug)]
pub enum LineAct { Order(Exchange, String), TpSl(Exchange, String), Preview(&'static str) }

/// Requests from the chart to the app: move an order / trigger, put a price into the order panel,
/// a position tool's whole order (entry, stop, target and the size risking its share of equity), or the
/// native interval whose history page before the oldest loaded bar is wanted (the view reached it).
#[derive(Clone, Debug)]
pub enum ChartAct { Move(LineAct, f64), Cancel(LineAct), Fill(f64), Position { entry: f64, stop: f64, target: f64, qty: Option<f64> }, Older(i64), Skin(bool) }

/// One moving average line: period, color (0xRRGGBB), exponential instead of simple, shown.
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MaLine { pub n: usize, pub col: u32, pub ema: bool, pub on: bool }

fn default_mas() -> Vec<MaLine> {
    vec![MaLine { n: 7, col: 0xf0b90b, ema: false, on: true }, MaLine { n: 25, col: 0xe05bc4, ema: false, on: true }, MaLine { n: 99, col: 0x9b8cf0, ema: false, on: true }]
}

fn rgb(c: u32) -> Color32 { Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8) }

fn dashed(painter: &egui::Painter, x0: f32, x1: f32, y: f32, col: Color32) {
    painter.extend(egui::Shape::dashed_line(&[pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, col), 4.0, 3.0));
}

/// Grid line, TradingView-style: 1 px dots, faint (dashes, not circles: cheap to tessellate).
pub(super) fn grid_line(painter: &egui::Painter, a: Pos2, b: Pos2) {
    painter.extend(egui::Shape::dashed_line(&[a, b], Stroke::new(1.0, line()), 1.5, 2.5));
}


/// Persisted in settings.json (see ui::Settings); runtime-only fields are skipped.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Chart {
    pub tf: i64,
    pub src: Option<Exchange>,
    heat: bool,
    /// estimated liquidation map, drawn as a profile on the right edge (perp)
    liqmap: bool,
    #[serde(deserialize_with = "crate::lenient_vec")]
    panes: Vec<(Pane, bool)>,
    /// heights of the visible sub-panes, top first (points); missing entries are `SUB_H`
    pane_h: Vec<f32>,
    /// the sub-panes' top edges last frame, for hit-testing the divider under the price plot
    #[serde(skip)] pane_tops: Vec<f32>,
    /// resizing panes: the divider's index (0 = price / first pane, i = pane i-1 / pane i), pointer y at
    /// the press, and the visible panes' heights then
    #[serde(skip)] pane_drag: Option<(usize, f32, Vec<f32>)>,
    /// 副图: each visible sub-pane's value-axis zoom from dragging its axis (1 = auto-fit), indexed like `pane_h`
    pane_zoom: Vec<f32>,
    /// 副图: each visible sub-pane's vertical pan, as a fraction of its range (0 = auto-fit), indexed like `pane_h`
    pane_shift: Vec<f32>,
    /// the sub-pane's value axis being dragged: its index, pointer y at the press, and its zoom then
    #[serde(skip)] pane_zoom_drag: Option<(usize, f32, f32)>,
    /// the sub-pane whose body the current drag started in: a vertical drag there moves that pane's values
    #[serde(skip)] pane_pan: Option<usize>,
    /// the visible sub-panes' rows last frame, for hit-testing a drag on a pane's value axis or body
    #[serde(skip)] pane_rects: Vec<Rect>,
    bar_w: f32,
    /// drawings per base asset
    #[serde(deserialize_with = "crate::lenient_map_vec")]
    drawings: std::collections::HashMap<String, Vec<Drawing>>,
    /// moving averages on the price chart (master toggle, then each line)
    ma: bool,
    mas: Vec<MaLine>,
    /// magnet: the crosshair's price snaps to the hovered bar's open / high / low / close
    magnet: bool,
    /// auto support / resistance from clustered swing highs and lows
    sr: bool,
    /// large resting orders in the aggregated book (liquidity walls)
    walls: bool,
    /// perp mark price line (the price liquidations and unrealized PnL use)
    mark: bool,
    /// closes through the value area edges or a high-volume node in the last bars
    breakouts: bool,
    /// session VWAP with sigma bands
    vwap: bool,
    /// Bollinger bands on the close
    bb: bool,
    /// footprint: traded volume per price inside each bar (text cells when zoomed in, a mini profile otherwise)
    fp: bool,
    /// footprint style: 0 = cluster bars (the cells replace the candle body), 1 = side clusters beside a full candle
    fp_style: u8,
    /// trades of at least `whale_usd` as bubbles on the candles
    whales: bool,
    /// own fills as B / S tags (perp)
    fills_on: bool,
    /// likely algos (algoscan): slicer clips as diamonds, icebergs as dotted levels
    algos: bool,
    whale_usd: f64,
    /// indicator inputs
    ind: Ind,
    /// drawings hidden (alerts still fire)
    hide: bool,
    /// sound of new alerts
    alert_sound: String,
    /// overlay defaults generation: settings from before 2 get the calmer defaults once
    #[serde(default)]
    style: u32,
    /// expected-move cone from the volatility model (+-1 / +-2 sigma over the next bars)
    cone: bool,
    /// Polymarket odds at their strikes (read-only reference)
    pub poly: bool,
    scale: Scale,
    /// positions / orders of the current symbol, set by the app every frame
    #[serde(skip)] pub lines: Vec<ChartLine>,
    /// an option-data pane is on: the app subscribes the option chains
    #[serde(skip)] pub wants_options: bool,
    /// Polymarket odds of the current base, set by the app every frame while `poly`
    #[serde(skip)] pub odds: Vec<depth::poly::Odds>,
    /// the order venue (the header's mark): the aggregate chart's Mark line is that venue's mark, like the header
    #[serde(skip)] pub mark_ex: Option<Exchange>,
    /// own fills of the current symbol (perp), oldest first, set by the app when they change
    #[serde(skip)] pub fills: Vec<depth::trade::Fill>,
    #[serde(skip)] base_unit: String,
    /// an index chart (`indices::show`): it brings history for every interval, so the picked interval
    /// is itself the native one (a daily chart is not folded from 4H bars)
    #[serde(skip)] pub idx: bool,
    /// the chart widget: time view (offset from the live edge, zoom, glide), manual price range, eased auto-fit;
    /// `bar_w` and `scale` above are its persisted part, copied in and out every frame
    #[serde(skip)] view: charting::Chart,
    /// the chart menu asked for a view reset, the "A" button for auto-fit (applied after the widget's frame)
    #[serde(skip)] reset_req: bool,
    #[serde(skip)] auto_req: bool,
    #[serde(skip)] liq: LiqCache,
    #[serde(skip)] cache: HeatCache,
    /// last heatmap column time the walls were computed for, and the (bid, ask) walls shown
    #[serde(skip)] walls_at: (i64, Vec<(f64, f64)>, Vec<(f64, f64)>),
    #[serde(skip)] tool: Option<Tool>,
    /// points placed so far of the drawing in progress, and the zone (price plot or sub-pane) its
    /// first point was placed in: a click elsewhere starts over instead of joining two scales
    #[serde(skip)] pending: Vec<(i64, f64)>,
    #[serde(skip)] pending_zone: Option<String>,
    /// drawing part under the pointer last frame (zone, index, 0 = point a, 1 = point b, 2 = whole),
    /// and the one being dragged: a drag that starts on a drawing edits it instead of panning. The
    /// zone is the symbol for the price plot, `symbol|pane…` for a sub-pane's own value scale.
    #[serde(skip)] hot: Option<(String, usize, u8)>,
    #[serde(skip)] drag: Option<(String, usize, u8)>,
    /// drawing edits: the last committed list (base, drawings), undo and redo stacks of earlier ones
    #[serde(skip)] committed: Option<(String, Vec<Drawing>)>,
    #[serde(skip)] undo: Vec<Vec<Drawing>>,
    #[serde(skip)] redo: Vec<Vec<Drawing>>,
    /// open right-click menu, where it was opened, and the list it belongs to (the symbol, or a
    /// sub-pane's `symbol|pane…`)
    #[serde(skip)] menu: Option<(Menu, Pos2, String)>,
    #[serde(skip)] replay: Option<Replay>,
    /// last price seen per base, to detect alert crossings
    #[serde(skip)] alert_px: std::collections::HashMap<String, f64>,
    /// alerts that fired since the app last notified: (title, body)
    #[serde(skip)] pub fired: Vec<(String, String)>,
    /// banner of the last alert and until when it shows
    #[serde(skip)] toast: Option<(String, std::time::Instant, Color32)>,
    /// one cell of a multi-chart layout: the legend names the interval
    #[serde(skip)] pub multi: bool,
    /// a layout cell's own symbol ("" = the active one); the active cell's is always ""
    pub sym: String,
    /// the cell's pair button was clicked this frame, and where it sits (a press there does not activate the cell)
    #[serde(skip)] pub pick: bool,
    #[serde(skip)] pub pick_rect: Rect,
    /// account line under the pointer last frame, the one being dragged, and a move awaiting
    /// confirmation (what, label, from, to, where)
    #[serde(skip)] line_hot: Option<usize>,
    #[serde(skip)] line_drag: Option<usize>,
    /// a move (Some(new price)) or cancel (None) of an account line waiting for confirmation
    #[serde(skip)] pending_move: Option<(LineAct, String, f64, Option<f64>, Pos2)>,
    /// requests for the app, drained each frame
    #[serde(skip)] pub actions: Vec<ChartAct>,
    /// set by the app: confirm before moving orders; keys present (order tools shown); account equity
    /// (USD) for the position tool's size; whether the trading venue amends in place
    #[serde(skip)] pub confirm: bool,
    #[serde(skip)] pub trading: bool,
    #[serde(skip)] pub equity: Option<f64>,
    #[serde(skip)] pub amends: bool,
    /// set by the app: the skin in use (the toolbar's menu shows which)
    #[serde(skip)] pub skin: bool,
    /// position tool: share of equity risked between entry and stop (percent)
    risk_pct: f64,
    /// set by the app: its chart layout; the toolbar's choice goes back through `layout_req`
    #[serde(skip)] pub layout: String,
    #[serde(skip)] pub layout_req: Option<String>,
    /// custom indicators shown as panes: file stems in the indicators folder (`crate::script`)
    scripts: Vec<String>,
    /// their output for this frame's bars, `Pane::Script(i)` = `script_out[i]`
    #[serde(skip)] script_out: Vec<std::sync::Arc<crate::script::Out>>,
    /// the main-chart indicator (a script stem drawn over the candles) and whether it shows
    main_ind: Option<String>,
    main_ind_on: bool,
    /// indicators temporarily laid over the candles even when they belong in a sub-pane
    overlay_tmp: Vec<String>,
    /// tuned parameter values per script stem (parameter name -> value), persisted
    ind_params: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>,
    /// this frame's output of the main indicator and of the temporary overlays
    #[serde(skip)] main_out: Option<std::sync::Arc<crate::script::Out>>,
    #[serde(skip)] overlay_out: Vec<std::sync::Arc<crate::script::Out>>,
    /// open 主图指标 dialogs: the picker's mode and the parameter window
    #[serde(skip)] ind_pick: Option<main_ind::IndPick>,
    /// 查找指标: what is typed into the picker's filter box (not persisted).
    #[serde(skip)] ind_search: String,
    #[serde(skip)] ind_win: Option<main_ind::ParamsWin>,
    /// 副图指标: the sub-pane the right-click menu belongs to (its index, where it opened, the bar time)
    #[serde(skip)] pane_menu: Option<(usize, Pos2, i64)>,
    /// the sub-panes shown this frame, in the order the widget numbers them
    #[serde(skip)] pane_list: Vec<Pane>,
    /// the order panes are laid out in, kept across 选择副图指标 so a pane keeps its place
    /// (`Pane::key()`, or `script:<stem>`), persisted with the layout
    pane_order: Vec<String>,
    /// 指标窗口个数: the window count picked from the right-click menu, applied on the next frame
    #[serde(skip)] pane_count_req: Option<usize>,
    /// 指标线悬停: the formula lines drawn this frame (hover tag, click to pin) and the pinned one
    #[serde(skip)] line_hits: Vec<LineHit>,
    #[serde(skip)] line_lock: Option<(String, usize)>,
    /// 恐慌 pane: the panic index at every minute of the loaded window, `(time ms, 0..100)`, and the
    /// bars it was computed from (bar count, last bar time) so it is redone only when a minute arrives
    #[serde(skip)] panic_line: Vec<(i64, f64)>,
    #[serde(skip)] panic_key: (usize, i64),
    /// 恐慌 pane: the market-wide daily Fear & Greed as our level (100 - API value) by day, set by the app
    #[serde(skip)] pub fng_hist: Vec<(i64, f64)>,
    /// 指标模板: saved window layouts (window count, indicators, their order), persisted with the chart
    templates: Vec<tpl::Template>,
    #[serde(skip)] tpl_win: bool,
    #[serde(skip)] tpl_rename: Option<usize>,
    #[serde(skip)] tpl_sel: Option<usize>,
    /// the template last applied or saved: two templates can hold the same layout, so the lit name
    /// and PageDown / PageUp remember which one is meant instead of the first layout match
    #[serde(skip)] tpl_cur: Option<usize>,
    #[serde(skip)] tpl_name: String,
    /// a list move (置顶) that must reach settings.json on this frame, not at the next one-second tick
    #[serde(skip)] tpl_save_now: bool,
    /// 便签: ten scratch notes per symbol (base, e.g. "BTC"), persisted with the chart
    #[serde(default)] notes: std::collections::BTreeMap<String, Vec<String>>,
    /// the open 便签 editor's slot (0..9), not persisted
    #[serde(skip)] note_edit: Option<usize>,
}

/// Defaults: an order-flow set. Heatmap + liquidity walls (where size rests), VWAP with bands and the
/// volume profile / auto S/R (where it traded), mark, breakouts and algo footprints; panes Volume,
/// CVD and OI. No moving averages or Bollinger (they repeat VWAP), no funding pane (the header shows
/// the predicted rate), so the price plot keeps most of the height.
impl Default for Chart {
    fn default() -> Self {
        Chart {
            tf: 1, src: None, heat: true, liqmap: false, liq: LiqCache::default(), view: charting::Chart::default(), reset_req: false, auto_req: false, bar_w: 7.0, cache: HeatCache::default(), walls_at: Default::default(),
            drawings: Default::default(), tool: None, pending: vec![], pending_zone: None, hot: None, drag: None, committed: None, undo: vec![], redo: vec![], menu: None, replay: None, alert_px: Default::default(), fired: vec![], toast: None, multi: false, sym: String::new(), pick: false, pick_rect: Rect::NOTHING, line_hot: None, line_drag: None, pending_move: None, actions: vec![], confirm: true, trading: false, equity: None, amends: false, skin: false, risk_pct: 1.0, layout: "1".into(), layout_req: None, scripts: vec![], script_out: vec![], main_ind: None, main_ind_on: true, overlay_tmp: vec![], ind_params: Default::default(), main_out: None, overlay_out: vec![], ind_pick: None, ind_search: String::new(), ind_win: None, pane_menu: None, pane_list: vec![], pane_order: vec![], pane_count_req: None, panic_line: vec![], panic_key: (0, 0), fng_hist: vec![], templates: vec![], tpl_win: false, tpl_rename: None, tpl_sel: None, tpl_cur: None, tpl_name: String::new(), tpl_save_now: false, ind: Ind::default(), hide: false, alert_sound: "depth:chime".into(), ma: false, mas: default_mas(), magnet: true, sr: true, walls: true, mark: true, breakouts: true, vwap: true, bb: false, fp: false, fp_style: 0, whales: false, fills_on: true, algos: true, whale_usd: 100_000.0, cone: false, poly: false, odds: vec![], mark_ex: None, style: 2, lines: vec![], wants_options: false, fills: vec![], base_unit: String::new(), idx: false, scale: Scale::Linear,
            panes: vec![(Pane::Vol, true), (Pane::Cvd, true), (Pane::Oi, true), (Pane::Funding, false), (Pane::Basis, false), (Pane::Ls, false), (Pane::Premium, false), (Pane::Ofi, false), (Pane::BookFlow, false), (Pane::Rsi, false), (Pane::Macd, false), (Pane::Delta, false), (Pane::Iv, false), (Pane::Skew, false), (Pane::Fear, false)],
            notes: Default::default(), note_edit: None,
            pane_h: vec![], pane_tops: vec![], pane_drag: None, pane_zoom: vec![], pane_shift: vec![], pane_zoom_drag: None, pane_pan: None, pane_rects: vec![], line_hits: vec![], line_lock: None,
        }
    }
}

/// Resample one-minute bars into `tf`-minute bars.
pub fn resample(bars: &[Bar], tf: i64) -> Vec<Bar> {
    if tf == 1 { return bars.to_vec(); }
    let mut out: Vec<Bar> = vec![];
    for b in bars {
        let t = bucket(b.t, tf);
        match out.last_mut() {
            Some(o) if o.t == t => {
                o.h = o.h.max(b.h); o.l = o.l.min(b.l); o.c = b.c;
                o.vol += b.vol; o.buy += b.buy; o.sell += b.sell;
                o.liq_long += b.liq_long; o.liq_short += b.liq_short;
                o.flow += b.flow;
                o.cvd = b.cvd;
                if b.oi.is_some() { o.oi = b.oi; }
                if b.funding_h.is_some() { o.funding_h = b.funding_h; }
                if b.funding_settled.is_some() { o.funding_settled = b.funding_settled; }
                if b.basis_bps.is_some() { o.basis_bps = b.basis_bps; }
                if b.ls.is_some() { o.ls = b.ls; }
            }
            _ => out.push(Bar { t, ..b.clone() }),
        }
    }
    out
}





/// Fractional bar index of time `t` (bars may have gaps; beyond either end extrapolate by `ms`).
fn idx_of(bars: &[Bar], t: i64, ms: i64) -> f32 {
    let i = bars.partition_point(|b| b.t <= t);
    if i == 0 { return (t - bars[0].t) as f32 / ms as f32; }
    let b = &bars[i - 1];
    (i - 1) as f32 + ((t - b.t) as f32 / ms as f32).min(if i < bars.len() { 0.999 } else { f32::MAX })
}

/// Time at fractional bar index `x`.
fn time_of(bars: &[Bar], x: f32, ms: i64) -> i64 {
    let i = (x.floor().max(0.0) as usize).min(bars.len() - 1);
    bars[i].t + ((x - i as f32) * ms as f32) as i64
}



/// 指标线悬停: one formula line drawn this frame, with the screen points its tag is hit-tested
/// against and the identity a click pins.
struct LineHit {
    /// the indicator's name and the plot's index inside it
    key: (String, usize),
    name: String,
    var: String,
    col: Color32,
    /// the visible bars' screen points and values, split where a NaN broke the line
    segs: Vec<Vec<(Pos2, f64)>>,
}

/// One paint phase of `Chart::show`: the frame's data and the widget's geometry.
struct Cx<'a> {
    a: &'a Agg, market: Market, smarket: Market, live: bool, editing: bool, loading_tf: bool,
    raw: &'a [Bar], bars: &'a [Bar], vis: &'a [Bar], i0: usize, i1: usize,
    /// the whole widget, the price area (legend rows and plot), the plot under the legend, the top of the time axis
    rect: Rect, main: Rect, main_plot: Rect, time_top: f32,
    fr: &'a Frame, ps: PScale, lo: f64, hi: f64,
    resp: &'a egui::Response,
    /// paints anywhere in the widget (the price axis column included)
    painter: &'a egui::Painter,
    /// the price grid's values and the bars of the time labels (the dotted grid)
    grid: &'a [f64], times: &'a [usize],
}

/// What a frame charts, besides the widget's geometry.
struct Data<'a> { a: &'a Agg, market: Market, smarket: Market, live: bool, loading_tf: bool, raw: &'a [Bar], bars: &'a [Bar], base: &'a str }

impl Data<'_> {
    fn cx<'b>(&'b self, f: &'b charting::Frame, editing: bool) -> Cx<'b> {
        let time_top = f.panes.last().map_or(f.plot.bottom(), |p| p.1.bottom());
        Cx { a: self.a, market: self.market, smarket: self.smarket, live: self.live, editing, loading_tf: self.loading_tf,
            raw: self.raw, bars: self.bars, vis: &self.bars[f.i0..=f.i1], i0: f.i0, i1: f.i1,
            rect: f.rect, main: f.legend.union(f.plot), main_plot: f.plot, time_top,
            fr: &f.axis, ps: f.scale, lo: f.scale.lo, hi: f.scale.hi, resp: f.response, painter: &f.full, grid: &f.grid, times: &f.times }
    }
}

/// The app's layers as the widget's overlay, with what one depth hands the next.
struct Ov<'a> {
    ch: &'a mut Chart, d: Data<'a>, panes: Vec<Pane>,
    /// auto-fit on (the "A" button lit)
    auto: bool,
    /// axis tags and labels placed so far (reserved in the widget's layout once the plot is painted)
    taken: Vec<Rect>,
    /// third legend row: each overlay's name, value and colour
    legend3: Vec<(String, String, Color32)>,
    mark: Option<f64>, mark_ax: Option<Rect>,
    fp_text: bool, mas: Vec<(Vec<Option<f64>>, MaLine)>, lmax: f64,
    /// hovered bar (else the newest), the premium pane's lines, each pane's value range (for the crosshair)
    hi_idx: usize, prem: Vec<pane::Prem>, ranges: Vec<(Rect, Option<(f64, f64)>)>,
    /// the pane rows' top edges and rows this frame, for the divider and value-axis hit-tests next frame
    tops: Vec<f32>, rects: Vec<Rect>,
    /// the replay bar is drawn after the widget (it needs `&mut Ui`): plot, bar axis, hovered bar's time
    replay_at: Option<(Rect, Frame, Option<i64>)>,
}

impl charting::Overlay for Ov<'_> {
    fn paint(&mut self, z: Z, f: &mut charting::Frame) {
        let editing = self.ch.drag.is_some() || self.ch.line_drag.is_some();
        match z {
            Z::Back => {
                // the layers size bars from this frame's zoom; a released drag ends a drawing's move
                self.ch.bar_w = f.axis.bar_w;
                // 指标线悬停: this frame's lines are collected again as the panes paint
                self.ch.line_hits.clear();
                if f.response.drag_stopped() { self.ch.drag = None; }
                let cx = self.d.cx(f, editing);
                cx.painter.rect_filled(cx.rect, 0, panel());
                // the liquidation map is opaque (Hyperdash style): it goes first, so the grid and the book heatmap stay on top of it
                if let Some((c, usd)) = self.ch.liq_layer(f.ui, &cx) {
                    // the colour scale in words: dark purple $0, pale yellow this much (Hyperdash draws it as a bar)
                    let scale = usd.map_or(String::new(), |u| format!(" · $0 – ${}", fmt_usd_short(u)));
                    self.legend3.push((super::l("Liquidation map").into(), format!("{}{scale}", super::l("above: shorts · below: longs")), c));
                }
                self.ch.backdrop(f.ui, &cx);
            }
            Z::BelowCandles => {
                let cx = self.d.cx(f, editing);
                let (a, smarket, main) = (cx.a, cx.smarket, cx.main);
                // label layout: the last-price axis tag is placed first; every other label moves up or
                // down until it overlaps none of them (place())
                let last = cx.bars.last().unwrap();
                let ly = cx.ps.y(last.c);
                self.taken = vec![Rect::from_min_size(pos2(main.right() + 2.0, ly - 10.0), vec2(AXIS_W - 4.0, 34.0))];
                // the tags that matter most are reserved before any context level: mark price, then the
                // account's own position / order lines (drawn later, in their reserved slots)
                self.mark = if self.ch.mark && smarket == Market::Perp && cx.live {
                    match self.ch.src {
                        Some(e) => a.venues.get(&(e, Market::Perp)).and_then(|v| v.mark),
                        // the aggregate chart: the order venue's mark, the one the header shows (user choice 2026-11-03; an
                        // OI-weighted mean across venues sat a few bp off it, Hyperliquid / Lighter premiums pulling it)
                        None => self.ch.mark_ex.and_then(|e| a.venues.get(&(e, Market::Perp))).and_then(|v| v.mark),
                    }
                } else { None };
                self.mark_ax = self.mark.filter(|m| *m > cx.lo && *m < cx.hi).map(|mk| place(Rect::from_min_size(pos2(main.right() + 2.0, cx.ps.y(mk) - 9.0), vec2(AXIS_W - 4.0, 18.0)), &mut self.taken));
                self.ch.levels(&cx, &mut self.taken, &mut self.legend3);
                self.fp_text = self.ch.candles(&cx);
            }
            Z::AboveCandles => {
                let cx = self.d.cx(f, editing);
                let hi_idx = f.hover_i.unwrap_or(cx.bars.len() - 1);
                (self.mas, self.lmax) = self.ch.studies(&cx, &mut self.legend3);
                self.ch.script_overlay(&cx, &mut self.legend3, hi_idx);
                self.ch.main_overlays(&cx, &mut self.legend3, hi_idx);
                self.ch.markers(f.ui, &cx, self.fp_text);
                self.ch.account_lines(f.ui, &cx, &mut self.taken);
                let last = cx.bars.last().unwrap();
                self.ch.last_price(&cx, last, cx.ps.y(last.c), self.mark, self.mark_ax, &mut self.legend3);
                self.ch.drawings_ui(f.ui, f.response, &f.full, cx.bars, &f.axis, cx.main, f.scale, self.d.base, false);
                self.hi_idx = f.hover_i.unwrap_or(cx.bars.len() - 1);
                self.prem = if self.panes.contains(&Pane::Premium) { pane::premium_lines(cx.a, cx.smarket, cx.vis, self.ch.tf * 60_000, self.hi_idx.checked_sub(cx.i0)) } else { vec![] };
                // the widget's price labels skip what the app placed on the axis
                for r in self.taken.drain(..) { f.reserve(r); }
            }
            Z::Top => {
                let cx = self.d.cx(f, editing);
                // the crosshair follows the pointer over the plot, the legend and the panes
                let hover = f.hover_i.and(f.response.hover_pos());
                self.ch.axis_chrome(f.ui, &cx, self.auto);
                self.ch.crosshair(f.ui, &cx, f, hover, self.hi_idx, &self.ranges);
                self.ch.legend(&cx, self.hi_idx, std::mem::take(&mut self.mas), self.lmax, std::mem::take(&mut self.legend3));
                self.ch.line_hover(&cx, f.response);
                self.ch.paint_toast(f.ui, &cx);
                self.replay_at = Some((cx.main_plot, *cx.fr, hover.map(|_| cx.bars[self.hi_idx].t)));
            }
        }
    }

    fn pane(&mut self, id: u32, p: &mut charting::PaneFrame) {
        self.tops.push(p.rect.top());
        self.rects.push(p.rect);
        let Some(&pn) = self.panes.get(id as usize) else { return };
        // 副图指标: a right-click opens the pane's own menu (it edits this indicator, not the candles')
        if p.response.secondary_clicked() {
            if let Some(pos) = p.response.interact_pointer_pos().filter(|q| p.rect.contains(*q)) {
                let i = p.axis.idx(pos.x).round() as isize;
                let i = i.clamp(p.i0 as isize, p.i1 as isize) as usize;
                self.ch.pane_menu = Some((id as usize, pos, self.d.bars.get(i).map_or(0, |b| b.t)));
                self.ch.menu = None;
            }
        }
        let zoom = self.ch.pane_zoom.get(id as usize).copied().unwrap_or(1.0);
        let shift = self.ch.pane_shift.get(id as usize).copied().unwrap_or(0.0);
        p.range = self.ch.draw_pane(&p.painter, pn, p.rect, self.d.bars, p.i0, p.i1, &p.axis, self.hi_idx, &self.prem, &self.d.a.opt_min, (zoom, shift));
        self.ranges.push((p.rect, p.range));
        // 画线工具 on the pane too: the same drawings on the pane's own value scale (its range is
        // known only now), kept under their own zone so each indicator keeps its own lines
        if let Some((lo, hi)) = p.range {
            let zone = self.ch.pane_zone(self.d.base, pn);
            let ps = PScale { lo, hi, log: false, r: charting::pane::inner(p.rect) };
            self.ch.drawings_ui(p.ui, p.response, &p.painter, self.d.bars, &p.axis, p.rect, ps, &zone, true);
        }
    }

    /// A drag that starts on an account line (hit-tested last frame) moves it, else one on a drawing edits it; not
    /// on the price axis, and no account line while a drawing tool is armed (panning stays on: placing is click-only).
    fn claims_drag(&mut self, pos: Pos2, on_axis: bool) -> bool {
        let ch = &mut *self.ch;
        ch.pane_pan = None;
        // a divider between the plot and the panes (or between two panes) resizes them instead of panning;
        // only in the plot area: in the numbers column right of it the drag scales that pane's range
        if !on_axis && let Some(i) = ch.pane_tops.iter().enumerate().position(|(k, t)| (pos.y - *t).abs() <= 4.0 && ch.pane_rects.get(k).is_some_and(|r| pos.x <= r.right())) {
            ch.line_drag = None;
            ch.drag = None;
            let h = (0..ch.pane_tops.len()).map(|k| ch.pane_h.get(k).copied().unwrap_or(SUB_H)).collect();
            ch.pane_drag = Some((i, pos.y, h));
            return true;
        }
        // a drag on a sub-pane's value axis (the numbers right of it) scales that pane's range, like the price axis
        if !on_axis && let Some(i) = ch.pane_rects.iter().position(|r| pos.x > r.right() && r.y_range().contains(pos.y)) {
            ch.line_drag = None;
            ch.drag = None;
            ch.pane_zoom_drag = Some((i, pos.y, ch.pane_zoom.get(i).copied().unwrap_or(1.0)));
            return true;
        }
        // a drawing hit last frame grabs the drag: in the price plot or in a sub-pane, each with its own zone
        let pane = if on_axis { None } else { ch.pane_rects.iter().position(|r| r.contains(pos)) };
        let zone = match pane.and_then(|i| self.panes.get(i)) {
            Some(pn) => ch.pane_zone(self.d.base, *pn),
            None => self.d.base.to_string(),
        };
        let grab = ch.hot.clone().filter(|h| h.0 == zone && h.2 != LOCKED);
        // a drag that starts in a sub-pane's body moves that pane's values (the price plot stays),
        // unless it grabbed a drawing there
        if let Some(i) = pane.filter(|_| grab.is_none()) { ch.pane_pan = Some(i); }
        ch.line_drag = if on_axis || ch.tool.is_some() { None } else { ch.line_hot };
        ch.drag = if on_axis || ch.line_drag.is_some() || grab.is_none() { None } else { grab };
        ch.line_drag.is_some() || ch.drag.is_some()
    }

    /// A double-click on a drawing does not reset the view.
    fn allows_reset(&mut self, _: Pos2) -> bool { self.ch.hot.is_none() }
}

impl Chart {
    /// 指标线悬停: the line nearest the pointer (within a few pixels), with the value at that point.
    fn line_hit_at(&self, pos: Pos2) -> Option<(usize, f64)> {
        let mut best: Option<(usize, f32, f64)> = None;
        for (i, h) in self.line_hits.iter().enumerate() {
            for seg in &h.segs {
                for w in seg.windows(2) {
                    let (a, va) = w[0];
                    let (b, vb) = w[1];
                    let ab = b - a;
                    let l2 = ab.length_sq();
                    let t = if l2 <= f32::EPSILON { 0.0 } else { ((pos - a).dot(ab) / l2).clamp(0.0, 1.0) };
                    let d = pos.distance(a + ab * t);
                    if best.is_none_or(|(_, bd, _)| d < bd) { best = Some((i, d, va + (vb - va) * t as f64)); }
                }
                if let [(a, va)] = seg.as_slice() {
                    let d = pos.distance(*a);
                    if best.is_none_or(|(_, bd, _)| d < bd) { best = Some((i, d, *va)); }
                }
            }
        }
        best.filter(|(_, d, _)| *d <= 5.0).map(|(i, _, v)| (i, v))
    }

    /// 指标线悬停: a click pins the line under the pointer (an empty click unpins); a hover shows a
    /// white tag with the indicator's name, the plot's name and the value at that point.
    fn line_hover(&mut self, cx: &Cx, resp: &egui::Response) {
        if resp.clicked() && self.tool.is_none() {
            let pick = resp.interact_pointer_pos()
                .and_then(|p| self.line_hit_at(p))
                .map(|(i, _)| self.line_hits[i].key.clone());
            self.line_lock = pick;
        }
        // the pinned line, redrawn thicker above the frame's own paint
        if let Some(k) = &self.line_lock {
            if let Some(h) = self.line_hits.iter().find(|h| &h.key == k) {
                let p = cx.painter.with_clip_rect(cx.rect);
                for seg in &h.segs {
                    let pts: Vec<Pos2> = seg.iter().map(|x| x.0).collect();
                    if pts.len() > 1 {
                        p.add(egui::Shape::line(pts.clone(), Stroke::new(4.5, h.col.gamma_multiply(0.35))));
                        p.add(egui::Shape::line(pts, Stroke::new(2.0, h.col)));
                    }
                }
            }
        }
        let Some(pos) = resp.hover_pos() else { return };
        let Some((i, v)) = self.line_hit_at(pos) else { return };
        let h = &self.line_hits[i];
        let head = if h.var.is_empty() || h.var == h.name { h.name.clone() } else { format!("{}  {}", h.name, h.var) };
        let g1 = cx.painter.layout_no_wrap(head, prop_s(10.0), Color32::from_rgb(105, 105, 105));
        let g2 = cx.painter.layout_no_wrap(fmt::fmt_big(v), mono_s(11.0), Color32::from_rgb(25, 25, 25));
        let (w, hh) = (g1.size().x.max(g2.size().x) + 16.0, g1.size().y + g2.size().y + 11.0);
        let mut at = pos + vec2(14.0, 14.0);
        if at.x + w > cx.rect.right() - 4.0 { at.x = pos.x - w - 14.0; }
        if at.y + hh > cx.rect.bottom() - 4.0 { at.y = pos.y - hh - 14.0; }
        let r = Rect::from_min_size(at, vec2(w, hh));
        let g1h = g1.size().y;
        cx.painter.rect_filled(r, 3.0, Color32::from_rgb(248, 248, 248));
        cx.painter.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_rgb(160, 160, 160)), egui::StrokeKind::Outside);
        cx.painter.galley(pos2(r.left() + 8.0, r.top() + 4.0), g1, Color32::from_rgb(105, 105, 105));
        cx.painter.galley(pos2(r.left() + 8.0, r.top() + 4.0 + g1h), g2, Color32::from_rgb(25, 25, 25));
    }

    /// Shows a custom indicator of the indicators folder on this chart (a pane, or over the candles when the
    /// formula says `{主图}`). One already shown is left as it is. A `{主图}` formula takes the main
    /// indicator's slot instead of a script entry, so 主图指标 and the templates see it as the main one.
    pub fn show_script(&mut self, stem: &str) {
        if crate::script::draws_on_main(stem) { self.set_main_ind(stem); return; }
        if !self.scripts.iter().any(|s| s == stem) { self.scripts.push(stem.to_string()); }
    }

    /// Shows an indicator by the key the indicator lists use: a built-in main-chart overlay
    /// (`sys:MA`) or a script of the indicators folder.
    pub fn show_indicator(&mut self, key: &str) {
        match key.strip_prefix("sys:").and_then(crate::builtin::find) {
            Some(b) => self.set_overlay(b.switch, true),
            None => self.show_script(key),
        }
    }

    /// 公式管理器: shows a built-in's editable copy, and turns the built-in itself off so the same lines
    /// are not drawn twice (and the copy takes the pane's place on a sub-chart).
    pub fn show_copy(&mut self, stem: &str) {
        if let Some(b) = crate::builtin::MAIN.iter().find(|b| b.stem().eq_ignore_ascii_case(stem)) {
            self.set_overlay(b.switch, false);
        }
        self.show_script(stem);
        let Some(sub) = crate::builtin::find_sub(stem) else { return };
        // a copy edited to draw on the main chart is no longer a sub-pane
        if !self.scripts.iter().any(|s| s == stem) { return; }
        let from = self.panes.iter_mut().find(|(p, _)| p.key() == sub.pane_key).map(|(p, on)| {
            *on = false;
            p.key().to_string()
        });
        let to = format!("script:{stem}");
        if !self.pane_order.iter().any(|k| *k == to) {
            let at = from.as_deref().and_then(|from| self.pane_order.iter().position(|k| *k == from));
            match at {
                Some(i) => self.pane_order[i] = to,
                None if from.is_some() && !self.pane_order.is_empty() => self.pane_order.push(to),
                None => {}
            }
        }
    }

    /// 主图指标: whether a built-in overlay is on (the picker's check state).
    pub(crate) fn overlay_on(&self, s: crate::builtin::Switch) -> bool {
        use crate::builtin::Switch::*;
        match s { Ma => self.ma, Boll => self.bb, Vwap => self.vwap, Sr => self.sr, Footprint => self.fp, Liqmap => self.liqmap, Walls => self.walls, Mark => self.mark }
    }

    /// 主图指标: turns a built-in overlay on or off.
    pub(crate) fn set_overlay(&mut self, s: crate::builtin::Switch, on: bool) {
        use crate::builtin::Switch::*;
        match s {
            Ma => self.ma = on, Boll => self.bb = on, Vwap => self.vwap = on, Sr => self.sr = on,
            Footprint => self.fp = on, Liqmap => self.liqmap = on, Walls => self.walls = on, Mark => self.mark = on,
        }
    }

    /// T1_FEAR: leaves only the 恐慌 pane on (screenshots).
    pub(crate) fn show_only_fear(&mut self) {
        if !self.panes.iter().any(|(p, _)| matches!(p, Pane::Fear)) { self.panes.push((Pane::Fear, true)); }
        for (p, on) in self.panes.iter_mut() { *on = matches!(p, Pane::Fear); }
    }

    pub fn show(&mut self, ui: &mut Ui, a: &Agg, market: Market, base: &str) {
        if let Ok(s) = std::env::var("T1_SCRIPT") { self.show_script(&s); }
        // one-time move to the calmer defaults (fewer overlays on by default); each stays a toggle
        if self.style < 2 { self.ma = false; self.walls = false; self.cone = false; self.style = 2; }
        // panes added after a layout was saved
        for p in [Pane::Premium, Pane::Ofi, Pane::BookFlow, Pane::Rsi, Pane::Macd, Pane::Delta, Pane::Iv, Pane::Skew, Pane::Fear] { if !self.panes.iter().any(|x| x.0 == p) { self.panes.push((p, false)); } }
        let smarket = if market == Market::Margin { Market::Spot } else { market };
        // 指标窗口个数: the count picked in the right-click menu, applied before the panes are listed
        if let Some(n) = self.pane_count_req.take() { self.apply_pane_count(n, smarket); }
        // 恐慌 pane: the panic index over every loaded minute (cheap enough once per new bar)
        if let Some(s) = a.series.get(&(None, Market::Perp)) {
            let key = (s.bars.len(), s.bars.back().map_or(0, |b| b.t));
            if self.panic_key != key {
                self.panic_key = key;
                let all: Vec<Bar> = s.bars.iter().cloned().collect();
                self.panic_line = all.iter().zip(depth::agg::panic_hist(&all)).filter_map(|(b, v)| Some((b.t, v?))).collect();
            }
        }
        self.wants_options = self.panes.iter().any(|(p, on)| *on && matches!(p, Pane::Iv | Pane::Skew));
        // the symbol the 便签 list edits (the toolbar draws before the bars have loaded)
        self.base_unit = base.to_string();
        self.toolbar(ui, a, smarket, base);
        // the 主图指标 dialogs work while the bars are still loading, and a tuned value applies this frame
        self.ind_dialogs(ui, smarket);
        let Some((raw, bars, loading_tf, now, next_t, live)) = self.load_bars(ui, a, smarket) else { return };

        let mut panes: Vec<Pane> = self.panes.iter().filter(|(p, on)| *on && (!p.perp_only() || smarket == Market::Perp)).map(|(p, _)| *p).collect();
        // custom indicators under the built-in panes; a deleted file just drops out
        let key = format!("{}|{}|{:?}|{:?}", self.base_unit, self.tf, self.src, smarket);
        // a tuned parameter changes the run, so it is part of the cache key
        let run_key = |stem: &str| match self.ind_params.get(stem) {
            Some(p) if !p.is_empty() => format!("{key}|{}", p.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",")),
            _ => key.clone(),
        };
        let no_params = std::collections::BTreeMap::new();
        let params_of = |stem: &str| self.ind_params.get(stem).unwrap_or(&no_params);
        self.script_out = self.scripts.iter().filter_map(|s| crate::script::run_with(s, &run_key(s), &bars, params_of(s))).collect();
        // the main-chart indicator and the temporary overlays, with their tuned parameters
        self.main_out = self.main_ind.as_ref().filter(|_| self.main_ind_on)
            .and_then(|s| crate::script::run_with(s, &run_key(s), &bars, params_of(s)));
        self.overlay_out = self.overlay_tmp.iter().filter_map(|s| crate::script::run_with(s, &run_key(s), &bars, params_of(s))).collect();
        // an overlay formula draws on the price plot instead of taking a pane
        panes.extend((0..self.script_out.len()).filter(|i| !self.script_out[*i].overlay).map(|i| Pane::Script(i as u16)));
        // 选择副图指标 keeps the pane's place: lay them out in the remembered order first
        self.order_panes(&mut panes);
        // legend rows sit above the plot: OHLC, MAs, then the overlays' key values when any is on
        let overlays = self.sr || self.vwap || self.cone || self.poly || self.bb || ((self.mark || self.liqmap) && smarket == Market::Perp);
        let inset = if overlays && self.ma && self.mas.iter().any(|m| m.on) { 70.0 } else if overlays { 52.0 } else { 48.0 };
        // the price plot keeps at least 120 points: panes that do not fit stay off (a small layout cell)
        panes.truncate(((ui.available_height() - TIME_H - inset - 120.0) / SUB_H).max(0.0) as usize);
        // dragging a pane's top divider resizes only the pane under it: the divider follows the
        // pointer, the price plot absorbs the height difference, every other pane keeps its height
        if let Some((i, y0, h0)) = &self.pane_drag {
            let n = panes.len();
            if *i < n {
                if let Some(p) = ui.input(|inp| inp.pointer.interact_pos()) {
                    let dy = p.y - *y0;
                    // the panes may take what the plot leaves above its 120 points; the other panes'
                    // heights stay as they were, so this one stops there
                    let have = (ui.available_height() - TIME_H - inset - 120.0).max(MIN_PANE);
                    let others: f32 = (0..n).filter(|k| k != i).map(|k| h0.get(k).copied().unwrap_or(SUB_H)).sum();
                    let max = (have - others).max(MIN_PANE);
                    let mut h: Vec<f32> = (0..n).map(|k| h0.get(k).copied().unwrap_or(SUB_H)).collect();
                    h[*i] = (h0.get(*i).copied().unwrap_or(SUB_H) - dy).clamp(MIN_PANE, max);
                    if self.pane_h.len() < n { self.pane_h.resize(n, SUB_H); }
                    self.pane_h[..n].copy_from_slice(&h);
                }
            }
        }
        // a vertical drag in a pane's body pans that pane's values, like a vertical drag on the price plot pans
        // the price graph; the price plot keeps its own (the widget ignores a drag started outside it)
        if let Some(i) = self.pane_pan {
            let dy = ui.input(|inp| inp.pointer.delta().y);
            if let Some(rect) = self.pane_rects.get(i).copied().filter(|_| dy != 0.0) {
                let ih = (rect.height() - 22.0).max(10.0);
                if self.pane_shift.len() <= i { self.pane_shift.resize(i + 1, 0.0); }
                self.pane_shift[i] = (self.pane_shift[i] + dy / ih).clamp(-20.0, 20.0);
            }
        }
        // dragging a pane's value axis zooms that pane (down stretches the range, like the price axis), kept until
        // a double-click resets the chart
        if let Some((i, y0, z0)) = self.pane_zoom_drag {
            if let Some(p) = ui.input(|inp| inp.pointer.interact_pos()) {
                if self.pane_zoom.len() <= i { self.pane_zoom.resize(i + 1, 1.0); }
                self.pane_zoom[i] = (z0 * ((p.y - y0) * 0.006).exp()).clamp(0.2, 5.0);
            }
        }
        // the footprint paints its own bars (`candles`)
        let fp_on = self.fp && a.fp.get(&(self.src, smarket)).is_some_and(|f| f.bin > 0.0);

        let mut w = std::mem::take(&mut self.view);
        (w.view.bar_w, w.scale, w.inset_top, w.axis_w, w.time_h) = (self.bar_w, self.scale, inset, AXIS_W, TIME_H);
        // the saved heights can add up to more than the plot has (a template with more sub-panes than the
        // heights were dragged for): they shrink together so the price plot keeps its 120 points
        let have = (ui.available_height() - TIME_H - inset - 120.0).max(MIN_PANE);
        w.panes = self.fit_panes(panes.len(), have);
        w.max_bar_w = if self.fp { 160.0 } else { 60.0 };
        // the app's own last price (countdown, bid / ask, mark), crosshair (magnet, "+"), footprint and dotted grid
        (w.last_price, w.crosshair, w.candles, w.grid) = (false, false, !fp_on, false);
        (w.fmt_price, w.fmt_time) = (Some(fmt_dp as fn(f64, usize) -> String), Some(fmt::axis_time as fn(i64, charting::TimeLabel) -> String));
        let candles: Vec<charting::Candle> = bars.iter().map(|b| charting::Candle { t: b.t, o: b.o, h: b.h, l: b.l, c: b.c, v: b.vol }).collect();
        // another symbol / interval / source snaps the auto-fit; the interval's history arriving asks for the older page again
        let key = format!("{base}|{}|{:?}|{loading_tf}", self.tf, self.src);
        let auto = w.y_range.is_none();
        let bar_ms = self.tf * 60_000;
        let mut ov = Ov { ch: self, d: Data { a, market, smarket, live, loading_tf, raw: &raw, bars: &bars, base }, panes: panes.clone(), auto, taken: vec![], legend3: vec![],
            mark: None, mark_ax: None, fp_text: false, mas: vec![], lmax: 0.0, hi_idx: bars.len() - 1, prem: vec![], ranges: vec![], tops: vec![], rects: vec![], replay_at: None };
        let r = w.show(ui, &charting::ChartData { candles: &candles, bar_ms, key: &key }, &mut ov);
        let replay_at = ov.replay_at.take();
        let (tops, rects) = (std::mem::take(&mut ov.tops), std::mem::take(&mut ov.rects));
        (self.pane_tops, self.pane_rects) = (tops, rects);
        self.pane_list = panes;
        if r.response.drag_stopped() { self.pane_drag = None; self.pane_zoom_drag = None; self.pane_pan = None; }
        // a double-click resets the view (the widget's own price range too): the panes' zoom and pan go back to auto
        if r.response.double_clicked() {
            self.pane_zoom.iter_mut().for_each(|z| *z = 1.0);
            self.pane_shift.iter_mut().for_each(|s| *s = 0.0);
        }
        // a pane divider or value axis shows the vertical-resize cursor
        let ptr = ui.input(|i| i.pointer.interact_pos());
        if self.pane_drag.is_some() || self.pane_zoom_drag.is_some() || ptr.is_some_and(|p| {
            self.pane_tops.iter().any(|t| (p.y - t).abs() <= 4.0) || self.pane_rects.iter().any(|r| p.x > r.right() && r.y_range().contains(p.y))
        }) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        if std::mem::take(&mut self.reset_req) { w.reset(); }
        if std::mem::take(&mut self.auto_req) { w.y_range = None; }
        self.bar_w = w.view.bar_w;
        self.view = w;
        // the view reached the oldest loaded bar: ask for the page before it (not while the interval's history is still loading)
        if r.reached_start && !loading_tf { self.actions.push(ChartAct::Older(native_tf(self.tf))); }
        if let Some((plot, fr, hover_t)) = replay_at { self.replay_ui(ui, &r.response, plot, &fr, hover_t, next_t, now); }
        // 副图指标: the sub-pane's right-click menu (opened by `Ov::pane` above)
        self.pane_menu_ui(ui, &r.response);
        // the open 便签 editor (a window over the chart)
        self.note_window(ui.ctx());
    }

    /// The sub-panes' heights for a chart of `n` panes: what was dragged and saved, shrunk together when
    /// they add up to more than `have` points, so the price plot above always keeps its 120 points (the
    /// widget draws nothing at all when the panes overflow the chart).
    fn fit_panes(&self, n: usize, have: f32) -> Vec<(u32, f32)> {
        let mut hs: Vec<f32> = (0..n).map(|i| self.pane_h.get(i).copied().filter(|h| h.is_finite()).unwrap_or(SUB_H).max(MIN_PANE)).collect();
        if hs.iter().sum::<f32>() > have {
            let mut left = have;
            for (k, h) in hs.iter_mut().enumerate() {
                // each pane takes at most what is left once the rest keep their shortest height
                *h = h.min((left - MIN_PANE * (n - k - 1) as f32).max(MIN_PANE));
                left -= *h;
            }
        }
        hs.into_iter().enumerate().map(|(i, h)| (i as u32, h)).collect()
    }

    /// The bars to chart: the live 1m series resampled to the interval, stitched to native-interval
    /// history and cut at the replay bar; None (after drawing a placeholder) when there is nothing.
    /// Returns (1m bars, chart bars, interval history loading, time, next replay bar, live).
    fn load_bars(&mut self, ui: &mut Ui, a: &Agg, smarket: Market) -> Option<(Vec<Bar>, Vec<Bar>, bool, f64, Option<i64>, bool)> {
        let Some(series) = a.series.get(&(self.src, smarket)) else {
            ui.centered_and_justified(|ui| ui.label(t("chart.loading")));
            return None;
        };
        let mut raw: Vec<Bar> = series.bars.iter().cloned().collect();
        let mut bars = resample(&raw, self.tf);
        // native-interval history, resampled when the interval is built from a smaller one
        let nt = if self.idx { self.tf } else { native_tf(self.tf) };
        let tf_hist = (nt > 1).then(|| a.tf.get(&(nt as u32)).and_then(|s| s.bars(self.src, smarket))).flatten()
            .map(|h| if nt == self.tf { h.to_vec() } else { resample(h, self.tf) });
        let loading_tf = nt > 1 && tf_hist.is_none();
        if let (Some(h), Some(first)) = (tf_hist.as_deref(), raw.first()) { bars = stitch(h, bars, first.t, self.tf); }
        // a cross-venue bar opened by trades before any index price exists has no OHLC yet: a zero
        // low would stretch the price axis to 0
        bars.retain(|b| b.l > 0.0 && b.c > 0.0);
        if bars.is_empty() { ui.centered_and_justified(|ui| ui.label(t("chart.empty"))); return None; }
        // bar replay: advance while playing, then hide every bar after the replay bar
        let now = ui.input(|i| i.time);
        let mut next_t = None;
        if let Some(r) = self.replay.as_mut() {
            if let (Some(mut at), true) = (r.at, r.playing) {
                let step = 1.0 / SPEEDS[r.speed];
                while now - r.last >= step {
                    r.last += step;
                    match bars.iter().find(|b| b.t > at) { Some(b) => at = b.t, None => { r.playing = false; break; } }
                }
                r.at = Some(at);
                // one repaint per step, not every frame
                if r.playing { ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((r.last + step - now).max(0.0))); }
            } else { r.last = now; }
            next_t = r.at.and_then(|at| bars.iter().find(|b| b.t > at).map(|b| b.t));
        }
        // live-only overlays (book, liquidation map, account lines, bid / ask) are off in a replay
        let live = !self.replay.is_some_and(|r| r.at.is_some());
        if let Some(at) = self.replay.and_then(|r| r.at) {
            bars.truncate(bars.partition_point(|b| b.t <= at).max(1));
            let end = bars.last().map_or(at, |b| b.t) + self.tf * 60_000;
            raw.truncate(raw.partition_point(|b| b.t < end));
        }
        Some((raw, bars, loading_tf, now, next_t, live))
    }

    /// Replay: picking the start bar (vertical line under the pointer, click to start), then the
    /// play / step / speed / exit bar at the bottom of the plot; Right arrow steps one bar.
    #[allow(clippy::too_many_arguments)]
    fn replay_ui(&mut self, ui: &mut Ui, resp: &egui::Response, plot: Rect, fr: &Frame, hover_t: Option<i64>, next_t: Option<i64>, now: f64) {
        let painter = &ui.painter_at(resp.rect);
        let Some(r) = self.replay.as_mut() else { return };
        if r.at.is_none() {
            if let (Some(p), Some(ht)) = (resp.hover_pos().filter(|p| plot.contains(*p)), hover_t) {
                let x = fr.x(fr.idx(p.x).round());
                painter.vline(x, plot.top()..=plot.bottom(), Stroke::new(1.5, accent()));
                painter.rect_filled(Rect::from_min_max(pos2(x, plot.top()), plot.right_bottom()), 0, panel().gamma_multiply(0.6));
                if resp.clicked() { r.at = Some(ht); r.last = now; self.view.view.right = 0.0; }
            }
        } else if resp.hovered() && ui.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
            if let Some(n) = next_t { r.at = Some(n); }
        }
        // a floating control bar, styled as a popup (radius 6, hairline, soft shadow)
        let w = if r.at.is_some() { 252.0 } else { painter.layout_no_wrap(t("replay.pick").to_string(), prop_m(12.5), fg()).size().x + 64.0 };
        let bar = Rect::from_center_size(pos2(plot.center().x, plot.bottom() - 26.0), vec2(w, 36.0));
        painter.add(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(if light() { 32 } else { 120 }) }.as_shape(bar, 6));
        painter.rect(bar, 6, popup_bg(), Stroke::new(1.0, line()), egui::StrokeKind::Inside);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(4.0, 4.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        child.spacing_mut().item_spacing.x = 2.0;
        let mut exit = false;
        if r.at.is_some() {
            let playing = r.playing;
            if kit::icon_button(&mut child, kit::H, false, |p, rr, c| {
                let m = rr.center();
                if playing { for dx in [-2.5f32, 2.5] { p.rect_filled(Rect::from_center_size(m + vec2(dx, 0.0), vec2(2.5, 10.0)), 1, c); } }
                else { p.add(egui::Shape::convex_polygon(vec![m + vec2(-3.5, -5.5), m + vec2(5.5, 0.0), m + vec2(-3.5, 5.5)], c, Stroke::NONE)); }
            }).on_hover_text(t("replay.play")).clicked() { r.playing = !r.playing; r.last = now; }
            if kit::icon_button(&mut child, kit::H, false, |p, rr, c| {
                let m = rr.center();
                p.add(egui::Shape::convex_polygon(vec![m + vec2(-4.5, -5.0), m + vec2(3.0, 0.0), m + vec2(-4.5, 5.0)], c, Stroke::NONE));
                p.rect_filled(Rect::from_center_size(m + vec2(4.5, 0.0), vec2(2.0, 10.0)), 0, c);
            }).on_hover_text(t("replay.step")).clicked() { if let Some(n) = next_t { r.at = Some(n); } }
            if kit::button(&mut child, &format!("{}x", SPEEDS[r.speed]), kit::Look::Ghost, kit::H, Some(40.0), true).on_hover_text(t("replay.speed")).clicked() { r.speed = (r.speed + 1) % SPEEDS.len(); }
            child.add_space(6.0);
            child.label(RichText::new(t("replay.title")).font(prop_m(12.5)).color(mu()));
        } else {
            child.add_space(8.0);
            child.label(RichText::new(t("replay.pick")).font(prop_m(12.5)).color(fg()));
        }
        child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let x = kit::icon_button(ui, kit::H, false, |p, rr, c| {
                let m = rr.center();
                p.line_segment([m + vec2(-4.0, -4.0), m + vec2(4.0, 4.0)], Stroke::new(1.4, c));
                p.line_segment([m + vec2(-4.0, 4.0), m + vec2(4.0, -4.0)], Stroke::new(1.4, c));
            });
            if x.on_hover_text(t("replay.exit")).clicked() { exit = true; }
        });
        if exit { self.replay = None; }
    }

    /// The chart's live price for alerts: the composite, or the charted venue's own mid.
    pub fn price(&self, a: &Agg, market: Market) -> Option<f64> {
        let m = if market == Market::Margin || market == Market::Option { Market::Spot } else { market };
        match self.src { None => a.mid(m), Some(e) => a.venues.get(&(e, m)).and_then(|v| v.mid()) }
    }

    /// Back to auto-fit at the live edge: a manual price range from one symbol is meaningless for
    /// another (BTC at 80k vs a coin at 0.3 would leave the chart empty).
    pub fn reset_view(&mut self) { self.view.y_range = None; self.view.view.right = 0.0; self.pending.clear(); self.liq = LiqCache::default(); self.cache = HeatCache::default(); }

    /// Keyboard zoom shortcut: one wheel notch in (`dir` > 0) or out, main chart and sub-panes together.
    pub fn zoom(&mut self, dir: f32) { self.view.zoom(dir); }

    /// How a coin opens from the Hunter page: 5 minute bars with the open interest and funding panes
    /// (liquidations are always drawn on the candles). Other panes stay as the user set them.
    pub fn hunter_view(&mut self) {
        self.tf = 5;
        for (p, on) in self.panes.iter_mut() { if matches!(p, Pane::Oi | Pane::Funding) { *on = true; } }
    }
}

/// Alert sounds: "none", macOS system sounds ("sys:Glass") and the bundled ones ("depth:chime").
const SYS_SOUNDS: [&str; 14] = ["Basso", "Blow", "Bottle", "Frog", "Funk", "Glass", "Hero", "Morse", "Ping", "Pop", "Purr", "Sosumi", "Submarine", "Tink"];
/// (id, i18n key, wav)
const OWN_SOUNDS: [(&str, &str, &[u8]); 4] = [
    ("chime", "sound.chime", include_bytes!("../../assets/sounds/chime.wav")), ("bell", "sound.bell", include_bytes!("../../assets/sounds/bell.wav")),
    ("alarm", "sound.alarm", include_bytes!("../../assets/sounds/alarm.wav")), ("pulse", "sound.pulse", include_bytes!("../../assets/sounds/pulse.wav")),
];

/// (id, display name) of every alert sound, bundled first.
pub fn sounds() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = OWN_SOUNDS.iter().map(|(k, key, _)| (format!("depth:{k}"), t(key).to_string())).collect();
    if cfg!(target_os = "macos") { v.extend(SYS_SOUNDS.iter().map(|n| (format!("sys:{n}"), n.to_string()))); }
    v.push(("none".into(), t("sound.none").to_string()));
    v
}

fn sound_name(id: &str) -> String { sounds().into_iter().find(|(k, _)| k == id).map_or_else(|| id.to_string(), |(_, n)| n) }

/// The file behind a sound id: a macOS system sound, or a bundled one written once to the cache
/// folder (the players need a file). None for "none", an unknown id, a system sound off macOS.
fn sound_path(id: &str) -> Option<std::path::PathBuf> {
    if let Some(n) = id.strip_prefix("sys:") {
        cfg!(target_os = "macos").then(|| std::path::PathBuf::from(format!("/System/Library/Sounds/{n}.aiff")))
    } else if let Some((k, _, wav)) = id.strip_prefix("depth:").and_then(|n| OWN_SOUNDS.iter().find(|(k, _, _)| *k == n)) {
        depth::sys::cache_dir().map(|d| d.join("sounds").join(format!("{k}.wav"))).filter(|p| p.exists() || {
            p.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::write(p, wav).is_ok()
        })
    } else { None }
}

/// Plays an alert sound without blocking (any OS, through `sys::play_sound_file`).
pub fn play_sound(id: &str) {
    if let Some(p) = sound_path(id) { depth::sys::play_sound_file(&p); }
}

/// Sound picker as a submenu (keeps the right-click menu open); choosing one plays it.
fn sound_menu(ui: &mut Ui, cur: &mut String) {
    ui.menu_button(format!("{}: {}", t("alert.sound"), sound_name(cur)), |ui| {
        for (id, name) in sounds() {
            if ui.selectable_label(*cur == id, name).clicked() { play_sound(&id); *cur = id; }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `show` on 300 one-minute bars, one 1200 x 800 frame per event batch.
    fn frames(ctx: &egui::Context, ch: &mut Chart, a: &Agg, batches: Vec<Vec<egui::Event>>) {
        for ev in batches {
            let input = egui::RawInput { events: ev, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| ch.show(ui, a, Market::Spot, "BTC"));
            // no renderer: the texture uploads are dropped on purpose
            out.textures_delta.clear();
        }
    }
    fn agg() -> Agg {
        let mut a = Agg::default();
        let t0 = 1_794_182_400_000;
        let bars = (0..300).map(|i| { let c = 80_000.0 + (i as f64 * 0.1).sin() * 400.0; Bar { t: t0 + i * 60_000, o: c - 50.0, h: c + 100.0, l: c - 100.0, c, vol: 1.0, ..Default::default() } }).collect();
        a.series.insert((None, Market::Spot), depth::agg::Series { bars });
        a
    }
    fn mv(x: f32, y: f32) -> egui::Event { egui::Event::PointerMoved(pos2(x, y)) }
    fn btn(x: f32, y: f32, down: bool) -> egui::Event { egui::Event::PointerButton { pos: pos2(x, y), button: egui::PointerButton::Primary, pressed: down, modifiers: Default::default() } }

    #[test]
    fn a_hover_tag_hits_the_line_under_the_pointer() {
        let mut c = Chart::default();
        c.line_hits.push(LineHit {
            key: ("MA".into(), 0), name: "MA".into(), var: "MA5".into(), col: Color32::RED,
            segs: vec![vec![(pos2(0.0, 0.0), 1.0), (pos2(10.0, 10.0), 2.0)]],
        });
        // on the segment: the tag names the line and its interpolated value
        let (i, v) = c.line_hit_at(pos2(5.0, 5.0)).unwrap();
        assert_eq!(i, 0);
        assert!((v - 1.5).abs() < 1e-6, "{v}");
        // a few pixels off still counts, far off does not
        assert!(c.line_hit_at(pos2(5.0, 8.0)).is_some());
        assert!(c.line_hit_at(pos2(5.0, 40.0)).is_none());
    }

    #[test]
    fn the_interval_pills_go_short_to_long() {
        let mins: Vec<i64> = TFS.iter().map(|t| t.0).collect();
        assert!(mins.windows(2).all(|w| w[0] < w[1]), "{mins:?}");
        assert!(mins.contains(&3), "3m belongs between 1m and 5m");
        assert_eq!(&mins[..3], &[1, 3, 5]);
        assert_eq!(TFS[TF_QUICK].1, "6MO", "only half-year and year fold into the menu");
    }

    #[test]
    fn the_full_time_label_carries_the_year() {
        // 1_794_182_400_000 is 2026-11-09T00:00Z: the crosshair label must name the year
        let s = fmt::fmt_time_full(1_794_182_400_000);
        assert!(s.starts_with("2026/"), "{s}");
        assert_eq!(s.split(' ').count(), 2, "{s}");
        assert!(fmt::fmt_time(1_794_182_400_000, true).ends_with("11/8") || fmt::fmt_time(1_794_182_400_000, true).ends_with("11/9"), "the axis label stays month and day");
    }

    #[test]
    fn the_widget_pans_asks_for_older_bars_and_resets() {
        let (a, ctx) = (agg(), egui::Context::default());
        let mut ch = Chart { heat: false, ..Default::default() };
        frames(&ctx, &mut ch, &a, vec![vec![], vec![]]);
        assert!(ch.actions.is_empty() && ch.view.view.right == 0.0);
        // a long drag right pans back to the oldest bar: one request for the page before it
        let (x0, y) = (300.0, 300.0);
        frames(&ctx, &mut ch, &a, vec![vec![mv(x0, y)], vec![btn(x0, y, true)], vec![mv(x0 + 400.0, y)], vec![mv(x0 + 800.0, y)], vec![btn(x0 + 800.0, y, false)], vec![], vec![]]);
        assert!(ch.view.view.right > 100.0, "{:?}", ch.view.view);
        assert_eq!(ch.actions.iter().filter(|x| matches!(x, ChartAct::Older(1))).count(), 1, "{:?}", ch.actions);
        // a double-click on the empty plot goes back to the live edge
        frames(&ctx, &mut ch, &a, vec![vec![mv(x0, y)], vec![btn(x0, y, true)], vec![btn(x0, y, false)], vec![btn(x0, y, true)], vec![btn(x0, y, false)], vec![]]);
        assert_eq!(ch.view.view.right, 0.0);
    }

    #[test]
    fn saved_pane_heights_shrink_to_keep_the_price_plot() {
        // a template with two sub-panes sharing heights dragged for a taller layout: 492 + 299 overflows
        let ch = Chart { pane_h: vec![492.0, 299.0, 174.0], ..Default::default() };
        let panes = ch.fit_panes(2, 700.0);
        let sum: f32 = panes.iter().map(|p| p.1).sum();
        assert!(sum <= 700.0 + 0.01, "{panes:?}");
        assert!(panes.iter().all(|p| p.1 >= MIN_PANE), "{panes:?}");
        assert!((panes[0].1 - 492.0).abs() < 0.01, "{panes:?}");
        // heights that fit are left alone, and a pane saved without one takes the default
        assert_eq!(ch.fit_panes(1, 700.0), vec![(0, 492.0)]);
        assert_eq!(ch.fit_panes(4, 1100.0), vec![(0, 492.0), (1, 299.0), (2, 174.0), (3, SUB_H)]);
        // a chart whose panes overflow is drawn, not left blank (the widget bails out when they leave the
        // price plot no height): every pane keeps its shortest height and still gets a row
        let (a, ctx) = (agg(), egui::Context::default());
        let mut ch = Chart { heat: false, pane_h: vec![900.0; 3], ..Default::default() };
        frames(&ctx, &mut ch, &a, vec![vec![], vec![]]);
        assert!(!ch.pane_tops.is_empty(), "the chart drew nothing: {:?}", ch.pane_tops);
    }

    #[test]
    fn vertical_drag_moves_the_price_graph() {
        let (a, ctx) = (agg(), egui::Context::default());
        let mut ch = Chart { heat: false, ..Default::default() };
        frames(&ctx, &mut ch, &a, vec![vec![], vec![]]);
        assert!(ch.view.y_range.is_none());
        let (x, y0) = (600.0, 250.0);
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, y0)], vec![btn(x, y0, true)], vec![mv(x, y0 + 100.0)], vec![btn(x, y0 + 100.0, false)], vec![]]);
        assert!(ch.view.y_range.is_some(), "a vertical drag should freeze the price range");
    }

    #[test]
    fn the_divider_under_the_plot_resizes_the_panes_not_the_time() {
        let (a, ctx) = (agg(), egui::Context::default());
        let mut ch = Chart { heat: false, ..Default::default() };
        frames(&ctx, &mut ch, &a, vec![vec![], vec![]]);
        let (x, y) = (600.0, *ch.pane_tops.first().expect("three panes are on"));
        // drag the divider up 30: the first pane grows, the plot gives up the same 30 points, no panning
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, y)], vec![btn(x, y, true)], vec![mv(x, y - 30.0)], vec![btn(x, y - 30.0, false)], vec![], vec![]]);
        assert!((ch.pane_h[0] - (SUB_H + 30.0)).abs() < 1.0, "{:?}", ch.pane_h);
        assert_eq!(ch.view.view.right, 0.0);
        // it stops at the shortest pane
        let y = ch.pane_tops[0];
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, y)], vec![btn(x, y, true)], vec![mv(x, y + 400.0)], vec![btn(x, y + 400.0, false)], vec![], vec![]]);
        assert_eq!(ch.pane_h[0], MIN_PANE);
    }

    #[test]
    fn a_pane_divider_resizes_only_the_pane_under_it_and_the_others_keep_their_heights() {
        let (a, ctx) = (agg(), egui::Context::default());
        let mut ch = Chart { heat: false, ..Default::default() };
        frames(&ctx, &mut ch, &a, vec![vec![], vec![]]);
        assert!(ch.pane_tops.len() >= 2, "at least two panes are on");
        let (x, y) = (600.0, ch.pane_tops[1]);
        // drag the second pane's top divider down 20: only that pane shrinks, the others keep their heights
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, y)], vec![btn(x, y, true)], vec![mv(x, y + 20.0)], vec![btn(x, y + 20.0, false)], vec![], vec![]]);
        assert!((ch.pane_h[1] - (SUB_H - 20.0)).abs() < 1.0, "{:?}", ch.pane_h);
        assert!(ch.pane_h.iter().enumerate().filter(|(k, _)| *k != 1).all(|(_, h)| (h - SUB_H).abs() < 1.0), "{:?}", ch.pane_h);
        // drag it far up: only that pane grows, the others still keep their heights
        let y = ch.pane_tops[1];
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, y)], vec![btn(x, y, true)], vec![mv(x, y - 400.0)], vec![btn(x, y - 400.0, false)], vec![], vec![]]);
        assert!(ch.pane_h[1] > SUB_H + 10.0, "{:?}", ch.pane_h);
        assert!(ch.pane_h.iter().enumerate().filter(|(k, _)| *k != 1).all(|(_, h)| (h - SUB_H).abs() < 1.0), "{:?}", ch.pane_h);
        assert_eq!(ch.view.view.right, 0.0);
    }

    #[test]
    fn a_drag_on_a_panes_value_axis_scales_that_pane_not_the_time() {
        let (a, ctx) = (agg(), egui::Context::default());
        let mut ch = Chart { heat: false, ..Default::default() };
        frames(&ctx, &mut ch, &a, vec![vec![], vec![]]);
        let r = *ch.pane_rects.first().expect("three panes are on");
        // the numbers sit right of the pane's row, in the price axis column
        let (x, y) = (r.right() + 20.0, r.center().y);
        // drag down 60: the pane's range stretches, the chart does not pan
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, y)], vec![btn(x, y, true)], vec![mv(x, y + 30.0)], vec![mv(x, y + 60.0)], vec![btn(x, y + 60.0, false)], vec![], vec![]]);
        assert!(ch.pane_zoom[0] > 1.2, "{:?}", ch.pane_zoom);
        assert_eq!(ch.view.view.right, 0.0, "the chart did not pan");
        // a vertical drag in the pane's body moves that pane's values, the price graph stays
        let (bx, by) = (r.center().x, r.center().y);
        frames(&ctx, &mut ch, &a, vec![vec![mv(bx, by)], vec![btn(bx, by, true)], vec![mv(bx, by + 20.0)], vec![mv(bx, by + 40.0)], vec![btn(bx, by + 40.0, false)], vec![], vec![]]);
        assert!(ch.pane_shift[0] > 0.2, "{:?}", ch.pane_shift);
        assert!(ch.view.y_range.is_none(), "the price graph did not move");
        // a double-click resets the view and brings the pane back to auto-fit
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, y)], vec![btn(x, y, true)], vec![btn(x, y, false)], vec![btn(x, y, true)], vec![btn(x, y, false)], vec![]]);
        assert_eq!(ch.pane_zoom[0], 1.0);
        assert_eq!(ch.pane_shift[0], 0.0);
    }

    #[test]
    fn a_value_axis_drag_scales_only_that_pane_even_near_its_top_divider() {
        let (a, ctx) = (agg(), egui::Context::default());
        let mut ch = Chart { heat: false, ..Default::default() };
        frames(&ctx, &mut ch, &a, vec![vec![], vec![]]);
        assert!(ch.pane_rects.len() >= 2, "two panes are on");
        let (r0, r1) = (ch.pane_rects[0], ch.pane_rects[1]);
        let h0 = ch.pane_h.clone();
        // 2 px under the second pane's top divider, in the numbers column: it still scales that
        // pane's values only, the first pane's zoom and every pane's height stay
        let (x, y) = (r1.right() + 20.0, r1.top() + 2.0);
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, y)], vec![btn(x, y, true)], vec![mv(x, y + 30.0)], vec![mv(x, y + 60.0)], vec![btn(x, y + 60.0, false)], vec![], vec![]]);
        assert!(ch.pane_zoom[1] > 1.2, "{:?}", ch.pane_zoom);
        assert_eq!(ch.pane_zoom.first().copied().unwrap_or(1.0), 1.0, "the first pane kept its zoom");
        assert_eq!(ch.pane_h, h0, "no pane was resized");
        // dragging the first pane's value axis leaves the second pane's zoom alone too
        let (x0, y0) = (r0.right() + 20.0, r0.center().y);
        frames(&ctx, &mut ch, &a, vec![vec![mv(x0, y0)], vec![btn(x0, y0, true)], vec![mv(x0, y0 - 30.0)], vec![mv(x0, y0 - 60.0)], vec![btn(x0, y0 - 60.0, false)], vec![], vec![]]);
        assert!(ch.pane_zoom[0] < 0.8, "{:?}", ch.pane_zoom);
        assert!(ch.pane_zoom[1] > 1.2, "the second pane kept its zoom: {:?}", ch.pane_zoom);
        assert_eq!(ch.pane_h, h0, "no pane was resized");
    }

    #[test]
    fn show_copy_puts_a_sub_pane_builtin_copy_in_its_place() {
        // a name no user file is likely to shadow as a main-chart script
        let stem = crate::builtin::find_sub("Long___short").unwrap().stem();
        if crate::script::draws_on_main(&stem) { return; }
        let mut ch = Chart::default();
        ch.panes.iter_mut().find(|(p, _)| p.key() == "chart.ls").unwrap().1 = true;
        ch.pane_order = vec!["chart.vol".into(), "chart.ls".into(), "chart.rsi".into()];
        ch.show_copy(&stem);
        assert!(ch.scripts.iter().any(|s| *s == stem));
        assert!(!ch.panes.iter().find(|(p, _)| p.key() == "chart.ls").unwrap().1, "the built-in pane stays off");
        assert_eq!(ch.pane_order, ["chart.vol", "script:Long___short", "chart.rsi"]);
        // a second Modify reuses the copy's slot instead of adding a duplicate
        ch.show_copy(&stem);
        assert_eq!(ch.pane_order, ["chart.vol", "script:Long___short", "chart.rsi"]);
        assert_eq!(ch.scripts.iter().filter(|s| s.as_str() == stem).count(), 1);
    }

    #[test]
    fn a_main_chart_formula_takes_the_main_slot_not_a_pane() {
        // 线性回归通道 & co. say `{主图}`: run by name (the command bar's pinyin initials) they draw over
        // the candles, i.e. they are the chart's main indicator
        let Some((stem, ..)) = crate::script::tdx_list().into_iter().find(|s| s.3) else { return };
        let mut ch = Chart { heat: false, ..Default::default() };
        ch.show_script(&stem);
        assert_eq!(ch.main_ind.as_deref(), Some(stem.as_str()));
        assert!(ch.main_ind_on);
        assert!(!ch.scripts.contains(&stem), "{:?}", ch.scripts);
        // a formula that needs a pane still becomes a script
        let pane = crate::script::tdx_list().into_iter().find(|s| !s.3).map(|s| s.0);
        if let Some(pane) = pane {
            ch.show_script(&pane);
            assert!(ch.scripts.contains(&pane), "{:?}", ch.scripts);
            assert_eq!(ch.main_ind.as_deref(), Some(stem.as_str()));
        }
    }

    #[test]
    fn an_account_line_drag_moves_the_line_not_the_chart() {
        let (a, ctx) = (agg(), egui::Context::default());
        let price = 80_000.0;
        let line = ChartLine { price, ex: None, tag: "Limit".into(), sub: "1".into(), col: Color32::RED, act: Some(LineAct::Preview("px")) };
        let mut ch = Chart { heat: false, confirm: false, lines: vec![line], ..Default::default() };
        frames(&ctx, &mut ch, &a, vec![vec![]]);
        // find the line: the pointer over it makes it hot
        let x = 600.0;
        let y = (60..700).step_by(3).map(|y| y as f32).find(|y| { frames(&ctx, &mut ch, &a, vec![vec![mv(x, *y)]]); ch.line_hot.is_some() }).expect("line found");
        frames(&ctx, &mut ch, &a, vec![vec![btn(x, y, true)], vec![mv(x + 30.0, y + 20.0)], vec![mv(x + 60.0, y + 40.0)], vec![btn(x + 60.0, y + 40.0, false)], vec![]]);
        assert_eq!(ch.view.view.right, 0.0, "the chart did not pan");
        let moved: Vec<f64> = ch.actions.iter().filter_map(|x| match x { ChartAct::Move(LineAct::Preview("px"), p) => Some(*p), _ => None }).collect();
        assert!(moved.len() == 1 && moved[0] < price, "{:?}", ch.actions);
    }

    #[test]
    fn a_drawing_drag_edits_it_and_every_layer_paints() {
        let (a, ctx) = (agg(), egui::Context::default());
        // the replay bar writes in the app's fonts
        theme::install(&ctx);
        let mut ch = Chart { heat: false, ..Default::default() };
        let t = a.series[&(None, Market::Spot)].bars[200].t;
        ch.drawings.insert("BTC".into(), vec![Drawing::new(Tool::HLine, (t, 80_000.0), (t, 80_000.0))]);
        frames(&ctx, &mut ch, &a, vec![vec![]]);
        let x = 500.0;
        let y = (60..700).step_by(3).map(|y| y as f32).find(|y| { frames(&ctx, &mut ch, &a, vec![vec![mv(x, *y)]]); ch.hot.is_some() }).expect("drawing found");
        frames(&ctx, &mut ch, &a, vec![vec![btn(x, y, true)], vec![mv(x + 30.0, y - 20.0)], vec![mv(x + 60.0, y - 40.0)], vec![btn(x + 60.0, y - 40.0, false)], vec![]]);
        assert_eq!(ch.view.view.right, 0.0, "the chart did not pan");
        assert!(ch.drawings["BTC"][0].a.1 > 80_000.0, "{:?}", ch.drawings["BTC"][0].a);
        // every pane, overlay and scale, the footprint switch and replay's start picker, under the pointer
        for (p, on) in ch.panes.iter_mut() { *on = !matches!(p, Pane::Iv | Pane::Skew); }
        (ch.ma, ch.bb, ch.cone, ch.fp, ch.whales) = (true, true, true, true, true);
        for sc in [Scale::Log, Scale::Percent] {
            ch.scale = sc;
            frames(&ctx, &mut ch, &a, vec![vec![mv(x, 300.0)], vec![mv(x, 700.0)]]);
        }
        ch.replay = Some(Replay::new(None, 0.0));
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, 130.0)], vec![btn(x, 130.0, true)], vec![btn(x, 130.0, false)], vec![]]);
        assert!(ch.replay.is_some_and(|r| r.at.is_some()), "the click picked the replay bar");
    }

    #[test]
    fn a_tool_draws_on_a_sub_pane_with_its_own_values() {
        let (a, ctx) = (agg(), egui::Context::default());
        theme::install(&ctx);
        let mut ch = Chart { heat: false, ..Default::default() };
        frames(&ctx, &mut ch, &a, vec![vec![]]);
        // the first sub-pane (volume), whose box the chart recorded last frame
        let r = ch.pane_rects[0];
        let (x, y) = (r.center().x, r.center().y);
        ch.tool = Some(Tool::HLine);
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, y)], vec![btn(x, y, true)], vec![btn(x, y, false)], vec![]]);
        assert!(ch.tool.is_none(), "the click placed the point and disarmed the tool");
        let zone = ch.pane_zone("BTC", Pane::Vol);
        let list = ch.drawings.get(&zone).expect("the pane kept its own drawing");
        assert_eq!(list.len(), 1);
        // the level is the volume scale the hint showed, not a price
        assert!((0.0..10.0).contains(&list[0].a.1), "{:?}", list[0].a);
        assert!(ch.drawings.get("BTC").is_none_or(|l| l.is_empty()), "the price plot's list stayed empty");
        // a right-click on the line edits that drawing, not the pane's indicator menu
        let sec = egui::Event::PointerButton { pos: pos2(x, y), button: egui::PointerButton::Secondary, pressed: true, modifiers: Default::default() };
        let sec_up = egui::Event::PointerButton { pos: pos2(x, y), button: egui::PointerButton::Secondary, pressed: false, modifiers: Default::default() };
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, y)], vec![sec], vec![sec_up], vec![]]);
        assert!(ch.pane_menu.is_none(), "the pane menu did not give way to the drawing's");
        assert!(matches!(ch.menu, Some((Menu::Drawing(0, _), _, ref z)) if *z == zone), "{:?}", ch.menu);
        ch.menu = None;
        // dragging the line moves its level: the pane's values and the view stay put
        let before = ch.drawings[&zone][0].a.1;
        frames(&ctx, &mut ch, &a, vec![vec![mv(x, y)], vec![btn(x, y, true)], vec![mv(x, y - 20.0)], vec![mv(x, y - 30.0)], vec![btn(x, y - 30.0, false)], vec![]]);
        assert!(ch.drawings[&zone][0].a.1 > before, "the line moved up: {:?}", ch.drawings[&zone][0].a);
        assert_eq!(ch.pane_shift.first().copied().unwrap_or(0.0), 0.0, "the pane's values did not pan");
        assert_eq!(ch.view.view.right, 0.0, "the chart did not pan");
    }

    #[test]
    fn a_formula_background_paints_a_gradient_behind_the_pane() {
        let (a, ctx) = (agg(), egui::Context::default());
        let bars: Vec<Bar> = a.series[&(None, Market::Spot)].bars.iter().cloned().collect();
        // DRAWGBK / DRAWGBK_DIV: two colours, top to bottom by default, `DIV` bands along the way
        let out = |src: &str| crate::tdx::Tdx::parse(src, "x").unwrap().run(&bars);
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, 100.0));
        let paint = |o: &crate::script::Out| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| pane::paint_backdrop(ui.painter(), o, 0, bars.len() - 1, rect));
            out.textures_delta.clear();   // no renderer here
            out.shapes.into_iter().filter_map(|c| match c.shape { egui::Shape::Mesh(m) => Some(m), _ => None }).collect::<Vec<_>>()
        };
        // the same colour twice is one flat fill, not a gradient
        let o = out("DRAWGBK(O>0,RGB(33,47,58),RGB(33,47,58),0);");
        assert!(paint(&o).is_empty(), "a flat colour is not a mesh");
        // a real gradient, top to bottom by default: red at the top edge, blue at the bottom
        let meshes = paint(&out("DRAWGBK(O>0,RGB(255,0,0),RGB(0,0,255),0);"));
        assert_eq!(meshes.len(), 1);
        let m = &meshes[0];
        assert_eq!(m.vertices.len(), 4);
        let edge = |y: f32| m.vertices.iter().filter(|v| v.pos.y == y).map(|v| v.color).collect::<Vec<_>>();
        assert_eq!(edge(rect.top()), vec![Color32::from_rgb(255, 0, 0); 2], "the first colour starts the gradient");
        assert_eq!(edge(rect.bottom()), vec![Color32::from_rgb(0, 0, 255); 2]);
        assert_eq!(m.indices.len(), 6);
        // a 4th argument other than 0 runs it across instead: red left edge to blue right edge
        let across = paint(&out("DRAWGBK(O>0,RGB(255,0,0),RGB(0,0,255),1);"));
        let left: Vec<_> = across[0].vertices.iter().filter(|v| v.pos.x == rect.left()).map(|v| v.color).collect();
        assert_eq!(left, vec![Color32::from_rgb(255, 0, 0); 2]);
        // DRAWGBK_DIV splits the gradient into as many segments
        assert_eq!(paint(&out("DRAWGBK_DIV(O>0,RGB(255,0,0),RGB(0,0,255),0,3);")).len(), 3);
        // the condition is read at the newest bar: off there, nothing goes behind the chart, even when it held
        // for most of the visible bars (a background is a state, not a per-bar mark)
        assert!(paint(&out("DRAWGBK(C<0,RGB(255,0,0),RGB(0,0,255),0);")).is_empty());
        assert!(paint(&out("DRAWGBK(CURRBARSCOUNT>5,RGB(255,0,0),RGB(0,0,255),0);")).is_empty());
    }

    #[test]
    fn a_hollow_stick_fills_with_the_background_over_a_solid_one() {
        let (a, ctx) = (agg(), egui::Context::default());
        let bars: Vec<Bar> = a.series[&(None, Market::Spot)].bars.iter().cloned().collect();
        // 探测底部 draws a solid stick and, where the trend turns, a hollow one at the same place
        let o = crate::tdx::Tdx::parse("STICKLINE(1,1,2,4,0),COLORRED;\nSTICKLINE(1,1.5,2,4,1),COLORCYAN;", "x").unwrap().run(&bars);
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, 100.0));
        let fr = Frame { first: 0.0, right_edge: (bars.len() - 1) as f32, bar_w: 10.0, plot: rect };
        let y = |v: f64| 100.0 - v as f32 * 30.0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for k in 0..o.shapes.len() { pane::draw_shape(ui.painter(), &o, k, 0, bars.len() - 1, &fr, &y, rect, 10.0); }
        });
        out.textures_delta.clear();
        let rects: Vec<_> = out.shapes.into_iter().filter_map(|c| match c.shape { egui::Shape::Rect(r) => Some(r), _ => None }).collect();
        // the hollow stick is background-filled and outlined in one shape, so the solid stick under it no longer shows
        assert!(rects.iter().any(|r| r.fill == bg() && r.stroke.width > 0.0 && r.stroke.color == Color32::from_rgb(0x4d, 0xff, 0xff)), "{rects:?}");
        assert!(rects.iter().any(|r| r.fill == Color32::from_rgb(0xff, 0x4d, 0x4d)), "{rects:?}");
    }

    #[test]
    fn a_point_dot_line_paints_a_dot_at_each_bar() {
        let ctx = egui::Context::default();
        let pts = [pos2(10.0, 10.0), pos2(20.0, 20.0), pos2(30.0, 15.0)];
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| pane::script_line(ui.painter(), &pts, Color32::from_rgb(0xff, 0x4d, 0x4d), crate::script::LineStyle::PointDot, 1.0));
        out.textures_delta.clear();
        // three dots, not a joined path
        assert_eq!(out.shapes.iter().filter(|c| matches!(c.shape, egui::Shape::Circle(_))).count(), 3);
        assert!(!out.shapes.iter().any(|c| matches!(c.shape, egui::Shape::Path(_))));
    }

    #[test]
    fn line_thickness_scales_the_stroke() {
        let ctx = egui::Context::default();
        let pts = [pos2(10.0, 10.0), pos2(20.0, 20.0)];
        let stroke_w = |w: f32| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| pane::script_line(ui.painter(), &pts, Color32::from_rgb(0xff, 0x4d, 0x4d), crate::script::LineStyle::Line, w));
            out.textures_delta.clear();
            out.shapes.iter().find_map(|c| match &c.shape { egui::Shape::Path(p) => Some(p.stroke.width), _ => None }).unwrap_or(0.0)
        };
        let thin = stroke_w(1.0);
        assert!(thin > 0.0, "the default line paints");
        // LINETHICK4 is four times LINETHICK1; junk widths stay thin, and widths cap at 9
        assert!((stroke_w(4.0) - thin * 4.0).abs() < 1e-4);
        assert_eq!(stroke_w(f32::NAN), thin);
        assert_eq!(stroke_w(0.0), thin);
        assert_eq!(stroke_w(20.0), thin * 9.0);
    }

    #[test]
    fn a_color_stick_colours_by_side_of_zero() {
        // COLORSTICK ignores the formula's own colour: Tongdaxin paints above zero red, below cyan
        assert_eq!(pane::color_stick(1.0), Color32::from_rgb(0xff, 0x4d, 0x4d));
        assert_eq!(pane::color_stick(-1.0), Color32::from_rgb(0x4d, 0xff, 0xff));
    }

    #[test]
    fn sound_ids_resolve_to_files() {
        assert!(sound_path("depth:bell").is_some_and(|p| p.ends_with("sounds/bell.wav")));
        assert!(sound_path("none").is_none() && sound_path("depth:nope").is_none());
        // the system sounds exist on macOS only
        assert_eq!(sound_path("sys:Glass").is_some(), cfg!(target_os = "macos"));
    }
}
