//! Answer markdown drawn from [`StreamDoc`]'s cached blocks, keeping completed paragraphs and
//! blocks incrementally rendered with zero-dependency syntax highlighting, slim code headers, and
//! unbloated hover-only table actions.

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
    syntax::highlight_code,
    theme::{MONO, Palette, radius, text},
};

fn parse_local_file_target(raw: &str) -> Option<(String, Option<usize>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("mailto:")
    {
        return None;
    }
    let without_scheme = if let Some(rest) = trimmed.strip_prefix("file:///") {
        rest.to_owned()
    } else if let Some(rest) = trimmed.strip_prefix("file://") {
        rest.to_owned()
    } else if trimmed.contains("://") {
        return None;
    } else {
        trimmed.to_owned()
    };

    if let Some((path, frag)) = without_scheme.rsplit_once("#L")
        && let Ok(line) = frag.split('-').next().unwrap_or("").parse::<usize>()
    {
        return Some((path.to_owned(), Some(line)));
    }
    if let Some((path, line_s)) = without_scheme.rsplit_once(':')
        && line_s.chars().all(|c| c.is_ascii_digit())
        && !line_s.is_empty()
        && let Ok(line) = line_s.parse::<usize>()
    {
        return Some((path.to_owned(), Some(line)));
    }
    Some((without_scheme, None))
}

fn format_csv_table(head: &[String], rows: &[Vec<String>]) -> String {
    let esc = |cell: &str| {
        if cell.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", cell.replace('"', "\"\""))
        } else {
            cell.to_owned()
        }
    };
    let mut out = String::new();
    out.push_str(&head.iter().map(|c| esc(c)).collect::<Vec<_>>().join(","));
    for row in rows {
        out.push('\n');
        out.push_str(&row.iter().map(|c| esc(c)).collect::<Vec<_>>().join(","));
    }
    out
}

fn runs_el(
    p: Palette,
    id: SharedString,
    runs: &[Inline],
    on_open_file: Option<Rc<dyn Fn(String, Option<usize>, &mut Window, &mut App)>>,
) -> AnyElement {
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
        .on_click(ranges, move |index, window, cx| {
            let url = &urls[index];
            if url.starts_with("http://") || url.starts_with("https://") {
                cx.open_url(url);
            } else if let Some((path, line)) = parse_local_file_target(url)
                && let Some(cb) = &on_open_file
            {
                cb(path, line, window, cx);
            }
        })
        .into_any_element()
}

pub struct CodeBlockActions {
    pub feedback_label: Rc<dyn Fn(&str) -> Option<String>>,
    pub on_copy: Rc<dyn Fn(String, String, &mut App)>,
    pub on_export: Rc<dyn Fn(String, String, String, &mut Window, &mut App)>,
    pub is_code_expanded: Option<Rc<dyn Fn(&str) -> bool>>,
    pub on_toggle_code_fold: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_open_file: Option<Rc<dyn Fn(String, Option<usize>, &mut Window, &mut App)>>,
}

const CODE_FOLD_LINES: usize = 16;

fn block_el(
    p: Palette,
    key: &str,
    k: usize,
    block: &Block,
    actions: Option<&CodeBlockActions>,
) -> AnyElement {
    let id = |suffix: &str| SharedString::from(format!("{key}-{k}{suffix}"));
    let open_file_cb = || actions.and_then(|a| a.on_open_file.clone());
    match block {
        Block::Heading(level, runs) => div()
            .pt(px(if k == 0 { 0. } else { 6. }))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(match level {
                1 => 20.,
                2 => 17.,
                _ => text::BODY,
            }))
            .child(runs_el(p, id("h"), runs, open_file_cb()))
            .into_any_element(),
        Block::Para(runs) => div()
            .child(runs_el(p, id("p"), runs, open_file_cb()))
            .into_any_element(),
        Block::Quote(runs) => div()
            .pl(px(12.))
            .border_l_2()
            .border_color(p.border)
            .text_color(p.muted)
            .child(runs_el(p, id("q"), runs, open_file_cb()))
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
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(runs_el(p, id(&format!("l{i}")), item, open_file_cb())),
                    )
            }))
            .into_any_element(),
        Block::Code { lang, text: body, open } => {
            let copy = body.clone();
            let export_lang = lang.clone();
            let export_body = body.clone();
            let copy_key = format!("{key}-{k}-code-copy");
            let export_key = format!("{key}-{k}-code-export");
            let fold_key = format!("{key}-{k}-code-fold");
            let copy_feedback = actions.and_then(|a| (a.feedback_label)(&copy_key));
            let export_feedback = actions.and_then(|a| (a.feedback_label)(&export_key));
            let on_copy_cb = actions.map(|a| Rc::clone(&a.on_copy));
            let on_export_cb = actions.map(|a| Rc::clone(&a.on_export));
            let lines: Vec<&str> = body.lines().collect();
            let total_lines = lines.len();
            let can_fold = !*open
                && total_lines > CODE_FOLD_LINES
                && actions.and_then(|a| a.on_toggle_code_fold.as_ref()).is_some();
            let is_expanded = actions
                .and_then(|a| a.is_code_expanded.as_ref())
                .is_none_or(|f| f(&fold_key));
            let visible_count = if can_fold && !is_expanded {
                CODE_FOLD_LINES
            } else {
                total_lines
            };
            let on_toggle_fold = actions.and_then(|a| a.on_toggle_code_fold.clone());
            let code_group: SharedString = id("code-grp");
            div()
                .flex()
                .flex_col()
                .group(code_group.clone())
                .rounded(px(radius::ROW))
                .overflow_hidden()
                .bg(p.strip)
                .border_1()
                .border_color(p.hairline)
                .child(
                    div()
                        .h(px(30.))
                        .pl(px(12.))
                        .pr(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.subtle)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(if lang.is_empty() { "code".to_owned() } else { lang.clone() }),
                        )
                        .when(*open, |bar| {
                            bar.child(
                                div()
                                    .text_color(p.subtle)
                                    .child("Writing…"),
                            )
                        })
                        .when(!open, |bar| {
                            let export_icon = if export_feedback.is_some() { "check" } else { "download" };
                            let copy_icon = if copy_feedback.is_some() { "check" } else { "copy" };
                            let export_fg = if export_feedback.is_some() { p.fg } else { p.subtle };
                            let copy_fg = if copy_feedback.is_some() { p.fg } else { p.subtle };
                            let fb_active = copy_feedback.is_some() || export_feedback.is_some();
                            bar.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .opacity(if fb_active { 1. } else { 0.72 })
                                    .group_hover(code_group.clone(), |b| b.opacity(1.))
                                    .when_some(on_export_cb, |b, on_export| {
                                        b.child(
                                            div()
                                                .id(ElementId::Name(id("export")))
                                                .size(px(22.))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(5.))
                                                .hover(|btn| btn.bg(p.hover))
                                                .cursor_pointer()
                                                .tooltip(crate::shell::tooltip(
                                                    p,
                                                    export_feedback.clone().unwrap_or_else(|| "Save code to file".into()),
                                                ))
                                                .child(icon(export_icon, 13., export_fg))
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
                                            .size(px(22.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(5.))
                                            .hover(|btn| btn.bg(p.hover))
                                            .cursor_pointer()
                                            .tooltip(crate::shell::tooltip(
                                                p,
                                                copy_feedback.clone().unwrap_or_else(|| "Copy code".into()),
                                            ))
                                            .child(icon(copy_icon, 13., copy_fg))
                                            .on_click(move |_, _, cx| {
                                                if let Some(cb) = &on_copy_cb {
                                                    cb(copy_key.clone(), copy.clone(), cx);
                                                } else {
                                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                                }
                                            }),
                                    ),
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
                        .children(lines.into_iter().take(visible_count).map(|line| {
                            if line.is_empty() {
                                div().child(" ").into_any_element()
                            } else {
                                div()
                                    .child(highlight_code(lang, line, &p.syntax))
                                    .into_any_element()
                            }
                        })),
                )
                .when(can_fold, |card| {
                    let toggle_cb = on_toggle_fold.clone();
                    let label = if is_expanded {
                        "Show less".to_owned()
                    } else {
                        format!("Show all {total_lines} lines")
                    };
                    let chev = if is_expanded { "chevron-down" } else { "chevron-right" };
                    card.child(
                        div()
                            .id(ElementId::Name(id("fold")))
                            .h(px(26.))
                            .px(px(12.))
                            .border_t_1()
                            .border_color(p.hairline)
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(5.))
                            .text_size(px(text::FOOTNOTE))
                            .text_color(p.subtle)
                            .hover(|b| b.bg(p.hover).text_color(p.fg))
                            .cursor_pointer()
                            .child(icon(chev, 12., p.subtle))
                            .child(label)
                            .on_click(move |_, window, cx| {
                                if let Some(cb) = &toggle_cb {
                                    cb(fold_key.clone(), window, cx);
                                }
                            }),
                    )
                })
                .into_any_element()
        }
        Block::Rule => div().my(px(4.)).h(px(1.)).bg(p.hairline).into_any_element(),
        Block::Table(head, rows) => {
            let table_key = format!("tbl-copy-{key}-{k}");
            let csv_key = format!("tbl-csv-{key}-{k}");
            let copy_feedback = actions.and_then(|a| (a.feedback_label)(&table_key));
            let csv_feedback = actions.and_then(|a| (a.feedback_label)(&csv_key));
            let on_copy_cb = actions.map(|a| Rc::clone(&a.on_copy));
            let on_export_cb = actions.map(|a| Rc::clone(&a.on_export));
            let copy_icon = if copy_feedback.is_some() { "check" } else { "copy" };
            let csv_icon = if csv_feedback.is_some() { "check" } else { "download" };
            let copy_fg = if copy_feedback.is_some() { p.fg } else { p.subtle };
            let csv_fg = if csv_feedback.is_some() { p.fg } else { p.subtle };
            let md = crate::strip::format_markdown_table(&crate::strip::PastedTable {
                headers: head.clone(),
                rows: rows.clone(),
                raw: String::new(),
            });
            let csv = format_csv_table(head, rows);
            let tbl_group: SharedString = id("tbl-grp");
            let fb_active = copy_feedback.is_some() || csv_feedback.is_some();
            div()
                .relative()
                .group(tbl_group.clone())
                .flex()
                .flex_col()
                .rounded(px(radius::ROW))
                .overflow_hidden()
                .border_1()
                .border_color(p.hairline)
                .text_size(px(text::UI))
                .child(
                    div()
                        .flex()
                        .pr(px(52.))
                        .bg(p.strip)
                        .font_weight(FontWeight::SEMIBOLD)
                        .children(head.iter().enumerate().map(|(c, cell)| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .px(px(12.))
                                .py(px(8.))
                                .child(runs_el(
                                    p,
                                    format!("{key}-{k}-th-{c}").into(),
                                    &prime_ui_core::chat::markdown::inline(cell),
                                    open_file_cb(),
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
                                .px(px(12.))
                                .py(px(8.))
                                .child(runs_el(
                                    p,
                                    format!("{key}-{k}-td-{r}-{c}").into(),
                                    &prime_ui_core::chat::markdown::inline(cell),
                                    open_file_cb(),
                                ))
                        }))
                }))
                .child(
                    div()
                        .absolute()
                        .top(px(5.))
                        .right(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .p(px(2.))
                        .rounded(px(6.))
                        .bg(p.raised)
                        .border_1()
                        .border_color(p.hairline)
                        .opacity(if fb_active { 1. } else { 0. })
                        .group_hover(tbl_group, |b| b.opacity(1.))
                        .child(
                            div()
                                .id(ElementId::Name(id("tbl-copy")))
                                .size(px(22.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .hover(|b| b.bg(p.hover))
                                .cursor_pointer()
                                .tooltip(crate::shell::tooltip(
                                    p,
                                    copy_feedback.clone().unwrap_or_else(|| "Copy Markdown table".into()),
                                ))
                                .child(icon(copy_icon, 12., copy_fg))
                                .on_click(move |_, _, cx| {
                                    if let Some(cb) = &on_copy_cb {
                                        cb(table_key.clone(), md.clone(), cx);
                                    } else {
                                        cx.write_to_clipboard(ClipboardItem::new_string(md.clone()));
                                    }
                                }),
                        )
                        .when_some(on_export_cb, |bar, on_export| {
                            bar.child(
                                div()
                                    .id(ElementId::Name(id("tbl-csv")))
                                    .size(px(22.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.))
                                    .hover(|b| b.bg(p.hover))
                                    .cursor_pointer()
                                    .tooltip(crate::shell::tooltip(
                                        p,
                                        csv_feedback.clone().unwrap_or_else(|| "Export CSV".into()),
                                    ))
                                    .child(icon(csv_icon, 12., csv_fg))
                                    .on_click(move |_, window, cx| {
                                        on_export(csv_key.clone(), "csv".into(), csv.clone(), window, cx);
                                    }),
                            )
                        }),
                )
                .into_any_element()
        }
    }
}

/// Renders compact muted Markdown for readable model reasoning blocks.
pub fn thought_markdown(key: &str, text: &str, p: Palette) -> gpui::Div {
    let blocks = prime_ui_core::chat::markdown::parse(text);
    div()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(px(6.))
        .text_size(px(text::SMALL))
        .line_height(px(19.))
        .text_color(p.muted)
        .children(
            blocks
                .iter()
                .enumerate()
                .map(|(k, b)| block_el(p, key, k, b, None)),
        )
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
