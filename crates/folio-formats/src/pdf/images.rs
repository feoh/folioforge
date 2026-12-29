//! Only these generated filenames, never the original image references, reach TeX.

use super::{EngineRoute, MAX_ENGINE_OUTPUT};
use crate::latex::engine::is_svg;
use crate::registry::FormatError;
use crate::walk::{self, Part};
use folio_core::model::{Attr, ContentDigest, DiagnosticCode, Document, Inline};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) struct StagedImage {
    pub(super) name: String,
    pub(super) bytes: Arc<[u8]>,
}

pub(super) fn check_references(
    route: EngineRoute,
    count: u64,
    context: &ConversionContext,
) -> Result<(), FormatError> {
    if count == 0 {
        return Ok(());
    }
    // In particular, don't even resolve document paths on Windows: filesystem
    // canonicalization can contact a UNC share before the resource root check.
    if !cfg!(unix) || !route.accepts_math_and_images() {
        return Err(FormatError::new(
            "pdf",
            "images are not supported on this PDF engine route or platform (requires pdflatex, pdflatex-dev or xelatex on Unix)",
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

fn raster_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else {
        None
    }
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
    context: &mut ConversionContext,
) -> Result<Vec<StagedImage>, FormatError> {
    context.check_time().map_err(resource_error)?;
    let quotas = context.resource_quotas();
    let carried: HashMap<&str, _> = source
        .media_references
        .iter()
        .filter_map(|reference| {
            let asset = source.media.get(&reference.digest)?;
            Some((reference.logical_path.as_str(), asset))
        })
        .collect();
    let mut staged = Vec::<StagedImage>::new();
    let mut by_digest = HashMap::<ContentDigest, usize>::new();
    let mut by_reference = HashMap::<String, usize>::new();
    let mut total = 0u64;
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
            if let Some(&index) = by_reference.get(&target.url) {
                target.url = staged[index].name.clone();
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
            let index = match by_digest.get(&asset.digest) {
                Some(&index) => index,
                None => {
                    if is_svg(&target.url) || asset.media_type.as_deref() == Some("image/svg+xml") {
                        // Pandoc converts these with rsvg-convert. Where that
                        // is not installed, it warns and the engine fails.
                        return Err(FormatError {
                            engine_status: Some(43),
                            ..FormatError::new(
                                "pdf",
                                format!(
                                    "could not convert image {}: SVG images are not supported in PDF; use PNG or JPEG",
                                    target.url
                                ),
                            )
                        });
                    }
                    let extension = raster_extension(&asset.bytes).ok_or_else(|| {
                        FormatError::new("pdf", "PDF image staging supports only PNG and JPEG")
                    })?;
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
                    if total > quotas.max_total_bytes.min(MAX_ENGINE_OUTPUT) {
                        return Err(FormatError::new(
                            "pdf",
                            "PDF image staging byte limit exceeded",
                        ));
                    }
                    let index = staged.len();
                    by_digest.insert(asset.digest, index);
                    staged.push(StagedImage {
                        name: format!("image-{index:x}.{extension}"),
                        bytes: Arc::clone(&asset.bytes),
                    });
                    index
                }
            };
            let original = std::mem::replace(&mut target.url, staged[index].name.clone());
            by_reference.insert(original, index);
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
    Ok(staged)
}

fn resource_error(error: folio_core::model::Diagnostic) -> FormatError {
    FormatError::new("pdf", error.to_string())
}
