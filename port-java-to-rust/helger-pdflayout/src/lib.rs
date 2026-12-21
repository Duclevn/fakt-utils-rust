//! A port of the parts of Helger's ph-pdf-layout (and its rich text module) that phlox uses to
//! draw an invoice: boxes, vertical and horizontal boxes, tables, rich text, images, page sets
//! with headers and footers, and a PDF writer for the laid-out pages.
//!
//! Sizes are `f32` and computed in the same order as the Java code, so a text breaks at the
//! same place and a page ends at the same element.

pub mod element;
pub mod font;
pub mod pageset;
pub mod pdf;
pub mod richtext;
pub mod spec;
