//! 主图指标: the main-chart indicator drawn over the candles, the temporary overlays, and the dialogs
//! behind the chart's right-click menu (picking one, tuning its parameters).
use super::*;
use super::fmt::fmt_big;
use super::pane;
use super::chrome::{menu_row, menu_rows, menu_sep};

/// Which list the indicator picker is showing.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum IndPick {
    /// 选择主图指标: double-click replaces the main indicator
    Main,
    /// 临时叠加其它指标: double-click adds or removes a temporary overlay
    Overlay,
    /// 选择副图指标: double-click replaces the indicator of this sub-pane (its index)
    Pane(usize),
}

/// One row of the indicator picker: a built-in sub-pane or a script of the indicators folder.
pub(super) enum PickRow {
    Builtin(Pane),
    Script(String),
}

/// One row of the parameter window: name, allowed range and the value the chart draws with.
pub(super) struct ParamRow {
    name: String,
    min: f64,
    max: f64,
    value: f64,
}

/// 调整指标参数: the parameter values of one script, edited live.
pub(super) struct ParamsWin {
    stem: String,
    name: String,
    rows: Vec<ParamRow>,
}

impl Chart {
    /// Makes `stem` the main-chart indicator and shows it. An enabled pane copy is dropped: the same
    /// script would otherwise be drawn twice.
    pub(super) fn set_main_ind(&mut self, stem: &str) {
        self.main_ind = Some(stem.to_string());
        self.main_ind_on = true;
        self.scripts.retain(|s| s != stem);
        self.overlay_tmp.retain(|s| s != stem);
    }

    /// The `{主图}` script enabled from the Scripts menu: it draws over the candles outside the
    /// main-indicator slot, so the 主图指标 commands must treat it as the current indicator too.
    pub(super) fn overlay_script(&self) -> Option<String> {
        self.script_out.iter().zip(&self.scripts).rev().find(|(o, _)| o.overlay).map(|(_, s)| s.clone())
    }

    /// The indicator drawn over the candles: the picked main indicator, a `{主图}` script, or the
    /// last temporary overlay.
    pub(super) fn main_stem(&self) -> Option<String> {
        self.main_ind.clone().or_else(|| self.overlay_script()).or_else(|| self.overlay_tmp.last().cloned())
    }

    /// 显隐主图指标.
    pub(super) fn toggle_main_ind(&mut self) {
        if self.main_ind.is_some() { self.main_ind_on = !self.main_ind_on; }
        // a {主图} script has no hidden state: hiding it means taking it off the chart
        else if let Some(stem) = self.overlay_script() {
            self.scripts.retain(|s| *s != stem);
            let key = format!("script:{stem}");
            self.pane_order.retain(|k| *k != key);
        }
    }

    /// 临时叠加其它指标: add or remove a script over the candles.
    pub(super) fn toggle_overlay(&mut self, stem: &str) {
        if let Some(i) = self.overlay_tmp.iter().position(|s| s == stem) { self.overlay_tmp.remove(i); }
        else if self.main_ind.as_deref() != Some(stem) { self.overlay_tmp.push(stem.to_string()); }
    }

    /// 删除当前指标: every indicator over the candles goes, leaving the candles alone.
    pub(crate) fn clear_main_ind(&mut self) {
        self.main_ind = None;
        self.main_ind_on = false;
        self.overlay_tmp.clear();
        // a {主图} script enabled from the Scripts menu draws over the candles too: it goes off the
        // chart as well, its file stays
        let over: Vec<String> = self.script_out.iter().zip(&self.scripts).filter(|(o, _)| o.overlay).map(|(_, s)| s.clone()).collect();
        if !over.is_empty() {
            self.scripts.retain(|s| !over.contains(s));
            self.pane_order.retain(|k| !k.starts_with("script:") || self.scripts.iter().any(|s| k == &format!("script:{s}")));
        }
        // the built-in overlays are indicators too
        self.liqmap = false;
        self.ma = false;
        self.vwap = false;
        self.sr = false;
        self.bb = false;
        self.mark = false;
        self.breakouts = false;
        self.walls = false;
        self.fp = false;
        self.whales = false;
        self.cone = false;
    }

    /// 调整指标参数: opens the window on the main indicator's parameter table.
    pub(super) fn open_ind_params(&mut self) {
        // with no main indicator, a temporary overlay is the "current" one
        if let Some(stem) = self.main_stem() { self.open_params_for(&stem); }
    }

    /// 调整指标参数: the parameter window of one script, edited live.
    pub(super) fn open_params_for(&mut self, stem: &str) {
        let name = crate::script::list().into_iter().find(|(s, _, _)| s == stem).map(|(_, n, _)| n).unwrap_or_else(|| stem.to_string());
        let rows = crate::script::params(stem).into_iter().map(|p| {
            let value = self.ind_params.get(stem).and_then(|m| m.get(&p.name)).copied().unwrap_or(p.def);
            ParamRow { name: p.name, min: p.min, max: p.max, value }
        }).collect();
        self.ind_win = Some(ParamsWin { stem: stem.to_string(), name, rows });
    }

    /// 修改当前指标公式: the formula editor for a Tongdaxin main indicator; a JS one opens in its file.
    pub(super) fn edit_main_ind(&mut self) {
        // with no main indicator, a temporary overlay is the "current" one
        if let Some(stem) = self.main_stem() { self.edit_formula(&stem); }
    }

    /// 修改当前指标公式: the formula editor of one script; a JS one opens in its file.
    pub(super) fn edit_formula(&mut self, stem: &str) {
        let Some(dir) = crate::script::dir() else { return };
        let tdx = dir.join(format!("{stem}.tdx"));
        let name = crate::script::list().into_iter().find(|(s, _, _)| s == stem).map(|(_, n, _)| n).unwrap_or_else(|| stem.to_string());
        if tdx.exists() {
            crate::formula_edit::open(&name, stem, Some(&tdx));
        } else {
            let js = dir.join(format!("{stem}.ts"));
            if js.exists() { crate::settings::reveal(&js); }
        }
    }

    /// The main indicator and the temporary overlays, over the candles. A formula that normally draws in
    /// its own pane is fitted to the visible price range, so its line and the candles share one scale.
    pub(super) fn main_overlays(&self, cx: &Cx, legend3: &mut Vec<(String, String, Color32)>, hi_idx: usize) {
        let mut outs: Vec<&crate::script::Out> = vec![];
        if self.main_ind_on { if let Some(o) = &self.main_out { outs.push(o); } }
        outs.extend(self.overlay_out.iter().map(|o| &**o));
        for o in outs { draw(cx, o, legend3, self.bar_w, hi_idx); }
    }

    /// The dialogs of the 主图指标 / 副图指标 submenus (the picker list and the parameter window).
    pub(super) fn ind_dialogs(&mut self, ui: &mut Ui, market: Market) {
        let ctx = ui.ctx().clone();
        if let Some(mode) = self.ind_pick {
            let (cur_main, cur_ov) = (self.main_ind.clone(), self.overlay_tmp.clone());
            // 副图指标: the pane being replaced and the script it shows now
            let cur_pane = match mode { IndPick::Pane(id) => self.pane_list.get(id).copied(), _ => None };
            let cur_stem = cur_pane.and_then(|p| match p { Pane::Script(i) => self.scripts.get(i as usize).cloned(), _ => None });
            let builtin: Vec<Pane> = if matches!(mode, IndPick::Pane(_)) {
                self.panes.iter().filter(|(p, _)| !p.perp_only() || market == Market::Perp).map(|(p, _)| *p).collect()
            } else { vec![] };
            let scripts = crate::script::list();
            let mut open = true;
            let mut choose = None;
            let title = match mode { IndPick::Main => t("main.ind.pick"), IndPick::Overlay => t("main.ind.overlay"), IndPick::Pane(_) => t("pane.ind.pick") };
            egui::Window::new(title).id(egui::Id::new("ind-picker")).open(&mut open)
                .resizable(true).collapsible(false).default_width(320.0).default_height(380.0).show(&ctx, |ui| {
                ui.label(RichText::new(t("main.ind.pick_hint")).font(prop(11.5)).color(mu()));
                ui.add_space(4.0);
                egui::ScrollArea::vertical().id_salt("ind-picker-list").max_height(340.0).auto_shrink([false, true]).show(ui, |ui| {
                    if builtin.is_empty() && scripts.is_empty() { ui.label(RichText::new(t("main.ind.none")).font(prop(12.0)).color(mu())); }
                    for p in &builtin {
                        if ui.selectable_label(cur_pane == Some(*p), t(p.key())).double_clicked() { choose = Some(PickRow::Builtin(*p)); }
                    }
                    for (stem, name, err) in &scripts {
                        let on = match mode {
                            IndPick::Main => cur_main.as_deref() == Some(stem),
                            IndPick::Overlay => cur_ov.iter().any(|s| s == stem),
                            IndPick::Pane(_) => cur_stem.as_deref() == Some(stem),
                        };
                        let r = ui.selectable_label(on, name.as_str());
                        let r = match err { Some(e) => r.on_hover_text(e.as_str()), None => r.on_hover_text(stem.as_str()) };
                        if r.clicked() || r.double_clicked() { choose = Some(PickRow::Script(stem.clone())); }
                    }
                });
            });
            if let Some(row) = choose {
                match mode {
                    IndPick::Main => if let PickRow::Script(stem) = row { self.set_main_ind(&stem); self.ind_pick = None; },
                    IndPick::Overlay => if let PickRow::Script(stem) = row { self.toggle_overlay(&stem); },
                    IndPick::Pane(id) => { self.set_pane_ind(id, row); self.ind_pick = None; }
                }
            }
            if !open { self.ind_pick = None; }
        }

        if let Some(mut w) = self.ind_win.take() {
            let mut open = true;
            let mut changed = false;
            egui::Window::new(format!("{} — {}", t("main.ind.params"), w.name)).id(egui::Id::new("ind-params"))
                .open(&mut open).resizable(false).collapsible(false).default_width(300.0).show(&ctx, |ui| {
                if w.rows.is_empty() {
                    ui.label(RichText::new(t("main.ind.no_params")).font(prop(12.0)).color(mu()));
                    return;
                }
                egui::Grid::new("ind-param-rows").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    for row in &mut w.rows {
                        ui.label(RichText::new(&row.name).font(prop(12.5)).color(fg()));
                        let step = ((row.max - row.min) / 100.0).max(0.01);
                        let r = ui.add(egui::DragValue::new(&mut row.value).range(row.min..=row.max).speed(step));
                        if r.changed() { changed = true; }
                        ui.end_row();
                    }
                });
            });
            if changed {
                let m = self.ind_params.entry(w.stem.clone()).or_default();
                for r in &w.rows { m.insert(r.name.clone(), r.value); }
            }
            if open { self.ind_win = Some(w); }
        }
    }

    /// 副图指标: opens the sub-pane menu at `at` (T1_PANE screenshots; the chart itself opens it on a right-click).
    pub(crate) fn open_pane_menu(&mut self, id: usize, at: Pos2) { self.pane_menu = Some((id, at, 0)); }

    /// 选择副图指标: opens the picker for a sub-pane (T1_PANE=2 screenshots).
    pub(crate) fn open_pane_pick(&mut self, id: usize) { self.ind_pick = Some(IndPick::Pane(id)); }

    /// 副图指标: the sub-pane's right-click menu. Same shape as the chart's, but every indicator command
    /// edits the pane under the pointer.
    pub(super) fn pane_menu_ui(&mut self, ui: &mut Ui, resp: &egui::Response) {
        let Some((id, at, ts)) = self.pane_menu else { return };
        let panes = self.pane_list.clone();
        let Some(pn) = panes.get(id).copied() else { self.pane_menu = None; return };
        // 显隐副图指标: a built-in pane shows whether it is on (a script has no hidden state)
        let on = match pn { Pane::Script(_) => false, p => self.panes.iter().find(|(q, _)| *q == p).is_some_and(|(_, on)| *on) };
        let mut open = true;
        let mut act: Option<&'static str> = None;
        egui::Popup::menu(resp).id(ui.id().with("pane_menu")).at_position(at).open_bool(&mut open)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            menu_rows(ui, 220.0);
            // 指标窗口个数: main chart + sub-panes
            let cur = self.pane_list.len() + 1;
            ui.menu_button(t("pane.count"), |ui| {
                menu_rows(ui, 130.0);
                for n in 1..=10 {
                    if menu_row(ui, cur == n, &format!("{n} {}", t("pane.count.win")), None).clicked() {
                        self.pane_count_req = Some(n);
                        ui.close();
                    }
                }
            });
            menu_sep(ui);
            ui.menu_button(t("pane.ind"), |ui| {
                menu_rows(ui, 200.0);
                if menu_row(ui, false, t("pane.ind.pick"), None).clicked() { act = Some("pick"); ui.close(); }
                if menu_row(ui, on, t("pane.ind.toggle"), None).clicked() { act = Some("toggle"); ui.close(); }
                if menu_row(ui, false, t("main.ind.clear"), None).clicked() { act = Some("clear"); ui.close(); }
                menu_sep(ui);
                if menu_row(ui, false, t("main.ind.params"), None).clicked() { act = Some("params"); ui.close(); }
                if menu_row(ui, false, t("main.ind.edit"), None).clicked() { act = Some("edit"); ui.close(); }
            });
            menu_sep(ui);
            if ui.button(t("replay.from_here")).clicked() { self.replay = Some(Replay::new(Some(ts), ui.input(|i| i.time))); ui.close(); }
            if ui.button(t("chart.reset")).clicked() { self.reset_req = true; ui.close(); }
        });
        if !open { self.pane_menu = None; }
        match act {
            Some("pick") => self.ind_pick = Some(IndPick::Pane(id)),
            Some("toggle") => self.toggle_pane(pn),
            Some("clear") => self.remove_pane(pn),
            Some("params") => if let Some(stem) = self.pane_stem(&panes, id) { self.open_params_for(&stem); },
            Some("edit") => if let Some(stem) = self.pane_stem(&panes, id) { self.edit_formula(&stem); },
            _ => {}
        }
    }

    /// The script a sub-pane shows, if it is a custom indicator.
    fn pane_stem(&self, panes: &[Pane], id: usize) -> Option<String> {
        match panes.get(id)? { Pane::Script(i) => self.scripts.get(*i as usize).cloned(), _ => None }
    }

    /// 显隐副图指标: a built-in pane toggles; a custom indicator is removed (it has no hidden state).
    pub(super) fn toggle_pane(&mut self, pn: Pane) {
        match pn {
            Pane::Script(_) => self.remove_pane(pn),
            p => if let Some((_, on)) = self.panes.iter_mut().find(|(q, _)| *q == p) { *on = !*on; },
        }
    }

    /// 指标窗口个数: makes the chart show `n` windows in total (the main chart plus `n - 1` sub-panes).
    /// Built-in sub-panes are turned off first from the bottom; custom-indicator panes are removed when
    /// the count has to shrink below them, so selecting 1 window leaves only the main chart.
    pub(super) fn apply_pane_count(&mut self, n: usize, market: Market) {
        let want_subs = n.saturating_sub(1);
        // custom indicators: drop the excess from the end when shrinking
        if self.scripts.len() > want_subs {
            self.scripts.truncate(want_subs);
            // keep pane_order in sync (best effort)
            self.pane_order.retain(|k| !k.starts_with("script:") || self.scripts.iter().any(|s| k == &format!("script:{s}")));
        }
        // custom indicators currently shown as panes take their share of the count (count them from the
        // layout, not from the (possibly stale) script list)
        let scripts = self.pane_list.iter().filter(|p| matches!(p, Pane::Script(_))).count();
        let want = want_subs.saturating_sub(scripts);
        let usable = |p: &Pane| !p.perp_only() || market == Market::Perp;
        let mut on = self.panes.iter().filter(|(p, on)| *on && usable(p)).count();
        if on > want {
            for (p, flag) in self.panes.iter_mut().rev() {
                if on == want { break; }
                if *flag && usable(p) { *flag = false; on -= 1; }
            }
        } else {
            for (p, flag) in self.panes.iter_mut() {
                if on == want { break; }
                if !*flag && usable(p) { *flag = true; on += 1; }
            }
        }
    }

    /// 删除当前指标: hides the sub-pane's indicator; the formula file stays.
    pub(super) fn remove_pane(&mut self, pn: Pane) {        match pn {
            Pane::Script(i) => {
                if let Some(stem) = self.scripts.get(i as usize).cloned() { self.scripts.retain(|s| *s != stem); }
            }
            p => if let Some((_, on)) = self.panes.iter_mut().find(|(q, _)| *q == p) { *on = false; },
        }
    }

    /// 选择副图指标: the pane under the pointer shows another indicator, in that pane's place.
    pub(super) fn set_pane_ind(&mut self, id: usize, row: PickRow) {
        let Some(cur) = self.pane_list.get(id).copied() else { return };
        self.remember_pane(cur, &row);
        self.remove_pane(cur);
        match row {
            PickRow::Script(stem) => self.show_script(&stem),
            PickRow::Builtin(p) => if let Some((_, on)) = self.panes.iter_mut().find(|(q, _)| *q == p) { *on = true; },
        }
    }

    /// The layout key of a pane: a built-in pane's i18n key, or `script:<stem>`.
    pub(super) fn pane_key(&self, p: Pane) -> String {
        match p {
            Pane::Script(i) => self.scripts.get(i as usize).map(|s| format!("script:{s}")).unwrap_or_default(),
            _ => p.key().to_string(),
        }
    }

    /// 选择副图指标: the new indicator takes the replaced pane's place in the layout.
    fn remember_pane(&mut self, cur: Pane, row: &PickRow) {
        if self.pane_order.is_empty() {
            let init: Vec<String> = self.pane_list.iter().map(|p| self.pane_key(*p)).collect();
            self.pane_order = init;
        }
        let from = self.pane_key(cur);
        let to = match row {
            PickRow::Builtin(p) => p.key().to_string(),
            PickRow::Script(s) => format!("script:{s}"),
        };
        match self.pane_order.iter().position(|k| *k == from) {
            Some(i) => self.pane_order[i] = to,
            None => self.pane_order.push(to),
        }
    }

    /// Lays the panes out in the remembered order; anything not in it follows in the default order.
    pub(super) fn order_panes(&self, panes: &mut Vec<Pane>) {
        if self.pane_order.is_empty() { return; }
        let mut ordered = Vec::with_capacity(panes.len());
        for k in &self.pane_order {
            if let Some(i) = panes.iter().position(|p| self.pane_key(*p) == *k) { ordered.push(panes.remove(i)); }
        }
        ordered.append(panes);
        *panes = ordered;
    }
}

/// The visible value range of every plot of one formula, so all its lines share one scale.
fn value_range(o: &crate::script::Out, i0: usize, i1: usize) -> Option<(f64, f64)> {
    let (mut mn, mut mx) = (f64::INFINITY, f64::NEG_INFINITY);
    for pl in &o.plots {
        for v in pl.vals.get(i0..=i1).unwrap_or_default().iter().filter(|v| v.is_finite()) {
            mn = mn.min(*v);
            mx = mx.max(*v);
        }
    }
    (mn.is_finite() && mx.is_finite()).then_some((mn, mx))
}

/// One script over the candles: every plot, its value at the hovered bar in the legend, and (an
/// overlay formula's) drawings.
fn draw(cx: &Cx, o: &crate::script::Out, legend3: &mut Vec<(String, String, Color32)>, bar_w: f32, hi_idx: usize) {
    if o.err.is_some() { return; }
    let Cx { i0, i1, main_plot, fr, ps, painter, lo, hi, .. } = *cx;
    let (plo, phi) = (lo.min(hi), lo.max(hi));
    let y = |v: f64| ps.y(v);
    // a sub-pane formula has its own units: fit the whole formula to the visible price range, one
    // scale for every plot, so constant guide lines (0/20/50/80/100) stay apart
    let fit = if o.overlay { None } else { value_range(o, i0, i1) };
    for (k, pl) in o.plots.iter().enumerate() {
        let col = pl.color.as_deref().and_then(pane::script_color).unwrap_or_else(|| [accent(), warn(), purple(), up(), dn()][k % 5]);
        let py = |v: f64| match fit {
            Some((mn, mx)) if mx > mn => y(plo + (v - mn) / (mx - mn) * (phi - plo)),
            Some(_) => y((plo + phi) / 2.0),
            None => y(v),
        };
        let clip = painter.with_clip_rect(main_plot);
        let mut pts: Vec<Pos2> = vec![];
        let flush = |pts: &mut Vec<Pos2>| {
            if pts.len() > 1 { clip.add(egui::Shape::line(std::mem::take(pts), Stroke::new(1.2, col))); } else { pts.clear(); }
        };
        for i in i0..=i1 {
            match pl.vals.get(i).copied().filter(|v| v.is_finite()) {
                Some(v) => pts.push(pos2(fr.x(i as f32), py(v))),
                None => flush(&mut pts),
            }
        }
        flush(&mut pts);
        // the legend follows the crosshair; off a bar it shows the newest value
        let shown = pl.vals.get(hi_idx).copied().filter(|v| v.is_finite())
            .or_else(|| pl.vals.get(i0..=i1).unwrap_or_default().iter().rev().copied().find(|v| v.is_finite()));
        if let Some(v) = shown {
            legend3.push((if pl.title.is_empty() { o.name.clone() } else { pl.title.clone() }, fmt_big(v), col));
        }
    }
    // drawings belong to the price axis; a fitted sub-pane formula has no price coordinates
    if o.overlay { pane::draw_shapes(painter, o, i0, i1, fr, &y, main_plot, bar_w); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_lines_share_one_scale_and_stay_apart() {
        let plot = |v: f64| crate::script::Plot { title: String::new(), color: None, hist: false, vals: vec![v; 3] };
        // 价格百分位: five constant lines plus the percentile itself
        let o = crate::script::Out {
            name: "pct".into(), plots: vec![plot(100.0), plot(80.0), plot(50.0), plot(20.0), plot(0.0), plot(37.5)],
            shapes: vec![], overlay: false, err: None,
        };
        // one scale over the whole formula, not per plot: the constants keep their order
        assert_eq!(value_range(&o, 0, 2), Some((0.0, 100.0)));
        // a plot without visible values does not drag the scale
        let empty = crate::script::Plot { title: String::new(), color: None, hist: false, vals: vec![f64::NAN; 3] };
        let o = crate::script::Out { plots: vec![plot(10.0), empty], ..o };
        assert_eq!(value_range(&o, 0, 2), Some((10.0, 10.0)));
    }

    #[test]
    fn deleting_the_indicator_leaves_the_candles_alone() {
        let mut c = Chart::default();
        c.main_ind = Some("x".into());
        c.main_ind_on = true;
        c.overlay_tmp.push("y".into());
        // a {主图} script from the Scripts menu goes too; one drawing in a sub-pane stays
        let out = |overlay: bool| std::sync::Arc::new(crate::script::Out {
            name: String::new(), plots: vec![], shapes: vec![], overlay, err: None,
        });
        c.scripts = vec!["over".into(), "pane".into()];
        c.script_out = vec![out(true), out(false)];
        c.clear_main_ind();
        assert!(c.main_ind.is_none() && !c.main_ind_on && c.overlay_tmp.is_empty());
        assert_eq!(c.scripts, vec!["pane".to_string()]);
        assert!(!c.ma && !c.vwap && !c.sr && !c.bb && !c.mark);
    }

    #[test]
    fn the_sub_pane_menu_edits_that_pane_only() {
        let mut c = Chart::default();
        c.panes = vec![(Pane::Vol, true), (Pane::Macd, true)];
        c.scripts = vec!["a".into(), "b".into()];
        // 删除当前指标: the built-in pane goes off, the scripts are untouched
        c.remove_pane(Pane::Macd);
        assert!(c.panes.iter().any(|(p, on)| *p == Pane::Macd && !*on));
        assert_eq!(c.scripts, vec!["a".to_string(), "b".to_string()]);
        // 显隐副图指标 toggles it back on
        c.toggle_pane(Pane::Macd);
        assert!(c.panes.iter().any(|(p, on)| *p == Pane::Macd && *on));
        // 删除当前指标 on a script drops it from the enabled list, the file stays on disk
        c.remove_pane(Pane::Script(1));
        assert_eq!(c.scripts, vec!["a".to_string()]);
        // 选择副图指标 replaces the pane's indicator
        c.pane_list = vec![Pane::Vol];
        c.set_pane_ind(0, PickRow::Script("c".into()));
        assert!(c.panes.iter().any(|(p, on)| *p == Pane::Vol && !*on));
        assert_eq!(c.scripts, vec!["a".to_string(), "c".to_string()]);
    }

    #[test]
    fn the_window_count_opens_that_many_panes() {
        let mut c = Chart::default();
        c.panes = vec![(Pane::Vol, true), (Pane::Cvd, true), (Pane::Rsi, false)];
        c.apply_pane_count(1, Market::Spot);
        assert!(c.panes.iter().all(|(_, on)| !*on), "one window leaves the candles alone");
        // n windows = the candles + n - 1 sub-panes
        c.apply_pane_count(3, Market::Spot);
        assert_eq!(c.panes.iter().filter(|(_, on)| *on).count(), 2);
        c.apply_pane_count(2, Market::Spot);
        assert_eq!(c.panes.iter().filter(|(_, on)| *on).count(), 1);
        // a custom indicator pane takes its share of the count
        c.pane_list = vec![Pane::Script(0)];
        c.apply_pane_count(2, Market::Spot);
        assert!(c.panes.iter().all(|(_, on)| !*on));
    }

    #[test]
    fn changing_the_window_count_keeps_the_panes_already_shown() {
        let mut c = Chart::default();
        // 主图 + RSI + MACD: the user's two picks stay when a window is added
        c.panes = vec![(Pane::Vol, false), (Pane::Rsi, true), (Pane::Macd, true)];
        c.apply_pane_count(4, Market::Spot);
        assert!(c.panes.iter().any(|(p, on)| *p == Pane::Rsi && *on));
        assert!(c.panes.iter().any(|(p, on)| *p == Pane::Macd && *on));
        assert_eq!(c.panes.iter().filter(|(_, on)| *on).count(), 3);
        // shrinking drops the bottom panes first, not every pane
        c.apply_pane_count(2, Market::Spot);
        assert_eq!(c.panes.iter().filter(|(_, on)| *on).count(), 1);
        assert!(c.panes.iter().any(|(p, on)| *p == Pane::Vol && *on));
    }

    #[test]
    fn changing_a_panes_indicator_keeps_its_place() {
        let mut c = Chart::default();
        c.panes = vec![(Pane::Vol, true), (Pane::Rsi, true), (Pane::Macd, true), (Pane::Delta, false)];
        c.pane_list = vec![Pane::Vol, Pane::Rsi, Pane::Macd];
        // the middle pane switches from RSI to Delta: it stays second, the others do not move
        c.set_pane_ind(1, PickRow::Builtin(Pane::Delta));
        let mut shown: Vec<Pane> = c.panes.iter().filter(|(_, on)| *on).map(|(p, _)| *p).collect();
        c.order_panes(&mut shown);
        assert!(shown == vec![Pane::Vol, Pane::Delta, Pane::Macd]);
        // a script swapped for another keeps the pane's slot too
        c.scripts = vec!["a".into(), "b".into()];
        c.pane_list = vec![Pane::Script(0), Pane::Script(1)];
        c.pane_order.clear();
        c.set_pane_ind(0, PickRow::Script("c".into()));
        let mut shown = vec![Pane::Script(0), Pane::Script(1)];
        c.order_panes(&mut shown);
        assert!(shown == vec![Pane::Script(1), Pane::Script(0)]);
    }

    #[test]
    fn the_pane_order_survives_a_restart() {
        let mut c = Chart::default();
        c.pane_order = vec!["chart.macd".into(), "chart.vol".into()];
        let json = serde_json::to_string(&c).unwrap();
        let back: Chart = serde_json::from_str(&json).unwrap();
        assert_eq!(back.pane_order, c.pane_order);
        // a layout saved before the field existed still loads
        let old = r#"{"tf":1}"#;
        assert!(serde_json::from_str::<Chart>(old).unwrap().pane_order.is_empty());
    }
}
