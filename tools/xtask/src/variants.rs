//! `xtask variants CASE` changes the document of a case in many small ways and
//! compares both programs on each result.
//!
//! A fix that fits only the document that was pinned passes its case, the gate
//! and the sweep. Its neighbours show it. With `--against`, a build from before
//! the change tells which of them the change made worse.

use super::sweep::Runner;
use super::{Config, Scratch, base_format, in_parallel, parse_cases, parse_config, verify_config};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// Variants that one run compares at most.
const MAX_VARIANTS: usize = 400;
/// Differences that are printed.
const MAX_PRINTED: usize = 12;

fn text(value: &str) -> Value {
    json!({"t": "Str", "c": value})
}

fn paragraph(value: &str) -> Value {
    json!({"t": "Para", "c": [text(value)]})
}

const BLOCKS: &[&str] = &[
    "Plain",
    "Para",
    "LineBlock",
    "CodeBlock",
    "RawBlock",
    "BlockQuote",
    "OrderedList",
    "BulletList",
    "DefinitionList",
    "Header",
    "HorizontalRule",
    "Table",
    "Figure",
    "Div",
];

fn is_block(node: &Value) -> bool {
    node["t"].as_str().is_some_and(|tag| BLOCKS.contains(&tag))
}

/// Other values for one node, which may be several nodes or none.
fn node_variants(node: &Value) -> Vec<Vec<Value>> {
    let mut out = vec![vec![], vec![node.clone(), node.clone()]];
    let tag = node["t"].as_str().unwrap_or_default();
    if is_block(node) {
        out.push(vec![paragraph("before"), node.clone()]);
        out.push(vec![node.clone(), paragraph("after")]);
        out.push(vec![json!({"t": "BulletList", "c": [[node]]})]);
        out.push(vec![json!({"t": "BlockQuote", "c": [node]})]);
        out.push(vec![json!({"t": "Div", "c": [["", [], []], [node]]})]);
    } else {
        for other in [text("w"), json!({"t": "Space"})] {
            out.push(vec![other.clone(), node.clone()]);
            out.push(vec![node.clone(), other]);
        }
        out.push(vec![json!({"t": "Emph", "c": [node]})]);
        out.push(vec![json!({"t": "Span", "c": [["", [], []], [node]]})]);
    }
    let swapped = |other: &str| {
        let mut node = node.clone();
        node["t"] = json!(other);
        vec![node]
    };
    match tag {
        "Plain" => out.push(swapped("Para")),
        "Para" => out.push(swapped("Plain")),
        "InlineMath" => out.push(swapped("DisplayMath")),
        "Space" => out.push(swapped("SoftBreak")),
        "SoftBreak" | "LineBreak" => out.push(swapped("Space")),
        "Header" => {
            for level in [0, 1, 2, 4, 7] {
                let mut node = node.clone();
                node["c"][0] = json!(level);
                out.push(vec![node]);
            }
        }
        _ => {}
    }
    out
}

fn string_variants(value: &str) -> Vec<String> {
    let mut out = ["", " ", "a b", "1.", "*", "a\nb"]
        .map(str::to_owned)
        .to_vec();
    out.extend([
        format!("{value}\n"),
        format!("\n{value}"),
        format!("{value} x"),
        format!("x{value}"),
    ]);
    out
}

/// Every document that differs from DOCUMENT in one place, the part at PART
/// being looked at. REBUILD puts a new part back into the document.
fn vary(part: &Value, parent: &str, rebuild: &dyn Fn(Value) -> Value, out: &mut Vec<Value>) {
    match part {
        Value::Array(items) => {
            let is_attr = items.len() == 3
                && items[0].is_string()
                && items[1].is_array()
                && items[2].is_array();
            if is_attr {
                for attr in [
                    json!(["", [], []]),
                    json!(["i", [], []]),
                    json!(["", ["c"], []]),
                    json!(["", [], [["k", "v"]]]),
                ] {
                    out.push(rebuild(attr));
                }
                return;
            }
            let is_nodes = !items.is_empty()
                && items.iter().all(|item| {
                    item["t"].as_str().is_some_and(|tag| {
                        !tag.starts_with("Align") && !tag.starts_with("ColWidth")
                    })
                });
            let is_items = matches!(parent, "BulletList" | "OrderedList" | "LineBlock")
                && items.iter().all(Value::is_array);
            for (index, item) in items.iter().enumerate() {
                let splice = |replacement: Vec<Value>| {
                    let mut items = items.clone();
                    items.splice(index..=index, replacement);
                    rebuild(Value::Array(items))
                };
                if is_nodes {
                    out.extend(node_variants(item).into_iter().map(&splice));
                } else if is_items {
                    out.push(splice(vec![item.clone(), item.clone()]));
                    out.push(splice(vec![json!([])]));
                    out.push(splice(vec![item.clone(), json!([])]));
                }
                let parent = if parent == "OrderedList" && index == 1 {
                    "BulletList"
                } else {
                    ""
                };
                vary(item, parent, &|item| splice(vec![item]), out);
            }
        }
        Value::Object(fields) if fields.contains_key("c") => {
            let tag = part["t"].as_str().unwrap_or_default();
            let content = |value: Value| {
                let mut part = part.clone();
                part["c"] = value;
                rebuild(part)
            };
            vary(&part["c"], tag, &content, out);
        }
        Value::String(value) => {
            out.extend(
                string_variants(value)
                    .into_iter()
                    .map(|value| rebuild(json!(value))),
            );
        }
        _ => {}
    }
}

fn variants(document: &Value) -> Vec<Value> {
    let rebuild = |blocks: Value| {
        let mut document = document.clone();
        document["blocks"] = blocks;
        document
    };
    let mut all = vec![document.clone()];
    vary(&document["blocks"], "", &rebuild, &mut all);
    for name in document["meta"]
        .as_object()
        .into_iter()
        .flat_map(|meta| meta.keys())
    {
        let content = |value: Value| {
            let mut document = document.clone();
            document["meta"][name] = value;
            document
        };
        vary(&document["meta"][name], "", &content, &mut all);
    }
    let mut seen = BTreeSet::new();
    all.retain(|variant| seen.insert(variant.to_string()));
    // An even selection, so that no part of a large document is left out.
    let step = all.len().div_ceil(MAX_VARIANTS).max(1);
    all.into_iter().step_by(step).collect()
}

/// The options of a case for documents outside its directory: a value that
/// names a file beside the case becomes an absolute path.
fn portable_options(options: &[String], directory: &Path) -> Vec<String> {
    options
        .iter()
        .map(|option| match option.split_once('=') {
            Some((name, value)) if !value.is_empty() && directory.join(value).is_file() => {
                format!("{name}={}", directory.join(value).display())
            }
            _ => option.clone(),
        })
        .collect()
}

pub(super) fn run(args: &[OsString]) -> Result<(), String> {
    let mut rest = Vec::new();
    let mut against = None;
    let mut writers = None;
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        let name = argument.to_str().unwrap_or_default();
        if !matches!(name, "--against" | "--writers") {
            rest.push(argument.clone());
            continue;
        }
        let value = args
            .next()
            .and_then(|value| value.to_str())
            .ok_or_else(|| format!("{name} requires a value"))?;
        if name == "--against" {
            against = Some(PathBuf::from(value));
        } else {
            writers = Some(value.split(',').map(str::to_owned).collect::<Vec<_>>());
        }
    }
    let (config, positionals) = parse_config(&rest)?;
    let [id] = positionals.as_slice() else {
        return Err("usage: xtask variants CASE [--writers A,B] [--against FOLIOFORGE]".into());
    };
    let cases = parse_cases()?;
    let case = cases
        .iter()
        .find(|case| &case.id == id)
        .ok_or_else(|| format!("no case {id:?}"))?;
    if case.reader != "json" {
        return Err(format!(
            "{id} is a {} reader case; write variants of its input by hand",
            case.reader
        ));
    }
    let document: Value = serde_json::from_slice(
        &fs::read(&case.input).map_err(|error| format!("cannot read the case: {error}"))?,
    )
    .map_err(|error| format!("invalid document: {error}"))?;
    let scratch =
        Scratch::new().map_err(|error| format!("cannot create scratch directory: {error}"))?;
    let home = scratch.0.join("home");
    verify_config(&config, &home)?;
    let before = against
        .map(|folioforge| fs::canonicalize(&folioforge).map_err(|error| error.to_string()))
        .transpose()?
        .map(|folioforge| Config {
            pandoc: config.pandoc.clone(),
            archive: config.archive.clone(),
            folioforge,
            pdf_engine: None,
            pdf_tools_dir: None,
        });
    let options = fs::canonicalize(&case.input)
        .ok()
        .and_then(|input| {
            let directory = input.parent()?;
            Some(portable_options(&case.writer_options, directory))
        })
        .unwrap_or_else(|| case.writer_options.clone());
    if !options.is_empty() {
        println!("OPTIONS {}", case.writer_options.join(" "));
    }
    let runner = Runner::new(&config, &home, &scratch, false).with_options(options.clone());
    let earlier = before
        .as_ref()
        .map(|config| Runner::new(config, &home, &scratch, false).with_options(options.clone()));

    let writers = writers.unwrap_or_else(|| vec![base_format(&case.writer).to_owned()]);
    let directory = scratch.0.join("variants");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let documents = variants(&document);
    let jobs = writers
        .iter()
        .flat_map(|writer| documents.iter().map(move |document| (writer, document)))
        .enumerate()
        .collect::<Vec<_>>();
    let threads = std::thread::available_parallelism().map_or(1, |count| count.get().div_ceil(4));
    let results = in_parallel(&jobs, threads, |(index, (writer, document))| {
        let input = directory.join(format!("{index}.json"));
        fs::write(&input, document.to_string()).map_err(|error| error.to_string())?;
        let matched_before = earlier
            .as_ref()
            .is_some_and(|earlier| earlier.difference("json", writer, &input).is_none());
        let detail = runner.difference("json", writer, &input);
        let mut lost = Vec::new();
        if detail.is_some() {
            let before = earlier
                .as_ref()
                .map(|earlier| earlier.lost_words("json", writer, &input))
                .unwrap_or_default();
            lost = runner.lost_words("json", writer, &input);
            lost.retain(|word| !before.contains(word));
        }
        Ok::<_, String>((matched_before, detail, lost))
    });
    for runner in earlier.iter().chain([&runner]) {
        runner.check_started()?;
    }
    let mut differing = Vec::new();
    let mut before_count = 0;
    let mut losing = 0;
    for ((_, (writer, document)), result) in jobs.iter().zip(results) {
        let (matched_before, detail, lost) = result?;
        before_count += usize::from(matched_before);
        if let Some(mut detail) = detail {
            if !lost.is_empty() {
                losing += 1;
                detail = format!("TEXT LOST {lost:?}: {detail}");
            }
            differing.push((
                matched_before || !lost.is_empty(),
                document["blocks"].to_string(),
                *writer,
                detail,
            ));
        }
    }
    // What became worse comes first, and small documents before large ones.
    differing.sort_by_key(|(is_worse, blocks, ..)| (!is_worse, blocks.len()));
    for (is_worse, blocks, writer, detail) in differing.iter().take(MAX_PRINTED) {
        let mark = if *is_worse { "WORSE" } else { "DIFF" };
        println!(
            "{mark} {writer} {}\n  {}",
            blocks.chars().take(400).collect::<String>(),
            detail.chars().take(300).collect::<String>()
        );
    }
    let worse = differing.iter().filter(|(is_worse, ..)| *is_worse).count();
    println!(
        "VARIANTS {} of {} match Pandoc, {} differ{}",
        jobs.len() - differing.len(),
        jobs.len(),
        differing.len(),
        if earlier.is_some() {
            format!("; {before_count} matched before your change, {worse} of them differ now")
        } else {
            String::new()
        }
    );
    if earlier.is_some() && worse == 0 && jobs.len() - differing.len() > before_count {
        println!("BETTER, and nothing got worse: commit it.");
    }
    if losing > 0 {
        return Err(format!(
            "{losing} variants lose text that Pandoc keeps; never commit that"
        ));
    }
    if worse > 0 {
        return Err(format!("{worse} variants got worse"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{portable_options, variants};
    use serde_json::json;

    #[test]
    fn options_that_name_a_file_beside_the_case_become_absolute() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let options = ["--standalone", "--csl=Cargo.toml", "--wrap=none"].map(str::to_owned);
        let expected = format!("--csl={}", directory.join("Cargo.toml").display());
        assert_eq!(
            portable_options(&options, directory),
            ["--standalone", expected.as_str(), "--wrap=none"]
        );
    }

    #[test]
    fn variants_change_one_place_and_keep_the_document_well_formed() {
        let document = json!({"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [
            {"t": "BulletList", "c": [[{"t": "Plain", "c": [{"t": "Str", "c": "a"}]}]]},
        ]});
        let found = variants(&document);
        let has = |blocks: serde_json::Value| found.iter().any(|found| found["blocks"] == blocks);
        assert_eq!(found[0], document);
        assert!(has(json!([])));
        assert!(has(json!([{"t": "BulletList", "c": [[]]}])));
        assert!(has(
            json!([{"t": "BulletList", "c": [[{"t": "Para", "c": [{"t": "Str", "c": "a"}]}]]}])
        ));
        assert!(has(
            json!([{"t": "BulletList", "c": [[{"t": "Plain", "c": []}]]}])
        ));
        assert!(found.iter().all(|found| found["blocks"].is_array()));
    }
}
