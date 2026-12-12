//! 国际指数: Nasdaq, Hang Seng, BSE Sensex and Vietnam's HOSE index. Eastmoney's public quotes and
//! klines (no key; quotes are snapshots polled every 10 s), fetched by one background thread; the
//! page only reads the shared view.
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use crate::kit;
use crate::theme::*;
use crate::{fmt_px, t};
use eframe::egui::{self, Align2, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

/// Eastmoney secid and the name's i18n key.
const LIST: [(&str, &str); 4] = [
    ("100.NDX", "ind.ndx"),
    ("100.HSI", "ind.hsi"),
    ("100.SENSEX", "ind.sensex"),
    ("100.VNINDEX", "ind.vn"),
];
/// Eastmoney klt: minutes 5/15/30/60, 101 days.
const TFS: [(u32, &str); 5] = [(5, "5m"), (15, "15m"), (30, "30m"), (60, "1h"), (101, "ind.day")];
const UT: &str = "fa5fd1943c7b386f172d6893dbfba10b";

#[derive(Clone, Default)]
struct Quote {
    last: f64,
    pct: f64,
}

#[derive(Clone)]
struct Bar {
    t: String,
    o: f64,
    h: f64,
    l: f64,
    c: f64,
}

struct View {
    quotes: Vec<Quote>,
    bars: Vec<Bar>,
    /// the index and interval the bars belong to, and when they were fetched
    loaded: Option<(usize, u32)>,
    at: Option<Instant>,
    sel: usize,
    tf: u32,
    err: Option<String>,
}

impl Default for View {
    fn default() -> Self {
        View { quotes: vec![Quote::default(); LIST.len()], bars: vec![], loaded: None, at: None, sel: 0, tf: 101, err: None }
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
            let mut tick = tokio::time::interval(Duration::from_secs(10));
            loop {
                tick.tick().await;
                poll_quotes().await;
                poll_kline().await;
                ctx.request_repaint();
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
    let n = if tf >= 101 { 250 } else { 300 };
    let url = format!("https://push2his.eastmoney.com/api/qt/stock/kline/get?secid={secid}&klt={tf}&fqt=1&lmt={n}&end=20500101&fields1=f1,f2,f3,f4,f5,f6&fields2=f51,f52,f53,f54,f55,f56,f57&ut={UT}");
    let j = depth::ws::get_json(&url).await?;
    let Some(list) = j["data"]["klines"].as_array() else { anyhow::bail!("no klines"); };
    let mut out = Vec::with_capacity(list.len());
    for s in list {
        // date(or time), open, close, high, low, volume, amount
        let p: Vec<&str> = s.as_str().unwrap_or("").split(',').collect();
        if p.len() < 6 { continue; }
        let f = |i: usize| p[i].parse::<f64>().unwrap_or(f64::NAN);
        let (o, c, h, l) = (f(1), f(2), f(3), f(4));
        if [o, h, l, c].iter().any(|x| !x.is_finite()) { continue; }
        out.push(Bar { t: p[0].to_string(), o, h, l, c });
    }
    if out.is_empty() { anyhow::bail!("no klines"); }
    Ok(out)
}

async fn poll_quotes() {
    let mut qs = Vec::with_capacity(LIST.len());
    let mut err = None;
    for (secid, _) in LIST {
        match quote(secid).await {
            Ok(q) => qs.push(q),
            Err(e) => { qs.push(Quote::default()); err = Some(format!("{e:#}")); }
        }
    }
    let mut v = view().lock().unwrap();
    v.quotes = qs;
    v.err = err;
}

async fn poll_kline() {
    let (sel, tf, stale) = {
        let v = view().lock().unwrap();
        let fresh = matches!((v.loaded, v.at), (Some(l), Some(at)) if l == (v.sel, v.tf) && at.elapsed() < Duration::from_secs(30));
        (v.sel, v.tf, !fresh)
    };
    if !stale { return; }
    let (secid, _) = LIST[sel.min(LIST.len() - 1)];
    match kline(secid, tf).await {
        Ok(bars) => {
            let mut v = view().lock().unwrap();
            v.bars = bars;
            v.loaded = Some((sel, tf));
            v.at = Some(Instant::now());
            v.err = None;
        }
        Err(e) => { view().lock().unwrap().err = Some(format!("{e:#}")); }
    }
}

/// The 指数 page: four quote cards, the interval pills and the selected index's candles.
pub fn show(ui: &mut Ui) {
    let (quotes, bars, sel, tf, err) = {
        let v = view().lock().unwrap();
        (v.quotes.clone(), v.bars.clone(), v.sel, v.tf, v.err.clone())
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("ind.title")).font(prop(15.0)).color(fg_strong()));
        ui.label(RichText::new(t("ind.src")).font(prop(11.0)).color(mu()));
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let w = ((ui.available_width() - 24.0) / LIST.len() as f32).max(150.0);
        for (i, (_, key)) in LIST.iter().enumerate() {
            if card(ui, t(*key), &quotes[i], i == sel, w).clicked() { view().lock().unwrap().sel = i; }
        }
    });
    if let Some(e) = err {
        ui.add_space(4.0);
        ui.label(RichText::new(format!("{}: {e}", t("ind.fail"))).font(prop(11.0)).color(WARN));
    }
    ui.add_space(8.0);
    let labels: Vec<&str> = TFS.iter().map(|(_, k)| t(*k)).collect();
    let cur = TFS.iter().position(|(m, _)| *m == tf).unwrap_or(TFS.len() - 1);
    if let Some(i) = crate::top::pills(ui, "ind.tf", &labels, cur, 22.0, 12.0) { view().lock().unwrap().tf = TFS[i].0; }
    ui.add_space(6.0);
    chart(ui, &bars);
}

fn card(ui: &mut Ui, name: &str, q: &Quote, on: bool, w: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 64.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, kit::rad(), panel2());
    if on { p.rect_stroke(r, kit::rad(), Stroke::new(1.0, accent()), egui::StrokeKind::Inside); }
    p.text(r.left_top() + Vec2::new(10.0, 8.0), Align2::LEFT_TOP, name, prop(12.0), if on { fg_strong() } else { fg() });
    p.text(r.left_bottom() + Vec2::new(10.0, -8.0), Align2::LEFT_BOTTOM, fmt_px(q.last), prop(19.0), fg());
    let (txt, col) = if q.last <= 0.0 { ("—".to_string(), mu()) } else { (format!("{:+.2}%", q.pct), if q.pct >= 0.0 { up() } else { dn() }) };
    p.text(r.right_bottom() + Vec2::new(-10.0, -9.0), Align2::RIGHT_BOTTOM, txt, prop(12.0), col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn chart(ui: &mut Ui, bars: &[Bar]) {
    let h = ui.available_height().max(180.0);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    let p = ui.painter_at(r);
    if bars.is_empty() {
        p.text(r.center(), Align2::CENTER_CENTER, t("ind.loading"), prop(13.0), mu());
        return;
    }
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for b in bars { lo = lo.min(b.l); hi = hi.max(b.h); }
    if !(lo.is_finite() && hi.is_finite()) || hi <= lo { return; }
    let pad = (hi - lo) * 0.05;
    let (lo, hi) = (lo - pad, hi + pad);
    let y = |v: f64| r.bottom() - ((v - lo) / (hi - lo)) as f32 * r.height();
    for k in 0..=4 {
        let v = lo + (hi - lo) * k as f64 / 4.0;
        let yy = y(v);
        p.hline(r.x_range(), yy, Stroke::new(1.0, line().gamma_multiply(0.5)));
        p.text(Pos2::new(r.right() - 4.0, yy), Align2::RIGHT_TOP, fmt_px(v), prop(10.0), mu());
    }
    let bw = r.width() / bars.len() as f32;
    let w = (bw * 0.6).max(1.0);
    for (i, b) in bars.iter().enumerate() {
        let x = r.left() + (i as f32 + 0.5) * bw;
        let col = if b.c >= b.o { up() } else { dn() };
        p.vline(x, egui::Rangef::new(y(b.h), y(b.l)), Stroke::new(1.0, col));
        let (top, bot) = (y(b.o.max(b.c)), y(b.o.min(b.c)).max(y(b.o.max(b.c)) + 1.0));
        p.rect_filled(Rect::from_min_max(Pos2::new(x - w / 2.0, top), Pos2::new(x + w / 2.0, bot)), 0, col);
    }
    if let Some(pos) = resp.hover_pos().filter(|p| r.contains(*p)) {
        let i = (((pos.x - r.left()) / bw).floor() as usize).min(bars.len() - 1);
        let b = &bars[i];
        let lab = format!("{}  O {}  H {}  L {}  C {}", b.t, fmt_px(b.o), fmt_px(b.h), fmt_px(b.l), fmt_px(b.c));
        let galley = p.layout_no_wrap(lab, prop(11.0), fg());
        let bg = Rect::from_min_size(r.left_top() + Vec2::new(6.0, 6.0), galley.size() + Vec2::new(12.0, 6.0));
        p.rect_filled(bg, 3, panel2());
        p.galley(bg.min + Vec2::new(6.0, 3.0), galley, fg());
        p.vline(r.left() + (i as f32 + 0.5) * bw, r.y_range(), Stroke::new(1.0, mu()));
    }
}
