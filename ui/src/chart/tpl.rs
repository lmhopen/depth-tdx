//! 指标模板: a saved layout of the chart's windows — how many, which indicator in each, and the
//! order they appear in. The strip under the chart switches templates, saves the current layout and
//! opens the manager; the templates ride along with the chart's own settings.
use super::*;

/// One saved layout: the built-in panes and their switches, the custom indicators, the layout order
/// and the main-chart indicator; the panes' value-axis zoom / pan belong to the template too, so
/// switching templates brings that template's scaling back instead of leaking it to the next one.
#[derive(Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Template {
    pub name: String,
    pub panes: Vec<(Pane, bool)>,
    pub scripts: Vec<String>,
    pub order: Vec<String>,
    pub main: Option<String>,
    pub main_on: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zoom: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shift: Vec<f32>,
}

/// A command picked in the manager, applied after its window closes.
enum Act {
    /// 双击: the windows on screen replace the template's layout
    Replace(usize),
    Rename(usize),
    Delete(usize),
    Up(usize),
    Down(usize),
    /// 置顶: the template jumps to the front of the list (the others keep their order)
    Top(usize),
}

/// How many template names fit side by side in `avail` px: while more names follow the current one
/// the fold pill (22 px + a gap) must still fit, so the overflow folds into its menu.
fn fit_count(widths: &[f32], avail: f32, gap: f32) -> usize {
    let mut left = avail;
    for (i, w) in widths.iter().enumerate() {
        let keep = if i + 1 < widths.len() { 22.0 + gap } else { 0.0 };
        if w + gap > left - keep { return i; }
        left -= w + gap;
    }
    widths.len()
}

impl Template {
    /// Whether two templates hold the same chart layout (the pane zoom / pan is per-template state,
    /// not part of what the bundled pack defines).
    fn same_layout(&self, other: &Template) -> bool {
        self.name == other.name && self.panes == other.panes && self.scripts == other.scripts
            && self.order == other.order && self.main == other.main && self.main_on == other.main_on
    }

    /// 组成内容: "主:三色K线  副:RSI  副:MACD". A script marked `{主图}` (or run by name from the command
    /// line) draws over the candles instead of taking a pane, so it fills the main slot: the template does
    /// not keep a separate main-indicator field for it.
    fn content(&self) -> String {
        let over = self.scripts.iter().find(|s| crate::script::draws_on_main(s));
        let main = self.main.clone().or_else(|| over.cloned());
        let mut parts = vec![format!("{}:{}", t("tpl.main"), main.as_deref().unwrap_or(t("tpl.none")))];
        for (p, on) in &self.panes { if *on { parts.push(format!("{}:{}", t("tpl.sub"), t(p.key()))); } }
        for s in self.scripts.iter().filter(|s| over != Some(*s)) { parts.push(format!("{}:{}", t("tpl.sub"), s)); }
        parts.join("  ")
    }
}

/// The template pack shipped in `assets/templates.json`: the layouts for the panes and formulas Depth
/// bundles, so a fresh install opens with a strip of templates instead of none.
fn bundled() -> &'static [Template] {
    static PACK: std::sync::OnceLock<Vec<Template>> = std::sync::OnceLock::new();
    PACK.get_or_init(|| serde_json::from_str(include_str!("../../../assets/templates.json")).unwrap_or_default())
}

/// A fingerprint of the bundled pack: the marker holds it, so a release that changes the pack
/// brings its templates to installs that already have the old ones.
fn pack_hash() -> u64 {
    include_str!("../../../assets/templates.json").bytes()
        .fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// Installs the bundled pack on a fresh machine, and brings an existing install in line when a
/// release ships a newer pack: same-name templates take the bundled layout, missing ones are added.
pub(crate) fn install_bundled(ch: &mut Chart) {
    let Some(d) = depth::sys::data_dir() else { return };
    let marker = d.join(".templates");
    let hash = pack_hash().to_string();
    if std::fs::read_to_string(&marker).ok().as_deref() == Some(hash.as_str()) { return; }
    ch.sync_bundled();
    // the pack's scripts must be there and its main-chart formulas must draw over the candles on an
    // older install too
    let ind = d.join("indicators");
    crate::script::install_examples(&ind);
    crate::script::mark_overlays(&ind);
    let _ = std::fs::write(&marker, hash);
}

impl Chart {
    /// Replaces or adds the bundled templates, saved at the next tick.
    pub(crate) fn sync_bundled(&mut self) -> usize {
        let mut n = 0;
        for tp in bundled() {
            match self.templates.iter_mut().find(|t| t.name == tp.name) {
                Some(t) if !t.same_layout(tp) => { *t = tp.clone(); n += 1; }
                Some(_) => {}
                None => { self.templates.push(tp.clone()); n += 1; }
            }
        }
        if n > 0 { self.tpl_save_now = true; }
        n
    }

    /// 指标模板栏: 窗口 / 模板管理 / 另存为, then the saved template names.
    pub(crate) fn tpl_bar(&mut self, ui: &mut Ui) {
        let mut pick = None;
        ui.horizontal(|ui| {
            let cur = self.pane_list.len() + 1;
            ui.menu_button(t("tpl.window"), |ui| {
                for n in 1..=12 {
                    if ui.selectable_label(cur == n, format!("{n} {}", t("pane.count.win"))).clicked() {
                        self.pane_count_req = Some(n);
                        ui.close();
                    }
                }
            });
            if kit::button(ui, t("tpl.manager"), kit::Look::Secondary, kit::H_SM, Some(72.0), true).clicked() {
                self.tpl_win = true;
            }
            if kit::button(ui, t("tpl.save_as"), kit::Look::Secondary, kit::H_SM, Some(56.0), true).clicked() {
                // 另存为 goes straight to the manager: its bottom row takes the name and saves
                self.tpl_name.clear();
                self.tpl_win = true;
            }
            // the template whose layout is on screen right now stays lit; swapping an indicator or
            // changing the window count breaks the match, so no name lies about what is drawn
            let active = self.active_template();
            // as many names as fit the row, the rest fold into one menu (like the intervals past the
            // quick ones); a name's width depends on its text, so measure each before placing it
            let gap = ui.spacing().item_spacing.x;
            let widths: Vec<f32> = self.templates.iter().map(|tp| ui.painter().layout_no_wrap(tp.name.clone(), prop_m(12.5), fg()).size().x + 20.0).collect();
            let fold = fit_count(&widths, ui.available_width(), gap);
            for (i, tp) in self.templates.iter().enumerate().take(fold) {
                let look = if Some(i) == active { kit::Look::GhostOn } else { kit::Look::Ghost };
                if kit::button(ui, &tp.name, look, kit::H_SM, None, true).clicked() { pick = Some(i); }
            }
            if fold < self.templates.len() {
                let more = super::chrome::pill(ui, "", false);
                super::chrome::chevron_down(ui.painter(), more.rect.center(), theme::mu());
                egui::Popup::menu(&more).show(|ui| {
                    super::chrome::menu_rows(ui, 160.0);
                    // the full template list can be taller than the screen: scroll it inside the menu
                    let h = (ui.ctx().content_rect().height() - 80.0).max(160.0);
                    egui::ScrollArea::vertical().id_salt("tpl-fold").max_height(h).show(ui, |ui| {
                        for (i, tp) in self.templates.iter().enumerate().skip(fold) {
                            if super::chrome::menu_row(ui, Some(i) == active, &tp.name, None).clicked() { pick = Some(i); ui.close(); }
                        }
                    });
                });
            }
        });
        if let Some(i) = pick { self.apply_template(i); }
    }

    /// 当前模板: the template last applied or saved while its layout is still what is on screen;
    /// otherwise the first template whose layout matches. Another indicator, another window count,
    /// another order or the main indicator switched off breaks the match, so no name stays lit while
    /// it no longer describes the chart.
    pub(crate) fn active_template(&self) -> Option<usize> {
        if let Some(i) = self.tpl_cur {
            if self.templates.get(i).is_some_and(|tp| self.template_matches(tp)) { return Some(i); }
        }
        self.templates.iter().position(|tp| self.template_matches(tp))
    }

    /// Whether the chart's layout is `tp`'s.
    fn template_matches(&self, tp: &Template) -> bool {
        // `apply_template` moves a `{主图}` formula out of the script list into the main slot;
        // compare that same layout, or such a template never lights up / checks after a click
        let (mut scripts, mut main, mut main_on) = (tp.scripts.clone(), tp.main.clone(), tp.main_on);
        if let Some(over) = scripts.iter().find(|s| crate::script::draws_on_main(s)).cloned() {
            scripts.retain(|s| *s != over);
            if main.is_none() { (main, main_on) = (Some(over), true); }
        }
        // `show()` pushes built-in panes added after a layout was saved, all switched off: compare
        // the panes the chart actually draws, or an old template never lights up after a click
        let drawn = |ps: &[(Pane, bool)]| -> Vec<Pane> { ps.iter().filter(|(_, on)| *on).map(|(p, _)| *p).collect() };
        drawn(&tp.panes) == drawn(&self.panes) && scripts == self.scripts && tp.order == self.pane_order
            && main == self.main_ind && main_on == self.main_ind_on
    }

    /// Keeps the remembered template index on the same template after it moves from `from` to `to`.
    fn retarget_tpl_cur(&mut self, from: usize, to: usize) {
        match self.tpl_cur {
            Some(i) if i == from => self.tpl_cur = Some(to),
            Some(i) if i >= to && i < from => self.tpl_cur = Some(i + 1),
            Some(i) if i > from && i <= to => self.tpl_cur = Some(i - 1),
            _ => {}
        }
    }

    /// 置顶: the template at `i` moves to the front, the rest keep their order. The new order is
    /// written to settings.json on this frame.
    fn top_template(&mut self, i: usize) {
        if i >= self.templates.len() { return; }
        self.tpl_sel = Some(0);
        if i == 0 { return; }
        let tp = self.templates.remove(i);
        self.templates.insert(0, tp);
        self.retarget_tpl_cur(i, 0);
        self.tpl_save_now = true;
    }

    /// Whether a 置顶 move wants settings written right now instead of at the next tick.
    pub(crate) fn take_save_now(&mut self) -> bool { std::mem::take(&mut self.tpl_save_now) }

    /// Shows the saved layout: window count, indicators and their order come back together.
    pub(crate) fn apply_template(&mut self, i: usize) {
        if self.templates.get(i).is_none() { return; }
        // remember the zoom / pan under the template on screen now, then bring back the target's own:
        // a template never saved with any comes back auto-fit, never with the previous template's
        if let Some(cur) = self.active_template().filter(|k| *k != i) {
            let (zoom, shift) = (self.pane_zoom.clone(), self.pane_shift.clone());
            if let Some(t) = self.templates.get_mut(cur) { t.zoom = zoom; t.shift = shift; }
        }
        let Some(tp) = self.templates.get(i) else { return };
        let (panes, mut scripts, order) = (tp.panes.clone(), tp.scripts.clone(), tp.order.clone());
        let (mut main, mut main_on) = (tp.main.clone(), tp.main_on);
        let (zoom, shift) = (tp.zoom.clone(), tp.shift.clone());
        // a `{主图}` formula a template still lists as a script draws over the candles: it comes back to the
        // main indicator's slot, where 主图指标 and the next 另存为 see it (templates saved before that was so)
        if let Some(over) = scripts.iter().find(|s| crate::script::draws_on_main(s)).cloned() {
            scripts.retain(|s| *s != over);
            if main.is_none() { (main, main_on) = (Some(over), true); }
        }
        self.panes = panes;
        self.scripts = scripts;
        self.pane_order = order;
        (self.main_ind, self.main_ind_on) = (main, main_on);
        self.pane_zoom = zoom;
        self.pane_shift = shift;
        self.pane_zoom_drag = None;
        self.pane_pan = None;
        self.tpl_cur = Some(i);
    }

    /// PageDown / PageUp: the next / previous template by its place in the list, wrapping at both
    /// ends. With no template lighting up right now, forward starts at the first and backward at
    /// the last.
    pub(crate) fn step_template(&mut self, forward: bool) {
        let n = self.templates.len();
        if n == 0 { return; }
        let i = match self.active_template() {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => 0,
            None => n - 1,
        };
        self.apply_template(i);
    }

    /// 指标模板: open the manager / the save-as dialog (also the screenshot hooks).
    pub(crate) fn show_tpl_manager(&mut self) { self.tpl_win = true; }
    pub(crate) fn show_tpl_save(&mut self, name: &str) { self.tpl_name = name.to_string(); self.tpl_win = true; }

    /// 另存为: records the windows on screen. A name already used replaces that template.
    pub(crate) fn save_template(&mut self) {
        let name = self.tpl_name.trim().to_string();
        if name.is_empty() { return; }
        let order = if self.pane_order.is_empty() {
            self.pane_list.iter().map(|p| self.pane_key(*p)).collect()
        } else {
            self.pane_order.clone()
        };
        // keep the order the template just recorded: the name lights up as the current one at once
        self.pane_order = order.clone();
        let tp = Template {
            name: name.clone(), panes: self.panes.clone(), scripts: self.scripts.clone(), order,
            main: self.main_ind.clone(), main_on: self.main_ind_on,
            zoom: self.pane_zoom.clone(), shift: self.pane_shift.clone(),
        };
        let i = match self.templates.iter().position(|x| x.name == name) {
            Some(i) => { self.templates[i] = tp; i }
            None => { self.templates.push(tp); self.templates.len() - 1 }
        };
        self.tpl_cur = Some(i);
    }

    /// The 模板管理 and 改名 windows.
    pub(crate) fn tpl_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(i) = self.tpl_rename {
            let mut open = true;
            let mut close = false;
            let mut ok = false;
            egui::Window::new(t("tpl.rename")).id(egui::Id::new("tpl-rename")).open(&mut open)
                .resizable(false).collapsible(false).default_width(300.0).show(ctx, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.tpl_name).desired_width(f32::INFINITY));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let ready = !self.tpl_name.trim().is_empty();
                        if kit::button(ui, t("tpl.rename"), kit::Look::Fill(accent()), kit::H_SM, Some(80.0), ready).clicked() { ok = true; }
                        if kit::button(ui, t("tpl.cancel"), kit::Look::Secondary, kit::H_SM, Some(80.0), true).clicked() { close = true; }
                    });
                });
            if close { open = false; }
            if ok {
                let name = self.tpl_name.trim().to_string();
                if let Some(tp) = self.templates.get_mut(i) { tp.name = name; }
                self.tpl_rename = None;
            }
            if !open { self.tpl_rename = None; }
        }

        if !self.tpl_win { return; }
        let mut open = true;
        let mut close = false;
        let mut save = false;
        let mut act: Option<Act> = None;
        let mut sel = self.tpl_sel;
        egui::Window::new(t("tpl.manager.title")).id(egui::Id::new("tpl-manager")).open(&mut open)
            .resizable(true).default_size([700.0, 380.0]).show(ctx, |ui| {
                if self.templates.is_empty() {
                    ui.label(RichText::new(t("tpl.empty")).font(prop(12.0)).color(mu()));
                }
                egui::ScrollArea::vertical().id_salt("tpl-list").max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                    egui::Grid::new("tpl-grid").num_columns(3).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                        for head in [t("tpl.col.no"), t("tpl.col.name"), t("tpl.col.content")] {
                            ui.label(RichText::new(head).font(prop_m(11.5)).color(mu()));
                        }
                        ui.end_row();
                        for (i, tp) in self.templates.iter().enumerate() {
                            let r = ui.selectable_label(sel == Some(i), format!("{}", i + 1));
                            if r.clicked() { sel = Some(i); }
                            if r.double_clicked() { act = Some(Act::Replace(i)); }
                            // the name row is clickable too: 改名 needs no aiming at the number, and a
                            // double-click overwrites this template with the windows on screen now
                            let n = ui.selectable_label(sel == Some(i), RichText::new(&tp.name).font(prop(12.0)).color(fg()));
                            if n.clicked() { sel = Some(i); }
                            if n.double_clicked() { act = Some(Act::Replace(i)); }
                            ui.label(RichText::new(tp.content()).font(prop(11.5)).color(dim()));
                            ui.end_row();
                        }
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    let has = sel.is_some();
                    let i = sel.unwrap_or(0);
                    if kit::button(ui, t("tpl.top"), kit::Look::Secondary, kit::H_SM, Some(60.0), has && i > 0).clicked() { act = Some(Act::Top(i)); }
                    if kit::button(ui, t("tpl.up"), kit::Look::Secondary, kit::H_SM, Some(60.0), has && i > 0).clicked() { act = Some(Act::Up(i)); }
                    if kit::button(ui, t("tpl.down"), kit::Look::Secondary, kit::H_SM, Some(60.0), has && i + 1 < self.templates.len()).clicked() { act = Some(Act::Down(i)); }
                    if kit::button(ui, t("tpl.rename"), kit::Look::Secondary, kit::H_SM, Some(60.0), has).clicked() { act = Some(Act::Rename(i)); }
                    if kit::button(ui, t("tpl.delete"), kit::Look::Danger, kit::H_SM, Some(60.0), has).clicked() { act = Some(Act::Delete(i)); }
                    if kit::button(ui, t("tpl.close"), kit::Look::Secondary, kit::H_SM, Some(60.0), true).clicked() { close = true; }
                    ui.separator();
                    // 另存为 lands here: name it and save the windows on screen as a template
                    ui.add(egui::TextEdit::singleline(&mut self.tpl_name).hint_text(t("tpl.name")).desired_width(150.0));
                    let ready = !self.tpl_name.trim().is_empty();
                    if kit::button(ui, t("tpl.save"), kit::Look::Fill(accent()), kit::H_SM, Some(60.0), ready).clicked() { save = true; }
                });
            });
        self.tpl_sel = sel;
        if close { open = false; }
        if save { self.save_template(); self.tpl_name.clear(); }
        if let Some(a) = act {
            match a {
                Act::Replace(i) => {
                    if let Some(name) = self.templates.get(i).map(|tp| tp.name.clone()) {
                        self.tpl_name = name;
                        self.save_template();
                        self.tpl_name.clear();
                    }
                }
                Act::Rename(i) => {
                    self.tpl_name = self.templates.get(i).map(|tp| tp.name.clone()).unwrap_or_default();
                    self.tpl_rename = Some(i);
                }
                Act::Delete(i) => {
                    if i < self.templates.len() { self.templates.remove(i); }
                    match self.tpl_cur {
                        Some(k) if k == i => self.tpl_cur = None,
                        Some(k) if k > i => self.tpl_cur = Some(k - 1),
                        _ => {}
                    }
                    self.tpl_sel = None;
                }
                Act::Up(i) => if i > 0 { self.templates.swap(i, i - 1); self.retarget_tpl_cur(i, i - 1); self.tpl_sel = Some(i - 1); },
                Act::Down(i) => if i + 1 < self.templates.len() { self.templates.swap(i, i + 1); self.retarget_tpl_cur(i, i + 1); self.tpl_sel = Some(i + 1); },
                Act::Top(i) => self.top_template(i),
            }
        }
        if !open { self.tpl_win = false; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two templates may hold the same layout (e.g. two names pointing at one indicator setup):
    /// the one applied stays lit and PageDown / PageUp move by its place in the list, not from the
    /// first layout match, which sent PageDown from the twin to the template after the earlier one.
    #[test]
    fn templates_keep_their_own_pane_value_axis_zoom() {
        let mk = |n: &str, p: Pane| Template { name: n.into(), panes: vec![(p, true)], scripts: vec![], order: vec![], main: None, main_on: false, ..Default::default() };
        let mut c = Chart::default();
        c.templates.push(mk("a", Pane::Rsi));
        c.templates.push(mk("b", Pane::Macd));
        c.apply_template(0);
        c.pane_zoom = vec![1.5];
        c.pane_shift = vec![0.2];
        // switching away remembers a's zoom and gives b its own: auto-fit, never a's zoom
        c.apply_template(1);
        assert!(c.pane_zoom.is_empty(), "b starts auto-fit, not with a's zoom: {:?}", c.pane_zoom);
        assert!(c.pane_shift.is_empty(), "{:?}", c.pane_shift);
        c.pane_zoom = vec![0.7];
        // switching back restores a's own zoom and pan
        c.apply_template(0);
        assert_eq!(c.pane_zoom, vec![1.5]);
        assert_eq!(c.pane_shift, vec![0.2]);
        c.apply_template(1);
        assert_eq!(c.pane_zoom, vec![0.7]);
        assert!(c.pane_shift.is_empty());
        // saving a template records the current zoom / pan with it
        c.tpl_name = "b".into();
        c.pane_shift = vec![0.3];
        c.save_template();
        let b = c.templates.iter().position(|t| t.name == "b").unwrap();
        assert_eq!(c.templates[b].zoom, vec![0.7]);
        assert_eq!(c.templates[b].shift, vec![0.3]);
        // the zoom / pan is per-template state, not part of the layout the bundled pack compares
        assert!(c.templates[b].same_layout(&mk("b", Pane::Macd)), "zoom / pan is not a layout change");
    }

    #[test]
    fn paging_keeps_its_place_when_two_templates_share_a_layout() {
        let mk = |n: &str, p: Pane| Template { name: n.into(), panes: vec![(p, true)], scripts: vec![], order: vec![], main: None, main_on: false, ..Default::default() };
        let mut c = Chart::default();
        for (n, p) in [("a", Pane::Vol), ("b", Pane::Rsi), ("b2", Pane::Rsi), ("c", Pane::Macd)] { c.templates.push(mk(n, p)); }
        c.apply_template(2);
        assert_eq!(c.active_template(), Some(2), "the applied name stays lit, not the first twin");
        c.step_template(true);
        assert_eq!(c.active_template(), Some(3), "PageDown goes to the template after the applied one");
        c.step_template(false);
        assert_eq!(c.active_template(), Some(2));
        c.step_template(false);
        assert_eq!(c.active_template(), Some(1), "PageUp reaches the twin before it");
        c.step_template(true);
        assert_eq!(c.active_template(), Some(2), "PageDown from the first twin reaches the second, not past it");
        c.apply_template(3);
        c.step_template(true);
        assert_eq!(c.active_template(), Some(0), "PageDown wraps from the last template to the first");
        // editing breaks the match; restoring it brings the remembered name back
        c.apply_template(2);
        c.panes.push((Pane::Macd, true));
        assert_eq!(c.active_template(), None);
        c.panes.pop();
        assert_eq!(c.active_template(), Some(2));
        // 置顶 keeps the remembered template
        c.apply_template(2);
        c.top_template(3);
        assert_eq!(c.templates[0].name, "c");
        assert_eq!(c.active_template(), Some(3), "b2 stays lit after the list moves");
        c.top_template(3);
        assert_eq!(c.templates[0].name, "b2");
        assert_eq!(c.active_template(), Some(0), "b2 stays lit when it moves to the front");
        // saving under an existing name remembers that name, not an earlier twin
        c.panes = vec![(Pane::Rsi, true)];
        c.tpl_name = "b".into();
        c.save_template();
        let b = c.templates.iter().position(|t| t.name == "b").unwrap();
        assert_eq!(c.active_template(), Some(b));
    }

    #[test]
    fn the_bundled_pack_installs_and_a_newer_pack_brings_old_installs_in_line() {
        let pack = bundled();
        assert!(pack.len() > 10, "assets/templates.json carries the pack");
        let mut c = Chart::default();
        assert_eq!(c.sync_bundled(), pack.len());
        assert_eq!(c.templates[0].name, pack[0].name);
        // the second run (or a machine already on this pack) changes nothing
        assert_eq!(c.sync_bundled(), 0);
        assert_eq!(c.templates.len(), pack.len());
        // a missing template comes back, and an edited one takes the bundled layout again
        c.templates.remove(3);
        c.templates[0].main = Some("something else".into());
        assert_eq!(c.sync_bundled(), 2);
        assert_eq!(c.templates.len(), pack.len());
        assert_eq!(c.templates[0].main, pack[0].main);
        assert_eq!(c.templates.last().unwrap().name, pack[3].name);
    }

    #[test]
    fn the_pack_hash_follows_the_bundled_file() {
        let h = pack_hash();
        assert_ne!(h, 0);
        assert_eq!(h, pack_hash(), "stable within a build");
    }

    #[test]
    fn template_names_fold_when_the_row_is_full() {
        // 60 px names, 8 px gaps, and the fold pill takes 22 px plus its own gap: 68 + 68 + 8 + 22 = 166
        assert_eq!(fit_count(&[60.0, 60.0, 60.0], 170.0, 8.0), 2);
        assert_eq!(fit_count(&[60.0, 60.0, 60.0], 140.0, 8.0), 1);
        // not even the first name fits
        assert_eq!(fit_count(&[100.0, 60.0], 40.0, 8.0), 0);
        // nothing to fold
        assert_eq!(fit_count(&[], 0.0, 8.0), 0);
    }

    #[test]
    fn move_to_top_pulls_a_template_to_the_front_and_keeps_the_rest_in_order() {
        let mut c = Chart::default();
        for n in ["a", "b", "c", "d"] {
            c.templates.push(Template { name: n.into(), panes: vec![], scripts: vec![], order: vec![], main: None, main_on: false, ..Default::default() });
        }
        c.top_template(2);
        let names: Vec<&str> = c.templates.iter().map(|tp| tp.name.as_str()).collect();
        assert_eq!(names, ["c", "a", "b", "d"]);
        assert_eq!(c.tpl_sel, Some(0));
        assert!(c.take_save_now(), "置顶 asks for the settings to be written now");
        // the first is already on top, and an index past the end changes nothing
        c.top_template(0);
        assert_eq!(c.templates.iter().map(|tp| tp.name.as_str()).collect::<Vec<_>>(), ["c", "a", "b", "d"]);
        c.top_template(9);
        assert_eq!(c.templates.len(), 4);
        assert!(!c.take_save_now(), "a no-op move asks for no write");
    }

    #[test]
    fn an_old_template_still_lights_when_the_program_added_an_off_pane_since_it_was_saved() {
        let mut c = Chart::default();
        c.templates.push(Template { name: "t".into(), panes: vec![(Pane::Vol, true)], scripts: vec![], order: vec![], main: None, main_on: false, ..Default::default() });
        c.apply_template(0);
        assert_eq!(c.active_template(), Some(0));
        // `show()` pushes the built-in panes a saved layout predates, all off
        c.panes.push((Pane::Fear, false));
        assert_eq!(c.active_template(), Some(0), "an off pane the template never knew about is not a change");
        // switching it on is a different layout
        c.panes.last_mut().unwrap().1 = true;
        assert_eq!(c.active_template(), None);
    }

    #[test]
    fn applying_a_template_puts_an_over_the_candles_formula_back_in_the_main_slot() {
        let Some((stem, ..)) = crate::script::tdx_list().into_iter().find(|s| s.3) else { return };
        let mut c = Chart::default();
        // a template saved before `{主图}` formulas took the main slot: it lists one as a script
        c.templates.push(Template { name: "t".into(), panes: vec![], scripts: vec![stem.clone(), "gone".into()], order: vec![], main: None, main_on: false, ..Default::default() });
        c.apply_template(0);
        assert_eq!(c.main_ind.as_deref(), Some(stem.as_str()));
        assert!(c.main_ind_on);
        assert!(!c.scripts.contains(&stem), "{:?}", c.scripts);
        assert!(c.scripts.contains(&"gone".to_string()));
        assert_eq!(c.active_template(), Some(0), "the template just applied is the lit one");
    }

    #[test]
    fn a_script_drawn_over_the_candles_fills_the_main_slot() {
        // 线性回归通道 and friends are `{主图}` formulas: run by name from the command line they sit in
        // `scripts` but draw over the candles, so the manager must not call them a 副图 nor say 主:无
        let Some((stem, name, ..)) = crate::script::tdx_list().into_iter().find(|s| s.3) else { return };
        let tp = Template { name: "t".into(), panes: vec![], scripts: vec![stem.clone()], order: vec![], main: None, main_on: false, ..Default::default() };
        let c = tp.content();
        assert!(c.starts_with(&format!("{}:{stem}", t("tpl.main"))), "{c}");
        assert!(!c.contains(&format!("{}:{stem}", t("tpl.sub"))), "{c}");
        // a script that takes a pane keeps its 副图 label, and a saved main indicator wins over both
        let tp = Template { scripts: vec!["no-such-script".into()], main: Some("m".into()), ..tp };
        let c = tp.content();
        assert!(c.starts_with(&format!("{}:m", t("tpl.main"))), "{c}");
        assert!(c.contains(&format!("{}:no-such-script", t("tpl.sub"))), "{c}");
        let _ = name;
    }

    #[test]
    fn the_template_on_screen_is_the_lit_one_until_the_layout_changes() {
        let mut c = Chart::default();
        c.panes = vec![(Pane::Vol, true), (Pane::Rsi, true)];
        c.pane_order = vec!["chart.vol".into(), "chart.rsi".into()];
        (c.main_ind, c.main_ind_on) = (Some("m".into()), true);
        c.tpl_name = "组合1".into();
        c.save_template();
        c.tpl_name = "组合2".into();
        c.save_template();
        assert_eq!(c.active_template(), Some(1), "the name just saved is the lit one, even with the same layout");
        c.apply_template(0);
        assert_eq!(c.active_template(), Some(0), "picking the twin lights it instead");
        // another main indicator, another window, a reorder: no name stays lit
        c.main_ind = Some("other".into());
        assert_eq!(c.active_template(), None);
        c.main_ind = Some("m".into());
        c.panes.push((Pane::Macd, true));
        assert_eq!(c.active_template(), None);
        c.panes.pop();
        assert_eq!(c.active_template(), Some(0));
        c.pane_order.swap(0, 1);
        assert_eq!(c.active_template(), None);
    }

    #[test]
    fn saving_the_windows_on_screen_lights_the_new_name() {
        let mut c = Chart::default();
        c.panes = vec![(Pane::Vol, true)];
        c.tpl_name = "新组合".into();
        c.save_template();
        assert_eq!(c.active_template(), Some(0));
    }

    #[test]
    fn paging_steps_through_templates_and_wraps_at_both_ends() {
        let mut c = Chart::default();
        for (n, p) in [("a", Pane::Vol), ("b", Pane::Rsi), ("c", Pane::Macd)] {
            c.templates.push(Template { name: n.into(), panes: vec![(p, true)], scripts: vec![], order: vec![], main: None, main_on: false, ..Default::default() });
        }
        c.apply_template(0);
        assert_eq!(c.active_template(), Some(0));
        c.step_template(true);
        assert_eq!(c.active_template(), Some(1));
        c.step_template(true);
        assert_eq!(c.active_template(), Some(2));
        c.step_template(true);
        assert_eq!(c.active_template(), Some(0), "PageDown wraps from the last template to the first");
        c.step_template(false);
        assert_eq!(c.active_template(), Some(2), "PageUp wraps from the first template to the last");
        c.step_template(false);
        assert_eq!(c.active_template(), Some(1));
        c.step_template(false);
        assert_eq!(c.active_template(), Some(0));
        // an edited layout matches no template: forward starts at the first, back at the last
        c.panes = vec![];
        assert_eq!(c.active_template(), None);
        c.step_template(true);
        assert_eq!(c.active_template(), Some(0));
        c.panes = vec![];
        c.step_template(false);
        assert_eq!(c.active_template(), Some(2));
        // no templates: nothing moves and nothing panics
        let mut empty = Chart::default();
        empty.step_template(true);
        empty.step_template(false);
    }

    #[test]
    fn a_template_records_the_windows_and_puts_them_back() {
        let mut c = Chart::default();
        c.panes = vec![(Pane::Vol, true), (Pane::Rsi, true), (Pane::Macd, false)];
        c.scripts = vec!["x".into()];
        c.pane_order = vec!["chart.vol".into(), "chart.rsi".into(), "script:x".into()];
        c.main_ind = Some("m".into());
        c.main_ind_on = true;
        c.tpl_name = "组合1".into();
        c.save_template();
        // another layout, then the template brings the first one back
        c.panes = vec![(Pane::Vol, false)];
        c.scripts.clear();
        c.pane_order.clear();
        (c.main_ind, c.main_ind_on) = (None, false);
        c.apply_template(0);
        assert!(c.panes.iter().any(|(p, on)| *p == Pane::Vol && *on));
        assert!(c.panes.iter().any(|(p, on)| *p == Pane::Rsi && *on));
        assert!(!c.panes.iter().any(|(p, on)| *p == Pane::Macd && *on));
        assert_eq!(c.scripts, vec!["x".to_string()]);
        assert_eq!(c.pane_order, vec!["chart.vol".to_string(), "chart.rsi".to_string(), "script:x".to_string()]);
        assert_eq!(c.main_ind.as_deref(), Some("m"));
        assert!(c.main_ind_on);
        // saving under an existing name replaces it instead of adding a twin
        c.tpl_name = "组合1".into();
        c.save_template();
        assert_eq!(c.templates.len(), 1);
        // templates ride along with the chart's settings
        let back: Chart = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.templates.len(), 1);
        assert!(back.templates[0].panes.iter().any(|(p, on)| *p == Pane::Rsi && *on));
    }
}
