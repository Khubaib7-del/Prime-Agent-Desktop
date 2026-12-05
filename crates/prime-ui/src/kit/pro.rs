//! The full component set part of `kit`: the items only Pro components use.
#![allow(unused_imports)]

use super::*;

/// A coloured dot.
pub(crate) fn dot(col: Hsla) -> impl IntoElement {
    div().flex_none().size(px(7.)).rounded_full().bg(col)
}
