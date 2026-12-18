//! Sub-panes under the price plot (volume, CVD, OI, funding, oscillators, premium, options),
//! the scale toggles and the crosshair (the widget lays the panes out and labels the axes).
use super::*;
use super::fmt::{fmt_big, fmt_time_full};
use super::ind::{macd, rsi, sma};

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum Pane { Vol, Cvd, Oi, Funding, Basis, Ls, Premium, Ofi, BookFlow, Rsi, Macd, Delta, Iv, Skew, Fear,
    /// a custom indicator: `Chart::script_out[i]`, never persisted (the enabled scripts are `Chart::scripts`)
    #[serde(skip)] Script(u16) }

impl Pane {
    pub(super) fn key(self) -> &'static str {
        match self {
            Pane::Vol => "chart.vol", Pane::Cvd => "chart.cvd", Pane::Oi => "chart.oi",
            Pane::Funding => "chart.funding", Pane::Basis => "chart.basis", Pane::Ls => "chart.ls",
            Pane::Premium => "chart.premium", Pane::Ofi => "chart.ofi", Pane::BookFlow => "chart.bookflow",
            Pane::Rsi => "chart.rsi", Pane::Macd => "chart.macd", Pane::Delta => "chart.delta",
            Pane::Iv => "chart.iv", Pane::Skew => "chart.skew", Pane::Fear => "chart.fear", Pane::Script(_) => "",
        }
    }
    pub(super) fn perp_only(self) -> bool { matches!(self, Pane::Oi | Pane::Funding | Pane::Basis | Pane::Ls) }
}

use charting::pane::{self as cpane, y_of};

/// One venue's line in the premium pane.
pub(crate) struct Prem {
    col: Color32, name: String,
    /// premium over the composite (bp) per visible bar
    vals: Vec<Option<f64>>,
    /// value at the hovered (or last) bar
    hover: Option<f64>,
    /// the venue's usual premium: median of its 1m history
    usual: f64,
    /// the hovered value is far outside the venue's own noise (same rule as the dislocation signal)
    odd: bool,
}

impl Prem { fn dev(&self) -> f64 { self.hover.map_or(0.0, |v| v - self.usual) } }

/// Per-venue premium over the composite for the visible bars (mean of the 1m premiums inside
/// each bar), its usual level and whether the hovered bar is abnormal.
pub(super) fn premium_lines(a: &Agg, market: Market, vis: &[Bar], ms: i64, hk: Option<usize>) -> Vec<Prem> {
    let mut out: Vec<Prem> = a.venues.keys().filter(|(_, m)| *m == market).filter_map(|&(e, m)| {
        let p = a.premium_bps(e, m);
        let (usual, sd) = depth::quant::robust(&p.iter().map(|x| x.1).collect::<Vec<_>>())?;
        let map: std::collections::BTreeMap<i64, f64> = p.into_iter().collect();
        let vals: Vec<Option<f64>> = vis.iter().map(|b| {
            let (n, sum) = map.range(b.t..b.t + ms).fold((0usize, 0.0), |acc, (_, v)| (acc.0 + 1, acc.1 + v));
            (n > 0).then(|| sum / n as f64)
        }).collect();
        let hover = hk.and_then(|k| vals.get(k).copied().flatten());
        let odd = hover.is_some_and(|v| (v - usual).abs() >= 5.0 * sd.max(1.0));
        Some(Prem { col: ex_color(e), name: format!("{e:?}"), vals, hover, usual, odd })
    }).collect();
    out.sort_by(|x, y| x.name.cmp(&y.name));
    out
}

/// COLORSTICK's own colours: above zero red, below cyan, whatever colour the formula wrote (Tongdaxin).
pub(super) fn color_stick(v: f64) -> Color32 { if v > 0.0 { Color32::from_rgb(0xff, 0x4d, 0x4d) } else { Color32::from_rgb(0x4d, 0xff, 0xff) } }

impl Chart {
    /// The axis separators and, in the corner under the price axis, the scale toggles: % and log (click again for
    /// linear) and "A" (auto-fit, lit while on).
    pub(super) fn axis_chrome(&mut self, ui: &Ui, cx: &Cx, auto: bool) {
        let Cx { rect, main, time_top: top, painter, .. } = *cx;
        painter.hline(rect.left()..=rect.right(), top, Stroke::new(1.0, line()));
        painter.vline(main.right(), rect.top()..=rect.bottom(), Stroke::new(1.0, line()));
        let corner = Rect::from_min_max(pos2(main.right() + 1.0, top + 1.0), pos2(rect.right(), rect.bottom()));
        let ar = Rect::from_min_size(pos2(corner.left() + 50.0, corner.top() + 1.0), vec2(18.0, corner.height() - 2.0));
        let auto_resp = ui.interact(ar, ui.id().with("auto"), Sense::click());
        if auto || auto_resp.hovered() { painter.rect_filled(ar, 3, hl()); }
        painter.text(ar.center(), Align2::CENTER_CENTER, "A", prop_m(11.0), if auto { accent() } else { mu() });
        if auto_resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("chart.auto_tip")).clicked() { self.auto_req = true; }
        for (i, (sc, lab)) in [(Scale::Percent, "%"), (Scale::Log, "log")].into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(corner.left() + 2.0 + i as f32 * 22.0, corner.top() + 1.0), vec2(20.0 + i as f32 * 6.0, corner.height() - 2.0));
            let rs = ui.interact(r, ui.id().with(("scale", i)), Sense::click());
            let on = self.scale == sc;
            if on || rs.hovered() { painter.rect_filled(r, 3, hl()); }
            painter.text(r.center(), Align2::CENTER_CENTER, lab, prop_m(11.0), if on { accent() } else { mu() });
            if rs.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.scale = if on { Scale::Linear } else { sc }; }
        }
    }

    /// The crosshair at `hover` (bar `hi_idx`): dashed lines, the price (magnet: snapped to the bar's OHLC) or a
    /// pane's value on the axis, the "+" that puts the price into the order panel, the time on the time axis.
    pub(super) fn crosshair(&mut self, ui: &Ui, cx: &Cx, f: &charting::Frame, hover: Option<Pos2>, hi_idx: usize, ranges: &[(Rect, Option<(f64, f64)>)]) {
        let Cx { live, editing, bars, rect, main, main_plot, time_top: top, fr, ps, painter, .. } = *cx;
        let Some(p) = hover else { return };
        let y = |v: f64| ps.y(v);
        let ty = top + TIME_H / 2.0;
        let x = fr.x(hi_idx as f32);
        // dashed and faint: the crosshair must not hide the candles and lines under it
        let cross = Stroke::new(1.0, mu().linear_multiply(0.55));
        painter.extend(egui::Shape::dashed_line(&[pos2(x, rect.top()), pos2(x, top)], cross, 4.0, 4.0));
        if main_plot.contains(p) {
            // magnet: within 12px of the hovered bar's open / high / low / close the line sits on it
            let hb = &bars[hi_idx];
            let py = if self.magnet {
                [hb.o, hb.h, hb.l, hb.c].into_iter().map(|v| y(v)).filter(|yy| (yy - p.y).abs() < 12.0)
                    .min_by(|a, b| (a - p.y).abs().total_cmp(&(b - p.y).abs())).unwrap_or(p.y)
            } else { p.y };
            painter.extend(egui::Shape::dashed_line(&[pos2(main.left(), py), pos2(main.right(), py)], cross, 4.0, 4.0));
            let v = ps.v(py);
            // four decimals: the grid's step (dp 0 on a five-figure price) would round it to whole units
            let txt = if f.base.is_some() { f.label(v) } else { crate::fmt_dp(v, 4) };
            let g = painter.layout_no_wrap(txt, mono_m(11.5), Color32::WHITE);
            // the tag grows leftward from the axis edge so four decimals never clip
            let lab = Rect::from_min_size(pos2(main.right() + AXIS_W - g.size().x - 12.0, py - 9.0), vec2(g.size().x + 12.0, 18.0));
            painter.rect_filled(lab, 2, cross_bg());
            painter.galley(pos2(lab.left() + 6.0, py - g.size().y / 2.0), g, Color32::WHITE);
            // TradingView's "+": puts the crosshair price into the order panel
            if self.trading && live && !editing {
                let pb = Rect::from_min_size(pos2(main.right() - 22.0, py - 9.0), vec2(20.0, 18.0));
                let pr = ui.interact(pb, ui.id().with("fill_px"), Sense::click());
                painter.rect_filled(pb, 3, if pr.hovered() { accent() } else { cross_bg() });
                painter.text(pb.center(), Align2::CENTER_CENTER, "+", prop(14.0), Color32::WHITE);
                if pr.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("tr.fill_px")).clicked() { self.actions.push(ChartAct::Fill(ps.v(py))); }
            }
        }
        // over a sub-pane: its own horizontal line and value on the axis
        for (r, sc) in ranges {
            let (Some((plo, phi)), true) = (sc, r.contains(p)) else { continue };
            let inner = cpane::inner(*r);
            if !(p.y >= inner.top() && p.y <= inner.bottom()) { continue; }
            painter.extend(egui::Shape::dashed_line(&[pos2(r.left(), p.y), pos2(r.right(), p.y)], cross, 4.0, 4.0));
            let v = plo + (inner.bottom() - p.y) as f64 / inner.height() as f64 * (phi - plo);
            let lab = Rect::from_min_size(pos2(main.right() + 1.0, p.y - 8.0), vec2(AXIS_W - 2.0, 16.0));
            painter.rect_filled(lab, 2, cross_bg());
            painter.text(lab.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, fmt_big(v), mono_m(11.0), Color32::WHITE);
        }
        let g = painter.layout_no_wrap(fmt_time_full(bars[hi_idx].t), mono_m(11.5), Color32::WHITE);
        // a long label (year and minute) still has to sit inside the chart at the first and last bar
        let half = (g.size().x + 16.0) / 2.0;
        let cx = x.clamp(rect.left() + half, rect.right() - half);
        let tl = Rect::from_center_size(pos2(cx, ty), vec2(g.size().x + 16.0, TIME_H - 2.0));
        painter.rect_filled(tl, 2, cross_bg());
        painter.galley(tl.center() - g.size() / 2.0, g, Color32::WHITE);
    }

    #[allow(clippy::too_many_arguments)]
    /// Returns the value range the pane was drawn with (for the crosshair), None when it drew nothing.
    pub(super) fn draw_pane(&mut self, painter: &egui::Painter, p: Pane, r: Rect, bars: &[Bar], i0: usize, i1: usize, fr: &Frame, hi: usize, prem: &[Prem], opt: &std::collections::BTreeMap<i64, depth::agg::OptStat>, (zoom, shift): (f32, f32)) -> Option<(f64, f64)> {
        let (vis, hb) = (&bars[i0..=i1], &bars[hi]);
        // the top 18px hold the legend, so lines never run through it
        let inner = cpane::inner(r);
        // a formula's DRAWGBK background goes in first: the pane name, lines and drawings stay readable on it
        if let Pane::Script(i) = p {
            let o = &self.script_out[i as usize];
            if o.err.is_none() { for k in 0..o.shapes.len() { paint_backdrop(painter, o, k, i1, inner); } }
        }
        let label = |s: String, col: Color32, x: f32| cpane::label(painter, r, s, col, x);
        // design: pane name 12 medium grey, values tabular (the chart palette's muted is the axis red)
        let title = match p { Pane::Script(i) => self.script_out[i as usize].name.as_str(), _ => t(p.key()) };
        let mut lx = painter.text(pos2(r.left() + 6.0, r.top() + 10.0), Align2::LEFT_CENTER, title, prop_m(12.0), super::theme::mu()).right() + 8.0;
        let scale = std::cell::Cell::new(None);
        let axis = |lo: f64, hi: f64, fmt: &dyn Fn(f64) -> String| {
            scale.set(Some((lo, hi)));
            cpane::axis(painter, r, lo, hi, fmt);
        };
        let line = |vals: Vec<(usize, f64)>, lo: f64, hi: f64, col: Color32, step: bool| cpane::line(painter, fr, i0, inner, vals, lo, hi, col, step);
        let range = cpane::range;
        // a drag on the pane's value axis scales its range around the middle, a vertical drag in its body pans it
        // (1 / 0 = auto-fit, set by `Chart::pane_zoom` / `Chart::pane_shift`)
        let z = zoom.clamp(0.2, 5.0) as f64;
        let sh = shift as f64;
        let fit = |(lo, hi): (f64, f64)| {
            let (lo, hi) = if z == 1.0 { (lo, hi) } else { let mid = (lo + hi) / 2.0; let half = (hi - lo) / 2.0 * z; (mid - half, mid + half) };
            let d = (hi - lo) * sh;
            (lo + d, hi + d)
        };
        let zero_line = |lo: f64, hi: f64| cpane::zero_line(painter, r, lo, hi);
        match p {
            Pane::Vol => {
                // volume bars are anchored at zero, so they scale like the axis around it
                let max = vis.iter().map(|b| b.vol).fold(0.0, f64::max).max(1e-12) * z;
                let (lo, hi) = (max * sh, max * (1.0 + sh));
                let yv = |v: f64| inner.bottom() - ((v - lo) / (hi - lo)) as f32 * inner.height();
                let bw = (self.bar_w * 0.7).max(1.0);
                for (k, b) in vis.iter().enumerate() {
                    let x = fr.x((i0 + k) as f32);
                    let y0 = yv(0.0);
                    if b.buy + b.sell > 0.0 {
                        let yb = yv(b.vol * b.buy / (b.buy + b.sell));
                        painter.rect_filled(Rect::from_min_max(pos2(x - bw / 2.0, yv(b.vol)), pos2(x + bw / 2.0, yb)), 0, up().linear_multiply(0.6));
                        painter.rect_filled(Rect::from_min_max(pos2(x - bw / 2.0, yb), pos2(x + bw / 2.0, y0)), 0, dn().linear_multiply(0.6));
                    } else {
                        painter.rect_filled(Rect::from_min_max(pos2(x - bw / 2.0, yv(b.vol)), pos2(x + bw / 2.0, y0)), 0, dim());
                    }
                }
                // over every loaded bar, like the oscillators: over the visible ones the left edge had no average and
                // the line started wherever the view did
                let vols: Vec<f64> = bars.iter().map(|b| b.vol).collect();
                // volume averages follow the MA toggle: off by default, the bars speak for themselves
                for (n, col) in [(5usize, accent()), (10, dn())].into_iter().filter(|_| self.ma) {
                    let m = sma(&vols, n);
                    line(m[i0..=i1].iter().enumerate().filter_map(|(k, v)| Some((k, (*v)?))).collect(), lo, hi, col.linear_multiply(0.9), false);
                }
                lx = label(format!("{} {}", fmt_big(hb.vol), self.base_unit), fg(), lx);
                lx = label(format!("≈{} USDT", fmt_big(hb.vol * hb.c)), mu(), lx);
                if hb.buy + hb.sell > 0.0 { label(format!("B {} / S {}", fmt_big(hb.buy), fmt_big(hb.sell)), mu(), lx); }
                axis(lo, hi, &fmt_big);
            }
            Pane::Cvd | Pane::Oi | Pane::Ls | Pane::Basis => {
                let get = |b: &Bar| -> Option<f64> { match p { Pane::Cvd => Some(b.cvd), Pane::Oi => b.oi, Pane::Ls => b.ls, _ => b.basis_bps } };
                let vals: Vec<(usize, f64)> = vis.iter().enumerate().filter_map(|(k, b)| Some((k, get(b)?))).collect();
                if vals.is_empty() { return None; }
                let (lo, hi) = fit(range(&vals.iter().map(|x| x.1).collect::<Vec<_>>(), p == Pane::Basis));
                zero_line(lo, hi);
                let col = match p { Pane::Cvd => accent(), Pane::Oi => warn(), Pane::Ls => purple(), _ => fg() };
                line(vals, lo, hi, col, false);
                let fmt: &dyn Fn(f64) -> String = match p { Pane::Ls => &|v| format!("{v:.3}"), Pane::Basis => &|v| format!("{v:+.2}bp"), _ => &fmt_big };
                if let Some(v) = get(hb) { label(fmt(v), col, lx); }
                axis(lo, hi, fmt);
            }
            Pane::Premium => {
                // each venue against the composite; the axis ignores the 2% most extreme points so one
                // stale feed cannot flatten the rest
                let mut all: Vec<f64> = prem.iter().flat_map(|l| l.vals.iter().flatten().copied()).collect();
                if all.is_empty() { return None; }
                all.sort_by(f64::total_cmp);
                let n = all.len();
                let (lo, hi) = fit(range(&[all[n / 50], all[(n - 1) - n / 50]], true));
                zero_line(lo, hi);
                for l in prem {
                    let mut pts: Vec<Pos2> = vec![];
                    let flush = |pts: &mut Vec<Pos2>| {
                        let pts = std::mem::take(pts);
                        if pts.len() > 1 { painter.add(egui::Shape::line(pts, Stroke::new(if l.odd { 1.6 } else { 1.0 }, l.col.linear_multiply(if l.odd { 1.0 } else { 0.55 })))); }
                    };
                    for (k, v) in l.vals.iter().enumerate() {
                        match v {
                            Some(v) => pts.push(pos2(fr.x((i0 + k) as f32), y_of(v.clamp(lo, hi), lo, hi, inner))),
                            None => flush(&mut pts),
                        }
                    }
                    flush(&mut pts);
                }
                // legend: venues furthest from their usual premium first; "usual" only when it matters
                let mut leg: Vec<&Prem> = prem.iter().filter(|l| l.hover.is_some()).collect();
                leg.sort_by(|x, y| y.dev().abs().total_cmp(&x.dev().abs()));
                for l in leg {
                    let v = l.hover.unwrap_or(0.0);
                    let s = if l.odd { format!("{} {v:+.1} ({:+.1} vs usual)", l.name, l.dev()) } else { format!("{} {v:+.1}", l.name) };
                    if lx > r.right() - 60.0 { break; }
                    lx = label(s, l.col, lx);
                }
                axis(lo, hi, &|v| format!("{v:+.1}bp"));
            }
            // inferred from L2 book updates (live only): OFI is top-of-book pressure, book flow is the
            // net liquidity each side gained within 0.25% of mid (adds minus cancels)
            // per-bar taker delta (buys minus sells) has the same histogram shape
            Pane::Ofi | Pane::BookFlow | Pane::Delta => {
                let net = |b: &Bar| match p { Pane::Ofi => b.flow.ofi, Pane::Delta => b.buy - b.sell, _ => { let (nb, na) = b.book_net(); nb - na } };
                let vals: Vec<f64> = vis.iter().map(net).collect();
                let max = vals.iter().fold(0.0f64, |m, v| m.max(v.abs())).max(1e-12);
                let (lo, hi) = fit((-max * 1.08, max * 1.08));
                let zy = y_of(0.0, lo, hi, inner);
                painter.hline(r.left()..=r.right(), zy, Stroke::new(1.0, super::line()));
                let bw = (self.bar_w * 0.7).max(1.0);
                for (k, v) in vals.iter().enumerate().filter(|(_, v)| **v != 0.0) {
                    let x = fr.x((i0 + k) as f32);
                    let col = if *v > 0.0 { up() } else { dn() }.linear_multiply(0.7);
                    painter.rect_filled(Rect::from_min_max(pos2(x - bw / 2.0, zy.min(y_of(*v, lo, hi, inner))), pos2(x + bw / 2.0, zy.max(y_of(*v, lo, hi, inner)))), 0, col);
                }
                let v = net(hb);
                lx = label(format!("{v:+.2} {}", self.base_unit), if v >= 0.0 { up() } else { dn() }, lx);
                if p == Pane::BookFlow {
                    let (nb, na) = hb.book_net();
                    label(format!("{} {:+.1} / {} {:+.1}", t("tr.bid"), nb, t("tr.ask"), na), mu(), lx);
                }
                axis(lo, hi, &fmt_big);
            }
            // oscillators run over every loaded bar so the left edge is warmed up
            Pane::Rsi => {
                let closes: Vec<f64> = bars.iter().map(|b| b.c).collect();
                let v = rsi(&closes, self.ind.rsi.max(1));
                let (lo, hi_) = fit((0.0, 100.0));
                let (y70, y30) = (y_of(70.0, lo, hi_, inner), y_of(30.0, lo, hi_, inner));
                painter.rect_filled(Rect::from_x_y_ranges(r.left()..=r.right(), y70..=y30), 0, purple().gamma_multiply(0.07));
                for yy in [y70, y30, y_of(50.0, lo, hi_, inner)] { painter.hline(r.left()..=r.right(), yy, Stroke::new(1.0, super::line())); }
                line((i0..=i1).filter_map(|i| Some((i - i0, v[i]?))).collect(), lo, hi_, purple(), false);
                if let Some(x) = v[hi] { label(format!("{}  {x:.2}", self.ind.rsi), purple(), lx); }
                axis(lo, hi_, &|x| format!("{x:.0}"));
            }
            Pane::Macd => {
                let closes: Vec<f64> = bars.iter().map(|b| b.c).collect();
                let [mf, ms, mg] = self.ind.macd.map(|x| x.max(1));
                let m = macd(&closes, mf, ms, mg);
                let seen: Vec<(f64, f64, f64)> = m[i0..=i1].iter().flatten().copied().collect();
                if seen.is_empty() { return None; }
                let max = seen.iter().fold(0.0f64, |a, (l, s, h)| a.max(l.abs()).max(s.abs()).max(h.abs())).max(1e-12);
                let (lo, hi_) = fit((-max * 1.08, max * 1.08));
                let zy = y_of(0.0, lo, hi_, inner);
                painter.hline(r.left()..=r.right(), zy, Stroke::new(1.0, super::line()));
                let bw = (self.bar_w * 0.7).max(1.0);
                // histogram: bright while growing away from zero, faded while shrinking (TradingView)
                for i in i0..=i1 {
                    let Some((_, _, h)) = m[i] else { continue };
                    let prev = i.checked_sub(1).and_then(|j| m[j]).map_or(h, |x| x.2);
                    let col = if h >= 0.0 { up() } else { dn() }.gamma_multiply(if h.abs() >= prev.abs() { 0.8 } else { 0.4 });
                    let (x, yh) = (fr.x(i as f32), y_of(h, lo, hi_, inner));
                    painter.rect_filled(Rect::from_min_max(pos2(x - bw / 2.0, zy.min(yh)), pos2(x + bw / 2.0, zy.max(yh))), 0, col);
                }
                line((i0..=i1).filter_map(|i| Some((i - i0, m[i]?.0))).collect(), lo, hi_, rgb(0x2962ff), false);
                line((i0..=i1).filter_map(|i| Some((i - i0, m[i]?.1))).collect(), lo, hi_, rgb(0xff6d00), false);
                if let Some((l, s, h)) = m[hi] {
                    let f = |v: f64| fmt_dp(v, (3.0 - max.log10().floor()).clamp(0.0, 8.0) as usize);
                    lx = label(format!("{mf} {ms} {mg}"), mu(), lx);
                    lx = label(f(h), if h >= 0.0 { up() } else { dn() }, lx);
                    lx = label(f(l), rgb(0x2962ff), lx);
                    label(f(s), rgb(0xff6d00), lx);
                }
                axis(lo, hi_, &|v| fmt_dp(v, (3.0 - max.log10().floor()).clamp(0.0, 8.0) as usize));
            }
            Pane::Funding => {
                let pred: Vec<(usize, f64)> = vis.iter().enumerate().filter_map(|(k, b)| Some((k, b.funding_h? * 1e4))).collect();
                let sett: Vec<(usize, f64)> = vis.iter().enumerate().filter_map(|(k, b)| Some((k, b.funding_settled? * 1e4))).collect();
                let all: Vec<f64> = pred.iter().chain(sett.iter()).map(|x| x.1).collect();
                if all.is_empty() { return None; }
                let (lo, hi) = fit(range(&all, true));
                zero_line(lo, hi);
                line(sett, lo, hi, warn(), true);
                line(pred, lo, hi, accent(), false);
                if let Some(v) = hb.funding_h { lx = label(format!("{} {:+.4}", t("chart.funding_pred"), v * 1e4), accent(), lx); }
                if let Some(v) = hb.funding_settled { label(format!("{} {:+.4} bp/h", t("chart.funding_settled"), v * 1e4), warn(), lx); }
                axis(lo, hi, &|v| format!("{v:+.3}"));
            }
            Pane::Script(i) => {
                let (o, hov) = (&self.script_out[i as usize], hi);
                if let Some(e) = &o.err { label(e.clone(), warn(), lx); return None; }
                let mut seen: Vec<f64> = o.plots.iter().filter(|p| !p.nodraw).flat_map(|p| p.vals[i0..=i1].iter().copied().filter(|v| v.is_finite())).collect();
                for s in &o.shapes { s.shape.values(&mut seen); }
                // only NODRAW lines: nothing to draw or scale, but their names and values still show
                if seen.is_empty() {
                    for (k, pl) in o.plots.iter().enumerate() {
                        let col = pl.color.as_deref().and_then(script_color).unwrap_or_else(|| default_line_color(k));
                        if let Some(v) = pl.vals.get(hov).filter(|v| v.is_finite()) {
                            let s = if pl.title.is_empty() { fmt_big(*v) } else { format!("{} {}", pl.title, fmt_big(*v)) };
                            lx = label(s, col, lx);
                        }
                    }
                    return None;
                }
                let (lo, hi) = fit(range(&seen, o.plots.iter().any(|p| p.hist)));
                zero_line(lo, hi);
                let zy = y_of(0.0, lo, hi, inner);
                let bw = (self.bar_w * 0.5).max(1.0);
                // Tongdaxin paints in statement order: a drawing goes in where the formula wrote it, so a
                // STICKLINE above a line stays behind that line instead of covering it
                let yv = |v: f64| y_of(v, lo, hi, inner);
                let mut next = 0;
                let mut flush = |upto: usize| {
                    while next < o.shapes.len() && o.shapes[next].order < upto { draw_shape(painter, o, next, i0, i1, fr, &yv, inner, self.bar_w); next += 1; }
                };
                for (k, pl) in o.plots.iter().enumerate() {
                    flush(pl.order);
                    let col = pl.color.as_deref().and_then(script_color).unwrap_or_else(|| default_line_color(k));
                    // NODRAW: no line/bars, the legend entry below still shows
                    if !pl.nodraw && pl.hist {
                        for (j, v) in pl.vals[i0..=i1].iter().enumerate().filter(|(_, v)| v.is_finite() && **v != 0.0) {
                            let (x, yv) = (fr.x((i0 + j) as f32), y_of(*v, lo, hi, inner));
                            painter.rect_filled(Rect::from_min_max(pos2(x - bw / 2.0, zy.min(yv)), pos2(x + bw / 2.0, zy.max(yv))), 0, color_stick(*v));
                        }
                    } else if !pl.nodraw {
                        // a NaN breaks the line
                        let mut run: Vec<(usize, f64)> = vec![];
                        let mut segs: Vec<Vec<(Pos2, f64)>> = vec![];
                        let flush_seg = |run: &mut Vec<(usize, f64)>, segs: &mut Vec<Vec<(Pos2, f64)>>| {
                            if run.is_empty() { return; }
                            let pts: Vec<Pos2> = run.iter().map(|(j, v)| pos2(fr.x((i0 + j) as f32), y_of(*v, lo, hi, inner))).collect();
                            if run.len() > 1 { segs.push(pts.iter().copied().zip(run.iter().map(|(_, v)| *v)).collect()); }
                            script_line(painter, &pts, col, pl.style, pl.width);
                            run.clear();
                        };
                        for (j, v) in pl.vals[i0..=i1].iter().enumerate() {
                            if v.is_finite() { run.push((j, *v)); } else { flush_seg(&mut run, &mut segs); }
                        }
                        flush_seg(&mut run, &mut segs);
                        if !segs.is_empty() {
                            self.line_hits.push(LineHit { key: (o.name.clone(), k), name: o.name.clone(), var: pl.title.clone(), col, segs });
                        }
                    }
                    if let Some(v) = pl.vals.get(hov).filter(|v| v.is_finite()) {
                        let s = if pl.title.is_empty() { fmt_big(*v) } else { format!("{} {}", pl.title, fmt_big(*v)) };
                        lx = label(s, if pl.hist { color_stick(*v) } else { col }, lx);
                    }
                }
                flush(usize::MAX);
                axis(lo, hi, &fmt_big);
            }
            // option-implied, sampled live from the chains (saved across restarts): the last minute
            // sample inside each bar, in vol points
            Pane::Iv | Pane::Skew => {
                let ms = self.tf * 60_000;
                let get = |b: &Bar| opt.range(b.t..b.t + ms).next_back().and_then(|(_, s)| if p == Pane::Iv { s.iv30 } else { s.rr25 }).map(|v| v * 100.0);
                let vals: Vec<(usize, f64)> = vis.iter().enumerate().filter_map(|(k, b)| Some((k, get(b)?))).collect();
                if vals.is_empty() { label(t("chart.opt_loading").to_string(), dim(), lx); return None; }
                let (lo, hi) = fit(range(&vals.iter().map(|x| x.1).collect::<Vec<_>>(), p == Pane::Skew));
                zero_line(lo, hi);
                let col = if p == Pane::Iv { warn() } else if get(hb).unwrap_or(0.0) >= 0.0 { up() } else { dn() };
                line(vals, lo, hi, col, false);
                if let Some(v) = get(hb) { label(if p == Pane::Iv { format!("{v:.2}%") } else { format!("{v:+.2}") }, col, lx); }
                axis(lo, hi, &|v| format!("{v:.1}"));
            }
            // 恐慌: our intraday panic index (same numbers as the header's gauge, ranked over the loaded
            // window) against the market-wide daily Fear & Greed, both as 0 calm .. 100 panic
            Pane::Fear => {
                let ms = self.tf * 60_000;
                let at = |v: &[(i64, f64)], t: i64| v.partition_point(|x| x.0 < t).checked_sub(1).map(|i| v[i].1);
                // the sample in force at each bar's end
                let short: Vec<Option<f64>> = vis.iter().map(|b| at(&self.panic_line, b.t + ms)).collect();
                let mkt: Vec<Option<f64>> = vis.iter().map(|b| at(&self.fng_hist, b.t + ms)).collect();
                let points = |vals: &[Option<f64>]| -> Vec<(usize, f64)> { vals.iter().enumerate().filter_map(|(k, v)| Some((k, (*v)?))).collect() };
                let (short, mkt) = (points(&short), points(&mkt));
                if short.is_empty() && mkt.is_empty() { label(t("chart.fear_loading").to_string(), dim(), lx); return None; }
                let (lo, hi_) = fit((0.0, 100.0));
                for y in [25.0, 50.0, 75.0] { painter.hline(r.left()..=r.right(), y_of(y, lo, hi_, inner), Stroke::new(1.0, super::line())); }
                let hover = hi - i0;
                let sv = short.iter().find(|(k, _)| *k == hover).map(|x| x.1);
                let mv = mkt.iter().find(|(k, _)| *k == hover).map(|x| x.1);
                // the daily market line steps between days, the intraday one runs bar to bar
                line(short, lo, hi_, accent(), false);
                line(mkt, lo, hi_, warn(), true);
                if let Some(v) = sv { lx = label(format!("{} {v:.0}", t("chart.fear.short")), accent(), lx); }
                if let Some(v) = mv { label(format!("{} {v:.0}", t("chart.fear.market")), warn(), lx); }
                axis(lo, hi_, &|v| format!("{v:.0}"));
            }
        }
        scale.get()
    }
}

/// One of a Tongdaxin formula's drawing statements: x from the bar frame, y from the caller's value scale (the
/// pane's own range, or the price scale when the formula overlays the candles).
#[allow(clippy::too_many_arguments)]
/// DRAWGBK / DRAWGBK_DIV: a formula's own background. Tongdaxin fills the whole area while the condition holds,
/// with a gradient from its first colour to its second (top to bottom, or left to right when the formula's 4th
/// argument is not 0; a 5th argument splits it into that many segments). Painted before everything else in the
/// pane, so lines, candles and drawings stay on top of it.
pub(super) fn paint_backdrop(painter: &egui::Painter, o: &crate::script::Out, k: usize, last: usize, clip: Rect) {
    use crate::tdx::Shape;
    let Shape::Backdrop { cond, top, bottom, across, div } = &o.shapes[k].shape else { return };
    // a background is a state, not a per-bar mark: Tongdaxin fills the window while the current bar's condition
    // holds, so a bull/bear backdrop follows the newest bar instead of painting every colour it ever was
    if !cond.get(last).copied().is_some_and(|v| v.is_finite() && v != 0.0) { return }
    let (c1, c2) = (top.as_deref().and_then(script_color), bottom.as_deref().and_then(script_color));
    // one colour given: the whole background is that colour
    let (c1, c2) = match (c1, c2) {
        (Some(a), Some(b)) => (a, b),
        (Some(a), None) => (a, a),
        (None, Some(b)) => (b, b),
        (None, None) => return,
    };
    let n = if *div >= 2.0 { (*div).round().min(8.0) as usize } else { 1 };
    for band in 0..n {
        // one segment of the gradient, cut along its own direction
        let (p0, p1) = (band as f32 / n as f32, (band + 1) as f32 / n as f32);
        let r = if *across {
            Rect::from_min_max(pos2(clip.left() + p0 * clip.width(), clip.top()), pos2(clip.left() + p1 * clip.width(), clip.bottom()))
        } else {
            Rect::from_min_max(pos2(clip.left(), clip.top() + p0 * clip.height()), pos2(clip.right(), clip.top() + p1 * clip.height()))
        };
        if c1 == c2 {
            painter.rect_filled(r, 0, c1);
            continue;
        }
        let mut mesh = egui::Mesh::default();
        // first colour at the start of the segment, second at its end
        if *across {
            mesh.colored_vertex(r.left_top(), c1);
            mesh.colored_vertex(r.right_top(), c2);
            mesh.colored_vertex(r.right_bottom(), c2);
            mesh.colored_vertex(r.left_bottom(), c1);
        } else {
            mesh.colored_vertex(r.left_top(), c1);
            mesh.colored_vertex(r.right_top(), c1);
            mesh.colored_vertex(r.right_bottom(), c2);
            mesh.colored_vertex(r.left_bottom(), c2);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// A formula line in the style its formula asked for (Tongdaxin's DOTLINE, POINTDOT, CIRCLEDOT and
/// CROSSDOT) and as heavy as `LINETHICKn` asked (`width`: 1 the thin default, 4 four times as heavy):
/// a dashed run, or a dot / ring / cross at every bar instead of a joined line.
pub(super) fn script_line(p: &egui::Painter, pts: &[Pos2], col: Color32, style: crate::script::LineStyle, width: f32) {
    use crate::script::LineStyle::*;
    if pts.is_empty() { return; }
    // Tongdaxin's widths are 1..9; 0, negatives and NaN stay the thin default
    let w = if width.is_finite() { width.clamp(1.0, 9.0) } else { 1.0 };
    match style {
        Line => { if pts.len() > 1 { p.add(egui::Shape::line(pts.to_vec(), Stroke::new(1.2 * w, col))); } }
        DotLine => { if pts.len() > 1 { p.extend(egui::Shape::dashed_line(pts, Stroke::new(w, col), 2.0 * w, 3.0 * w)); } }
        PointDot => for q in pts { p.circle_filled(*q, 1.2 * w, col); },
        CircleDot => for q in pts { p.circle_stroke(*q, 2.0 * w, Stroke::new(w, col)); },
        CrossDot => for q in pts {
            let r = 2.0 * w;
            p.line_segment([*q + vec2(-r, -r), *q + vec2(r, r)], Stroke::new(w, col));
            p.line_segment([*q + vec2(-r, r), *q + vec2(r, -r)], Stroke::new(w, col));
        }
    }
}

pub(super) fn draw_shape(painter: &egui::Painter, o: &crate::script::Out, k: usize, i0: usize, i1: usize, fr: &Frame, y: &dyn Fn(f64) -> f32, clip: Rect, bw: f32) {
    use crate::tdx::Shape;
    let p = painter.with_clip_rect(clip);
    let x = |i: usize| fr.x(i as f32);
    let col = |c: &Option<String>, k: usize| c.as_deref().and_then(script_color).unwrap_or_else(|| default_line_color(k));
    let at = |v: &[f64], i: usize| v.get(i).copied().filter(|v| v.is_finite());
    // a condition counts only when it is a real, non-zero value: DRAWNULL leaves a gap, not a mark
    let truthy = |c: &[f64], i: usize| c.get(i).copied().is_some_and(|v| v.is_finite() && v != 0.0);
    let s = &o.shapes[k].shape;
    match s {
        Shape::Stick { cond, p1, p2, width, empty, color } => {
            let w = if *width <= 0.0 { 1.0 } else { (bw * (width / 4.0).clamp(0.0, 1.0) as f32).max(1.0) };
            let c = col(color, k);
            for i in i0..=i1 {
                if !truthy(cond, i) { continue; }
                let (Some(a), Some(b)) = (at(p1, i), at(p2, i)) else { continue };
                let (ya, yb) = (y(a), y(b));
                let r = Rect::from_min_max(pos2(x(i) - w / 2.0, ya.min(yb)), pos2(x(i) + w / 2.0, ya.max(yb)));
                // Tongdaxin's hollow stick is filled with the background and then outlined: it covers a
                // solid stick drawn under it (探测底部 draws both at the same place)
                if *empty { p.rect(r, 0, bg(), Stroke::new(1.0, c), egui::StrokeKind::Inside); } else { p.rect_filled(r, 0, c); }
            }
        }
        Shape::Band { cond, a, b, color, color2 } => {
            let fill = |c: Color32| c.gamma_multiply(0.16);
            // DRAWBAND paints each side in its own colour and a DRAWNULL side stays clear;
            // FILLRGN has one colour either way (the palette's when it names none)
            let (c1, c2) = match color2 {
                Some(c2) => (color.as_deref().and_then(script_color).map(fill), c2.as_deref().and_then(script_color).map(fill)),
                None => { let c = fill(col(color, k)); (Some(c), Some(c)) }
            };
            for i in i0..i1 {
                let on = |j: usize| cond.as_ref().is_none_or(|c| truthy(c, j));
                if !on(i) || !on(i + 1) { continue; }
                let (Some(a0), Some(a1), Some(b0), Some(b1)) = (at(a, i), at(a, i + 1), at(b, i), at(b, i + 1)) else { continue };
                let c = if a0 >= b0 { c1 } else { c2 };
                let Some(c) = c else { continue };
                p.add(egui::Shape::convex_polygon(vec![pos2(x(i), y(a0)), pos2(x(i + 1), y(a1)), pos2(x(i + 1), y(b1)), pos2(x(i), y(b0))], c, Stroke::NONE));
            }
        }
        Shape::Text { cond, at: a, text, color } => {
            let c = col(color, k);
            for i in i0..=i1 {
                if !truthy(cond, i) { continue; }
                if let Some(v) = at(a, i) { p.text(pos2(x(i), y(v) - 3.0), Align2::CENTER_BOTTOM, text, prop(10.0), c); }
            }
        }
        Shape::Number { cond, at: a, vals, color } => {
            let c = col(color, k);
            for i in i0..=i1 {
                if !truthy(cond, i) { continue; }
                if let (Some(v), Some(n)) = (at(a, i), at(vals, i)) { p.text(pos2(x(i), y(v) - 3.0), Align2::CENTER_BOTTOM, crate::tdx::fmt_num(n), prop(10.0), c); }
            }
        }
        Shape::Icon { cond, at: a, icon, color } => {
            let c = col(color, k);
            let glyph = match icon { 1 => "▲", 2 => "▼", 3 => "●", _ => "◆" };
            for i in i0..=i1 {
                if !truthy(cond, i) { continue; }
                if let Some(v) = at(a, i) { p.text(pos2(x(i), y(v)), Align2::CENTER_CENTER, glyph, prop(10.0), c); }
            }
        }
        Shape::Segment { c1, p1, c2, p2, expand, color } => {
            let c = col(color, k);
            let mut start: Option<(usize, f64)> = None;
            for i in 0..=i1 {
                if truthy(c1, i) {
                    if let Some(v) = at(p1, i) { start = Some((i, v)); }
                }
                if !truthy(c2, i) { continue; }
                let (Some((s, a)), Some(b)) = (start, at(p2, i)) else { continue };
                let (xa, ya, xb, yb) = (x(s), y(a), x(i), y(b));
                let (mut x2, mut y2) = (xb, yb);
                if *expand && i > s && (xb - xa).abs() > 0.5 {
                    let e = ((clip.right() - xb) / (xb - xa)).max(0.0);
                    x2 += (xb - xa) * e; y2 += (yb - ya) * e;
                }
                p.line_segment([pos2(xa, ya), pos2(x2, y2)], Stroke::new(1.0, c));
                start = None;
            }
        }
        Shape::Polyline { cond, at: a, color } => {
            let c = col(color, k);
            let pts: Vec<Pos2> = (0..=i1).filter(|i| truthy(cond, *i))
                .filter_map(|i| at(a, i).map(|v| pos2(x(i), y(v)))).collect();
            if pts.len() > 1 { p.add(egui::Shape::line(pts, Stroke::new(1.0, c))); }
        }
        Shape::Slope { cond, price, slope, len, direct, color, width } => {
            let c = col(color, k);
            let sw = (*width as f32).max(1.0);
            for i in i0..=i1 {
                if !truthy(cond, i) { continue; }
                let (Some(pv), Some(sl), Some(ln), Some(dr)) = (at(price, i), at(slope, i), at(len, i), at(direct, i)) else { continue };
                let l = ln.round() as i64;
                if l <= 0 { continue; }
                let direct = dr as i32;
                // vertical lines are pixel-height special cases; skip them here
                if sl.abs() >= 9999.5 { continue; }
                let left = direct == 1 || direct == 2;
                let right = direct == 0 || direct == 2;
                let mut start = i as i64;
                let mut end = i as i64;
                if left { start -= l; }
                if right { end += l; }
                let lo_idx = start.max(i0 as i64).max(0);
                let hi_idx = end.min(i1 as i64);
                if hi_idx <= lo_idx { continue; }
                let price_at = |j: i64| pv + sl * (j - i as i64) as f64;
                let (ya, yb) = (y(price_at(lo_idx)), y(price_at(hi_idx)));
                p.line_segment([pos2(x(lo_idx as usize), ya), pos2(x(hi_idx as usize), yb)], Stroke::new(sw, c));
            }
        }
        // painted up front by `paint_backdrop`, never in statement order (a background must stay a background)
        Shape::Backdrop { .. } => {}
        Shape::FixedText { cond, x: fx, y: fy, align, text, color } => {
            if cond.iter().any(|v| *v != 0.0) {
                let c = col(color, k);
                let pos = pos2(clip.left() + *fx as f32 * clip.width(), clip.top() + *fy as f32 * clip.height());
                p.text(pos, if *align == 0 { Align2::LEFT_TOP } else { Align2::RIGHT_TOP }, text, prop(10.0), c);
            }
        }
        Shape::FixedNumber { cond, x: fx, y: fy, align, vals, color } => {
            if cond.iter().any(|v| *v != 0.0) {
                if let Some(v) = vals.iter().rev().find(|v| v.is_finite()) {
                    let c = col(color, k);
                    let pos = pos2(clip.left() + *fx as f32 * clip.width(), clip.top() + *fy as f32 * clip.height());
                    p.text(pos, if *align == 0 { Align2::LEFT_TOP } else { Align2::RIGHT_TOP }, crate::tdx::fmt_num(*v), prop(10.0), c);
                }
            }
        }
        Shape::RectRel { x0, y0, x1, y1, color } => {
            // per-mille of the pane; a zero-height rectangle still draws as a hair line
            let at = |a: f64, b: f64| pos2(clip.left() + clip.width() * (a / 1000.0) as f32, clip.top() + clip.height() * (b / 1000.0) as f32);
            let mut r = Rect::from_two_pos(at(*x0, *y0), at(*x1, *y1));
            if r.width() < 1.0 { r = r.expand2(vec2(0.5, 0.0)); }
            if r.height() < 1.0 { r = r.expand2(vec2(0.0, 0.5)); }
            p.rect_filled(r, 0, col(color, k));
        }
    }
}

/// Fallback color for an indicator line that names none.
pub(super) fn default_line_color(k: usize) -> Color32 {
    match k {
        0 => Color32::from_rgb(0xff, 0xff, 0xff),
        1 => Color32::from_rgb(0xff, 0xff, 0x00),
        2 => Color32::from_rgb(0xff, 0x00, 0xff),
        3 => Color32::from_rgb(0x00, 0xff, 0x00),
        4 => Color32::from_rgb(0x00, 0x00, 0xff),
        5 => Color32::from_rgb(0xff, 0x00, 0x00),
        6 => Color32::from_rgb(0x80, 0x80, 0x80),
        _ => [accent(), warn(), purple(), up(), dn()][k % 5],
    }
}

/// A script's color: "#rrggbb" or a theme name (follows light / dark).
pub(super) fn script_color(s: &str) -> Option<Color32> {
    Some(match s {
        "up" => up(), "down" => dn(), "accent" => accent(), "warn" => warn(), "purple" => purple(), "fg" => fg(), "muted" => mu(),
        _ => {
            let h = u32::from_str_radix(s.strip_prefix('#')?, 16).ok().filter(|_| s.len() == 7)?;
            Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8)
        }
    })
}
