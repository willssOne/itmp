//! The smart playlist editor: a name, presets, match all/any rules, sort and limit. Rules are
//! edited with chips only (no free text), so the sheet stays small and works at 900 px wide.

use super::{style::*, Player};
use crate::{
    smart::{self, Field, Rule, SmartRules, Sort},
    InputMode,
};
use gpui::{div, hsla, prelude::*, px, AnyElement, Context, SharedString, Window};

/// The most rules one smart playlist holds.
const MAX_RULES: usize = 4;
/// Song counts the limit chip steps through (None = no limit).
const LIMITS: [Option<u32>; 5] = [None, Some(25), Some(50), Some(100), Some(200)];

/// A smart playlist being edited.
pub struct Draft {
    /// Index of the playlist being edited; None = a new one.
    pub editing: Option<usize>,
    pub rules: SmartRules,
}

fn next_field(f: Field) -> Field {
    let all = Field::ALL;
    let at = all.iter().position(|x| *x == f).unwrap_or(0);
    all[(at + 1) % all.len()]
}

fn next_sort(s: Sort) -> Sort {
    let at = Sort::ALL.iter().position(|x| *x == s).unwrap_or(0);
    Sort::ALL[(at + 1) % Sort::ALL.len()]
}

fn next_limit(l: Option<u32>) -> Option<u32> {
    let at = LIMITS.iter().position(|x| *x == l).unwrap_or(0);
    LIMITS[(at + 1) % LIMITS.len()]
}

/// The three chips of one rule: field, operator and value.
fn rule_chips(r: &Rule) -> (String, String, String) {
    match r.field {
        Field::Loved => ("Loved".into(), "is".into(), if r.value != 0 { "yes".into() } else { "no".into() }),
        f => {
            let op = match r.op {
                smart::Op::AtLeast => "at least",
                smart::Op::AtMost => "at most",
                smart::Op::Is => "is",
            };
            (f.label().into(), op.into(), r.value.to_string())
        }
    }
}

impl Player {
    /// Opens the editor for a new smart playlist, or for playlist `editing`.
    pub(super) fn open_smart_editor(&mut self, editing: Option<usize>, cx: &mut Context<Self>) {
        self.ctx_menu = None;
        let (name, rules) = editing
            .and_then(|i| self.eng.lib.playlists.get(i))
            .map(|p| (p.name.clone(), p.smart.clone().unwrap_or_default()))
            .unwrap_or_else(|| {
                let start = SmartRules { rules: vec![Rule::new(Field::Loved)], ..Default::default() };
                (String::new(), start)
            });
        self.smart_name.update(cx, |t, cx| t.set_text(name, cx));
        self.smart_draft = Some(Draft { editing, rules });
        self.eng.input_mode = InputMode::SmartPlaylist;
        cx.notify();
    }

    fn edit_smart_rules(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut SmartRules)) {
        if let Some(d) = self.smart_draft.as_mut() {
            f(&mut d.rules);
        }
        cx.notify();
    }

    fn save_smart_draft(&mut self, cx: &mut Context<Self>) {
        let name = self.smart_name.read(cx).text();
        let Some(draft) = self.smart_draft.take() else { return };
        if self.eng.save_smart_playlist(draft.editing, &name, draft.rules.clone()) {
            self.close_modal(cx);
        } else {
            self.smart_draft = Some(draft);
            cx.notify();
        }
    }

    pub(super) fn render_smart_sheet(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(draft) = self.smart_draft.as_ref() else { return div().into_any_element() };
        let rules = draft.rules.clone();
        let editing = draft.editing.is_some();
        let now = crate::cache::now_ts();
        let count = smart::evaluate(&self.eng.lib.entries, &rules, now).len();

        let mut presets = div().flex().flex_wrap().gap(px(6.));
        for (i, name) in smart::PRESET_NAMES.iter().enumerate() {
            let label = smart::preset(name).map_or(*name, |p| p.0);
            presets = presets.child(chip(("smart-preset", i), label, false).on_click(cx.listener(move |this, _, _, cx| {
                if let Some((label, start)) = smart::preset(smart::PRESET_NAMES[i]) {
                    this.edit_smart_rules(cx, |r| *r = start);
                    if this.smart_name.read(cx).text().trim().is_empty() {
                        this.smart_name.update(cx, |t, cx| t.set_text(label, cx));
                    }
                }
            })));
        }

        let mut rule_rows = div().flex().flex_col().gap(px(8.));
        for (i, r) in rules.rules.iter().enumerate() {
            let (field, op, value) = rule_chips(r);
            let flip = r.field != Field::Loved;
            let row = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(chip(("smart-field", i), field, true).on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_smart_rules(cx, |s| {
                        if let Some(r) = s.rules.get_mut(i) {
                            *r = Rule::new(next_field(r.field));
                        }
                    });
                })))
                .child(chip(("smart-op", i), op, flip).on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_smart_rules(cx, |s| {
                        if let Some(r) = s.rules.get_mut(i) {
                            *r = r.flip_op();
                        }
                    });
                })))
                .child(chip(("smart-value", i), value, true).on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_smart_rules(cx, |s| {
                        if let Some(r) = s.rules.get_mut(i) {
                            *r = r.next_value();
                        }
                    });
                })))
                .child(div().flex_1())
                .child(icon_button(("smart-del", i), "x", 12., text3()).on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_smart_rules(cx, |s| {
                        if i < s.rules.len() {
                            s.rules.remove(i);
                        }
                    });
                })));
            rule_rows = rule_rows.child(row);
        }
        let can_add = rules.rules.len() < MAX_RULES;
        let add = soft_button("smart-add", Some("plus"), "Add rule")
            .when(can_add, |d| {
                d.on_click(cx.listener(|this, _, _, cx| {
                    this.edit_smart_rules(cx, |s| {
                        let next = s.rules.last().map(|r| next_field(r.field)).unwrap_or(Field::Loved);
                        s.rules.push(Rule::new(next));
                    });
                }))
            })
            .when(!can_add, |d| d.opacity(0.4));

        let all_on = rules.match_all;
        let limit_label = rules.limit.map_or("none".to_string(), |n| n.to_string());
        let footer = div()
            .flex_none()
            .px(px(22.))
            .pt(px(12.))
            .pb(px(18.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(text2())
                    .child(SharedString::from(format!("{count} {} now", if count == 1 { "song" } else { "songs" }))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(soft_button("smart-cancel", None, "Cancel").on_click(cx.listener(|this, _, _, cx| this.close_modal(cx))))
                    .child(
                        pill_button("smart-save", "sparkles", if editing { "Save" } else { "Create" }, true)
                            .on_click(cx.listener(|this, _, _, cx| this.save_smart_draft(cx))),
                    ),
            );

        let head = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(14.))
            .px(px(22.))
            .pt(px(22.))
            .pb(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon("sparkles").size(px(18.)).text_color(accent_h()))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(17.)).font_weight(gpui::FontWeight::SEMIBOLD).child(if editing { "Edit Smart Playlist" } else { "New Smart Playlist" }))
                    .child(icon_button("smart-x", "x", 14., text3()).on_click(cx.listener(|this, _, _, cx| this.close_modal(cx)))),
            )
            .child(
                div()
                    .h(px(36.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .bg(hsla(0., 0., 1., 0.07))
                    .border_1()
                    .border_color(separator())
                    .child(div().flex_1().min_w_0().text_size(px(14.)).child(self.smart_name.clone())),
            );
        let body = div()
            .id("smart-scroll")
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(14.))
            .px(px(22.))
            .pb(px(4.))
            .child(section_label("Start from"))
            .child(presets)
            .child(section_label("Songs that match"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(segment("smart-all", "All rules", all_on).on_click(cx.listener(|this, _, _, cx| {
                        this.edit_smart_rules(cx, |s| s.match_all = true);
                    })))
                    .child(segment("smart-any", "Any rule", !all_on).on_click(cx.listener(|this, _, _, cx| {
                        this.edit_smart_rules(cx, |s| s.match_all = false);
                    }))),
            )
            .child(rule_rows)
            .child(div().flex().items_center().gap(px(8.)).child(add))
            .child(section_label("Then"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(chip("smart-sort", format!("Sort · {}", rules.sort.label()), true).on_click(cx.listener(|this, _, _, cx| {
                        this.edit_smart_rules(cx, |s| s.sort = next_sort(s.sort));
                    })))
                    .child(chip("smart-limit", format!("Limit · {limit_label}"), rules.limit.is_some()).on_click(cx.listener(|this, _, _, cx| {
                        this.edit_smart_rules(cx, |s| s.limit = next_limit(s.limit));
                    }))),
            );

        let sheet = Self::sheet(560.).max_h(Self::sheet_room(window)).flex().flex_col().child(head).child(body).child(footer);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(self.scrim("smart-scrim", cx, |p, cx| p.close_modal(cx)))
            .child(self.centered(super::pop_in(sheet, ("smart-in", self.modal_epoch), 240), "smart-sheet"))
            .into_any_element()
    }
}
