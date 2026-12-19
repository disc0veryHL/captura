//! Captura core: everything except the UI. The egui app calls this directly.

pub mod capture;
pub mod i18n;
pub mod library;
pub mod meta;
pub mod pipeline;
pub mod model;
pub mod thumbs;
pub mod util;

pub use library::Library;
pub use model::*;
