//! Answer markdown, drawn from a [`StreamDoc`]'s cached blocks. Same block set and look as
//! The kit's `MarkdownEl`, but: it never re-parses (the doc did that incrementally), paragraphs are
//! one `StyledText` so they flow and wrap like text, links open in the browser, ids are unique per
//! answer, sizes follow the app's text scale, and code blocks get a copy button.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClipboardItem, ElementId, FontStyle, FontWeight, HighlightStyle,
    InteractiveText, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    StyledText, UnderlineStyle, Window, div, prelude::*, px,
};
use prime_ui_core::chat::markdown::{Block, Inline};

use crate::{
    assets::icon,
    stream::{RunStyle, StreamDoc, inline_runs},
    theme::{MONO, Palette, radius, text},
};

fn runs_el(p: Palette, id: SharedString, runs: &[Inline]) -> AnyElement {
    let flat = inline_runs(runs);
    let highlights: Vec<_> = flat
        .styles
        .iter()
        .map(|(range, style)| {
            let style = match style {
                RunStyle::Bold => HighlightStyle {
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..HighlightStyle::default()
                },
                RunStyle::Italic => HighlightStyle {
                    font_style: Some(FontStyle::Italic),
                    ..HighlightStyle::default()
                },
                RunStyle::Code => HighlightStyle {
                    background_color: Some(p.code_inline_bg),
                    ..HighlightStyle::default()
                },
                RunStyle::Link => HighlightStyle {
                    color: Some(p.link),
                    underline: Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(p.link),
                        wavy: false,
                    }),
                    ..HighlightStyle::default()
                },
            };
            (range.clone(), style)
        })
        .collect();
    let styled = StyledText::new(flat.text).with_highlights(highlights);
    if flat.links.is_empty() {
        return styled.into_any_element();
    }
    let (ranges, urls): (Vec<_>, Vec<_>) = flat.links.into_iter().unzip();
    InteractiveText::new(ElementId::Name(id), styled)
        .on_click(ranges, move |index, _, cx| cx.open_url(&urls[index]))
        .into_any_element()
}

pub struct CodeBlockActions {
    pub feedback_label: Rc<dyn Fn(&str) -> Option<String>>,
    pub on_copy: Rc<dyn Fn(String, String, &mut App)>,
    pub on_export: Rc<dyn Fn(String, String, String, &mut Window, &mut App)>,
}

fn block_el(
    p: Palette,
    key: &str,
    k: usize,
    block: &Block,
    actions: Option<&CodeBlockActions>,
) -> AnyElement {
    let id = |suffix: &str| SharedString::from(format!("{key}-{k}{suffix}"));
    match block {
        Block::Heading(level, runs) => div()
            .pt(px(if k == 0 { 0. } else { 6. }))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(match level {
                1 => 20.,
                2 => 17.,
                _ => text::BODY,
            }))
            .child(runs_el(p, id("h"), runs))
            .into_any_element(),
        Block::Para(runs) => div().child(runs_el(p, id("p"), runs)).into_any_element(),
        Block::Quote(runs) => div()
            .pl(px(12.))
            .border_l_2()
            .border_color(p.border)
            .text_color(p.muted)
            .child(runs_el(p, id("q"), runs))
            .into_any_element(),
        Block::List(ordered, items) => div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(items.iter().enumerate().map(|(i, item)| {
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(18.))
                            .text_color(p.muted)
                            .child(if *ordered { format!("{}.", i + 1) } else { "•".into() }),
                    )
                    .child(div().flex_1().min_w_0().child(runs_el(p, id(&format!("l{i}")), item)))
            }))
            .into_any_element(),
        Block::Code { lang, text: body, open } => {
            let copy = body.clone();
            let export_lang = lang.clone();
            let export_body = body.clone();
            let copy_key = format!("{key}-{k}-code-copy");
            let export_key = format!("{key}-{k}-code-export");
            let copy_feedback = actions.and_then(|a| (a.feedback_label)(&copy_key));
            let export_feedback = actions.and_then(|a| (a.feedback_label)(&export_key));
            let on_copy_cb = actions.map(|a| Rc::clone(&a.on_copy));
            let on_export_cb = actions.map(|a| Rc::clone(&a.on_export));
            div()
                .flex()
                .flex_col()
                .rounded(px(radius::ROW))
                .bg(p.strip)
                .border_1()
                .border_color(p.hairline)
                .child(
                    div()
                        .h(px(30.))
                        .pl(px(12.))
                        .pr(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.subtle)
                        .child(div().flex_1().child(if lang.is_empty() { "code".to_owned() } else { lang.clone() }))
                        .when(!open, |bar| {
                            let export_label = export_feedback.as_deref().unwrap_or("Export");
                            let copy_label = copy_feedback.as_deref().unwrap_or("Copy");
                            let export_icon = if export_feedback.is_some() { "check" } else { "download" };
                            let copy_icon = if copy_feedback.is_some() { "check" } else { "copy" };
                            let export_fg = if export_feedback.is_some() { p.fg } else { p.subtle };
                            let copy_fg = if copy_feedback.is_some() { p.fg } else { p.subtle };
                            bar.when_some(on_export_cb, |bar, on_export| {
                                bar.child(
                                    div()
                                        .id(ElementId::Name(id("export")))
                                        .h(px(22.))
                                        .px(px(6.))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .rounded(px(5.))
                                        .text_color(export_fg)
                                        .hover(|b| b.bg(p.hover).text_color(p.fg))
                                        .cursor_pointer()
                                        .child(icon(export_icon, 12., export_fg))
                                        .child(export_label.to_owned())
                                        .on_click(move |_, window, cx| {
                                            on_export(
                                                export_key.clone(),
                                                export_lang.clone(),
                                                export_body.clone(),
                                                window,
                                                cx,
                                            )
                                        }),
                                )
                            })
                            .child(
                                div()
                                    .id(ElementId::Name(id("copy")))
                                    .h(px(22.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .rounded(px(5.))
                                    .text_color(copy_fg)
                                    .hover(|b| b.bg(p.hover).text_color(p.fg))
                                    .cursor_pointer()
                                    .child(icon(copy_icon, 12., copy_fg))
                                    .child(copy_label.to_owned())
                                    .on_click(move |_, _, cx| {
                                        if let Some(cb) = &on_copy_cb {
                                            cb(copy_key.clone(), copy.clone(), cx);
                                        } else {
                                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                        }
                                    }),
                            )
                        }),
                )
                .child(
                    div()
                        .px(px(12.))
                        .pb(px(10.))
                        .font_family(MONO)
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .children(body.lines().map(|line| div().child(if line.is_empty() { " ".to_owned() } else { line.to_owned() }))),
                )
                .into_any_element()
        }
        Block::Rule => div().my(px(4.)).h(px(1.)).bg(p.hairline).into_any_element(),
        Block::Table(head, rows) => {
            let table_key = format!("tbl-copy-{key}-{k}");
            let copy_feedback = actions.and_then(|a| (a.feedback_label)(&table_key));
            let on_copy_cb = actions.map(|a| Rc::clone(&a.on_copy));
            let copy_label = copy_feedback.as_deref().unwrap_or("Copy");
            let copy_icon = if copy_feedback.is_some() { "check" } else { "copy" };
            let copy_fg = if copy_feedback.is_some() { p.fg } else { p.subtle };
            let md = crate::strip::format_markdown_table(&crate::strip::PastedTable {
                headers: head.clone(),
                rows: rows.clone(),
                raw: String::new(),
            });
            div()
                .flex()
                .flex_col()
                .rounded(px(radius::ROW))
                .overflow_hidden()
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .text_size(px(text::UI))
                .child(
                    div()
                        .h(px(28.))
                        .pl(px(10.))
                        .pr(px(6.))
                        .bg(p.raised)
                        .border_b_1()
                        .border_color(p.hairline)
                        .flex()
                        .items_center()
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.subtle)
                        .child(div().flex_1().child(format!("table · {}×{}", rows.len(), head.len())))
                        .child(
                            div()
                                .id(ElementId::Name(id("tbl-copy")))
                                .h(px(22.))
                                .px(px(6.))
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .rounded(px(5.))
                                .text_color(copy_fg)
                                .hover(|b| b.bg(p.hover).text_color(p.fg))
                                .cursor_pointer()
                                .child(icon(copy_icon, 12., copy_fg))
                                .child(copy_label.to_owned())
                                .on_click(move |_, _, cx| {
                                    if let Some(cb) = &on_copy_cb {
                                        cb(table_key.clone(), md.clone(), cx);
                                    } else {
                                        cx.write_to_clipboard(ClipboardItem::new_string(md.clone()));
                                    }
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .bg(p.raised)
                        .font_weight(FontWeight::SEMIBOLD)
                        .children(head.iter().enumerate().map(|(c, cell)| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .px(px(10.))
                                .py(px(6.))
                                .child(runs_el(
                                    p,
                                    format!("{key}-{k}-th-{c}").into(),
                                    &prime_ui_core::chat::markdown::inline(cell),
                                ))
                        })),
                )
                .children(rows.iter().enumerate().map(|(r, row)| {
                    div()
                        .flex()
                        .border_t_1()
                        .border_color(p.hairline)
                        .children(row.iter().enumerate().map(|(c, cell)| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .px(px(10.))
                                .py(px(6.))
                                .child(runs_el(
                                    p,
                                    format!("{key}-{k}-td-{r}-{c}").into(),
                                    &prime_ui_core::chat::markdown::inline(cell),
                                ))
                        }))
                }))
                .into_any_element()
        }
    }
}

/// An answer's blocks with code-block Copy / Export file action handlers and live feedback labels.
pub fn answer_with_actions(
    p: Palette,
    key: &str,
    doc: &StreamDoc,
    actions: Option<&CodeBlockActions>,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .text_size(px(text::BODY))
        .line_height(px(24.))
        .text_color(p.fg)
        .children(
            doc.blocks()
                .enumerate()
                .map(|(k, block)| block_el(p, key, k, block, actions)),
        )
}
