//! The pages of a PDF on screen, without the screen: [`Stack`] knows where each page lies and which parts
//! are in sight, [`Drawer`] draws those parts on a thread of its own.
//!
//! The PDF library is used in `draw.rs` alone, so that another one can take its place.

mod draw;
mod stack;

pub use draw::{Drawer, Event, Picture, SystemFont};
pub use stack::{Band, BandId, PageSize, Shown, Stack};

/// Tells the PDFs given to a [`Drawer`] apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct PdfId(pub u64);
