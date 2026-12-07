//! 指标模板: a saved layout of the chart's windows — how many, which indicator in each, and the
//! order they appear in. The strip under the chart switches templates, saves the current layout and
//! opens the manager; the templates ride along with the chart's own settings.
use super::*;

/// One saved layout: the built-in panes and their switches, the custom indicators, the layout order
/// and the main-chart indicator.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Template {
    pub name: String,
    pub panes: Vec<(Pane, bool)>,
    pub scripts: Vec<String>,
    pub order: Vec<String>,
    pub main: Option<String>,
    pub main_on: bool,
}

/// A command picked in the manager, applied after its window closes.
enum Act {
    Apply(usize),
    Rename(usize),
    Delete(usize),
    Up(usize),
    Down(usize),
}

impl Template {
    /// 组成内容: "主:三色K线  副:RSI  副:MACD".
    fn content(&self) -> String {
        let mut parts = vec![format!("{}:{}", t("tpl.main"), self.main.as_deref().unwrap_or(t("tpl.none")))];
        for (p, on) in &self.panes { if *on { parts.push(format!("{}:{}", t("tpl.sub"), t(p.key()))); } }
        for s in &self.scripts { parts.push(format!("{}:{}", t("tpl.sub"), s)); }
        parts.join("  ")
    }
}

impl Chart {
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
                self.tpl_name.clear();
                self.tpl_save = true;
            }
            egui::ScrollArea::horizontal().id_salt("tpl-bar").show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, tp) in self.templates.iter().enumerate() {
                        if kit::button(ui, &tp.name, kit::Look::Ghost, kit::H_SM, None, true).clicked() { pick = Some(i); }
                    }
                });
            });
        });
        if let Some(i) = pick { self.apply_template(i); }
    }

    /// Shows the saved layout: window count, indicators and their order come back together.
    pub(crate) fn apply_template(&mut self, i: usize) {
        let Some(tp) = self.templates.get(i) else { return };
        let (panes, scripts, order) = (tp.panes.clone(), tp.scripts.clone(), tp.order.clone());
        let (main, main_on) = (tp.main.clone(), tp.main_on);
        self.panes = panes;
        self.scripts = scripts;
        self.pane_order = order;
        (self.main_ind, self.main_ind_on) = (main, main_on);
    }

    /// 指标模板: open the manager / the save-as dialog (also the screenshot hooks).
    pub(crate) fn show_tpl_manager(&mut self) { self.tpl_win = true; }
    pub(crate) fn show_tpl_save(&mut self, name: &str) { self.tpl_name = name.to_string(); self.tpl_save = true; }

    /// 另存为: records the windows on screen. A name already used replaces that template.
    pub(crate) fn save_template(&mut self) {        let name = self.tpl_name.trim().to_string();
        if name.is_empty() { return; }
        let order = if self.pane_order.is_empty() {
            self.pane_list.iter().map(|p| self.pane_key(*p)).collect()
        } else {
            self.pane_order.clone()
        };
        let tp = Template {
            name: name.clone(), panes: self.panes.clone(), scripts: self.scripts.clone(), order,
            main: self.main_ind.clone(), main_on: self.main_ind_on,
        };
        match self.templates.iter().position(|x| x.name == name) {
            Some(i) => self.templates[i] = tp,
            None => self.templates.push(tp),
        }
    }

    /// The 模板管理 and 另存为 windows.
    pub(crate) fn tpl_dialogs(&mut self, ctx: &egui::Context) {
        if self.tpl_save {
            let mut open = true;
            let mut close = false;
            let mut save = false;
            egui::Window::new(t("tpl.saveas.title")).id(egui::Id::new("tpl-save")).open(&mut open)
                .resizable(false).collapsible(false).default_width(360.0).show(ctx, |ui| {
                    ui.label(RichText::new(t("tpl.name")).font(prop(12.0)).color(mu()));
                    ui.add(egui::TextEdit::singleline(&mut self.tpl_name).desired_width(f32::INFINITY));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let ok = !self.tpl_name.trim().is_empty();
                        if kit::button(ui, t("tpl.save"), kit::Look::Fill(accent()), kit::H_SM, Some(80.0), ok).clicked() { save = true; }
                        if kit::button(ui, t("tpl.cancel"), kit::Look::Secondary, kit::H_SM, Some(80.0), true).clicked() { close = true; }
                    });
                });
            if close { open = false; }
            if save { self.save_template(); self.tpl_save = false; }
            if !open { self.tpl_save = false; }
        }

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
        let mut act: Option<Act> = None;
        let mut sel = self.tpl_sel;
        egui::Window::new(t("tpl.manager.title")).id(egui::Id::new("tpl-manager")).open(&mut open)
            .resizable(true).default_size([620.0, 380.0]).show(ctx, |ui| {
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
                            if r.double_clicked() { act = Some(Act::Apply(i)); }
                            ui.label(RichText::new(&tp.name).font(prop(12.0)).color(fg()));
                            ui.label(RichText::new(tp.content()).font(prop(11.5)).color(dim()));
                            ui.end_row();
                        }
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    let has = sel.is_some();
                    let i = sel.unwrap_or(0);
                    if kit::button(ui, t("tpl.up"), kit::Look::Secondary, kit::H_SM, Some(60.0), has && i > 0).clicked() { act = Some(Act::Up(i)); }
                    if kit::button(ui, t("tpl.down"), kit::Look::Secondary, kit::H_SM, Some(60.0), has && i + 1 < self.templates.len()).clicked() { act = Some(Act::Down(i)); }
                    if kit::button(ui, t("tpl.rename"), kit::Look::Secondary, kit::H_SM, Some(60.0), has).clicked() { act = Some(Act::Rename(i)); }
                    if kit::button(ui, t("tpl.delete"), kit::Look::Danger, kit::H_SM, Some(60.0), has).clicked() { act = Some(Act::Delete(i)); }
                    if kit::button(ui, t("tpl.close"), kit::Look::Secondary, kit::H_SM, Some(60.0), true).clicked() { close = true; }
                });
            });
        self.tpl_sel = sel;
        if close { open = false; }
        if let Some(a) = act {
            match a {
                Act::Apply(i) => { self.apply_template(i); open = false; }
                Act::Rename(i) => {
                    self.tpl_name = self.templates.get(i).map(|tp| tp.name.clone()).unwrap_or_default();
                    self.tpl_rename = Some(i);
                }
                Act::Delete(i) => {
                    if i < self.templates.len() { self.templates.remove(i); }
                    self.tpl_sel = None;
                }
                Act::Up(i) => if i > 0 { self.templates.swap(i, i - 1); self.tpl_sel = Some(i - 1); },
                Act::Down(i) => if i + 1 < self.templates.len() { self.templates.swap(i, i + 1); self.tpl_sel = Some(i + 1); },
            }
        }
        if !open { self.tpl_win = false; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
