//! Natural image dimensions and the display size a document asks for.
use folio_core::model::Attr;

const SVG_DPI: f64 = 96.0;

/// Pixel dimensions with the resolution the file declares, or 72 per inch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ImageSize {
    pub width: f64,
    pub height: f64,
    pub horizontal_dpi: f64,
    pub vertical_dpi: f64,
}

impl ImageSize {
    pub(crate) fn read(bytes: &[u8]) -> Option<Self> {
        let size = png(bytes)
            .or_else(|| gif(bytes))
            .or_else(|| jpeg(bytes))
            .or_else(|| svg(bytes))?;
        (size.width > 0.0 && size.height > 0.0).then_some(size)
    }

    /// The size when vector images have `dpi` pixels to an inch.
    pub(crate) fn read_at(bytes: &[u8], dpi: u32) -> Option<Self> {
        let mut size = Self::read(bytes)?;
        if png(bytes)
            .or_else(|| gif(bytes))
            .or_else(|| jpeg(bytes))
            .is_none()
        {
            size.horizontal_dpi = f64::from(dpi);
            size.vertical_dpi = f64::from(dpi);
        }
        Some(size)
    }

    pub(crate) fn points(self) -> (f64, f64) {
        (
            self.width * 72.0 / self.horizontal_dpi,
            self.height * 72.0 / self.vertical_dpi,
        )
    }
}

fn big_endian(bytes: &[u8], offset: usize, length: usize) -> Option<f64> {
    let field = bytes.get(offset..offset.checked_add(length)?)?;
    Some(
        field
            .iter()
            .fold(0u32, |value, byte| value << 8 | u32::from(*byte)) as f64,
    )
}

fn png(bytes: &[u8]) -> Option<ImageSize> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let mut size = ImageSize {
        width: big_endian(bytes, 16, 4)?,
        height: big_endian(bytes, 20, 4)?,
        horizontal_dpi: 72.0,
        vertical_dpi: 72.0,
    };
    let mut offset = 8usize;
    while let (Some(length), Some(kind)) = (
        big_endian(bytes, offset, 4),
        bytes.get(offset + 4..offset + 8),
    ) {
        if kind == b"IDAT" {
            break;
        }
        if kind == b"pHYs" && bytes.get(offset + 16) == Some(&1) {
            let per_inch = |per_metre: f64| (per_metre * 254.0 / 10_000.0).floor();
            let horizontal = per_inch(big_endian(bytes, offset + 8, 4)?);
            let vertical = per_inch(big_endian(bytes, offset + 12, 4)?);
            if horizontal > 0.0 && vertical > 0.0 {
                size.horizontal_dpi = horizontal;
                size.vertical_dpi = vertical;
            }
        }
        offset = offset.checked_add(length as usize)?.checked_add(12)?;
    }
    Some(size)
}

fn gif(bytes: &[u8]) -> Option<ImageSize> {
    if !bytes.starts_with(b"GIF87a") && !bytes.starts_with(b"GIF89a") {
        return None;
    }
    let field = |offset: usize| {
        let pair = bytes.get(offset..offset + 2)?;
        Some(f64::from(u16::from_le_bytes([pair[0], pair[1]])))
    };
    Some(ImageSize {
        width: field(6)?,
        height: field(8)?,
        horizontal_dpi: 72.0,
        vertical_dpi: 72.0,
    })
}

fn jpeg(bytes: &[u8]) -> Option<ImageSize> {
    if !bytes.starts_with(b"\xff\xd8\xff") {
        return None;
    }
    let (mut horizontal_dpi, mut vertical_dpi) = (72.0, 72.0);
    // Pandoc only recognizes JPEG data by a JFIF or Exif segment.
    if !matches!(bytes.get(6..10)?, b"JFIF" | b"Exif") {
        return None;
    }
    let mut offset = 2usize;
    loop {
        while *bytes.get(offset)? == 0xff && *bytes.get(offset + 1)? == 0xff {
            offset += 1;
        }
        if *bytes.get(offset)? != 0xff {
            return None;
        }
        let marker = *bytes.get(offset + 1)?;
        let length = big_endian(bytes, offset + 2, 2)? as usize;
        match marker {
            0xe0 if bytes.get(offset + 4..offset + 8) == Some(b"JFIF") => {
                let per_unit = match bytes.get(offset + 11)? {
                    1 => Some(1.0),
                    2 => Some(2.54),
                    _ => None,
                };
                if let Some(per_unit) = per_unit {
                    let horizontal = (big_endian(bytes, offset + 12, 2)? * per_unit).floor();
                    let vertical = (big_endian(bytes, offset + 14, 2)? * per_unit).floor();
                    if horizontal > 0.0 && vertical > 0.0 {
                        horizontal_dpi = horizontal;
                        vertical_dpi = vertical;
                    }
                }
            }
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                return Some(ImageSize {
                    width: big_endian(bytes, offset + 7, 2)?,
                    height: big_endian(bytes, offset + 5, 2)?,
                    horizontal_dpi,
                    vertical_dpi,
                });
            }
            0xda | 0xd9 => return None,
            _ => {}
        }
        offset = offset.checked_add(length.max(2))?.checked_add(2)?;
    }
}

fn svg(bytes: &[u8]) -> Option<ImageSize> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(64 * 1024)]);
    let start = head.find("<svg")?;
    let tag = &head[start..start + head[start..].find('>')?];
    let attribute = |name: &str| {
        let mut rest = tag;
        while let Some(position) = rest.find(name) {
            let boundary = rest[..position].ends_with(char::is_whitespace);
            let after = rest[position + name.len()..].trim_start();
            rest = &rest[position + name.len()..];
            if let Some(value) = after.strip_prefix('=').filter(|_| boundary) {
                let value = value.trim_start();
                let quote = value
                    .chars()
                    .next()
                    .filter(|mark| matches!(mark, '"' | '\''))?;
                return value[1..].split(quote).next();
            }
        }
        None
    };
    let pixels = |name: &str| {
        Length::parse(attribute(name)?)
            .and_then(Length::inches)
            .map(|inches| (inches * SVG_DPI).floor())
    };
    let view_box: Vec<f64> = attribute("viewBox")
        .unwrap_or_default()
        .split([' ', ',', '\n', '\t'])
        .filter_map(|number| number.parse().ok())
        .collect();
    let side = |name: &str, index: usize| {
        pixels(name).or_else(|| view_box.get(index).map(|side| side.floor()))
    };
    Some(ImageSize {
        width: side("width", 2)?,
        height: side("height", 3)?,
        horizontal_dpi: SVG_DPI,
        vertical_dpi: SVG_DPI,
    })
}

/// A `width` or `height` requested in the document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Length {
    Inches(f64),
    Percent(f64),
}

impl Length {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let digits = value
            .find(|character: char| !character.is_ascii_digit() && character != '.')
            .unwrap_or(value.len());
        let (number, unit) = value.split_at(digits);
        let number: f64 = number.parse().ok()?;
        let inches = match unit {
            "%" => return Some(Self::Percent(number)),
            // Pandoc counts whole pixels.
            "" | "px" => number.floor() / 96.0,
            "in" | "inch" => number,
            "cm" => number * 0.3937007874,
            "mm" => number * 0.03937007874,
            "pt" => number / 72.0,
            "pc" => number * 12.0 / 72.0,
            "em" => number * 11.0 / 64.0,
            _ => return None,
        };
        Some(Self::Inches(inches))
    }

    pub(crate) fn from_attribute(attr: &Attr, name: &str) -> Option<Self> {
        attr.key_values
            .iter()
            .find(|(key, _)| key == name)
            .and_then(|(_, value)| Self::parse(value))
    }

    pub(crate) fn inches(self) -> Option<f64> {
        match self {
            Self::Inches(inches) => Some(inches),
            Self::Percent(_) => None,
        }
    }
}

/// A number the way Haskell prints it, which Pandoc's output relies on.
pub(crate) fn show_number(number: f64) -> String {
    let magnitude = number.abs();
    if magnitude != 0.0 && !(0.1..1e7).contains(&magnitude) {
        let text = format!("{number:e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let point = if mantissa.contains('.') { "" } else { ".0" };
        return format!("{mantissa}{point}e{exponent}");
    }
    format!("{number:?}")
}

/// At most five decimals, without trailing zeros.
pub(crate) fn round_number(number: f64) -> String {
    let text = format!("{number:.5}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_come_from_headers_and_declared_resolution() {
        let mut png =
            b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\x2c\0\0\0\x96\x08\x02\0\0\0CRC!".to_vec();
        assert_eq!(ImageSize::read(&png).unwrap().points(), (300.0, 150.0));
        png.extend(b"\0\0\0\x09pHYs\0\0\x2e\x23\0\0\x2e\x23\x01CRC!");
        let (width, _) = ImageSize::read(&png).unwrap().points();
        assert_eq!(show_number(width), "72.24080267558529");
        let svg =
            ImageSize::read(b"<svg width=\"2cm\" height='1in' viewBox=\"0 0 1 2\"/>").unwrap();
        assert_eq!(svg.points(), (56.25, 72.0));
        assert_eq!(ImageSize::read(b"junk"), None);
        assert_eq!(ImageSize::read(b"\xff\xd8\xff\xff\xff"), None);
        assert_eq!(ImageSize::read(b"\x89PNG\r\n\x1a\n"), None);
    }

    #[test]
    fn numbers_print_like_the_reference() {
        assert_eq!(show_number(0.0925925925925926), "9.25925925925926e-2");
        assert_eq!(show_number(120.0), "120.0");
        assert_eq!(round_number(2.0), "2");
        assert_eq!(round_number(1.0416666), "1.04167");
    }
}
