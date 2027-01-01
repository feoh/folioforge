//! Only generated names or `data:` addresses, never the original image
//! references, reach an engine.

use super::{EngineRoute, Intermediate, MAX_ENGINE_OUTPUT, pdf_page, svg};
use crate::image_size::{is_jpeg_frame, pdf::is_pdf};
use crate::latex::engine::is_svg;
use crate::registry::FormatError;
use crate::walk::{self, Part};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use folio_core::model::{Attr, ContentDigest, DiagnosticCode, Document, Inline};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::collections::HashMap;
use std::sync::Arc;

/// The most pixels of one image, 16,384 by 16,384 for example. An engine may
/// need four bytes for each, however small the file is.
pub(super) const MAX_PIXELS: u64 = 1 << 28;

/// How an image gets into the source of an engine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ImageUse {
    /// The engine reads a file in its directory.
    File,
    /// groff prints the description; the name stands in a comment.
    Description,
    /// The address holds the image, so that the engine need not read files.
    Address,
}

impl ImageUse {
    pub(super) fn of(intermediate: Intermediate) -> Self {
        match intermediate {
            Intermediate::Latex
            | Intermediate::Beamer
            | Intermediate::Context
            | Intermediate::Typst => Self::File,
            Intermediate::Ms => Self::Description,
            Intermediate::Html => Self::Address,
        }
    }
}

pub(super) struct StagedImage {
    /// What the source of the engine calls it.
    pub(super) name: String,
    pub(super) bytes: Arc<[u8]>,
    /// What the document calls an SVG image that `rsvg-convert` turns into the
    /// PDF image with that name.
    pub(super) to_convert: Option<String>,
}

pub(super) fn check_references(count: u64, context: &ConversionContext) -> Result<(), FormatError> {
    if count == 0 {
        return Ok(());
    }
    // In particular, don't even resolve document paths on Windows: filesystem
    // canonicalization can contact a UNC share before the resource root check.
    if !cfg!(unix) {
        return Err(FormatError::new(
            "pdf",
            "images are not supported in PDF on this platform (requires Unix)",
        ));
    }
    // Allow at most this many bytes of generated references before cloning the
    // document or rendering. Every occurrence pays, even for identical bytes.
    // 32 covers `image-`, a usize index in hex, and the raster extension.
    if count > context.max_input_bytes().min(MAX_ENGINE_OUTPUT) / 32 {
        return Err(FormatError::new(
            "pdf",
            "PDF image reference byte limit exceeded",
        ));
    }
    Ok(())
}

pub(super) fn raster_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else {
        None
    }
}

/// How many pixels the header of a PNG or JPEG image declares. Unlike
/// `ImageSize`, this takes the segments of a JPEG in any order, as decoders do.
pub(super) fn declared_pixels(bytes: &[u8], extension: &str) -> Option<u64> {
    let number = |offset: usize, length: usize| {
        let field = bytes.get(offset..offset.checked_add(length)?)?;
        Some(
            field
                .iter()
                .fold(0, |value, byte| value << 8 | u64::from(*byte)),
        )
    };
    if extension == "png" {
        return Some(number(16, 4)? * number(20, 4)?);
    }
    let mut offset = 2usize;
    loop {
        if *bytes.get(offset)? != 0xff {
            return None;
        }
        match *bytes.get(offset + 1)? {
            // Fills up.
            0xff => offset += 1,
            // These have no length.
            0x01 | 0xd0..=0xd8 => offset += 2,
            // The image data or the end comes before any size.
            0xd9 | 0xda => return None,
            marker if is_jpeg_frame(marker) => {
                return Some(number(offset + 5, 2)? * number(offset + 7, 2)?);
            }
            _ => offset = offset.checked_add(2 + number(offset + 2, 2)?.max(2) as usize)?,
        }
    }
}

/// Whether the image is taken for SVG. What it holds does not matter, so that
/// a compressed image is one under either name.
fn is_drawing(url: &str, media_type: Option<&str>) -> bool {
    is_svg(url)
        || url.to_ascii_lowercase().ends_with(".svgz")
        || media_type == Some("image/svg+xml")
}

/// The image as the engine gets it. A compressed SVG image must be unpacked.
fn staged_image(
    usage: ImageUse,
    route: EngineRoute,
    index: usize,
    url: &str,
    media_type: Option<&str>,
    bytes: &Arc<[u8]>,
    context: &mut ConversionContext,
) -> Result<StagedImage, FormatError> {
    let unchanged = |name| StagedImage {
        name,
        bytes: Arc::clone(bytes),
        to_convert: None,
    };
    if usage == ImageUse::Description {
        // groff would open these: its macros for PDF run other programs with a
        // shell, and PostScript is a program itself. The name decides, so what
        // another file holds does not matter.
        let url = url.to_ascii_lowercase();
        if [".pdf", ".ps", ".eps"].iter().any(|end| url.ends_with(end))
            || matches!(
                media_type,
                Some("application/pdf" | "application/postscript")
            )
        {
            return Err(FormatError::new(
                "pdf",
                format!(
                    "PDF and PostScript images are not supported with the {} PDF engine",
                    route.engine
                ),
            ));
        }
        return Ok(unchanged(format!("image-{index:x}")));
    }
    if is_drawing(url, media_type) {
        return staged_drawing(usage, route, index, url, bytes, context);
    }
    let extension = raster_extension(bytes).ok_or_else(|| {
        FormatError::new(
            "pdf",
            "only PNG, JPEG, SVG and PDF images are supported in PDF; PostScript images are programs",
        )
    })?;
    let pixels = declared_pixels(bytes, extension)
        .ok_or_else(|| FormatError::new("pdf", "the size of a PDF image cannot be read"))?;
    if pixels > MAX_PIXELS {
        return Err(FormatError::new(
            "pdf",
            format!("PDF image pixel limit exceeded: {pixels} pixels, at most {MAX_PIXELS}"),
        ));
    }
    Ok(unchanged(match usage {
        ImageUse::Address => {
            let kind = if extension == "jpg" {
                "jpeg"
            } else {
                extension
            };
            format!("data:image/{kind};base64,{}", STANDARD.encode(bytes))
        }
        _ => format!("image-{index:x}.{extension}"),
    }))
}

/// The page of a PDF image that the document asks for, if it is not the first.
/// Only the LaTeX writer passes it on, as Pandoc does, so the other engines
/// show the first page.
fn wanted_page(attr: &Attr, route: EngineRoute) -> Option<String> {
    let (_, page) = attr.key_values.iter().find(|(name, _)| name == "page")?;
    let page = page.trim().trim_start_matches('0');
    (route.intermediate.is_latex() && page != "1").then(|| page.to_owned())
}

/// One page of a PDF image, written anew, and the work that it took.
fn staged_page(
    route: EngineRoute,
    index: usize,
    url: &str,
    page: Option<&str>,
    bytes: &[u8],
    limit: u64,
) -> Result<(StagedImage, u64), FormatError> {
    if route.intermediate == Intermediate::Html {
        return Err(FormatError::new(
            "pdf",
            format!(
                "PDF images are not supported with the {} PDF engine; use SVG, PNG or JPEG",
                route.engine
            ),
        ));
    }
    let number = page.map_or(Ok(1), |page| {
        page.parse::<usize>()
            .map_err(|_| "its page attribute is no page number".to_owned())
    });
    let (bytes, work) = number
        .and_then(|number| pdf_page::rewritten(bytes, number, limit))
        .map_err(|problem| {
            drawing_error(
                route,
                url,
                &format!("this PDF image is not supported in PDF: {problem}"),
            )
        })?;
    let image = StagedImage {
        name: format!("image-{index:x}.pdf"),
        bytes: bytes.into(),
        to_convert: None,
    };
    Ok((image, work))
}

/// An address can hold the whole image, which is too long for a message.
fn shortened(address: &str) -> &str {
    let end = address.char_indices().nth(200);
    &address[..end.map_or(address.len(), |(at, _)| at)]
}

/// The error for an SVG or PDF image that the engine cannot get. In Pandoc such an
/// image makes TeX fail.
pub(super) fn drawing_error(route: EngineRoute, image: &str, problem: &str) -> FormatError {
    let image = shortened(image);
    FormatError {
        engine_status: route.intermediate.is_latex().then_some(43),
        ..FormatError::new("pdf", format!("could not convert image {image}: {problem}"))
    }
}

fn staged_drawing(
    usage: ImageUse,
    route: EngineRoute,
    index: usize,
    url: &str,
    bytes: &[u8],
    context: &mut ConversionContext,
) -> Result<StagedImage, FormatError> {
    if route.intermediate.is_latex() && route.is_given_as_path {
        return Err(drawing_error(
            route,
            url,
            "like Pandoc, this converts SVG images only for an engine that is given by its name, without a directory",
        ));
    }
    let drawing = svg::rewritten(bytes).map_err(|problem| {
        drawing_error(
            route,
            url,
            &format!("this SVG image is not supported in PDF: {problem}"),
        )
    })?;
    let is_html = route.intermediate == Intermediate::Html;
    let left_out = drawing.left_out + if is_html { drawing.left_out_fonts } else { 0 };
    if left_out > 0 {
        context.warn(
            DiagnosticCode::ResourceDenied,
            format!(
                "left out {left_out} part(s) of the image {} that name something outside of it or are no plain SVG",
                shortened(url)
            ),
            None,
        );
    }
    let name = match usage {
        ImageUse::Address => format!(
            "data:image/svg+xml;base64,{}",
            STANDARD.encode(&drawing.markup)
        ),
        // Typst draws it itself.
        _ if route.intermediate == Intermediate::Typst => format!("image-{index:x}.svg"),
        _ => format!("image-{index:x}.pdf"),
    };
    Ok(StagedImage {
        to_convert: name.ends_with(".pdf").then(|| url.to_owned()),
        name,
        bytes: drawing.markup.into_bytes().into(),
    })
}

/// The LaTeX writer puts dimensions into graphicx options. Only pass plain
/// numbers and known units, not other image attributes.
fn is_dimension(value: &str) -> bool {
    let number = value.trim_end_matches(|ch: char| ch.is_ascii_alphabetic() || ch == '%');
    matches!(
        &value[number.len()..],
        "" | "%" | "px" | "in" | "inch" | "cm" | "mm" | "pt" | "pc" | "em"
    ) && number.parse::<f64>().is_ok_and(f64::is_finite)
        && number
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
}

/// Build the staging plan without writing files. The context bounds resource
/// reads; the staging limits also apply to bytes already carried by the document.
pub(super) fn stage(
    document: &mut Document,
    source: &Document,
    route: EngineRoute,
    context: &mut ConversionContext,
) -> Result<Vec<StagedImage>, FormatError> {
    let usage = ImageUse::of(route.intermediate);
    context.check_time().map_err(resource_error)?;
    let quotas = context.resource_quotas();
    let max_total = quotas.max_total_bytes.min(MAX_ENGINE_OUTPUT);
    let carried: HashMap<&str, _> = source
        .media_references
        .iter()
        .filter_map(|reference| {
            let asset = source.media.get(&reference.digest)?;
            Some((reference.logical_path.as_str(), asset))
        })
        .collect();
    let mut staged = Vec::<StagedImage>::new();
    // Pages of one PDF image are images of their own.
    let mut by_digest = HashMap::<(ContentDigest, Option<String>), usize>::new();
    let mut by_reference = HashMap::<(String, Option<String>), usize>::new();
    let mut total = 0u64;
    let mut named = 0u64;
    let mut outcome = Ok(());
    walk::document(document, &mut |part| {
        if outcome.is_err() {
            return;
        }
        let Part::Inline(inline) = part else {
            return;
        };
        let Inline::Image(attr, description, target) = inline else {
            return;
        };
        let mut is_missing = false;
        outcome = (|| {
            // An address can be as long as an image, and every use repeats it.
            let mut name_of = |image: &StagedImage| {
                named = named.saturating_add(image.name.len() as u64);
                if named > MAX_ENGINE_OUTPUT {
                    return Err(FormatError::new(
                        "pdf",
                        "PDF image reference byte limit exceeded",
                    ));
                }
                Ok(image.name.clone())
            };
            let page = wanted_page(attr, route);
            let reference = (target.url.clone(), page);
            if let Some(&index) = by_reference.get(&reference) {
                target.url = name_of(&staged[index])?;
                return Ok(());
            }
            let resolved;
            let asset = match carried.get(target.url.as_str()) {
                Some(&asset) => asset,
                None => match context.resolve(&target.url) {
                    Ok(ResolvedResource::Embedded { asset, .. }) => {
                        resolved = asset;
                        &resolved
                    }
                    Ok(ResolvedResource::Remote(_)) => {
                        return Err(FormatError::new(
                            "pdf",
                            "remote images are not supported in PDF",
                        ));
                    }
                    Err(error) if error.code == DiagnosticCode::ResourceNotFound => {
                        is_missing = true;
                        return Ok(());
                    }
                    Err(error) => return Err(resource_error(error)),
                },
            };
            let is_page = usage != ImageUse::Description
                && is_pdf(&asset.bytes)
                && !is_drawing(&target.url, asset.media_type.as_deref());
            let page = reference.1.as_deref().filter(|_| is_page);
            let content = (asset.digest, page.map(str::to_owned));
            let index = match by_digest.get(&content) {
                Some(&index) => index,
                None => {
                    let size = asset.bytes.len() as u64;
                    if size > quotas.max_resource_bytes {
                        return Err(FormatError::new(
                            "pdf",
                            "PDF image resource byte limit exceeded",
                        ));
                    }
                    if staged.len() >= quotas.max_resources {
                        return Err(FormatError::new(
                            "pdf",
                            "PDF image resource count limit exceeded",
                        ));
                    }
                    total = total.saturating_add(size);
                    if total > max_total {
                        return Err(FormatError::new(
                            "pdf",
                            "PDF image staging byte limit exceeded",
                        ));
                    }
                    let index = staged.len();
                    let media_type = asset.media_type.as_deref();
                    let mut bytes = Arc::clone(&asset.bytes);
                    if usage != ImageUse::Description
                        && is_drawing(&target.url, media_type)
                        && svg::is_compressed(&bytes)
                    {
                        // What it unpacks to counts like another image.
                        let limit = quotas.max_resource_bytes.min(max_total - total);
                        let unpacked = svg::unpacked(&bytes, limit).map_err(|problem| {
                            drawing_error(
                                route,
                                &target.url,
                                &format!("this SVG image is not supported in PDF: {problem}"),
                            )
                        })?;
                        total += unpacked.len() as u64;
                        bytes = unpacked.into();
                    }
                    let image = if is_page {
                        let limit = max_total - total;
                        let (image, work) =
                            staged_page(route, index, &target.url, page, &bytes, limit)?;
                        total += work;
                        image
                    } else {
                        staged_image(
                            usage,
                            route,
                            index,
                            &target.url,
                            media_type,
                            &bytes,
                            context,
                        )?
                    };
                    by_digest.insert(content, index);
                    staged.push(image);
                    index
                }
            };
            target.url = name_of(&staged[index])?;
            by_reference.insert(reference, index);
            Ok(())
        })();
        if is_missing {
            context.warn(
                DiagnosticCode::ResourceNotFound,
                format!(
                    "Could not fetch resource {}: replacing image with description",
                    target.url
                ),
                None,
            );
            *inline = Inline::Span(
                std::mem::replace(attr, Attr::empty()),
                std::mem::take(description),
            );
        } else {
            attr.key_values.retain(|(name, value)| {
                matches!(name.as_str(), "width" | "height") && is_dimension(value)
            });
        }
    });
    outcome?;
    context.check_time().map_err(resource_error)?;
    if usage != ImageUse::File {
        staged.clear();
    }
    Ok(staged)
}

fn resource_error(error: folio_core::model::Diagnostic) -> FormatError {
    FormatError::new("pdf", error.to_string())
}
