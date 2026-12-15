//! 国际指数: Nasdaq, Hang Seng, BSE Sensex and Vietnam HOSE. Eastmoney's public quotes and klines
//! (no key; quotes polled every 10 s) are loaded into an `Agg` so the normal chart — indicators,
//! templates, sub-panes — analyses them exactly like a coin. Only the chart data differs: there are
//! no books, trades or funding for an index.
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::kit;
use crate::theme::*;
use crate::{fmt_px, t};
use depth::agg::{Agg, Bar, Series, TfSet};
use depth::Market;
use eframe::egui::{self, Align2, RichText, Sense, Ui, Vec2};

/// Eastmoney secid, the name's i18n key, the symbol the chart (notes, drawings) keys on, and the
/// Yahoo ticker for the long history (its daily line is the fallback when Eastmoney's kline path is
/// dropped by the network; empty where Yahoo has none). `100.NDX` on Eastmoney is the Nasdaq
/// Composite, hence `^IXIC` — the same index, so the two sources share a scale.
const LIST: [(&str, &str, &str, &str); 4] = [
    ("100.NDX", "ind.ndx", "NDX", "%5EIXIC"),
    ("100.HSI", "ind.hsi", "HSI", "%5EHSI"),
    ("100.SENSEX", "ind.sensex", "SENSEX", "%5EBSESN"),
    ("100.VNINDEX", "ind.vn", "VNINDEX", ""),
];
/// Eastmoney klt: 1, 5, 15, 60 minutes and 101 days.
const KLT: [u32; 5] = [1, 5, 15, 60, 101];
const UT: &str = "fa5fd1943c7b386f172d6893dbfba10b";

/// Aliases the pair picker and the command bar accept (matched exactly, lowercase).
const ALIAS: [&[&str]; 4] = [
    &["ndx", "nsdk", "nsdq", "nasdaq", "纳斯达克", "纳指"],
    &["hsi", "hszs", "hengsheng", "恒生", "恒生指数", "恒指"],
    &["sensex", "bse", "mumbai", "ydmb", "印度", "孟买", "印度孟买"],
    &["vnindex", "hose", "yuenan", "越南", "胡志明", "越南胡志明"],
];

/// The index an alias names, if any.
pub fn find(q: &str) -> Option<usize> {
    let q = q.trim().to_lowercase();
    let q = q.strip_suffix("/usdt").unwrap_or(&q);
    ALIAS.iter().position(|a| a.iter().any(|k| *k == q))
}

/// Candidates for the command bar: (score 0 exact / 1 prefix / 2 contains, index).
pub fn matches(word: &str) -> Vec<(u8, usize)> {
    let w = word.trim().to_lowercase();
    if w.len() < 2 { return vec![]; }
    let mut out = Vec::new();
    for (i, a) in ALIAS.iter().enumerate() {
        let s = a.iter().filter_map(|k| if *k == w { Some(0) } else if k.starts_with(&w) { Some(1) } else { None }).min();
        if let Some(s) = s { out.push((s, i)); }
    }
    out.sort();
    out
}

/// The chart symbol (notes, drawings) and the name shown for a pick.
pub fn code(i: usize) -> &'static str { LIST[i.min(LIST.len() - 1)].2 }
pub fn title(i: usize) -> &'static str { t(LIST[i.min(LIST.len() - 1)].1) }

/// A picker / command-bar value standing for an index: "IDX:<index>".
pub fn token(i: usize) -> String { format!("IDX:{i}") }
pub fn from_token(s: &str) -> Option<usize> { s.strip_prefix("IDX:")?.parse().ok().filter(|i| *i < LIST.len()) }

/// Switches the page to `i` (from the picker or the command bar).
pub fn select(i: usize) {
    let mut v = view().lock().unwrap();
    if v.sel != i {
        v.sel = i;
        v.agg = Agg::default();
    }
}

/// The index the page is showing.
pub fn sel() -> usize { view().lock().unwrap().sel }

/// The index's last price and day change, while the quotes are fresh.
pub fn last_quote(i: usize) -> Option<(f64, f64)> {
    let q = view().lock().unwrap().quotes.get(i.min(LIST.len() - 1)).cloned()?;
    (q.last > 0.0).then_some((q.last, q.pct))
}

/// Index `i` in the normal chart (picked by name in the perp screen): same bars, panes and
/// templates as the 指数 page, without the quote cards above it.
pub fn show_inline(ui: &mut Ui, ch: &mut crate::chart::Chart, i: usize) {
    let v = view().lock().unwrap();
    note(ui, &v);
    let base = LIST[i.min(LIST.len() - 1)].2;
    ch.idx = true;
    ch.src = None;
    ch.show(ui, &v.agg, Market::Spot, base);
}

#[derive(Clone, Default)]
struct Quote {
    last: f64,
    pct: f64,
}

/// The long history fetched from Yahoo for one index, kept between polls (daily bars rarely
/// change, and the request is slow).
struct Hist {
    key: usize,
    at: Instant,
    day: Vec<Bar>,
    h60: Vec<Bar>,
}

/// One index's klines, as fed to the chart's `Agg`.
struct Loaded {
    key: usize,
    at: Instant,
    m1: Vec<Bar>,
    m5: Vec<Bar>,
    m15: Vec<Bar>,
    m60: Vec<Bar>,
    day: Vec<Bar>,
}

struct View {
    quotes: Vec<Quote>,
    sel: usize,
    err: Option<String>,
    bars: Option<Loaded>,
    /// the chart's data source for `sel` (built from `bars`)
    agg: Agg,
    quotes_at: Option<Instant>,
    /// the bars came from the intraday trend, not the (blocked) kline path
    fallback: bool,
    /// Yahoo's daily / hourly history for `sel`, so the chart is not left with the trend's five days
    hist: Option<Hist>,
}

impl Default for View {
    fn default() -> Self {
        View { quotes: vec![Quote::default(); LIST.len()], sel: 0, err: None, bars: None, agg: Agg::default(), quotes_at: None, fallback: false, hist: None }
    }
}

fn view() -> &'static Mutex<View> {
    static V: OnceLock<Mutex<View>> = OnceLock::new();
    V.get_or_init(|| Mutex::new(View::default()))
}

/// Starts the poller once (the page itself only reads).
pub fn start(ctx: egui::Context) {
    let _ = view();
    std::thread::Builder::new().name("indices".into()).spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        rt.block_on(async move {
            // one-second tick: quotes every 10 s, the selected index's klines when they are missing
            // (a click on another index) or 30 s old
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tick.tick().await;
                let (sel, quotes_due, bars_due) = {
                    let v = view().lock().unwrap();
                    let quotes_due = v.quotes_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(10));
                    let bars_due = v.bars.as_ref().is_none_or(|l| l.key != v.sel || l.at.elapsed() >= Duration::from_secs(30));
                    (v.sel, quotes_due, bars_due)
                };
                if quotes_due { poll_quotes().await; }
                if bars_due && poll_bars(sel).await { ctx.request_repaint(); }
            }
        });
    }).ok();
}

async fn quote(secid: &str) -> anyhow::Result<Quote> {
    let url = format!("https://push2.eastmoney.com/api/qt/stock/get?secid={secid}&fields=f43,f59,f60,f169,f170&ut={UT}");
    let j = depth::ws::get_json(&url).await?;
    let d = &j["data"];
    if d.is_null() { anyhow::bail!("no data"); }
    let dp = d["f59"].as_i64().unwrap_or(2);
    let px = |k: &str| d[k].as_f64().unwrap_or(0.0) / 10f64.powi(dp as i32);
    Ok(Quote { last: px("f43"), pct: d["f170"].as_f64().unwrap_or(0.0) / 100.0 })
}

/// One index's klines for `tf`, from the start of the available history: the daily line goes back
/// to the index's listing, the intraday ones as far as the endpoint keeps (the server caps each
/// request itself, so an over-large `lmt` only means "everything there is").
async fn kline(secid: &str, tf: u32) -> anyhow::Result<Vec<Bar>> {
    let n = if tf >= 101 { 100_000 } else { 20_000 };
    let url = format!("https://push2his.eastmoney.com/api/qt/stock/kline/get?secid={secid}&klt={tf}&fqt=1&lmt={n}&beg=0&end=20500101&fields1=f1,f2,f3,f4,f5,f6&fields2=f51,f52,f53,f54,f55,f56,f57&ut={UT}");
    let j = depth::ws::get_json(&url).await?;
    let Some(list) = j["data"]["klines"].as_array() else { anyhow::bail!("no klines") };
    let out = rows(list);
    if out.is_empty() { anyhow::bail!("no klines"); }
    Ok(out)
}

/// The intraday trend: five days of 1-minute bars, for networks where the kline path is dropped
/// (a TLS reset after the request: the quote and trend paths still answer).
async fn trends(secid: &str) -> anyhow::Result<Vec<Bar>> {
    let url = format!("https://push2his.eastmoney.com/api/qt/stock/trends2/get?secid={secid}&ndays=5&iscr=0&fields1=f1,f2,f3,f4,f5,f6,f7,f8,f9,f10,f11,f12,f13&fields2=f51,f52,f53,f54,f55,f56,f57&ut={UT}");
    let j = depth::ws::get_json(&url).await?;
    let Some(list) = j["data"]["trends"].as_array() else { anyhow::bail!("no trends") };
    let out = rows(list);
    if out.is_empty() { anyhow::bail!("no trends"); }
    Ok(out)
}

/// Yahoo Finance bars: `chart.result[0]` holds `timestamp` plus parallel open/high/low/close/volume
/// arrays with nulls where the market did not trade. Daily bars are floored to 00:00 UTC like the
/// Eastmoney dates, so a daily bucket stays on its own date.
async fn yahoo(sym: &str, range: &str, interval: &str, daily: bool) -> anyhow::Result<Vec<Bar>> {
    if sym.is_empty() { anyhow::bail!("no history source"); }
    let url = format!("https://query1.finance.yahoo.com/v8/finance/chart/{sym}?range={range}&interval={interval}");
    let j = depth::ws::get_json_slow(&url, 40).await?;
    let r = &j["chart"]["result"][0];
    let Some(ts) = r["timestamp"].as_array() else { anyhow::bail!("no history") };
    let q = &r["indicators"]["quote"][0];
    let mut out = Vec::with_capacity(ts.len());
    for (k, t) in ts.iter().enumerate() {
        let Some(sec) = t.as_i64() else { continue };
        let f = |key: &str| q[key][k].as_f64();
        let (Some(o), Some(h), Some(l), Some(c)) = (f("open"), f("high"), f("low"), f("close")) else { continue };
        if [o, h, l, c].iter().any(|x| *x <= 0.0) { continue; }
        let t = if daily { sec.div_euclid(86_400) * 86_400_000 } else { sec * 1000 };
        out.push(Bar { t, o, h, l, c, vol: f("volume").unwrap_or(0.0).max(0.0), ..Default::default() });
    }
    if out.is_empty() { anyhow::bail!("no history"); }
    Ok(out)
}

/// The index's ten-year daily line and two years of hourly bars, fetched at most every 30 minutes
/// (a failed fetch is cached too, so a blocked host is not retried on every poll).
async fn hist(sel: usize) -> Option<(Vec<Bar>, Vec<Bar>)> {
    let cached = {
        let v = view().lock().unwrap();
        v.hist.as_ref().filter(|h| h.key == sel && h.at.elapsed() < Duration::from_secs(1800)).map(|h| (h.day.clone(), h.h60.clone()))
    };
    if let Some(h) = cached { return Some(h); }
    let sym = LIST[sel.min(LIST.len() - 1)].3;
    if sym.is_empty() { return None; }
    let (day, h60) = tokio::join!(yahoo(sym, "10y", "1d", true), yahoo(sym, "2y", "60m", false));
    let day = day.unwrap_or_default();
    let h60 = h60.unwrap_or_default();
    view().lock().unwrap().hist = Some(Hist { key: sel, at: Instant::now(), day: day.clone(), h60: h60.clone() });
    Some((day, h60))
}

/// Eastmoney rows: time (or date), open, close, high, low, volume, amount.
fn rows(list: &[serde_json::Value]) -> Vec<Bar> {
    let mut out = Vec::with_capacity(list.len());
    for s in list {
        let p: Vec<&str> = s.as_str().unwrap_or("").split(',').collect();
        if p.len() < 6 { continue; }
        let Some(t) = epoch(p[0]) else { continue };
        let f = |i: usize| p[i].parse::<f64>().unwrap_or(f64::NAN);
        let (o, c, h, l) = (f(1), f(2), f(3), f(4));
        if [o, h, l, c].iter().any(|x| !x.is_finite() || *x <= 0.0) { continue; }
        out.push(Bar { t, o, h, l, c, vol: f(5).max(0.0), ..Default::default() });
    }
    out
}

/// Minutes on a date (H. Hinnant's days_from_civil).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Eastmoney stamps are Beijing time ("2026-12-11 22:31"); daily rows are dates, kept at 00:00 UTC
/// so a daily bucket stays on its own date when the chart resamples it.
fn epoch(s: &str) -> Option<i64> {
    let (date, time) = match s.split_once(' ') { Some((d, t)) => (d, Some(t)), None => (s, None) };
    let mut it = date.split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let d: i64 = it.next()?.parse().ok()?;
    let days = days_from_civil(y, m, d);
    match time {
        Some(t) => {
            let mut hm = t.split(':');
            let h: i64 = hm.next()?.parse().ok()?;
            let mi: i64 = hm.next()?.parse().ok()?;
            Some((days * 86_400 + h * 3600 + mi * 60 - 8 * 3600) * 1000)
        }
        None => Some(days * 86_400 * 1000),
    }
}

/// The chart's `Agg` for one index: the 1m series plus prebuilt history for every interval the time
/// picker offers (the chart reads the interval itself as native, see `Chart::idx`).
fn build(l: &Loaded) -> Agg {
    let mut a = Agg::default();
    a.series.insert((None, Market::Spot), Series { bars: l.m1.iter().cloned().collect() });
    let mut put = |tf: u32, bars: Vec<Bar>| a.tf.insert(tf, TfSet { venues: Default::default(), agg: [(Market::Spot, bars)].into() });
    put(5, l.m5.clone());
    put(15, l.m15.clone());
    put(30, crate::chart::resample(&l.m15, 30));
    put(60, l.m60.clone());
    put(120, crate::chart::resample(&l.m60, 120));
    put(240, crate::chart::resample(&l.m60, 240));
    put(360, crate::chart::resample(&l.m60, 360));
    put(720, crate::chart::resample(&l.m60, 720));
    put(1440, l.day.clone());
    for tf in [10080i64, 43200, 129600, 259200, 525600] { put(tf as u32, crate::chart::resample(&l.day, tf)); }
    a
}

async fn poll_quotes() {
    let mut qs = Vec::with_capacity(LIST.len());
    let mut err = None;
    for (secid, ..) in LIST {
        match quote(secid).await {
            Ok(q) => qs.push(q),
            Err(e) => { qs.push(Quote::default()); err = Some(format!("{e:#}")); }
        }
    }
    let mut v = view().lock().unwrap();
    v.quotes = qs;
    v.err = err;
    v.quotes_at = Some(Instant::now());
}

/// Fetches `sel`'s klines and rebuilds the chart data. False when the fetch failed (old data kept).
async fn poll_bars(sel: usize) -> bool {
    let secid = LIST[sel.min(LIST.len() - 1)].0;
    let mut out = Loaded { key: sel, at: Instant::now(), m1: vec![], m5: vec![], m15: vec![], m60: vec![], day: vec![] };
    let mut err = None;
    let mut used = false;
    for tf in KLT {
        match kline(secid, tf).await {
            Ok(v) => match tf { 1 => out.m1 = v, 5 => out.m5 = v, 15 => out.m15 = v, 60 => out.m60 = v, _ => out.day = v },
            Err(e) => err = Some(format!("{e:#}")),
        }
    }
    if out.m1.is_empty() || out.day.is_empty() {
        // the kline path is dropped on some networks; the intraday trend still answers, so build
        // every interval from its 1-minute bars (about five days) instead of leaving the chart empty
        match trends(secid).await {
            Ok(m1) => {
                // the longer of the two 1-minute series is the base for every interval
                let base = std::mem::take(&mut out.m1);
                let base = if m1.len() > base.len() { m1 } else { base };
                out.m5 = crate::chart::resample(&base, 5);
                out.m15 = crate::chart::resample(&base, 15);
                out.m60 = crate::chart::resample(&base, 60);
                out.day = crate::chart::resample(&base, 1440);
                out.m1 = base;
                used = true;
                err = None;
            }
            Err(e) => if err.is_none() { err = Some(format!("{e:#}")); },
        };
    }
    // the kline path is dropped on some networks: the trend above only holds about five days, so
    // take the daily line and the hourly bars from Yahoo when the Eastmoney ones are short
    if out.day.len() < 500 {
        if let Some((day, h60)) = hist(sel).await {
            if day.len() > out.day.len() { out.day = day; }
            if h60.len() > out.m60.len() { out.m60 = h60; }
        }
    }
    if out.m1.is_empty() || out.day.is_empty() {
        let mut v = view().lock().unwrap();
        v.err = err;
        return false;
    }
    let agg = build(&out);
    // a long daily line came from elsewhere (Yahoo): the five-day note no longer applies
    let short = out.day.len() < 500;
    let mut v = view().lock().unwrap();
    // the selection changed while fetching: the caller will ask again for the new one
    if v.sel != sel { return false; }
    v.agg = agg;
    v.bars = Some(out);
    v.err = err;
    v.fallback = used && short;
    true
}

/// The title bar's index list, at the left end of the tab row where the perp page has its pair
/// button: the index on screen, and a popup with every index, its last price and day change.
pub fn menu(ui: &mut Ui) -> Option<usize> {
    let (sel, quotes) = { let v = view().lock().unwrap(); (v.sel, v.quotes.clone()) };
    let name = title(sel);
    let g = ui.painter().layout_no_wrap(name.to_string(), prop_s(14.0), fg_strong());
    let (r, resp) = ui.allocate_exact_size(Vec2::new(10.0 + g.size().x + 8.0 + 10.0 + 10.0, 30.0), Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let hv = ui.ctx().animate_bool_with_time(resp.id.with("hv"), resp.hovered() || open, 0.1);
    let p = ui.painter();
    p.rect(r, kit::rad() + 1, lerp(panel2(), hl(), hv), egui::Stroke::new(1.0, lerp(line(), edge(), hv)), egui::StrokeKind::Inside);
    p.galley(egui::pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g.clone(), fg_strong());
    // chevron, flipped while the list is open
    let c = egui::pos2(r.left() + 10.0 + g.size().x + 13.0, r.center().y);
    let (w, h) = (3.0, if open { -1.5 } else { 1.5 });
    p.add(egui::Shape::line(vec![c + Vec2::new(-w, -h), c + Vec2::new(0.0, h), c + Vec2::new(w, -h)], egui::Stroke::new(1.5, lerp(mu(), fg(), hv))));
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut pick = None;
    egui::Popup::from_toggle_button_response(&resp)
        .frame(crate::top::popup_frame(ui, 4))
        .align(egui::RectAlign::BOTTOM_START)
        .gap(4.0)
        .width(250.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
        .show(|ui| {
            ui.set_min_width(242.0);
            ui.set_max_width(242.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, (_, key, ..)) in LIST.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
                let on = i == sel;
                let p = ui.painter();
                if resp.hovered() || on { p.rect_filled(r, kit::rad(), if on { hl() } else { hl().gamma_multiply(0.7) }); }
                let cy = r.center().y;
                let q = &quotes[i];
                let (txt, col) = if q.last <= 0.0 { ("—".to_string(), mu()) } else { (format!("{:+.2}%", q.pct), if q.pct >= 0.0 { up() } else { dn() }) };
                p.text(egui::pos2(r.right() - 10.0, cy), Align2::RIGHT_CENTER, &txt, prop(11.5), col);
                let cw = p.layout_no_wrap(txt, prop(11.5), col).size().x;
                p.text(egui::pos2(r.right() - 18.0 - cw, cy), Align2::RIGHT_CENTER, fmt_px(q.last), mono(12.0), fg());
                p.text(egui::pos2(r.left() + 10.0, cy), Align2::LEFT_CENTER, t(*key), if on { prop_s(12.5) } else { prop(12.5) }, if on { fg_strong() } else { fg() });
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { pick = Some(i); }
            }
        });
    pick
}

/// What went wrong, above the chart: an outright failure, or the five-day stand-in for klines the
/// network blocks.
fn note(ui: &mut Ui, v: &View) {
    match (v.err.clone(), v.fallback) {
        (Some(e), _) => ui.label(RichText::new(format!("{}: {e}", t("ind.fail"))).font(prop(11.0)).color(WARN)),
        (None, true) => ui.label(RichText::new(t("ind.fallback")).font(prop(11.0)).color(WARN)),
        (None, false) => return,
    };
    ui.add_space(4.0);
}

/// The 指数 page: the market chart fed by the selected index's bars.
pub fn show(ui: &mut Ui, ch: &mut crate::chart::Chart) {
    let v = view().lock().unwrap();
    note(ui, &v);
    let base = LIST[v.sel].2;
    ch.idx = true;
    ch.src = None;
    ch.show(ui, &v.agg, Market::Spot, base);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beijing_stamps_and_daily_dates() {        // minute stamps are Beijing time: 00:00 there is 16:00 UTC the day before
        let a = epoch("2026-12-11 00:00").unwrap();
        assert_eq!(a.rem_euclid(86_400_000), 16 * 3600 * 1000);
        assert_eq!(epoch("2026-12-11 00:00").unwrap() - epoch("2026-12-10 00:00").unwrap(), 86_400_000);
        // a daily row stays at 00:00 UTC, which is 08:00 Beijing
        assert_eq!(epoch("2026-12-11").unwrap(), epoch("2026-12-11 08:00").unwrap());
        assert_eq!(epoch("2026-12-11").unwrap().rem_euclid(86_400_000), 0);
    }

    #[test]
    fn rows_take_eastmoney_column_order() {
        // "time,open,close,high,low,volume,amount": close comes before high, which is easy to swap
        let v: Vec<serde_json::Value> = vec!["2026-12-11 09:30,100,101,102,99,5,500".into()];
        let b = &rows(&v)[0];
        assert_eq!((b.o, b.c, b.h, b.l, b.vol), (100.0, 101.0, 102.0, 99.0, 5.0));
        // a row with a zero or missing price is dropped rather than drawn
        let bad: Vec<serde_json::Value> = vec!["2026-12-11 09:31,0,0,0,0,0,0".into(), "junk".into()];
        assert!(rows(&bad).is_empty());
    }

    #[test]
    fn aliases() {
        assert_eq!(find("hszs"), Some(1));
        assert_eq!(find("NSDK"), Some(0));
        assert_eq!(find("纳斯达克"), Some(0));
        assert_eq!(find("越南胡志明"), Some(3));
        assert_eq!(find("btc"), None);
        assert_eq!(from_token(&token(2)), Some(2));
        assert_eq!(from_token("BTC"), None);
    }
}
