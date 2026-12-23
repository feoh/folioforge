//! WordprocessingML adapters: the DOCX reader and writer.
mod math;
pub mod reader;
mod symbols;
pub mod writer;
mod xml;

pub use reader::DocxReader;

/// A floating-point number in the notation that Pandoc prints.
fn haskell_double(value: f64) -> String {
    let magnitude = value.abs();
    if value == 0.0 || (0.1..10_000_000.0).contains(&magnitude) {
        return format!("{value:?}");
    }
    let text = format!("{value:e}");
    match text.split_once('e') {
        Some((digits, exponent)) if !digits.contains('.') => format!("{digits}.0e{exponent}"),
        _ => text,
    }
}

#[cfg(test)]
mod writer_tests;
