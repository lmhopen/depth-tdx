//! 便签: ten scratch notes per symbol, kept in settings and opened from the toolbar's 便签 button
//! or the chart's right-click menu. Another symbol shows its own empty set.
use super::*;
use super::chrome::{menu_head, menu_row, menu_rows};

/// Slots per symbol.
const NOTE_SLOTS: usize = 10;
/// A note is a thought, not a document: cap it so a pasted page cannot grow settings.json forever.
const NOTE_MAX: usize = 4000;

impl Chart {
    /// The note in slot `n` for the symbol on screen (empty before anything was written).
    fn note_at(&self, n: usize) -> &str {
        self.notes.get(&self.base_unit).and_then(|v| v.get(n)).map(String::as_str).unwrap_or("")
    }

    /// The note in slot `n`, ready to edit; the symbol's list grows to the full ten slots.
    fn note_mut(&mut self, n: usize) -> &mut String {
        let key = self.base_unit.clone();
        let v = self.notes.entry(key).or_insert_with(|| vec![String::new(); NOTE_SLOTS]);
        if v.len() < NOTE_SLOTS { v.resize(NOTE_SLOTS, String::new()); }
        &mut v[n]
    }

    /// The ten 便签 rows; the slot clicked. Static so the right-click menu can call it while it
    /// already borrows the drawing list.
    pub(super) fn note_rows(ui: &mut Ui, notes: &[String], cur: Option<usize>) -> Option<usize> {
        let mut pick = None;
        for n in 0..NOTE_SLOTS {
            let label = note_label(notes.get(n).map(String::as_str).unwrap_or(""), n);
            if menu_row(ui, cur == Some(n), &label, None).clicked() { pick = Some(n); ui.close(); }
        }
        pick
    }

    /// The toolbar's 便签 list: the same ten rows as the right-click menu.
    pub(super) fn notes_menu(&mut self, ui: &mut Ui) {
        menu_rows(ui, 240.0);
        menu_head(ui, t("note.title"));
        let notes = self.notes.get(&self.base_unit).cloned().unwrap_or_default();
        if let Some(n) = Self::note_rows(ui, &notes, self.note_edit) { self.note_edit = Some(n); }
    }

    /// The note editor: one window on the chosen slot, written to settings as it is typed.
    pub(super) fn note_window(&mut self, ctx: &egui::Context) {
        let Some(n) = self.note_edit else { return };
        let mut open = true;
        let title = format!("{} {} · {}", t("note.title"), n + 1, self.base_unit);
        egui::Window::new(title).id(egui::Id::new(("note-edit", self.base_unit.clone()))).open(&mut open)
            .collapsible(false).resizable(true).default_width(380.0).show(ctx, |ui| {
                let s = self.note_mut(n);
                if s.chars().count() > NOTE_MAX { *s = s.chars().take(NOTE_MAX).collect(); }
                ui.add(egui::TextEdit::multiline(s).hint_text(t("note.hint"))
                    .desired_width(f32::INFINITY).desired_rows(NOTE_SLOTS));
            });
        if !open { self.note_edit = None; }
    }
}

/// "便签 1", and once written its first line as a hint.
fn note_label(text: &str, n: usize) -> String {
    let head: String = text.lines().next().unwrap_or("").trim().chars().take(16).collect();
    if head.is_empty() { format!("{} {}", t("note.slot"), n + 1) } else { format!("{} {} · {}", t("note.slot"), n + 1, head) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_kept_per_symbol_and_survive_a_switch() {
        let mut c = Chart::default();
        c.base_unit = "BTC".into();
        c.note_mut(0).push_str("80k is the line");
        c.base_unit = "ETH".into();
        assert_eq!(c.note_at(0), "", "another coin starts empty");
        c.note_mut(0).push_str("rotation idea");
        c.base_unit = "BTC".into();
        assert_eq!(c.note_at(0), "80k is the line");
        assert_eq!(c.note_at(9), "", "the other slots stay empty");
    }

    #[test]
    fn a_note_label_shows_the_first_line_shortened() {
        assert_eq!(note_label("", 2), format!("{} 3", t("note.slot")));
        assert_eq!(note_label("first\nsecond", 0), format!("{} 1 · first", t("note.slot")));
        let long = "一二三四五六七八九十一二三四五六七八九十";
        assert!(note_label(long, 0).chars().count() < long.chars().count() + 8);
    }
}
