use folio_core::model::{ContentDigest, MediaAsset, MediaReference};
use folio_formats::registry::{BufferedOutput, Direction, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Arc;

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

fn base64_decode(value: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = Vec::new();
    for chunk in value.as_bytes().chunks(4) {
        let values = chunk
            .iter()
            .map(|byte| {
                ALPHABET
                    .iter()
                    .position(|candidate| candidate == byte)
                    .unwrap_or(0) as u32
            })
            .collect::<Vec<_>>();
        let word = (values[0] << 18)
            | (values[1] << 12)
            | (values.get(2).copied().unwrap_or(0) << 6)
            | values.get(3).copied().unwrap_or(0);
        result.push((word >> 16) as u8);
        if chunk.get(2) != Some(&b'=') {
            result.push((word >> 8) as u8);
        }
        if chunk.get(3) != Some(&b'=') {
            result.push(word as u8);
        }
    }
    result
}

fn write(source: &[u8]) -> (Value, folio_core::model::Document) {
    let document = folio_formats::json::decode(source).unwrap();
    let registry = FormatRegistry::builtins();
    let mut output = BufferedOutput::default();
    registry
        .writer("ipynb")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();
    (serde_json::from_slice(&output.main).unwrap(), document)
}

#[test]
fn ipynb_writer_emits_empty_and_minimal_notebooks() {
    let registry = FormatRegistry::builtins();
    assert!(registry.names(Direction::Output).contains(&"ipynb"));
    assert!(registry.names(Direction::Input).contains(&"ipynb"));
    assert!(registry.reader("ipynb").is_ok());

    let (empty, _) = write(include_bytes!("compat/man/writer/empty.json"));
    assert_eq!(empty["cells"], serde_json::json!([]));
    assert_eq!(empty["nbformat"], 4);
    assert_eq!(empty["nbformat_minor"], 5);
    assert_eq!(empty["metadata"], serde_json::json!({}));

    let (minimal, _) = write(include_bytes!("compat/ipynb/writer/minimal.json"));
    assert_eq!(minimal["cells"][0]["cell_type"], "markdown");
    assert_eq!(
        minimal["cells"][0]["source"],
        serde_json::json!(["One line."])
    );
    assert_eq!(minimal["cells"][0]["metadata"], serde_json::json!({}));
    assert!(minimal["cells"][0]["id"].as_str().unwrap().contains('-'));

    let (raw_only, _) = write(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"RawBlock","c":["ipynb","ignored"]}]}"#,
    );
    assert_eq!(raw_only["cells"][0]["source"], serde_json::json!([]));
}

#[test]
fn cells_outputs_and_metadata_match_pandoc_314() {
    for name in [
        "code-cells",
        "cell-divisions",
        "loose-blocks",
        "raw-cells",
        "nested-outputs",
        "metadata",
    ] {
        let path = |suffix: &str| format!("tests/compat/ipynb/writer/{name}{suffix}");
        let (mut notebook, _) = write(&std::fs::read(path(".json")).unwrap());
        for cell in notebook["cells"].as_array_mut().unwrap() {
            let id = cell["id"].as_str().unwrap();
            if id.len() == 36 && id.as_bytes()[14] == b'4' {
                cell["id"] = "generated".into();
            }
        }
        let expected: Value =
            serde_json::from_slice(&std::fs::read(path(".expected.ipynb")).unwrap()).unwrap();
        assert_eq!(notebook, expected, "{name}");
    }
}

#[test]
fn ipynb_lossy_probe_records_notebook_only_fields_and_attachment_digest() {
    let notebook: Value = serde_json::from_slice(include_bytes!(
        "compat/ipynb/writer/notebook-only-lossy-probe.ipynb"
    ))
    .unwrap();
    let cells = notebook["cells"].as_array().unwrap();
    assert_eq!(
        cells
            .iter()
            .map(|cell| cell["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["md-cell", "code-cell"]
    );
    assert_eq!(notebook["metadata"]["kernelspec"]["name"], "python3");
    assert_eq!(cells[0]["metadata"]["tags"][0], "probe");
    assert_eq!(
        cells[0]["source"],
        serde_json::json!(["See ", "![pixel](attachment:pixel.png)"])
    );
    assert_eq!(cells[1]["execution_count"], 3);
    assert_eq!(cells[1]["outputs"][0]["output_type"], "stream");
    assert_eq!(cells[1]["outputs"][1]["data"]["image/png"], "aGVsbG8=");
    assert_eq!(cells[1]["outputs"][1]["data"]["text/plain"][0], "pixel");
    assert_eq!(
        cells[1]["attachments"]["pixel.png"]["image/png"],
        "aGVsbG8="
    );
    let attachment = base64_decode("aGVsbG8=");
    assert_eq!(
        format!("{:x}", Sha256::digest(attachment)),
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
}

#[test]
fn ipynb_writer_matches_pandoc_lossy_notebook_projection_without_mutating_media() {
    let (_, mut document) = write(include_bytes!("compat/ipynb/writer/independent-probe.json"));
    let bytes: Arc<[u8]> = Arc::from([0x89, b'P', b'N', b'G'].as_slice());
    let digest = ContentDigest([0x5a; 32]);
    document
        .media
        .insert(MediaAsset {
            logical_paths: vec!["figure.png".into()],
            digest,
            media_type: Some("image/png".into()),
            bytes: bytes.clone(),
        })
        .unwrap();
    document.media_references.push(MediaReference {
        logical_path: "figure.png".into(),
        digest,
    });
    let before = document.media.get(&digest).unwrap().clone();

    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer("ipynb")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();
    let notebook: Value = serde_json::from_slice(&output.main).unwrap();
    assert_eq!(notebook["metadata"], serde_json::json!({}));
    assert_eq!(notebook["cells"].as_array().unwrap().len(), 1);
    let cell = &notebook["cells"][0];
    assert_eq!(cell["cell_type"], "markdown");
    assert_eq!(cell["metadata"], serde_json::json!({}));
    let source = cell["source"].as_array().unwrap();
    assert!(source.iter().all(Value::is_string), "source is list-valued");
    let source = source
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()
        .unwrap()
        .join("");
    assert!(source.find("first").unwrap() < source.find("``` python").unwrap());
    assert!(source.find("``` python").unwrap() < source.find("last").unwrap());
    assert!(source.contains("attachment:figure.png"));
    assert!(cell.get("execution_count").is_none());
    assert!(cell.get("outputs").is_none());
    assert_eq!(document.media.get(&digest).unwrap(), &before);
    assert_eq!(
        document.media.get(&digest).unwrap().bytes.as_ref(),
        bytes.as_ref()
    );
}
