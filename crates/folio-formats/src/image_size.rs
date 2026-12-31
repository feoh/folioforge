//! Natural image dimensions and the display size a document asks for.
use folio_core::model::Attr;

pub(crate) mod pdf;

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

/// Why Pandoc has no size for this image.
pub(crate) fn unknown_size_reason(bytes: &[u8]) -> &'static str {
    if pdf::is_pdf(bytes) {
        "could not determine PDF size"
    } else {
        "could not determine image type"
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
            size.horizontal_dpi = density(horizontal);
            size.vertical_dpi = density(vertical);
        }
        offset = offset.checked_add(length as usize)?.checked_add(12)?;
    }
    Some(size)
}

/// The pixels per inch that a file declares, or 72 if it declares none.
pub(crate) fn density(declared: f64) -> f64 {
    if declared > 0.0 { declared } else { 72.0 }
}

fn gif(bytes: &[u8]) -> Option<ImageSize> {
    let (width, height) = gif_pixels(bytes)?;
    Some(ImageSize {
        width: f64::from(width),
        height: f64::from(height),
        horizontal_dpi: 72.0,
        vertical_dpi: 72.0,
    })
}

/// The pixels of a GIF. Pandoc knows them only if all its blocks are there: at
/// least one image and the trailer. It does not decode the images.
pub(crate) fn gif_pixels(bytes: &[u8]) -> Option<(u16, u16)> {
    const COLOR_TABLE: u8 = 0x80;
    if !bytes.starts_with(b"GIF87a") && !bytes.starts_with(b"GIF89a") {
        return None;
    }
    let field = |offset: usize| {
        let pair = bytes.get(offset..offset + 2)?;
        Some(u16::from_le_bytes([pair[0], pair[1]]))
    };
    let after_color_table = |at: usize, flags: u8| {
        let length = if flags & COLOR_TABLE == 0 {
            0
        } else {
            3 * (2usize << (flags & 7))
        };
        at + length
    };
    let after_data = |mut at: usize| loop {
        match *bytes.get(at)? {
            0 => return Some(at + 1),
            length => at += 1 + usize::from(length),
        }
    };
    let mut at = after_color_table(13, *bytes.get(10)?);
    let mut has_image = false;
    loop {
        at = match *bytes.get(at)? {
            b',' => {
                has_image = true;
                // The images have a byte for the size of their codes.
                after_data(after_color_table(at + 10, *bytes.get(at + 9)?) + 1)?
            }
            // A graphic control extension has a fixed size.
            b'!' if bytes.get(at + 1) == Some(&0xf9) => {
                if bytes.get(at + 2) != Some(&4) {
                    return None;
                }
                at + 8
            }
            b'!' => after_data(at + 2)?,
            b';' if has_image => return Some((field(6)?, field(8)?)),
            _ => return None,
        };
    }
}

/// Whether Pandoc takes the data for a JPEG: quantization tables or application
/// data of any kind come first.
pub(crate) fn is_jpeg(bytes: &[u8]) -> bool {
    matches!(bytes, [0xff, 0xd8, 0xff, 0xdb | 0xe0..=0xef, ..])
}

/// Whether the JPEG segment with this marker says how large the image is.
pub(crate) fn is_jpeg_frame(marker: u8) -> bool {
    matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc)
}

/// The pixels per inch in an Exif segment, given without its marker and length.
/// They go before those of a JFIF segment.
pub(crate) fn exif_density(segment: &[u8]) -> Option<(f64, f64)> {
    let data = segment.strip_prefix(b"Exif\0\0")?;
    let is_little_endian = match data.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let short = |at: usize| {
        let field = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if is_little_endian {
            u16::from_le_bytes(field)
        } else {
            u16::from_be_bytes(field)
        })
    };
    let long = |at: usize| {
        let field = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if is_little_endian {
            u32::from_le_bytes(field)
        } else {
            u32::from_be_bytes(field)
        })
    };
    let directory = long(4)? as usize;
    let (mut horizontal, mut vertical, mut per_inch) = (None, None, None);
    for index in 0..usize::from(short(directory)?) {
        let entry = directory + 2 + index * 12;
        let value = entry + 8;
        let ratio = || {
            let at = long(value)? as usize;
            let (numerator, denominator) = (long(at)?, long(at.checked_add(4)?)?);
            (denominator > 0).then(|| f64::from(numerator) / f64::from(denominator))
        };
        match short(entry)? {
            0x11a => horizontal = ratio(),
            0x11b => vertical = ratio(),
            0x128 => {
                per_inch = match short(value)? {
                    2 => Some(1.0),
                    3 => Some(2.54),
                    _ => None,
                }
            }
            _ => {}
        }
    }
    let per_inch = per_inch?;
    Some((
        (horizontal? * per_inch).floor(),
        (vertical? * per_inch).floor(),
    ))
}

fn jpeg(bytes: &[u8]) -> Option<ImageSize> {
    if !is_jpeg(bytes) {
        return None;
    }
    let (mut horizontal_dpi, mut vertical_dpi) = (72.0, 72.0);
    let mut has_exif_density = false;
    let mut offset = 2usize;
    loop {
        // More of these bytes fill up, unless a length follows them.
        while bytes.get(offset..offset + 2)? == [0xff; 2] && *bytes.get(offset + 2)? != 0 {
            offset += 1;
        }
        if *bytes.get(offset)? != 0xff {
            return None;
        }
        let marker = *bytes.get(offset + 1)?;
        let length = big_endian(bytes, offset + 2, 2)? as usize;
        match marker {
            0xe1 => {
                let segment = bytes.get(offset + 4..offset + 2 + length);
                if let Some((horizontal, vertical)) = segment.and_then(exif_density) {
                    horizontal_dpi = density(horizontal);
                    vertical_dpi = density(vertical);
                    has_exif_density = true;
                }
            }
            0xe0 if !has_exif_density && bytes.get(offset + 4..offset + 8) == Some(b"JFIF") => {
                let per_unit = match bytes.get(offset + 11)? {
                    1 => Some(1.0),
                    2 => Some(2.54),
                    _ => None,
                };
                if let Some(per_unit) = per_unit {
                    let horizontal = (big_endian(bytes, offset + 12, 2)? * per_unit).floor();
                    let vertical = (big_endian(bytes, offset + 14, 2)? * per_unit).floor();
                    horizontal_dpi = density(horizontal);
                    vertical_dpi = density(vertical);
                }
            }
            _ if is_jpeg_frame(marker) => {
                return Some(ImageSize {
                    width: big_endian(bytes, offset + 7, 2)?,
                    height: big_endian(bytes, offset + 5, 2)?,
                    horizontal_dpi,
                    vertical_dpi,
                });
            }
            // Pandoc does not expect the markers without a segment before the frame.
            0x01 | 0xd0..=0xd7 | 0xd9 | 0xda => return None,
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
    fn a_gif_has_a_size_when_all_its_blocks_are_there() {
        let screen = b"GIF89a\x03\0\x02\0\x80\0\0\0\0\0\xff\xff\xff";
        let image = b",\0\0\0\0\x03\0\x02\0\0\x02\x02\x44\x01\0";
        let control = b"!\xf9\x04\0\0\0\0\0";
        let comment = b"!\xfe\x01a\0";
        let size = |parts: &[&[u8]]| gif_pixels(&[&[&screen[..]], parts].concat().concat());
        for complete in [
            &[&image[..], b";"][..],
            &[control, image, comment, b";rest"],
            &[image, control, image, b";"],
        ] {
            assert_eq!(size(complete), Some((3, 2)));
        }
        for broken in [
            &[&b";"[..]][..],
            &[image],
            &[comment, b";"],
            &[image, b"\0;"],
            &[b"!\xf9\x03\0\0\0\0", image, b";"],
            &[&image[..image.len() - 1]],
        ] {
            assert_eq!(size(broken), None);
        }
        assert_eq!(gif_pixels(&screen[..8]), None);
    }

    #[test]
    fn exif_data_gives_the_density_of_a_jpeg() {
        let exif = |unit: u8, denominator: u8| {
            [
                &b"Exif\0\0II*\0\x08\0\0\0\x03\0"[..],
                b"\x1a\x01\x05\0\x01\0\0\0\x32\0\0\0",
                b"\x1b\x01\x05\0\x01\0\0\0\x32\0\0\0",
                &[0x28, 1, 3, 0, 1, 0, 0, 0, unit, 0, 0, 0],
                b"\0\0\0\0\x90\0\0\0",
                &[denominator, 0, 0, 0],
            ]
            .concat()
        };
        assert_eq!(exif_density(&exif(2, 1)), Some((144.0, 144.0)));
        assert_eq!(exif_density(&exif(3, 2)), Some((182.0, 182.0)));
        assert_eq!(exif_density(&exif(1, 1)), None);
        assert_eq!(exif_density(&exif(2, 0)), None);
        assert_eq!(exif_density(&exif(2, 1)[..60]), None);
        assert_eq!(exif_density(b"Exif\0\0II*\0\xff\xff\xff\xff"), None);
    }

    #[test]
    fn numbers_print_like_the_reference() {
        assert_eq!(show_number(0.0925925925925926), "9.25925925925926e-2");
        assert_eq!(show_number(120.0), "120.0");
        assert_eq!(round_number(2.0), "2");
        assert_eq!(round_number(1.0416666), "1.04167");
    }
}
