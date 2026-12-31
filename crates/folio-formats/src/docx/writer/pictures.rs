//! Embedded images: their size on the page and the markup that places them.
use super::{DocumentWriter, RunFormat, attribute};
use crate::{docx::xml::escape, image_size};
use folio_core::{
    media_types,
    model::{Attr, DiagnosticCode, Document, Inline, MediaAsset, Target},
    resource::{ConversionContext, ResolvedResource},
};

const EMU_PER_POINT: f64 = 12_700.0;
/// Size assumed for an image whose own size cannot be read.
pub(crate) const UNKNOWN_SIZE: (f64, f64) = (300.0, 200.0);
/// The largest size that the schema of DrawingML allows.
const MAX_EMU: i64 = 27_273_042_316_900;
const SCREEN_DPI: f64 = 96.0;
const PRINT_DPI: f64 = 72.0;

pub(super) struct Picture {
    pub(super) source: String,
    pub(super) id: u64,
    /// File name inside the package's media directory.
    pub(super) file: String,
    pub(super) media_type: String,
    pub(super) bytes: std::sync::Arc<[u8]>,
    /// Width and height in points, as the file has them.
    natural_size: (f64, f64),
}

pub(crate) fn media_type(asset: &MediaAsset, source: &str) -> String {
    let by_name = Some(source).filter(|source| !source.starts_with("data:"));
    by_name
        .and_then(media_types::of_path)
        .or_else(|| asset.media_type.clone())
        .unwrap_or_else(|| "application/octet-stream".to_owned())
}

/// The end of the name of a file of this type.
pub(crate) fn file_extension(media_type: &str) -> String {
    media_types::extension(media_type).map_or_else(String::new, |name| format!(".{name}"))
}

fn be16(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at + 2)?;
    Some(u32::from(u16::from_be_bytes([bytes[0], bytes[1]])))
}

fn le16(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at + 2)?;
    Some(u32::from(u16::from_le_bytes([bytes[0], bytes[1]])))
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at + 4)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

/// Size in points of a raster image with the given pixels and density.
fn points(width: u32, height: u32, dpi: (f64, f64)) -> Option<(f64, f64)> {
    (width > 0 && height > 0).then(|| {
        (
            f64::from(width) * PRINT_DPI / image_size::density(dpi.0),
            f64::from(height) * PRINT_DPI / image_size::density(dpi.1),
        )
    })
}

fn png_size(bytes: &[u8]) -> Option<(f64, f64)> {
    if bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let (width, height) = (be32(bytes, 16)?, be32(bytes, 20)?);
    let mut dpi = (PRINT_DPI, PRINT_DPI);
    let mut at = 8_usize;
    while let Some(length) = be32(bytes, at) {
        let kind = bytes.get(at + 4..at + 8)?;
        if kind == b"IDAT" {
            break;
        }
        if kind == b"pHYs" && bytes.get(at + 16) == Some(&1) {
            let per_inch = |per_meter: u32| (f64::from(per_meter) * 0.0254).floor();
            dpi = (
                per_inch(be32(bytes, at + 8)?),
                per_inch(be32(bytes, at + 12)?),
            );
        }
        at = at.checked_add(12)?.checked_add(length as usize)?;
    }
    points(width, height, dpi)
}

fn jpeg_size(bytes: &[u8]) -> Option<(f64, f64)> {
    let mut at = 2_usize;
    let mut dpi = None;
    let mut exif_dpi = None;
    loop {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        if marker == 0xff && bytes.get(at + 2) != Some(&0) {
            at += 1;
            continue;
        }
        let length = be16(bytes, at + 2)? as usize;
        match marker {
            0xe0 if bytes.get(at + 4..at + 9) == Some(b"JFIF\0") => {
                let unit = *bytes.get(at + 11)?;
                let (x, y) = (
                    f64::from(be16(bytes, at + 12)?),
                    f64::from(be16(bytes, at + 14)?),
                );
                dpi = Some(match unit {
                    1 => (x, y),
                    2 => ((x * 254.0 / 100.0).floor(), (y * 254.0 / 100.0).floor()),
                    _ => (PRINT_DPI, PRINT_DPI),
                });
            }
            0xe1 => {
                let segment = bytes.get(at + 4..at + 2 + length);
                exif_dpi = segment.and_then(image_size::exif_density).or(exif_dpi);
            }
            _ if image_size::is_jpeg_frame(marker) => {
                return points(
                    be16(bytes, at + 7)?,
                    be16(bytes, at + 5)?,
                    exif_dpi.or(dpi).unwrap_or((PRINT_DPI, PRINT_DPI)),
                );
            }
            0x01 | 0xd0..=0xd7 | 0xd9 | 0xda => return None,
            _ => {}
        }
        at = at.checked_add(2)?.checked_add(length)?;
    }
}

fn webp_size(bytes: &[u8]) -> Option<(f64, f64)> {
    let le24 = |at: usize| {
        let bytes = bytes.get(at..at + 3)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]))
    };
    let (width, height) = match bytes.get(12..16)? {
        b"VP8X" => (le24(24)? + 1, le24(27)? + 1),
        b"VP8 " => (le16(bytes, 26)? & 0x3fff, le16(bytes, 28)? & 0x3fff),
        b"VP8L" => {
            let packed = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);
            ((packed & 0x3fff) + 1, ((packed >> 14) & 0x3fff) + 1)
        }
        _ => return None,
    };
    points(width, height, (SCREEN_DPI, SCREEN_DPI))
}

/// A length in points, or a share of the page for a percentage.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Length {
    Points(f64),
    Percent(f64),
}

fn length(value: &str) -> Option<Length> {
    let value = value.trim();
    let end = value
        .find(|character: char| !(character.is_ascii_digit() || character == '.'))
        .unwrap_or(value.len());
    let number = value[..end].parse::<f64>().ok()?;
    let inches = match value[end..].trim() {
        "%" => return Some(Length::Percent(number)),
        "" | "px" => number.floor() / SCREEN_DPI,
        "in" | "inch" => number,
        "cm" => number * 0.393_700_787_4,
        "mm" => number * 0.039_370_078_74,
        "pt" => number / 72.0,
        "pc" => number / 6.0,
        "em" => number * 11.0 / 64.0,
        _ => return None,
    };
    Some(Length::Points(inches * PRINT_DPI))
}

fn svg_size(bytes: &[u8]) -> Option<(f64, f64)> {
    let source = std::str::from_utf8(bytes).ok()?;
    let mut reader = quick_xml::Reader::from_str(source);
    let root = loop {
        match reader.read_event().ok()? {
            quick_xml::events::Event::Start(element) | quick_xml::events::Event::Empty(element) => {
                break element;
            }
            quick_xml::events::Event::Eof => return None,
            _ => {}
        }
    };
    if root.local_name().as_ref() != b"svg" {
        return None;
    }
    let mut width = None;
    let mut height = None;
    let mut view = None;
    for attribute in root.attributes().flatten() {
        let value = String::from_utf8_lossy(&attribute.value).into_owned();
        match attribute.key.as_ref() {
            b"width" => width = length(&value),
            b"height" => height = length(&value),
            b"viewBox" => {
                let numbers = value
                    .split([' ', ',', '\n', '\t'])
                    .filter(|part| !part.is_empty())
                    .map(str::parse::<f64>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok();
                view = numbers
                    .filter(|numbers| numbers.len() == 4)
                    .map(|numbers| (numbers[2], numbers[3]));
            }
            _ => {}
        }
    }
    let pixels = |length: Option<Length>, fallback: Option<f64>| match length {
        Some(Length::Points(points)) => Some((points / PRINT_DPI * SCREEN_DPI).floor()),
        _ => fallback.map(f64::floor),
    };
    let width = pixels(width, view.map(|view| view.0))?;
    let height = pixels(height, view.map(|view| view.1))?;
    (width > 0.0 && height > 0.0).then_some((
        width * PRINT_DPI / SCREEN_DPI,
        height * PRINT_DPI / SCREEN_DPI,
    ))
}

/// Four numbers after a marker, as in a PostScript bounding box.
fn numbers_after(bytes: &[u8], marker: &[u8]) -> Option<[f64; 4]> {
    let start = bytes
        .windows(marker.len())
        .position(|window| window == marker)?
        + marker.len();
    let end = bytes.len().min(start + 200);
    let text = String::from_utf8_lossy(&bytes[start..end]);
    let mut numbers = text
        .split(|character: char| !(character.is_ascii_digit() || matches!(character, '.' | '-')))
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<f64>().ok());
    Some([
        numbers.next()??,
        numbers.next()??,
        numbers.next()??,
        numbers.next()??,
    ])
}

fn boxed_size(corners: [f64; 4]) -> Option<(f64, f64)> {
    let size = (corners[2] - corners[0], corners[3] - corners[1]);
    (size.0 > 0.0 && size.1 > 0.0).then_some(size)
}

/// Width over height in pixels, which differs from the ratio of the natural size
/// when the two densities of an image differ.
pub(crate) fn pixel_aspect_ratio(bytes: &[u8]) -> Option<f64> {
    let (width, height) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        (be32(bytes, 16)?, be32(bytes, 20)?)
    } else if image_size::is_jpeg(bytes) {
        jpeg_pixel_dimensions(bytes)?
    } else {
        return None;
    };
    (width > 0 && height > 0).then(|| f64::from(width) / f64::from(height))
}

fn jpeg_pixel_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2_usize;
    loop {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        if marker == 0xff && bytes.get(at + 2) != Some(&0) {
            at += 1;
            continue;
        }
        let length = be16(bytes, at + 2)? as usize;
        if image_size::is_jpeg_frame(marker) {
            return Some((be16(bytes, at + 7)?, be16(bytes, at + 5)?));
        }
        if matches!(marker, 0x01 | 0xd0..=0xd7 | 0xd9 | 0xda) {
            return None;
        }
        at = at.checked_add(2)?.checked_add(length)?;
    }
}

/// Natural size in points when vector images have `dpi` pixels to an inch.
pub(crate) fn natural_size(
    bytes: &[u8],
    dpi: u32,
    budget: &mut image_size::pdf::Budget,
) -> Option<(f64, f64)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png_size(bytes)
    } else if image_size::is_jpeg(bytes) {
        jpeg_size(bytes)
    } else if bytes.starts_with(b"GIF8") {
        let (width, height) = image_size::gif_pixels(bytes)?;
        points(width.into(), height.into(), (PRINT_DPI, PRINT_DPI))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        webp_size(bytes)
    } else if image_size::pdf::is_pdf(bytes) {
        image_size::pdf::page_size(bytes, budget)
    } else if bytes.starts_with(b"%!PS") {
        boxed_size(numbers_after(bytes, b"%%BoundingBox:")?)
    } else {
        let scale = SCREEN_DPI / f64::from(dpi);
        svg_size(bytes).map(|(width, height)| (width * scale, height * scale))
    }
}

/// Size on the page in EMU: what the attributes ask for, no wider than the text.
/// Percentages take precedence over physical lengths; physical-only sizing uses pixel aspect ratio.
fn placed_size(attr: &Attr, natural: (f64, f64), pixel_ratio: f64, text_width: f64) -> (i64, i64) {
    let natural_ratio = natural.0 / natural.1;
    let width = attribute(attr, "width").and_then(length);
    let height = attribute(attr, "height").and_then(length);
    let (x, y) = match (width, height) {
        (Some(Length::Percent(width)), Some(Length::Percent(height))) => {
            (width / 100.0 * text_width, height / 100.0 * text_width)
        }
        (Some(Length::Percent(percent)), Some(Length::Points(_))) => {
            let x = percent / 100.0 * text_width;
            (x, x / pixel_ratio)
        }
        (Some(Length::Points(_)), Some(Length::Percent(percent))) => {
            let y = percent / 100.0 * text_width;
            (y * pixel_ratio, y)
        }
        (Some(Length::Percent(percent)), None) => {
            let x = percent / 100.0 * text_width;
            (x, x * (natural.1 / natural.0))
        }
        (None, Some(Length::Percent(percent))) => {
            let y = percent / 100.0 * text_width;
            (y * natural_ratio, y)
        }
        (Some(Length::Points(x)), Some(Length::Points(y))) => (x, y),
        (Some(Length::Points(x)), None) => (x, x / pixel_ratio),
        (None, Some(Length::Points(y))) => (y * pixel_ratio, y),
        (None, None) => natural,
    };
    let (x, y) = (x * EMU_PER_POINT, y * EMU_PER_POINT);
    let limit = text_width * EMU_PER_POINT;
    let (x, y) = if x > limit {
        (limit, limit / x * y)
    } else {
        (x, y)
    };
    ((x as i64).min(MAX_EMU), (y as i64).min(MAX_EMU))
}

/// Media the reader registered under this path, or a local file. The error is
/// the reason why there is none, unless its address is a remote one.
pub(crate) fn load_picture(
    document: &Document,
    context: &mut ConversionContext,
    source: &str,
) -> Result<MediaAsset, Option<DiagnosticCode>> {
    let registered = document
        .media_references
        .iter()
        .find(|reference| reference.logical_path == source)
        .and_then(|reference| document.media.get(&reference.digest));
    if let Some(asset) = registered {
        return Ok(asset.clone());
    }
    match context.resolve(source).map_err(|error| Some(error.code))? {
        ResolvedResource::Embedded { asset, .. } => Ok(asset),
        ResolvedResource::Remote(_) => Err(None),
    }
}

impl DocumentWriter<'_> {
    pub(super) fn picture(&mut self, source: &str) -> Option<usize> {
        if let Some(index) = self
            .pictures
            .iter()
            .position(|picture| picture.source == source)
        {
            return Some(index);
        }
        let asset = load_picture(self.document, self.context, source).ok()?;
        // Pandoc does not know what to do with other types of a `data:` address.
        let is_data = source
            .get(..5)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"));
        if is_data
            && asset
                .media_type
                .as_deref()
                .and_then(media_types::extension)
                .is_none()
        {
            return None;
        }
        let natural_size =
            natural_size(&asset.bytes, self.options.markup.dpi, &mut self.pdf_budget);
        self.pdf_budget.warn_if_run_out(source, self.context);
        let id = self.unique_id();
        let media_type = media_type(&asset, source);
        self.pictures.push(Picture {
            source: source.to_owned(),
            id,
            file: format!("rId{id}{}", file_extension(&media_type)),
            media_type,
            natural_size: natural_size.unwrap_or(UNKNOWN_SIZE),
            bytes: asset.bytes,
        });
        Some(self.pictures.len() - 1)
    }

    pub(super) fn image(
        &mut self,
        attr: &Attr,
        alternate: &[Inline],
        target: &Target,
        run: &RunFormat,
        output: &mut String,
    ) {
        let Some(index) = self.picture(&target.url) else {
            self.context.warn(
                DiagnosticCode::ResourceNotFound,
                format!(
                    "could not fetch resource {}: replacing image with description",
                    target.url
                ),
                None,
            );
            let format = self.run_format_with_attr(attr, run);
            let description = self.inlines(alternate, &format);
            self.bookmarked(&attr.identifier, &description, output);
            return;
        };
        let picture = &self.pictures[index];
        let natural = picture.natural_size;
        let is_vector = picture.media_type == "image/svg+xml";
        let picture_id = picture.id;
        let pixel_ratio = pixel_aspect_ratio(&picture.bytes).unwrap_or(natural.0 / natural.1);
        let (cx, cy) = placed_size(attr, natural, pixel_ratio, self.reference.text_width());
        let blip = if is_vector {
            // Word reads vector images from an extension of the raster slot.
            format!(
                "<a:blip><a:extLst><a:ext uri=\"{{28A0092B-C50C-407E-A947-70E740481C1C}}\"><a14:useLocalDpi xmlns:a14=\"http://schemas.microsoft.com/office/drawing/2010/main\" val=\"0\" /></a:ext><a:ext uri=\"{{96DAC541-7B7A-43D3-8B79-37D633B846F1}}\"><asvg:svgBlip xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\" r:embed=\"rId{picture_id}\" /></a:ext></a:extLst></a:blip>"
            )
        } else {
            format!("<a:blip r:embed=\"rId{picture_id}\" />")
        };
        let drawing_id = self.unique_id();
        let shape_id = self.unique_id();
        let description = escape(&super::inlines::stringify(alternate));
        let drawing = format!(
            concat!(
                "<w:r><w:drawing><wp:inline><wp:extent cx=\"{cx}\" cy=\"{cy}\" />",
                "<wp:effectExtent b=\"0\" l=\"0\" r=\"0\" t=\"0\" />",
                "<wp:docPr descr=\"{description}\" title=\"{title}\" id=\"{drawing_id}\" name=\"Picture\" />",
                "<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">",
                "<pic:pic><pic:nvPicPr><pic:cNvPr descr=\"{source}\" id=\"{shape_id}\" name=\"Picture\" />",
                "<pic:cNvPicPr><a:picLocks noChangeArrowheads=\"1\" noChangeAspect=\"1\" /></pic:cNvPicPr></pic:nvPicPr>",
                "<pic:blipFill>{blip}<a:stretch><a:fillRect /></a:stretch></pic:blipFill>",
                "<pic:spPr bwMode=\"auto\"><a:xfrm><a:off x=\"0\" y=\"0\" /><a:ext cx=\"{cx}\" cy=\"{cy}\" /></a:xfrm>",
                "<a:prstGeom prst=\"rect\"><a:avLst /></a:prstGeom><a:noFill />",
                "<a:ln w=\"9525\"><a:noFill /><a:headEnd /><a:tailEnd /></a:ln></pic:spPr></pic:pic>",
                "</a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
            ),
            cx = cx,
            cy = cy,
            description = description,
            title = escape(&target.title),
            source = escape(&target.url),
            drawing_id = drawing_id,
            shape_id = shape_id,
            blip = blip,
        );
        self.bookmarked(&attr.identifier, &drawing, output);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placed_sizes_stay_in_the_range_of_the_schema() {
        let attr = |name: &str, value: &str| Attr {
            key_values: vec![(name.to_owned(), value.to_owned())],
            ..Attr::empty()
        };
        // The largest and the narrowest page that a PDF image can have.
        let natural = (1.0, 9_999_999.0);
        let ratio = natural.0 / natural.1;
        let placed = |attr: &Attr| placed_size(attr, natural, ratio, 400.0);
        assert_eq!(placed(&Attr::empty()), (12_700, 126_999_987_300));
        assert_eq!(placed(&attr("width", "5in")), (4_572_000, MAX_EMU));
        let (width, height) = placed(&attr("height", &"9".repeat(400)));
        assert!((0..=MAX_EMU).contains(&width) && (0..=MAX_EMU).contains(&height));
    }
}
