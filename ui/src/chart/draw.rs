//! User drawings: tools, the drawing model with its price alerts, placing / editing / painting
//! them and their right-click menu.
use super::*;
use super::chrome::{menu_row, menu_rows, menu_sep};
use super::fmt::fmt_qty_chart;

pub(super) use charting::draw::{position_qty, Drawing, Menu, Tool, DRAW_COLORS, LOCKED};

impl Chart {
    /// Records each finished drawing edit (a whole drag is one step) and applies Cmd+Z / Cmd+Shift+Z.
    fn undo_redo(&mut self, ui: &Ui, base: &str) {
        let cur = self.drawings.get(base).cloned().unwrap_or_default();
        match &self.committed {
            Some((b, prev)) if b == base => {
                if *prev != cur && self.drag.is_none() {
                    self.undo.push(prev.clone());
                    if self.undo.len() > 100 { self.undo.remove(0); }
                    self.redo.clear();
                    self.committed = Some((base.to_string(), cur.clone()));
                }
            }
            // another symbol: its history starts fresh
            _ => { self.undo.clear(); self.redo.clear(); self.committed = Some((base.to_string(), cur.clone())); }
        }
        let (undo, redo) = ui.input(|i| {
            let z = i.modifiers.command && i.key_pressed(egui::Key::Z);
            (z && !i.modifiers.shift, z && i.modifiers.shift)
        });
        let (from, to) = if undo { (&mut self.undo, &mut self.redo) } else if redo { (&mut self.redo, &mut self.undo) } else { return };
        let Some(prev) = from.pop() else { return };
        to.push(cur);
        self.drawings.insert(base.to_string(), prev.clone());
        self.committed = Some((base.to_string(), prev));
        self.hot = None;
        self.menu = None;
    }

    /// Place, draw, edit and delete drawings. Click places points for the armed tool (one for a
    /// horizontal line or a note, three for a channel, two otherwise); drag a handle to move that
    /// point or the body to move all of it; right-click opens the drawing's menu (color, style,
    /// alert, lock, delete) or, on the empty plot, the chart menu; Delete removes; Escape disarms.
    /// `on_pane`: a sub-pane's own value scale, where a blank right-click keeps the indicator menu
    /// and the menu itself is drawn once by the price plot's call.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn drawings_ui(&mut self, ui: &Ui, resp: &egui::Response, painter: &egui::Painter, bars: &[Bar], fr: &Frame, main: Rect, ps: PScale, base: &str, on_pane: bool) {
        let ms = self.tf * 60_000;
        let plot = ps.r;
        let y = |v: f64| ps.y(v);
        let to_screen = |(t, p): (i64, f64)| pos2(fr.x(idx_of(bars, t, ms)), y(p));
        let to_point = |p: Pos2| (time_of(bars, fr.idx(p.x), ms), ps.v(p.y));
        let typing = ui.ctx().egui_wants_keyboard_input();
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) { self.tool = None; self.pending.clear(); self.pending_zone = None; }
        // the undo history belongs to the price plot's list: a pane edit is not recorded
        // shortcut: no undo for sub-pane drawings, add per-zone history if it is asked for
        if !typing && !on_pane { self.undo_redo(ui, base); }

        let ptr = resp.hover_pos().filter(|p| plot.contains(*p));
        let (hidden, sound, equity, risk_pct) = (self.hide, self.alert_sound.clone(), self.equity, self.risk_pct);
        let list = self.drawings.entry(base.to_string()).or_default();
        let geom = charting::draw::Geom { to_screen: &to_screen, y: &y, main };

        // editing: the part grabbed at drag start follows the pointer, only in the zone it was grabbed in
        if let (Some((z, i, part)), true) = (self.drag.clone(), resp.dragged()) {
            if z == base {
                if let Some(d) = list.get_mut(i) {
                    let delta = resp.drag_delta();
                    d.drag_part(part, |pt: (i64, f64)| to_point(to_screen(pt) + delta));
                }
            }
        }

        let note = |d: &Drawing| charting::draw::note(painter, d);
        let note_rect = |d: &Drawing, gl: &egui::Galley| charting::draw::note_rect(d, &geom, gl);
        // part under the pointer: a handle first, then the nearest line (or a box's inside); locked drawings only answer
        // right-clicks
        let hit = ptr.filter(|_| self.tool.is_none() && !hidden).and_then(|p| charting::draw::hit(list, p, &geom, &|d| note_rect(d, &note(d))));
        let dragging = self.drag.as_ref().filter(|d| d.0 == base).map(|d| (d.1, d.2));
        let hot = dragging.or(hit);

        let click = resp.interact_pointer_pos().filter(|p| plot.contains(*p));
        if let (Some(tool), true, Some(p)) = (self.tool, resp.clicked(), click) {
            // a tool whose first point sits on another scale starts over here
            if self.pending_zone.as_deref() != Some(base) { self.pending.clear(); }
            self.pending_zone = Some(base.to_string());
            self.pending.push(to_point(p));
            if self.pending.len() >= tool.points() {
                let pts = std::mem::take(&mut self.pending);
                self.pending_zone = None;
                list.push(Drawing::placed(tool, &pts));
                self.tool = None;
                // a note is typed right away
                if tool == Tool::Text { self.menu = Some((Menu::Drawing(list.len() - 1, true), p, base.to_string())); }
            }
        } else if resp.secondary_clicked() {
            if self.tool.is_some() { self.tool = None; self.pending.clear(); self.pending_zone = None; }
            else if let Some(p) = click {
                match hot {
                    // a drawing's menu: it may belong to a sub-pane, so the zone travels with it
                    Some((i, _)) => {
                        self.pane_menu = None;
                        self.menu = Some((Menu::Drawing(i, false), p, base.to_string()));
                    }
                    // the empty price plot: the chart menu. On a sub-pane the blank menu stays the pane's
                    None if !on_pane => {
                        self.pane_menu = None;
                        self.menu = Some((Menu::Chart(to_point(p)), p, base.to_string()));
                    }
                    None => {}
                }
            }
        } else if let Some((i, part)) = hot.filter(|_| self.drag.is_none() && !typing) {
            if part != LOCKED && ui.input(|x| x.key_pressed(egui::Key::Delete) || x.key_pressed(egui::Key::Backspace)) {
                list.remove(i);
                self.hot = None;
                self.menu = None;
                return;
            }
        }

        // one menu for the whole widget, drawn by the price plot's call
        if !on_pane { self.drawing_menu(ui, resp, sound); }
        let list = self.drawings.entry(base.to_string()).or_default();
        if hidden {
            if self.hot.as_ref().is_some_and(|h| h.0 == base) { self.hot = None; }
            return;
        }

        let clip = painter.with_clip_rect(plot);
        let (fqty, fusd) = (|q: f64| fmt_qty_chart(q), |v: f64| fmt_usd_short(v));
        let pcx = charting::draw::PaintCx { clip: &clip, painter, plot, axis_w: AXIS_W, ms, base: &self.base_unit, equity, risk_pct, fmt_px: &fmt_px, fmt_qty: &fqty, fmt_usd: &fusd };
        let draw = |d: &Drawing, emph: bool, alpha: f32| {
            charting::draw::paint(&pcx, &geom, d, emph, alpha);
            let col = d.color().linear_multiply(alpha);
            // an armed alert: bell tag where the line meets the axis side of the plot
            if let (true, Some(lv)) = (d.meta.is_some(), d.level_at(bars.last().map_or(0, |b| b.t))) {
                let ay = y(lv);
                let g = painter.layout_no_wrap(format!("⏰ {}", fmt_px(lv)), mono(10.5), Color32::WHITE);
                let r = Rect::from_min_size(pos2(main.right() - g.size().x - 14.0, ay - 9.0), vec2(g.size().x + 10.0, 18.0));
                clip.rect_filled(r, 3, col);
                clip.galley(r.min + vec2(5.0, (18.0 - g.size().y) / 2.0), g, Color32::WHITE);
            }
        };
        for (i, d) in list.iter().enumerate() { draw(d, hot.is_some_and(|h| h.0 == i), 1.0); }
        // preview of a drawing in progress
        if let (Some(tool), Some(p)) = (self.tool, ptr) {
            let pt = to_point(p);
            let mut pts = self.pending.clone();
            pts.push(pt);
            if tool == Tool::Channel && pts.len() == 2 { pts.push(pt); }
            let pv = (pts.len() >= tool.points().min(2)).then(|| Drawing::placed(tool, &pts));
            if let Some(d) = pv { draw(&d, false, 0.6); }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        match hot {
            Some((_, 0 | 1 | 3)) => ui.ctx().set_cursor_icon(egui::CursorIcon::Grab),
            Some((_, LOCKED)) => {}
            Some(_) => { ui.ctx().set_cursor_icon(egui::CursorIcon::Move); if self.drag.is_none() && self.menu.is_none() { resp.clone().on_hover_text(t("draw.delete_tip")); } }
            None => {}
        }
        // only the zone the pointer is in (or the one being dragged) owns the hover: each call would
        // otherwise clear the hit another zone has just found
        if ptr.is_some() || dragging.is_some() {
            self.hot = hot.map(|(i, part)| (base.to_string(), i, part));
        } else if self.hot.as_ref().is_some_and(|h| h.0 == base) {
            self.hot = None;
        }
    }

    /// The right-click menu: a drawing's colour, style, alert, lock and delete, or (on the empty
    /// plot) an alert or line at the price, replay from there, view reset.
    fn drawing_menu(&mut self, ui: &Ui, resp: &egui::Response, sound: String) {
        // 主图指标 commands wait until the menu's borrows end (they touch the whole chart)
        let mut ind_act: Option<&'static str> = None;
        // a 便签 row picked in the submenu, applied after the menu's borrows end
        let mut note_pick: Option<usize> = None;
        // the current indicator (a {主图} script included), read before the menu borrows the chart
        let has_main = self.main_stem().is_some();
        // the right-click menu (egui's menu popup, so the sound submenu does not close it); it carries
        // the list it belongs to, the price plot or a sub-pane
        if let Some((m, at, zone)) = self.menu.clone() {
            let on_pane = zone.contains('|');
            let list = self.drawings.entry(zone.clone()).or_default();
            let mut open = true;
            let mut del = false;
            egui::Popup::menu(resp).id(ui.id().with("chart_menu")).at_position(at).open_bool(&mut open)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                menu_rows(ui, 220.0);
                match m {
                    Menu::Drawing(i, focus) => {
                        let Some(d) = list.get_mut(i) else { ui.close(); return };
                        if d.tool == Tool::Text {
                            let r = ui.add(egui::TextEdit::singleline(&mut d.text).hint_text(t("draw.text_hint")).desired_width(200.0));
                            if focus { r.request_focus(); }
                            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { ui.close(); }
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for c in DRAW_COLORS {
                                let (r, sw) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                                ui.painter().rect_filled(r.shrink(1.0), 3, rgb(c));
                                if d.color() == rgb(c) { ui.painter().rect_stroke(r, 3, Stroke::new(1.5, fg()), egui::StrokeKind::Inside); }
                                if sw.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { d.col = c; }
                            }
                        });
                        if !matches!(d.tool, Tool::Text | Tool::Measure) {
                            ui.horizontal(|ui| {
                                for (k, lab) in [(0u8, "draw.solid"), (1, "draw.dashed"), (2, "draw.dotted")] {
                                    if ui.selectable_label(d.dash == k, t(lab)).clicked() { d.dash = k; }
                                }
                            });
                        }
                        // an alert compares prices, so only the price plot's drawings offer it
                        if !on_pane && d.alertable() {
                            menu_sep(ui);
                            let mut on = d.meta.is_some();
                            if ui.checkbox(&mut on, t("alert.on")).on_hover_text(t("alert.tip")).changed() { d.meta = on.then(|| sound.clone()); }
                            if let Some(s) = &mut d.meta { sound_menu(ui, s); }
                        }
                        if d.tool == Tool::Position {
                            menu_sep(ui);
                            ui.horizontal(|ui| { ui.label(t("pos.risk")); ui.add(egui::DragValue::new(&mut self.risk_pct).range(0.05..=100.0).speed(0.05).suffix("%")); });
                            if self.trading && ui.button(t("pos.use")).clicked() {
                                self.actions.push(ChartAct::Position { entry: d.a.1, stop: d.b.1, target: d.c.1, qty: position_qty(self.equity, self.risk_pct, d.a.1, d.b.1) });
                                ui.close();
                            }
                        }
                        menu_sep(ui);
                        ui.checkbox(&mut d.locked, t("draw.lock"));
                        if ui.button(t("draw.delete")).clicked() { del = true; ui.close(); }
                        if focus { self.menu = Some((Menu::Drawing(i, false), at, zone.clone())); }
                    }
                    Menu::Chart((ts, px)) => {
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
                        // 主图指标: choose / show-hide the main indicator, temporary overlays, parameters, editor
                        ui.menu_button(t("main.ind"), |ui| {
                            menu_rows(ui, 200.0);
                            if menu_row(ui, false, t("main.ind.pick"), None).clicked() { ind_act = Some("pick"); ui.close(); }
                            if menu_row(ui, has_main, t("main.ind.toggle"), None).clicked() { ind_act = Some("toggle"); ui.close(); }
                            if menu_row(ui, false, t("main.ind.overlay"), None).clicked() { ind_act = Some("overlay"); ui.close(); }
                            if menu_row(ui, false, t("main.ind.clear"), None).clicked() { ind_act = Some("clear"); ui.close(); }
                            menu_sep(ui);
                            if menu_row(ui, false, t("main.ind.params"), None).clicked() { ind_act = Some("params"); ui.close(); }
                            if menu_row(ui, false, t("main.ind.edit"), None).clicked() { ind_act = Some("edit"); ui.close(); }
                        });
                        menu_sep(ui);
                        // 便签: the ten scratch notes of this symbol
                        ui.menu_button(t("note.title"), |ui| {
                            menu_rows(ui, 220.0);
                            let notes = self.notes.get(&self.base_unit).cloned().unwrap_or_default();
                            if let Some(n) = Self::note_rows(ui, &notes, self.note_edit) { note_pick = Some(n); }
                        });
                        menu_sep(ui);
                        if ui.button(format!("{}  {}", t("alert.add_at"), fmt_px(px))).clicked() {
                            let mut d = Drawing::new(Tool::HLine, (ts, px), (ts, px));
                            d.meta = Some(sound.clone());
                            list.push(d);
                            ui.close();
                        }
                        if ui.button(format!("{}  {}", t("draw.hline_at"), fmt_px(px))).clicked() { list.push(Drawing::new(Tool::HLine, (ts, px), (ts, px))); ui.close(); }
                        if ui.button(t("replay.from_here")).clicked() { self.replay = Some(Replay::new(Some(ts), ui.input(|i| i.time))); ui.close(); }
                        menu_sep(ui);
                        if ui.button(t("chart.reset")).clicked() { self.reset_req = true; ui.close(); }
                    }
                }
            });
            if del { if let Some((Menu::Drawing(i, _), _, _)) = self.menu { if i < list.len() { list.remove(i); } } }
            if !open || del { self.menu = None; }
        }
        if let Some(n) = note_pick { self.note_edit = Some(n); }
        match ind_act {
            Some("pick") => self.ind_pick = Some(super::main_ind::IndPick::Main),
            Some("toggle") => self.toggle_main_ind(),
            Some("overlay") => self.ind_pick = Some(super::main_ind::IndPick::Overlay),
            Some("clear") => self.clear_main_ind(),
            Some("params") => self.open_ind_params(),
            Some("edit") => self.edit_main_ind(),
            _ => {}
        }
    }

    /// Multi-chart layout: every cell shows the same drawings and alerts; an edit in one reaches all.
    pub fn adopt_drawings(&mut self, from: &Chart) {
        if self.drawings != from.drawings { self.drawings = from.drawings.clone(); }
        self.hide = from.hide;
    }

    /// The drawings zone of a sub-pane: the symbol plus the pane's kind (a script's name included),
    /// so a line drawn on the RSI pane stays on the RSI pane when the layout changes.
    pub(super) fn pane_zone(&self, base: &str, pn: Pane) -> String {
        let k = match pn {
            // by the indicator's name, so re-ordering the enabled scripts keeps the lines
            Pane::Script(i) => format!("script:{}", self.script_out.get(i as usize).map_or("", |o| o.name.as_str())),
            _ => pn.key().to_string(),
        };
        format!("{base}|{k}")
    }

    /// Bases with an armed alert.
    pub fn alert_bases(&self) -> Vec<String> {
        // a sub-pane's line is an indicator value, not a price: it never fires an alert
        self.drawings.iter().filter(|(b, v)| !b.contains('|') && v.iter().any(|d| d.meta.is_some())).map(|(b, _)| b.clone()).collect()
    }

    /// Fires every armed alert whose line the price crossed since the last check (once: the alert
    /// disarms, the line stays). `px` holds the latest price per base.
    pub fn check_alerts(&mut self, px: &std::collections::HashMap<String, f64>) {
        let ts = depth::now_ms();
        for (base, list) in self.drawings.iter_mut().filter(|(b, _)| !b.contains('|')) {
            let Some(&p) = px.get(base) else { continue };
            let Some(prev) = self.alert_px.insert(base.clone(), p) else { continue };
            for d in list.iter_mut() {
                let (Some(sound), Some(lv)) = (d.meta.clone(), d.level_at(ts)) else { continue };
                if (prev < lv) == (p < lv) { continue; }
                d.meta = None;
                let title = format!("{base} {} {}", if p >= lv { "↑" } else { "↓" }, fmt_px(lv));
                let body = format!("{} {}", t("alert.crossed"), fmt_px(p));
                play_sound(&sound);
                self.toast = Some((format!("⏰ {title} · {body}"), std::time::Instant::now() + std::time::Duration::from_secs(8), accent()));
                self.fired.push((title, body));
            }
        }
    }
}

/// Size (base units) that loses `risk_pct` of `equity` between `entry` and `stop`; None without
/// equity or a stop distance.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alerts_fire_once_on_crossing() {
        let mut c = Chart::default();
        let mut d = Drawing::new(Tool::HLine, (0, 100.0), (0, 100.0));
        d.meta = Some("none".into());
        c.drawings.insert("BTC".into(), vec![d]);
        let px = |p: f64| std::collections::HashMap::from([("BTC".to_string(), p)]);
        c.check_alerts(&px(99.0));
        c.check_alerts(&px(99.5));
        assert!(c.fired.is_empty());
        c.check_alerts(&px(100.0));
        assert_eq!(c.fired.len(), 1);
        assert!(c.drawings["BTC"][0].meta.is_none());
        c.check_alerts(&px(98.0));
        assert_eq!(c.fired.len(), 1);
        assert_eq!(c.alert_bases(), Vec::<String>::new());
    }
}
