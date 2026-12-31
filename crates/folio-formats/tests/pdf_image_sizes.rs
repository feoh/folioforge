//! How the writers share the work of measuring PDF images.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use flate2::{Compression, write::ZlibEncoder};
use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::io::{Cursor, Read as _, Write as _};

const PAGE: &[u8] = b"5 0 << /Type /Page /MediaBox [0 0 440 110] >>";

/// A PDF whose object stream holds this.
fn pdf(objects: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(objects).unwrap();
    [
        b"%PDF-1.5\n1 0 obj\n<< /Type /ObjStm >>\nstream\n",
        &encoder.finish().unwrap()[..],
        b"\nendstream\nendobj\n",
    ]
    .concat()
}

/// The output for a figure with each image, and the warnings.
fn write(format: &str, media_type: &str, images: &[&[u8]]) -> (Vec<u8>, Vec<String>) {
    let blocks: Vec<_> = images
        .iter()
        .map(|image| {
            let url = format!("data:{media_type};base64,{}", STANDARD.encode(image));
            serde_json::json!({"t": "Figure", "c": [["", [], []], [null, []], [
                {"t": "Plain", "c": [{"t": "Image", "c": [["", [], []], [], [url, ""]]}]}
            ]]})
        })
        .collect();
    let document = serde_json::json!({
        "pandoc-api-version": [1, 23, 1], "meta": {}, "blocks": blocks
    });
    let document = folio_formats::json::decode(document.to_string().as_bytes()).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: env!("CARGO_MANIFEST_DIR").into(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer(format)
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    let warnings = context.take_warnings();
    let warnings = warnings.into_iter().map(|warning| warning.message);
    (output.main, warnings.collect())
}

fn part(package: &[u8], name: &str) -> Option<String> {
    let mut package = zip::ZipArchive::new(Cursor::new(package)).unwrap();
    let mut text = String::new();
    let mut part = package.by_name(name).ok()?;
    part.read_to_string(&mut text).unwrap();
    Some(text)
}

/// One image that takes more work than allowed, and one that takes much.
fn costly() -> (Vec<u8>, Vec<u8>) {
    let spaces = vec![b' '; 16 << 20];
    let much = [&spaces[..6 << 20], PAGE].concat();
    (pdf(&spaces), pdf(&much))
}

#[test]
fn docx_and_pptx_warn_when_the_work_runs_out() {
    let (hostile, _) = costly();
    let sound = pdf(PAGE);
    let without_box = pdf(b"5 0 << /Type /Page >>");
    let images = [&hostile[..], &sound, &without_box];
    let warning = "could not determine image size for data: too much work to unpack the PDF";

    let (output, warnings) = write("docx", "application/pdf", &images);
    let body = part(&output, "word/document.xml").unwrap();
    // Pandoc says nothing about an image without a box.
    assert_eq!(warnings, [warning]);
    assert_eq!(
        body.matches("<wp:extent cx=\"3810000\" cy=\"2540000\"")
            .count(),
        2
    );
    assert_eq!(
        body.matches("<wp:extent cx=\"5334000\" cy=\"1333500\"")
            .count(),
        1
    );

    let (output, warnings) = write("pptx", "application/pdf", &images);
    assert_eq!(warnings, [warning]);
    let slides: String = (1..=images.len())
        .filter_map(|number| part(&output, &format!("ppt/slides/slide{number}.xml")))
        .collect();
    let pictures = slides.split("<p:pic>").skip(1);
    let ratios: Vec<f64> = pictures
        .map(|picture| {
            let side = |name: &str| -> f64 {
                let start = picture.find(name).unwrap() + name.len();
                let digits = picture[start..].split('"').next().unwrap();
                digits.parse().unwrap()
            };
            (side("<a:ext cx=\"") / side("cy=\"") * 10.0).round()
        })
        .collect();
    assert_eq!(ratios, [15.0, 40.0, 15.0]);
}

#[test]
fn a_size_found_after_the_work_ran_out_is_doubtful() {
    let (hostile, _) = costly();
    let later = [&hostile[..], b"/MediaBox [0 0 440 110]\n"].concat();
    let sound = pdf(PAGE);
    let warning = "could not determine image size for data: too much work to unpack the PDF";
    for (format, media_type) in [
        ("docx", "application/pdf"),
        ("pptx", "application/pdf"),
        ("odt", "application/pdf"),
        ("icml", "application/pdf"),
        ("rtf", "image/png"),
    ] {
        let (_, warnings) = write(format, media_type, &[&later, &sound, &later]);
        assert_eq!(warnings, [warning], "{format}");
        // An unknown size gives one warning, and none for the next image.
        let (_, warnings) = write(format, media_type, &[&hostile, &sound]);
        assert_eq!(warnings.len(), 1, "{format}: {warnings:?}");
    }
}

#[test]
fn an_image_is_measured_once_however_often_it_is_used() {
    let (hostile, much) = costly();
    let sound = pdf(PAGE);
    // The work that all images share is not enough to measure `much` ten times.
    let mut images = vec![&much[..]; 10];
    images.extend([&hostile[..], &hostile, &sound]);

    let (output, _) = write("rtf", "image/png", &images);
    let output = String::from_utf8(output).unwrap();
    assert_eq!(output.matches("\\picw440\\pich110").count(), 11);

    let (output, _) = write("odt", "application/pdf", &images);
    let content = part(&output, "content.xml").unwrap();
    assert_eq!(content.matches("svg:width=\"440.0pt\"").count(), 11);

    let (output, _) = write("docx", "application/pdf", &images);
    let body = part(&output, "word/document.xml").unwrap();
    assert_eq!(
        body.matches("<wp:extent cx=\"5334000\" cy=\"1333500\"")
            .count(),
        11
    );

    let (output, _) = write("icml", "application/pdf", &images);
    let output = String::from_utf8(output).unwrap();
    assert_eq!(output.matches("Right=\"440\" Bottom=\"110\"").count(), 11);
}
