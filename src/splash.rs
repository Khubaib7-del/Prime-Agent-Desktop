//! The Prime Agent butterfly over its animated "lab field", and the working pulse.
//!
//! Both are ports of Prime Agent's terminal UI (github.com/PrimeIntellect-ai/prime-agent):
//!
//! - **Lab field** (`crates/pa-tui/src/onboarding.rs`, `draw_field`; TS original
//!   `prime-onboarding-splash.ts`). The first-run screen draws the compact 7-row butterfly at
//!   column 5 over a field that advances one frame every 120 ms: sparse ambient dots from a hash,
//!   a diamond contour wave drifting right, a horizon of dashes, scan columns trailing the mark to
//!   its right, and three particle traces (dots, bullets, diamonds) riding a triangle wave. The
//!   butterfly itself never moves; the field moves around it.
//! - **Working pulse** (`crates/pa-tui/src/chat.rs`, `WORKING_ICON_FRAMES`): ◇ ◈ ◆ ◈ every 250 ms,
//!   the shared "still working" marker on running agents, tools and subagents.
//!
//! [`field`] reproduces `draw_field` cell for cell (the tests compare it with the TUI output).
//! The GPUI side draws each cell as a small vector shape instead of a terminal glyph, so nothing
//! depends on which fonts Windows has, and puts the vector butterfly in the mark's quiet zone.
//! With reduced motion the field is drawn once, still, and the pulse stays on ◆.

use gpui::{Hsla, IntoElement, ParentElement, Styled, div, px, rgb, svg};

use crate::theme::Palette;

/// The TUI's onboarding tick.
pub const FRAME_MS: u64 = 120;
/// The TUI's working-icon interval.
pub const PULSE_MS: u64 = 250;
/// The compact butterfly's footprint in the TUI, in cells, and its left indent.
pub const LOGO_COLS: usize = 22;
pub const LOGO_ROWS: usize = 7;
pub const LOGO_INDENT: usize = 5;
/// One terminal cell on screen (the TUI's 1:2 cell).
pub const CELL_W: f32 = 8.;
pub const CELL_H: f32 = 16.;

/// The theme colour a cell takes (`ThemeColor` in the TUI).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Dim,
    BorderMuted,
    Accent,
    Link,
    Warning,
}

/// What a cell draws; `ch` gives the TUI character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// `·`
    Dot,
    /// `•`
    Bullet,
    /// `◆`
    Diamond,
    /// `─`
    Dash,
    /// `╌`
    DashedDash,
    /// `┃`
    Bar,
    /// `▎`
    ThinBar,
}

impl Glyph {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn ch(self) -> char {
        match self {
            Glyph::Dot => '·',
            Glyph::Bullet => '•',
            Glyph::Diamond => '◆',
            Glyph::Dash => '─',
            Glyph::DashedDash => '╌',
            Glyph::Bar => '┃',
            Glyph::ThinBar => '▎',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub glyph: Glyph,
    pub tone: Tone,
    priority: u8,
}

fn put(canvas: &mut [Vec<Option<Cell>>], x: usize, y: usize, glyph: Glyph, tone: Tone, priority: u8) {
    if y >= canvas.len() || x >= canvas[y].len() {
        return;
    }
    if canvas[y][x].is_some_and(|cell| cell.priority > priority) {
        return;
    }
    canvas[y][x] = Some(Cell { glyph, tone, priority });
}

/// The field `width` cells wide and `height` rows tall at `frame`, with the mark's quiet zone at
/// `LOGO_INDENT..LOGO_INDENT + LOGO_COLS` (rows `0..height`). A port of the TUI's `draw_field`.
pub fn field(width: usize, height: usize, frame: u64) -> Vec<Vec<Option<Cell>>> {
    let mut canvas: Vec<Vec<Option<Cell>>> = vec![vec![None; width]; height];
    if width == 0 || height == 0 {
        return canvas;
    }
    let quiet = (LOGO_INDENT, LOGO_INDENT + LOGO_COLS - 1, 0usize, height - 1);
    let inside = |x: usize, y: usize| x >= quiet.0 && x <= quiet.1 && y >= quiet.2 && y <= quiet.3;
    let f = frame as usize;
    for y in 0..height {
        for x in 0..width {
            let hash = (x * 37 + y * 53 + f * 11 + x * y * 3) % 101;
            if hash < 3 {
                put(&mut canvas, x, y, Glyph::Dot, Tone::Dim, 1);
            }
            let center_x = width * 36 / 100;
            let center_y = height * 54 / 100;
            let contour = (x as i64 - center_x as i64).abs()
                + (y as i64 - center_y as i64).abs() * 4
                + (x / 6) as i64
                - frame as i64;
            if x < width * 82 / 100 && contour.rem_euclid(24) == 12 {
                let glyph = if (x + y) % 5 == 0 { Glyph::DashedDash } else { Glyph::Dot };
                put(&mut canvas, x, y, glyph, Tone::BorderMuted, 2);
            }
            let horizon_y = height * 58 / 100;
            if y == horizon_y && x % 2 == 0 && (x + f) % 13 < 2 {
                let tone = if (x + f) % 3 == 0 { Tone::Accent } else { Tone::Dim };
                put(&mut canvas, x, y, Glyph::Dash, tone, 3);
            }
            if x >= quiet.0 && !inside(x, y) && x % 4 == 0 {
                let scan_index = x / 4;
                let segment = (y + scan_index * 2 + f / 2) % 6;
                if y > 0 && y < height - 1 && segment < 2 {
                    let glyph = if (scan_index + y) % 4 == 0 { Glyph::Bar } else { Glyph::ThinBar };
                    put(&mut canvas, x, y, glyph, Tone::Link, 4);
                }
            }
        }
    }
    for trace in 0..3usize {
        let base = match trace {
            0 => height * 30 / 100,
            1 => height * 49 / 100,
            _ => height * 72 / 100,
        };
        for x in 0..width {
            let mut wave = (x * 2 + f + trace * 7) % 16;
            if wave > 7 {
                wave = 15 - wave;
            }
            // `Math.trunc((wave - 3) / 2)` in the TS original: keep the signed division.
            let y = (base as i64 + (wave as i64 - 3) / 2).max(0) as usize;
            if (x + f + trace * 13) % 41 == 0 {
                put(&mut canvas, x, y, Glyph::Diamond, Tone::Warning, 6);
            } else if (x + f) % 12 == 0 {
                put(&mut canvas, x, y, Glyph::Bullet, Tone::Accent, 6);
            } else {
                put(&mut canvas, x, y, Glyph::Dot, Tone::Accent, 3);
            }
        }
    }
    canvas
}

/// The working pulse frame at `ms`: 0 ◇, 1 ◈, 2 ◆, 3 ◈.
pub fn pulse_frame(ms: u64, reduced_motion: bool) -> usize {
    if reduced_motion {
        2
    } else {
        ((ms / PULSE_MS) % 4) as usize
    }
}

/// The field frame at `ms` (frame 0 when motion is reduced).
pub fn field_frame(ms: u64, reduced_motion: bool) -> u64 {
    if reduced_motion { 0 } else { ms / FRAME_MS }
}

/// The TUI's tone colours: the `prime` theme in dark, `light` in light.
fn tone_color(tone: Tone, dark: bool) -> Hsla {
    let hex = match (tone, dark) {
        (Tone::Dim, true) => 0x71717a,
        (Tone::BorderMuted, true) => 0x52525b,
        (Tone::Accent, true) => 0x7c6faf,
        (Tone::Link, true) => 0x38bdf8,
        (Tone::Warning, true) => 0xf59e0b,
        (Tone::Dim, false) => 0x767676,
        (Tone::BorderMuted, false) => 0xb0b0b0,
        (Tone::Accent, false) => 0x5a8080,
        (Tone::Link, false) => 0x547da7,
        (Tone::Warning, false) => 0x9a7326,
    };
    rgb(hex).into()
}

fn cell_shape(glyph: Glyph, color: Hsla) -> gpui::Div {
    let centered = || div().size_full().flex().items_center().justify_center();
    match glyph {
        Glyph::Dot => centered().child(div().size(px(2.)).rounded_full().bg(color)),
        Glyph::Bullet => centered().child(div().size(px(4.)).rounded_full().bg(color)),
        Glyph::Diamond => centered().child(svg().path("brand/diamond.svg").size(px(7.)).text_color(color)),
        Glyph::Dash => centered().child(div().w_full().h(px(1.5)).bg(color)),
        Glyph::DashedDash => centered().child(div().w(px(5.)).h(px(1.5)).rounded_full().bg(color)),
        Glyph::Bar => div().size_full().flex().justify_center().child(div().w(px(2.)).h_full().bg(color)),
        Glyph::ThinBar => div().size_full().flex().child(div().w(px(2.)).h_full().bg(color)),
    }
}

/// The butterfly in its quiet zone over the field, `cols` cells wide.
pub fn lab_field(p: Palette, cols: usize, frame: u64) -> gpui::Div {
    let rows = LOGO_ROWS;
    let cells = field(cols, rows, frame);
    let mut band = div()
        .relative()
        .flex_none()
        .w(px(cols as f32 * CELL_W))
        .h(px(rows as f32 * CELL_H));
    for (y, row) in cells.iter().enumerate() {
        for (x, cell) in row.iter().enumerate() {
            if let Some(cell) = cell {
                band = band.child(
                    div()
                        .absolute()
                        .left(px(x as f32 * CELL_W))
                        .top(px(y as f32 * CELL_H))
                        .w(px(CELL_W))
                        .h(px(CELL_H))
                        .child(cell_shape(cell.glyph, tone_color(cell.tone, p.dark))),
                );
            }
        }
    }
    band.child(
        div()
            .absolute()
            .left(px(LOGO_INDENT as f32 * CELL_W))
            .top_0()
            .w(px(LOGO_COLS as f32 * CELL_W))
            .h(px(rows as f32 * CELL_H))
            .flex()
            .items_center()
            .justify_center()
            .child(crate::assets::prime_mark(rows as f32 * CELL_H * 0.78, p.fg)),
    )
}

/// The working pulse (◇ ◈ ◆ ◈) as a vector diamond, `size` px.
pub fn pulse(frame: usize, size: f32, color: Hsla) -> impl IntoElement {
    let path = match frame {
        0 => "brand/diamond-outline.svg",
        2 => "brand/diamond.svg",
        _ => "brand/diamond-dot.svg",
    };
    svg().path(path).size(px(size)).flex_none().text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(width: usize, frame: u64) -> Vec<String> {
        field(width, LOGO_ROWS, frame)
            .into_iter()
            .map(|row| row.into_iter().map(|c| c.map_or(' ', |c| c.glyph.ch())).collect())
            .collect()
    }

    /// Golden rows from the TUI's `draw_field` (the TS original run in node with the Rust port's
    /// `▎` scan glyph), quiet zone 5..=26.
    #[test]
    fn field_matches_the_tui_cell_for_cell() {
        assert_eq!(
            text(40, 0),
            [
                "·                                       ",
                "◆      ··  ··  ··      ·•    · ··   ▎  ·",
                " ·· ···· ·· •··  ······  ·· ◆·· ▎·· •·· ",
                "  ·· ··   ·· ··   ·· ···  ·· ·· ▎ ·· ·· ",
                "•·  · ····  • ─··· ··  ·•·─ ▎  ···  •  ·",
                "• ··   ·· ···  ◆· ··   ·• ··┃  ·· ··   ·",
                "    · ·     • ·     · ·     · ·     • · ",
            ]
        );
        assert_eq!(
            text(40, 7),
            [
                "        ·         ·         ·           ",
                "   ··•      ··   ·  ···     ┃•      ··  ",
                "····  · ····  · ·•··  · ····▎ ····◆·  · ",
                " ···   · ···   · •··   · ··· ··· ···┃  ·",
                "·   ·•· ·   ··· ·   ······  ·•· ·   ▎·· ",
                "   ··• · · ··· ·   ··◆··   ··• ·▎  ··· ·",
                "· ·     ◆ ·     · ·     · ·     · ·     ",
            ]
        );
        assert_eq!(
            text(61, 113),
            [
                "    ·                ·           ·                           ",
                "·  ·   •·      ··      ··      •▎   ·  ··   ┃  ··      •▎    ",
                " · ····  · ····  ··•···  · ·▎··  · ···· ┃· •···  · ·▎··  · ··",
                "  · ···   ◆ ···   ······  · ▎···  · ··◆ ▎ ·····   · ┃··   · ·",
                "·· ·─  •·· ·   ···─•   ··◆··  ─•·· ·▎  ··· •─  ·┃· ◆   •·· ·▎",
                "· ·   ·•· ·   ··· ·   ··· ·   ·•· · ▎ ··· ·   ··▎ ·   ·•· · ┃",
                " · ·╌·     · ·     • ·     · ·   · · ·     • ·     · ·     · ",
            ]
        );
    }

    #[test]
    fn scan_columns_stay_out_of_the_quiet_zone() {
        for frame in 0..48 {
            for row in field(90, LOGO_ROWS, frame) {
                for (x, cell) in row.iter().enumerate() {
                    if let Some(cell) = cell
                        && matches!(cell.glyph, Glyph::Bar | Glyph::ThinBar)
                    {
                        assert!(x > LOGO_INDENT + LOGO_COLS - 1, "scan bar at {x}");
                    }
                }
            }
        }
    }

    #[test]
    fn reduced_motion_holds_still() {
        assert_eq!(field_frame(10_000, true), 0);
        assert_eq!(field_frame(1_200, false), 10);
        assert_eq!(pulse_frame(999, true), 2);
        let frames: Vec<_> = (0..4).map(|i| pulse_frame(i * PULSE_MS, false)).collect();
        assert_eq!(frames, [0, 1, 2, 3]);
    }
}
