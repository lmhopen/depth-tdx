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

/// Eastmoney secid, the name's i18n key and the symbol the chart (notes, drawings) keys on.
const LIST: [(&str, &str, &str); 4] = [
    ("100.NDX", "ind.ndx", "NDX"),
    ("100.HSI", "ind.hsi", "HSI"),
    ("100.SENSEX", "ind.sensex", "SENSEX"),
    ("100.VNINDEX", "ind.vn", "VNINDEX"),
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

/// The index's last price and day change, while the quotes are fresh.
pub fn last_quote(i: usize) -> Option<(f64, f64)> {
    let q = view().lock().unwrap().quotes.get(i.min(LIST.len() - 1)).cloned()?;
    (q.last > 0.0).then_some((q.last, q.pct))
}

/// Index `i` in the normal chart (picked by name in the perp screen): same bars, panes and
/// templates as the 指数 page, without the quote cards above it.
pub fn show_inline(ui: &mut Ui, ch: &mut crate::chart::Chart, i: usize) {
    let v = view().lock().unwrap();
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
}

impl Default for View {
    fn default() -> Self {
        View { quotes: vec![Quote::default(); LIST.len()], sel: 0, err: None, bars: None, agg: Agg::default(), quotes_at: None }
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

async fn kline(secid: &str, tf: u32) -> anyhow::Result<Vec<Bar>> {
    let n = if tf >= 101 { 2000 } else { 1200 };
    let url = format!("https://push2his.eastmoney.com/api/qt/stock/kline/get?secid={secid}&klt={tf}&fqt=1&lmt={n}&end=20500101&fields1=f1,f2,f3,f4,f5,f6&fields2=f51,f52,f53,f54,f55,f56,f57&ut={UT}");
    let j = depth::ws::get_json(&url).await?;
    let Some(list) = j["data"]["klines"].as_array() else { anyhow::bail!("no klines") };
    let mut out = Vec::with_capacity(list.len());
    for s in list {
        // time (or date), open, close, high, low, volume, amount
        let p: Vec<&str> = s.as_str().unwrap_or("").split(',').collect();
        if p.len() < 6 { continue; }
        let Some(t) = epoch(p[0]) else { continue };
        let f = |i: usize| p[i].parse::<f64>().unwrap_or(f64::NAN);
        let (o, c, h, l) = (f(1), f(2), f(3), f(4));
        if [o, h, l, c].iter().any(|x| !x.is_finite() || *x <= 0.0) { continue; }
        out.push(Bar { t, o, h, l, c, vol: f(5).max(0.0), ..Default::default() });
    }
    if out.is_empty() { anyhow::bail!("no klines"); }
    Ok(out)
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
    for tf in KLT {
        match kline(secid, tf).await {
            Ok(v) => match tf { 1 => out.m1 = v, 5 => out.m5 = v, 15 => out.m15 = v, 60 => out.m60 = v, _ => out.day = v },
            Err(e) => err = Some(format!("{e:#}")),
        }
    }
    if out.m1.is_empty() || out.day.is_empty() {
        let mut v = view().lock().unwrap();
        v.err = err;
        return false;
    }
    let agg = build(&out);
    let mut v = view().lock().unwrap();
    // the selection changed while fetching: the caller will ask again for the new one
    if v.sel != sel { return false; }
    v.agg = agg;
    v.bars = Some(out);
    v.err = err;
    true
}

/// The 指数 page: the quote cards, then the market chart fed by the selected index's bars.
pub fn show(ui: &mut Ui, ch: &mut crate::chart::Chart) {
    let mut v = view().lock().unwrap();
    let (quotes, sel, err) = (v.quotes.clone(), v.sel, v.err.clone());
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("ind.title")).font(prop(15.0)).color(fg_strong()));
        ui.label(RichText::new(t("ind.src")).font(prop(11.0)).color(mu()));
    });
    ui.add_space(8.0);
    let mut pick = None;
    ui.horizontal(|ui| {
        let w = ((ui.available_width() - 24.0) / LIST.len() as f32).max(150.0);
        for (i, (_, key, _)) in LIST.iter().enumerate() {
            if card(ui, t(*key), &quotes[i], i == sel, w).clicked() { pick = Some(i); }
        }
    });
    if let Some(i) = pick.filter(|i| *i != v.sel) {
        // the chart's data is replaced below on the next poll: show it loading meanwhile
        v.sel = i;
        v.agg = Agg::default();
        ch.reset_view();
    }
    if let Some(e) = err {
        ui.add_space(4.0);
        ui.label(RichText::new(format!("{}: {e}", t("ind.fail"))).font(prop(11.0)).color(WARN));
    }
    ui.add_space(6.0);
    let base = LIST[v.sel].2;
    ch.idx = true;
    ch.src = None;
    ch.show(ui, &v.agg, Market::Spot, base);
}

fn card(ui: &mut Ui, name: &str, q: &Quote, on: bool, w: f32) -> egui::Response {    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 58.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, kit::rad(), panel2());
    if on { p.rect_stroke(r, kit::rad(), egui::Stroke::new(1.0, accent()), egui::StrokeKind::Inside); }
    p.text(r.left_top() + Vec2::new(10.0, 8.0), Align2::LEFT_TOP, name, prop(12.0), if on { fg_strong() } else { fg() });
    p.text(r.left_bottom() + Vec2::new(10.0, -8.0), Align2::LEFT_BOTTOM, fmt_px(q.last), prop(18.0), fg());
    let (txt, col) = if q.last <= 0.0 { ("—".to_string(), mu()) } else { (format!("{:+.2}%", q.pct), if q.pct >= 0.0 { up() } else { dn() }) };
    p.text(r.right_bottom() + Vec2::new(-10.0, -9.0), Align2::RIGHT_BOTTOM, txt, prop(12.0), col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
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
