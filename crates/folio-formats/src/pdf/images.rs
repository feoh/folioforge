//! Handing a document's images to a PDF engine. The engine only ever sees
//! names chosen here, for bytes that the resource policy let us read: the
//! document's own paths never reach it.

use super::Intermediate;
use crate::registry::FormatError;
use crate::walk::{self, Part};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use folio_core::model::{Attr, DiagnosticCode, Document, Inline, MediaAsset};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A file to write beside the intermediate document.
pub(super) struct StagedImage {
    pub(super) name: String,
    pub(super) bytes: Arc<[u8]>,
}

/// The extension and media type of an image that the engines behind
/// `intermediate` draw themselves, told by its first bytes.
fn kind(intermediate: Intermediate, bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    // SVG is left out: it can name other files and addresses.
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(("jpg", "image/jpeg"))
    } else if (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"))
        && matches!(intermediate, Intermediate::Html | Intermediate::Typst)
    {
        Some(("gif", "image/gif"))
    } else if bytes.starts_with(b"%PDF-")
        && !matches!(intermediate, Intermediate::Html | Intermediate::Typst)
    {
        Some(("pdf", "application/pdf"))
    } else {
        None
    }
}

/// Whether an image dimension is a plain number with a known unit. Writers copy
/// dimensions into the engine's source.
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

/// Point every image of `document` at a staged file, or at its own bytes for an
/// HTML engine, which may not open local files. An image that cannot be read is
/// replaced by its description, as Pandoc does; nothing is fetched.
pub(super) fn stage(
    document: &mut Document,
    intermediate: Intermediate,
    context: &mut ConversionContext,
) -> Result<Vec<StagedImage>, FormatError> {
    let mut carried: BTreeMap<String, MediaAsset> = document
        .media_references
        .iter()
        .filter_map(|reference| {
            let asset = document.media.get(&reference.digest)?.clone();
            Some((reference.logical_path.clone(), asset))
        })
        .collect();
    let mut staged = Vec::new();
    // The new address of each old one.
    let mut addresses = BTreeMap::<String, String>::new();
    let mut failure = None;
    walk::document(document, &mut |part| {
        let Part::Inline(inline) = part else { return };
        let Inline::Image(attr, description, target) = inline else {
            return;
        };
        if failure.is_some() {
            return;
        }
        // Other attributes, such as `srcset`, can name files and addresses.
        attr.key_values.retain(|(name, value)| {
            matches!(name.as_str(), "width" | "height") && is_dimension(value)
        });
        if let Some(address) = addresses.get(&target.url) {
            target.url.clone_from(address);
            return;
        }
        if !carried.contains_key(&target.url) {
            match context.resolve(&target.url) {
                Ok(ResolvedResource::Embedded { asset, .. }) => {
                    carried.insert(target.url.clone(), asset);
                }
                Err(error) if error.code.is_limit() => {
                    failure = Some(error.to_string());
                    return;
                }
                Ok(ResolvedResource::Remote(_)) | Err(_) => {}
            }
        }
        let Some(asset) = carried.get(&target.url) else {
            context.warn(
                DiagnosticCode::ResourceNotFound,
                format!(
                    "Could not fetch resource {}: replacing image with description",
                    target.url
                ),
                None,
            );
            let attributes = Attr {
                identifier: String::new(),
                classes: vec!["image".into(), "placeholder".into()],
                key_values: Vec::new(),
            };
            *inline = Inline::Span(attributes, std::mem::take(description));
            return;
        };
        let Some((extension, media_type)) = kind(intermediate, &asset.bytes) else {
            failure = Some(format!(
                "cannot put image {:?} in a PDF: this engine route takes PNG and JPEG images, \
                 and no image is converted",
                target.url
            ));
            return;
        };
        let address = if intermediate == Intermediate::Html {
            format!("data:{media_type};base64,{}", STANDARD.encode(&asset.bytes))
        } else {
            let name = format!("image{}.{extension}", staged.len());
            staged.push(StagedImage {
                name: name.clone(),
                bytes: asset.bytes.clone(),
            });
            name
        };
        addresses.insert(std::mem::replace(&mut target.url, address.clone()), address);
    });
    match failure {
        Some(message) => Err(FormatError {
            exit_status: Some(43),
            ..FormatError::new("pdf", message)
        }),
        None => Ok(staged),
    }
}
