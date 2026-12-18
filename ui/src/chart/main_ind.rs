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

/// One row of the indicator picker: a built-in sub-pane, a built-in main-chart overlay, or a script of
/// the indicators folder.
pub(super) enum PickRow {
    Builtin(Pane),
    Overlay(&'static crate::builtin::Main),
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
    /// The name the main slot draws, shown like a sub-pane's title; a `{主图}` script fills it too.
    pub(super) fn main_name(&self) -> Option<&str> {
        if let Some(o) = &self.main_out { return Some(&o.name); }
        self.script_out.iter().zip(&self.scripts).rev().find(|(o, _)| o.overlay).map(|(o, _)| o.name.as_str())
    }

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

    /// The indicator parameters saved on the machine this build was made from
    /// (`assets/ind_params.json`): a fresh install runs the bundled windows with the same numbers
    /// instead of every parameter at its default. A value the user already has wins, so an edit (or
    /// a reset) is never undone by an upgrade.
    pub(crate) fn install_params(&mut self) {
        type Pack = std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>;
        static PACK: std::sync::OnceLock<Pack> = std::sync::OnceLock::new();
        let pack = PACK.get_or_init(|| serde_json::from_str(include_str!("../../../assets/ind_params.json")).unwrap_or_default());
        for (stem, ps) in pack {
            let e = self.ind_params.entry(stem.clone()).or_default();
            for (k, v) in ps { e.entry(k.clone()).or_insert(*v); }
        }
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
            let js = ["ts", "js"].iter().map(|e| dir.join(format!("{stem}.{e}"))).find(|p| p.exists());
            if let Some(js) = js { crate::tv_edit::open_file(&js); }
        }
    }

    /// The main indicator and the temporary overlays, over the candles. A formula that normally draws in
    /// its own pane is fitted to the visible price range, so its line and the candles share one scale.
    pub(super) fn main_overlays(&mut self, cx: &Cx, legend3: &mut Vec<(String, String, Color32)>, hi_idx: usize) {
        let mut outs: Vec<&crate::script::Out> = vec![];
        if self.main_ind_on { if let Some(o) = &self.main_out { outs.push(o); } }
        outs.extend(self.overlay_out.iter().map(|o| &**o));
        for o in outs { draw(cx, o, legend3, self.bar_w, hi_idx, &mut self.line_hits); }
    }

    /// The dialogs of the 主图指标 / 副图指标 submenus (the picker list and the parameter window).
    pub(super) fn ind_dialogs(&mut self, ui: &mut Ui, market: Market) {
        let ctx = ui.ctx().clone();
        if let Some(mode) = self.ind_pick {
            let (cur_main, cur_ov) = (self.main_ind.clone(), self.overlay_tmp.clone());
            // 副图指标: the pane being replaced and the script it shows now
            let cur_pane = match mode { IndPick::Pane(id) => self.pane_list.get(id).copied(), _ => None };
            let cur_stem = cur_pane.and_then(|p| match p { Pane::Script(i) => self.scripts.get(i as usize).cloned(), _ => None });
            let builtin_panes: Vec<Pane> = if matches!(mode, IndPick::Pane(_)) {
                self.panes.iter().filter(|(p, _)| !p.perp_only() || market == Market::Perp).map(|(p, _)| *p).collect()
            } else { vec![] };
            // 主图指标: the built-in overlays (MA, BOLL, ...) come before the scripts, which replace the slot
            let overlays: Vec<&'static crate::builtin::Main> = match mode {
                IndPick::Pane(_) => vec![],
                _ => crate::builtin::MAIN.iter().filter(|b| !b.perp_only || market == Market::Perp).collect(),
            };
            let scripts = crate::script::list();
            let mut open = true;
            let mut choose = None;
            let title = match mode { IndPick::Main => t("main.ind.pick"), IndPick::Overlay => t("main.ind.overlay"), IndPick::Pane(_) => t("pane.ind.pick") };
            egui::Window::new(title).id(egui::Id::new("ind-picker")).open(&mut open)
                .resizable(true).collapsible(false).default_width(320.0).default_height(460.0).show(&ctx, |ui| {
                ui.label(RichText::new(t("main.ind.pick_hint")).font(prop(11.5)).color(mu()));
                ui.add_space(4.0);
                ui.add(egui::TextEdit::singleline(&mut self.ind_search)
                    .hint_text(t("main.ind.search")).desired_width(f32::INFINITY));
                ui.add_space(4.0);
                // 查找指标: the typed text keeps only the rows whose name (or file) contains it
                let q = self.ind_search.trim().to_lowercase();
                let hit = |s: &str| ind_hit(&q, s);
                let mut shown = 0usize;
                // the list takes the window's own height (a fixed cap overflowed a short window: the
                // scroll bar landed outside it, so the rows past the fold could not be reached)
                let list_h = ui.available_height().max(120.0);
                egui::ScrollArea::vertical().id_salt("ind-picker-list").max_height(list_h)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .auto_shrink([false, true]).show(ui, |ui| {
                    for p in &builtin_panes {
                        let name = t(p.key());
                        if !hit(name) { continue; }
                        shown += 1;
                        if ui.selectable_label(cur_pane == Some(*p), name).double_clicked() { choose = Some(PickRow::Builtin(*p)); }
                    }
                    if overlays.iter().any(|b| hit(&b.name)) {
                        ui.add_space(2.0);
                        ui.label(RichText::new(l("Built-in")).font(prop(11.0)).color(mu()));
                    }
                    for b in &overlays {
                        if !hit(&b.name) { continue; }
                        shown += 1;
                        let on = self.overlay_on(b.switch);
                        if ui.selectable_label(on, format!("{} — {}", b.name, l("Built-in"))).clicked() { choose = Some(PickRow::Overlay(b)); }
                    }
                    for (stem, name, err) in &scripts {
                        if !hit(name) && !hit(stem) { continue; }
                        shown += 1;
                        let on = match mode {
                            IndPick::Main => cur_main.as_deref() == Some(stem),
                            IndPick::Overlay => cur_ov.iter().any(|s| s == stem),
                            IndPick::Pane(_) => cur_stem.as_deref() == Some(stem),
                        };
                        let r = ui.selectable_label(on, name.as_str());
                        let r = match err { Some(e) => r.on_hover_text(e.as_str()), None => r.on_hover_text(stem.as_str()) };
                        if r.clicked() || r.double_clicked() { choose = Some(PickRow::Script(stem.clone())); }
                    }
                    if shown == 0 { ui.label(RichText::new(t("main.ind.none")).font(prop(12.0)).color(mu())); }
                });
            });
            if let Some(row) = choose {
                match mode {
                    // a built-in overlay toggles in place; a script takes the main slot
                    IndPick::Main | IndPick::Overlay => match row {
                        PickRow::Overlay(b) => { let on = self.overlay_on(b.switch); self.set_overlay(b.switch, !on); }
                        PickRow::Script(stem) => {
                            if matches!(mode, IndPick::Main) { self.set_main_ind(&stem); self.ind_pick = None; }
                            else { self.toggle_overlay(&stem); }
                        }
                        PickRow::Builtin(_) => {}
                    },
                    IndPick::Pane(id) => { self.set_pane_ind(id, row); self.ind_pick = None; }
                }
                if self.ind_pick.is_none() { self.ind_search.clear(); }
            }
            if !open { self.ind_pick = None; self.ind_search.clear(); }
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

    /// 主图指标: opens the picker for the main chart, or its temporary overlays (T1_IND screenshots).
    pub(crate) fn open_main_pick(&mut self, overlay: bool) { self.ind_pick = Some(if overlay { IndPick::Overlay } else { IndPick::Main }); }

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
        let mut note_pick: Option<usize> = None;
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
            // 便签: the ten scratch notes of this symbol
            ui.menu_button(t("note.title"), |ui| {
                menu_rows(ui, 220.0);
                let notes = self.notes.get(&self.base_unit).cloned().unwrap_or_default();
                if let Some(n) = Self::note_rows(ui, &notes, self.note_edit) { note_pick = Some(n); }
            });
            menu_sep(ui);
            if ui.button(t("replay.from_here")).clicked() { self.replay = Some(Replay::new(Some(ts), ui.input(|i| i.time))); ui.close(); }
            if ui.button(t("chart.reset")).clicked() { self.reset_req = true; ui.close(); }
        });
        if !open { self.pane_menu = None; }
        if let Some(n) = note_pick { self.note_edit = Some(n); }
        match act {
            Some("pick") => self.ind_pick = Some(IndPick::Pane(id)),
            Some("toggle") => self.toggle_pane(pn),
            Some("clear") => self.remove_pane(pn),
            Some("params") => if let Some(stem) = self.pane_stem(&panes, id) { self.open_params_for(&stem); },
            Some("edit") => {
                let stem = self.pane_stem(&panes, id);
                let _ = self.edit_pane_formula(pn, stem, crate::script::dir().as_deref());
            }
            _ => {}
        }
    }

    /// 修改当前指标公式: a script opens its file; a built-in sub-pane opens its editable copy (written
    /// once, as the indicator manager's Modify does) and shows the copy in the pane's place.
    fn edit_pane_formula(&mut self, pn: Pane, stem: Option<String>, dir: Option<&std::path::Path>) -> Result<(), String> {
        if let Some(stem) = stem { self.edit_formula(&stem); return Ok(()); }
        let sub = crate::builtin::SUB.iter().find(|b| b.pane_key == pn.key())
            .ok_or_else(|| l("Built-in indicator").to_string())?;
        let src = sub.source.ok_or_else(|| crate::builtin::no_formula().to_string())?;
        let dir = dir.ok_or_else(|| l("No indicators folder").to_string())?;
        crate::formula::edit_builtin_copy(sub.name, src, dir)?;
        self.show_copy(&sub.stem());
        Ok(())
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
            // the sub-pane picker offers no main-chart overlay
            PickRow::Overlay(_) => {}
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
            // the sub-pane picker offers no main-chart overlay
            PickRow::Overlay(_) => from.clone(),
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

/// 查找指标: whether a picker row named `s` passes the filter; `q` is already trimmed and lowercased.
fn ind_hit(q: &str, s: &str) -> bool { q.is_empty() || s.to_lowercase().contains(q) }

/// The finite min and max of one line.
fn bounds(vals: &[f64]) -> Option<(f64, f64)> {
    let (mut mn, mut mx) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in vals.iter().filter(|v| v.is_finite()) { mn = mn.min(*v); mx = mx.max(*v); }
    (mn.is_finite() && mx.is_finite()).then_some((mn, mx))
}

/// How far one line travels.
fn span(vals: &[f64]) -> f64 { bounds(vals).map_or(0.0, |(l, h)| h - l) }

/// Where a formula's own units sit on the price axis: `close = a*value + b`, fitted over the loaded
/// history. A price percentile is exactly a straight function of the close, so every point lands on
/// its bar's close and the 0/100 guide lines mark the cheapest and dearest close of the window the
/// formula uses. `None` for a formula already in prices (MA, BOLL) or one unrelated to them (MACD):
/// those keep their own values on the price axis, as Tongdaxin does.
fn close_fit(o: &crate::script::Out, bars: &[Bar]) -> Option<(f64, f64)> {
    // the line that moves: a percentile formula's 0/100 guide lines are constant
    let pl = o.plots.iter().filter(|p| !p.nodraw).max_by(|a, b| span(&a.vals).total_cmp(&span(&b.vals)))?;
    let n = pl.vals.len().min(bars.len());
    let (mut m, mut sx, mut sy, mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut pmin, mut pmax) = (f64::INFINITY, f64::NEG_INFINITY);
    for i in 0..n {
        let (v, c) = (pl.vals[i], bars[i].c);
        if v.is_finite() && c.is_finite() {
            m += 1.0; sx += v; sy += c; sxx += v * v; sxy += v * c; syy += c * c;
            pmin = pmin.min(c); pmax = pmax.max(c);
        }
    }
    if m < 3.0 { return None; }
    let (mx, my) = (sx / m, sy / m);
    let (vx, vy, cv) = (sxx / m - mx * mx, syy / m - my * my, sxy / m - mx * my);
    // the line must be a straight function of the close, not merely correlated with it
    if !(vx > 0.0 && vy > 0.0 && cv * cv > 0.99 * vx * vy) { return None; }
    // most of its values already live where the closes do: it speaks prices, leave it alone
    let (vmin, vmax) = bounds(&pl.vals)?;
    if (vmax.min(pmax) - vmin.max(pmin)) / (vmax - vmin) > 0.5 { return None; }
    let a = cv / vx;
    Some((a, my - a * mx))
}

/// One script over the candles: every plot, its value at the hovered bar in the legend, and (an
/// overlay formula's) drawings.
fn draw(cx: &Cx, o: &crate::script::Out, legend3: &mut Vec<(String, String, Color32)>, bar_w: f32, hi_idx: usize, hits: &mut Vec<LineHit>) {
    if o.err.is_some() { return; }
    let Cx { i0, i1, bars, main_plot, fr, ps, painter, .. } = *cx;
    let y = |v: f64| ps.y(v);
    // a formula in its own units (a 0-100 price percentile) is laid on the closes it was computed
    // from; one already in prices (MA, BOLL) draws as it is
    let fit = close_fit(o, bars);
    // Tongdaxin paints in statement order, so each drawing goes in where the formula wrote it: a
    // STICKLINE written above a line stays behind that line
    let mut next = 0;
    let mut flush = |upto: usize| {
        if !o.overlay { return; }
        while next < o.shapes.len() && o.shapes[next].order < upto { pane::draw_shape(painter, o, next, i0, i1, fr, &y, main_plot, bar_w); next += 1; }
    };
    // a plot with a `tag` is named at its right end (POC 成交密集峰 56.01): the cheapest way to read a
    // level line without chasing the legend
    let mut tags: Vec<(String, f32, Color32)> = vec![];
    for (k, pl) in o.plots.iter().enumerate() {
        flush(pl.order);
        let col = pl.color.as_deref().and_then(pane::script_color).unwrap_or_else(|| pane::default_line_color(k));
        let py = |v: f64| y(match fit { Some((a, b)) => a * v + b, None => v });
        let clip = painter.with_clip_rect(main_plot);
        // NODRAW: no line, but its legend entry below still shows
        if !pl.nodraw {
            let mut pts: Vec<Pos2> = vec![];
            let mut vals: Vec<f64> = vec![];
            let mut segs: Vec<Vec<(Pos2, f64)>> = vec![];
            let flush = |pts: &mut Vec<Pos2>, vals: &mut Vec<f64>, segs: &mut Vec<Vec<(Pos2, f64)>>| {
                if pts.is_empty() { vals.clear(); return; }
                if pts.len() > 1 { segs.push(pts.iter().copied().zip(vals.iter().copied()).collect()); }
                pane::script_line(&clip, pts, col, pl.style, pl.width);
                pts.clear();
                vals.clear();
            };
            for i in i0..=i1 {
                match pl.vals.get(i).copied().filter(|v| v.is_finite()) {
                    Some(v) => { pts.push(pos2(fr.x(i as f32), py(v))); vals.push(v); }
                    None => flush(&mut pts, &mut vals, &mut segs),
                }
            }
            flush(&mut pts, &mut vals, &mut segs);
            if !segs.is_empty() {
                hits.push(LineHit { key: (o.name.clone(), k), name: o.name.clone(), var: pl.title.clone(), col, segs });
            }
        }
        // the legend follows the crosshair; off a bar it shows the newest value
        let shown = pl.vals.get(hi_idx).copied().filter(|v| v.is_finite())
            .or_else(|| pl.vals.get(i0..=i1).unwrap_or_default().iter().rev().copied().find(|v| v.is_finite()));
        if let Some(v) = shown {
            // no plot name: only the value, as a sub-pane's legend; the indicator's own name is the grey title
            legend3.push((pl.title.clone(), fmt_big(v), col));
        }
        if let Some(t) = &pl.tag {
            if o.overlay {
                if let Some(v) = pl.vals.get(i0..=i1).unwrap_or_default().iter().rev().copied().find(|v| v.is_finite()) {
                    tags.push((format!("{t} {}", fmt_big(v)), py(v), col));
                }
            }
        }
    }
    // drawings belong to the price axis; a fitted sub-pane formula has no price coordinates
    flush(usize::MAX);
    tags_at(painter, main_plot, tags);
}

/// The right-end names of tagged plots, nudged apart where two levels sit too close to read.
fn tags_at(painter: &egui::Painter, plot: Rect, mut tags: Vec<(String, f32, Color32)>) {
    tags.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut ys: Vec<f32> = tags.iter().map(|t| t.1).collect();
    spread(&mut ys, plot.top() + 8.0, plot.bottom() - 8.0);
    for ((s, _, col), yy) in tags.into_iter().zip(ys) {
        let g = painter.layout_no_wrap(s, prop(11.0), col);
        let r = Rect::from_min_size(pos2(plot.right() - g.size().x - 8.0, yy - g.size().y * 0.5), g.size() + vec2(8.0, 2.0));
        painter.rect_filled(r, 2.0, bg().gamma_multiply(0.78));
        painter.galley(r.min + vec2(3.0, 1.0), g, col);
    }
}

/// Pushes label rows apart to at least 15 px, in place, keeping their order and the block on screen.
fn spread(ys: &mut [f32], top: f32, bottom: f32) {
    const GAP: f32 = 15.0;
    let mut last = f32::NEG_INFINITY;
    for y in ys.iter_mut() {
        *y = y.max(last + GAP).max(top);
        last = *y;
    }
    // the block past the bottom slides back up as a whole; only a block taller than the plot overlaps
    let over = (last - bottom).max(0.0);
    for y in ys.iter_mut() { *y = (*y - over).max(top); }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Right-end labels never overlap and never leave the plot.
    #[test]
    fn level_tags_stack_without_overlap() {
        let mut ys = vec![302.0, 100.0, 305.0, 300.0];
        ys.sort_by(f32::total_cmp);
        spread(&mut ys, 20.0, 600.0);
        assert!(ys.windows(2).all(|w| w[1] - w[0] >= 15.0), "{ys:?}");
        assert!(ys.iter().all(|y| *y >= 20.0 && *y <= 600.0), "{ys:?}");
        // a block running off the bottom slides back up inside the plot
        let mut low = vec![590.0, 592.0, 595.0];
        spread(&mut low, 20.0, 600.0);
        assert!(low.iter().all(|y| *y >= 20.0 && *y <= 600.0), "{low:?}");
    }

    #[test]
    fn bundled_params_fill_only_what_is_missing() {
        let mut c = Chart::default();
        c.ind_params.entry("MA".into()).or_default().insert("N1".into(), 99.0);
        c.install_params();
        let ma = &c.ind_params["MA"];
        assert_eq!(ma["N1"], 99.0, "a number the user set stays");
        assert_eq!(ma["N2"], 10.0, "the rest comes from the bundled pack");
        // every stem in the pack landed, each with its parameters
        assert!(c.ind_params.keys().filter(|k| *k == "三色K线黄金分").count() == 1);
        assert_eq!(c.ind_params["滚动四季阈值"]["TH"], -70.0);
    }

    #[test]
    fn a_percentile_formula_lands_on_the_close_prices() {
        // closes 100..=200; the formula plots the percentile of each close plus the 0/100 guide lines
        let bars: Vec<Bar> = (0..=100).map(|i| Bar { c: 100.0 + i as f64, ..Default::default() }).collect();
        let plot = |v: f64| crate::script::Plot { title: String::new(), color: None, hist: false, nodraw: false, style: Default::default(), width: 1.0, tag: None, vals: vec![v; 101], order: 0 };
        let pct = |c: f64| (c - 100.0) / 100.0 * 100.0;
        let o = crate::script::Out {
            name: "pct".into(),
            plots: vec![plot(0.0), plot(100.0), crate::script::Plot { vals: bars.iter().map(|b| pct(b.c)).collect(), ..plot(0.0) }],
            shapes: vec![], overlay: true, err: None,
        };
        let (a, b) = close_fit(&o, &bars).unwrap();
        // its point at each bar, newest included, lands on that bar's close
        for (i, bar) in bars.iter().enumerate() {
            let price = a * o.plots[2].vals[i] + b;
            assert!((price - bar.c).abs() < 1e-9, "bar {i}: {price} vs {}", bar.c);
        }
    }

    #[test]
    fn a_moving_average_is_not_stretched_onto_the_closes() {
        // MA/BOLL already speak prices: their values live inside the closes' own range
        let bars: Vec<Bar> = (0..=100usize).map(|i| Bar { c: 100.0 + i as f64, ..Default::default() }).collect();
        let ma: Vec<f64> = (0..=100usize).map(|i| {
            let w = &bars[i.saturating_sub(4)..=i];
            w.iter().map(|b| b.c).sum::<f64>() / w.len() as f64
        }).collect();
        let plot = crate::script::Plot { title: "MA5".into(), color: None, hist: false, nodraw: false, style: Default::default(), width: 1.0, tag: None, vals: ma, order: 0 };
        let o = crate::script::Out { name: "MA".into(), plots: vec![plot], shapes: vec![], overlay: true, err: None };
        assert_eq!(close_fit(&o, &bars), None);
    }

    #[test]
    fn the_picker_filter_matches_any_part_of_a_name() {
        assert!(ind_hit("", "任意指标"));
        assert!(ind_hit("概率", "技术指标概率占比"));
        assert!(ind_hit("macd", "MACD超级长跑"));
        assert!(!ind_hit("boll", "MACD超级长跑"));
    }

    #[test]
    fn the_main_name_comes_from_the_slot_or_a_main_script() {
        let mut c = Chart::default();
        let out = |name: &str, overlay: bool| std::sync::Arc::new(crate::script::Out {
            name: name.into(), plots: vec![], shapes: vec![], overlay, err: None,
        });
        c.main_out = Some(out("主图公式", false));
        assert_eq!(c.main_name(), Some("主图公式"));
        // a hidden slot leaves a {主图} script to name the main chart
        c.main_out = None;
        c.scripts = vec!["pane".into(), "over".into()];
        c.script_out = vec![out("副图公式", false), out("叠加公式", true)];
        assert_eq!(c.main_name(), Some("叠加公式"));
        c.scripts.clear();
        c.script_out.clear();
        assert_eq!(c.main_name(), None);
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
    fn a_builtin_key_toggles_its_overlay_and_a_stem_shows_a_formula() {
        let mut c = Chart::default();
        c.ma = false;
        // the indicator lists' key for the built-in 均线
        c.show_indicator("sys:MA");
        assert!(c.ma);
        // a formula of the same name is a script, not the built-in
        c.show_indicator("MA");
        assert!(c.main_ind.as_deref() == Some("MA") || c.scripts.iter().any(|s| s == "MA"));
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
    fn every_builtin_sub_names_a_pane() {
        let c = Chart::default();
        for b in crate::builtin::SUB {
            assert!(c.panes.iter().any(|(p, _)| p.key() == b.pane_key), "{} has no pane {}", b.name, b.pane_key);
        }
    }

    #[test]
    fn the_pane_menu_edit_of_a_builtin_sub_opens_its_editable_copy_in_place() {
        let d = std::env::temp_dir().join(format!("depth-pane-edit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let sub = crate::builtin::SUB.iter().find(|b| b.pane_key == "chart.macd").unwrap();
        // a user file could make the script engine classify the copy as an overlay; skip then
        if crate::script::draws_on_main(&sub.stem()) {
            let _ = std::fs::remove_dir_all(&d);
            return;
        }
        let mut c = Chart::default();
        c.panes = vec![(Pane::Vol, true), (Pane::Macd, true)];
        c.pane_order = vec!["chart.vol".into(), "chart.macd".into()];
        // 副图 right-click → 修改当前指标公式 on the built-in MACD writes MACD.tdx and shows it in place
        c.edit_pane_formula(Pane::Macd, None, Some(&d)).unwrap();
        assert!(d.join("MACD.tdx").exists());
        assert!(c.scripts.iter().any(|s| s == "MACD"));
        assert!(!c.panes.iter().find(|(p, _)| p.key() == "chart.macd").unwrap().1);
        assert_eq!(c.pane_order, ["chart.vol", "script:MACD"]);
        // again: the user's edits are kept, and the copy is not added twice
        std::fs::write(d.join("MACD.tdx"), "{名称: MACD}\nX:1;").unwrap();
        c.edit_pane_formula(Pane::Macd, None, Some(&d)).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("MACD.tdx")).unwrap(), "{名称: MACD}\nX:1;");
        assert_eq!(c.scripts.iter().filter(|s| *s == "MACD").count(), 1);
        assert_eq!(c.pane_order, ["chart.vol", "script:MACD"]);
        // a built-in drawn from live data with no formula is refused rather than treated as a script
        assert!(c.edit_pane_formula(Pane::Fear, None, Some(&d)).is_err());
        let _ = std::fs::remove_dir_all(&d);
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
