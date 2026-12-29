use std::collections::HashSet;
use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const VERSION: &str = "3.14";
const RELEASE_URL: &str =
    "https://github.com/jgm/pandoc/releases/download/3.14/pandoc-3.14-linux-amd64.tar.gz";
const MANUAL_URL: &str = "https://github.com/jgm/pandoc/blob/3.14/MANUAL.txt";
const ARCHIVE_SHA256: &str = "c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8";
const INPUTS: &[&str] = &[
    "asciidoc",
    "biblatex",
    "bibtex",
    "bits",
    "commonmark",
    "commonmark_x",
    "creole",
    "csljson",
    "csv",
    "djot",
    "docbook",
    "docx",
    "dokuwiki",
    "endnotexml",
    "epub",
    "fb2",
    "fodt",
    "gfm",
    "haddock",
    "html",
    "ipynb",
    "jats",
    "jira",
    "json",
    "latex",
    "man",
    "markdown",
    "markdown_github",
    "markdown_mmd",
    "markdown_phpextra",
    "markdown_strict",
    "mdoc",
    "mediawiki",
    "muse",
    "native",
    "odt",
    "opml",
    "org",
    "pod",
    "pptx",
    "ris",
    "rst",
    "rtf",
    "t2t",
    "textile",
    "tikiwiki",
    "tsv",
    "twiki",
    "typst",
    "vimwiki",
    "xlsx",
    "xml",
];
const OUTPUTS: &[&str] = &[
    "ansi",
    "asciidoc",
    "asciidoc_legacy",
    "asciidoctor",
    "bbcode",
    "bbcode_fluxbb",
    "bbcode_hubzilla",
    "bbcode_phpbb",
    "bbcode_steam",
    "bbcode_xenforo",
    "beamer",
    "biblatex",
    "bibtex",
    "chunkedhtml",
    "commonmark",
    "commonmark_x",
    "context",
    "csljson",
    "djot",
    "docbook",
    "docbook4",
    "docbook5",
    "docx",
    "dokuwiki",
    "dzslides",
    "epub",
    "epub2",
    "epub3",
    "fb2",
    "fodt",
    "gfm",
    "haddock",
    "html",
    "html4",
    "html5",
    "icml",
    "ipynb",
    "jats",
    "jats_archiving",
    "jats_articleauthoring",
    "jats_publishing",
    "jira",
    "json",
    "latex",
    "man",
    "markdown",
    "markdown_github",
    "markdown_mmd",
    "markdown_phpextra",
    "markdown_strict",
    "markua",
    "mediawiki",
    "ms",
    "muse",
    "native",
    "odt",
    "opendocument",
    "opml",
    "org",
    "pdf",
    "plain",
    "pptx",
    "revealjs",
    "rst",
    "rtf",
    "s5",
    "slideous",
    "slidy",
    "t2t",
    "tei",
    "texinfo",
    "textile",
    "typst",
    "vimdoc",
    "xml",
    "xwiki",
    "zimwiki",
];

#[derive(Clone)]
struct Query {
    stdout: String,
    stderr: String,
    status: i32,
}

#[derive(Clone)]
struct Extension {
    name: String,
    enabled: bool,
}

#[derive(Clone)]
struct Format {
    name: String,
    owner: String,
    extension_file: String,
    extension_status: i32,
    extensions: Vec<Extension>,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("pandoc-inventory: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut pandoc = None;
    let mut archive = None;
    let mut mode = None;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--pandoc" => pandoc = args.next().map(PathBuf::from),
            "--archive" => archive = args.next().map(PathBuf::from),
            "--write" if mode.is_none() => mode = Some("write"),
            "--check" if mode.is_none() => mode = Some("check"),
            "--help" | "-h" => {
                println!(
                    "Usage: pandoc-inventory --pandoc PATH --archive PATH (--write|--check)\n\nUse only the checksum-pinned official Pandoc 3.14 Linux amd64 release archive."
                );
                return Ok(());
            }
            _ => return Err(format!("unknown or duplicate argument: {arg}").into()),
        }
    }

    let pandoc = pandoc.ok_or("--pandoc PATH is required")?;
    let archive = archive.ok_or("--archive PATH is required")?;
    let mode = mode.ok_or("choose exactly one of --write or --check")?;
    verify_archive(&archive)?;

    let version = query(&pandoc, &["--version"])?;
    if version.status != 0 || !version.stdout.starts_with("pandoc 3.14\n") {
        return Err(format!(
            "unexpected Pandoc version output: {}",
            version.stdout.lines().next().unwrap_or("<empty>")
        )
        .into());
    }
    let input = query(&pandoc, &["--list-input-formats"])?;
    let output = query(&pandoc, &["--list-output-formats"])?;
    require_success("--list-input-formats", &input)?;
    require_success("--list-output-formats", &output)?;
    let input_names = parse_names("input", &input.stdout)?;
    let output_names = parse_names("output", &output.stdout)?;
    if input_names != INPUTS || output_names != OUTPUTS {
        return Err(format!(
            "format inventory differs from the pinned 3.14 lists ({} inputs, {} outputs)",
            input_names.len(),
            output_names.len()
        )
        .into());
    }
    if !input_names.contains(&"xlsx".to_owned())
        || output_names.contains(&"xlsx".to_owned())
        || !output_names.contains(&"pdf".to_owned())
        || input_names.contains(&"pdf".to_owned())
    {
        return Err(
            "reader/writer direction check failed: XLSX must be input-only and PDF output-only"
                .into(),
        );
    }
    if input_names.len() * output_names.len() != 4_004 {
        return Err("directed pair count is not 4,004".into());
    }

    let mut names: Vec<String> = input_names.iter().chain(&output_names).cloned().collect();
    names.sort();
    names.dedup();
    let mut extension_queries = Vec::new();
    for name in &names {
        extension_queries.push((
            name.clone(),
            query(&pandoc, &[&format!("--list-extensions={name}")])?,
        ));
    }
    let extension_map: Vec<(String, Query, Vec<Extension>)> = extension_queries
        .into_iter()
        .map(|(name, query)| {
            let extensions = if query.status == 0 {
                parse_extensions(&query.stdout)?
            } else {
                Vec::new()
            };
            Ok((name, query, extensions))
        })
        .collect::<Result<_, Box<dyn Error>>>()?;

    let input_formats = formats(&input_names, "reader", &extension_map);
    let output_formats = formats(&output_names, "writer", &extension_map);
    check_owners("reader", &input_formats)?;
    check_owners("writer", &output_formats)?;

    let root = PathBuf::from("compat/3.14");
    let mut expected = vec![
        ("raw/version.stdout".to_owned(), version.stdout.into_bytes()),
        ("raw/version.stderr".to_owned(), version.stderr.into_bytes()),
        (
            "raw/input-formats.stdout".to_owned(),
            input.stdout.into_bytes(),
        ),
        (
            "raw/input-formats.stderr".to_owned(),
            input.stderr.into_bytes(),
        ),
        (
            "raw/output-formats.stdout".to_owned(),
            output.stdout.into_bytes(),
        ),
        (
            "raw/output-formats.stderr".to_owned(),
            output.stderr.into_bytes(),
        ),
    ];
    for (name, query, _) in &extension_map {
        expected.push((
            format!("raw/extensions/{name}.stdout"),
            query.stdout.as_bytes().to_vec(),
        ));
        expected.push((
            format!("raw/extensions/{name}.stderr"),
            query.stderr.as_bytes().to_vec(),
        ));
    }
    let generated_manifest = manifest(&input_formats, &output_formats, &extension_map);
    let manifest_path = root.join("manifest.json");
    let current_manifest = fs::read_to_string(&manifest_path)?;
    let generated_manifest = preserve_curated_manifest_sections(
        &generated_manifest,
        &current_manifest,
        &["conversion_options", "non_conversion_cli_features"],
    )?;
    expected.push(("manifest.json".to_owned(), generated_manifest.into_bytes()));

    if mode == "write" {
        for (relative, bytes) in expected {
            let path = root.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, bytes)?;
        }
        println!("wrote Pandoc {VERSION} inventory: 52 readers, 77 writers, 4,004 directed pairs");
    } else {
        let mut errors = Vec::new();
        for (relative, expected_bytes) in expected {
            let path = root.join(&relative);
            match fs::read(&path) {
                Ok(actual) if actual == expected_bytes => {}
                Ok(_) => errors.push(format!("{} differs", path.display())),
                Err(error) => errors.push(format!("{}: {error}", path.display())),
            }
        }
        if !errors.is_empty() {
            return Err(format!("inventory verification failed:\n{}", errors.join("\n")).into());
        }
        println!(
            "verified byte-identical Pandoc {VERSION} inventory: 52 readers, 77 writers, 4,004 directed pairs"
        );
    }
    Ok(())
}

fn query(pandoc: &Path, args: &[&str]) -> Result<Query, Box<dyn Error>> {
    let output = Command::new(pandoc)
        .env("HOME", "/folioforge-pandoc-home")
        .env("XDG_DATA_HOME", "/folioforge-pandoc-home/.local/share")
        .args(args)
        .output()?;
    Ok(capture(output))
}

fn capture(output: Output) -> Query {
    Query {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        status: output.status.code().unwrap_or(-1),
    }
}

fn require_success(label: &str, query: &Query) -> Result<(), Box<dyn Error>> {
    if query.status != 0 {
        return Err(format!("{label} exited {}: {}", query.status, query.stderr).into());
    }
    Ok(())
}

fn parse_names(direction: &str, stdout: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let names: Vec<String> = stdout.lines().map(str::to_owned).collect();
    let mut sorted = names.clone();
    sorted.sort();
    if names != sorted
        || names
            .iter()
            .any(|name| name.is_empty() || name.trim() != name)
    {
        return Err(
            format!("{direction} format listing is not cleanly sorted, one name per line").into(),
        );
    }
    let unique: HashSet<&str> = names.iter().map(String::as_str).collect();
    if unique.len() != names.len() {
        return Err(format!("duplicate {direction} format names").into());
    }
    Ok(names)
}

fn parse_extensions(stdout: &str) -> Result<Vec<Extension>, Box<dyn Error>> {
    let mut result = Vec::new();
    for line in stdout.lines() {
        let (enabled, name) = match line.as_bytes().first() {
            Some(b'+') => (true, &line[1..]),
            Some(b'-') => (false, &line[1..]),
            _ => return Err(format!("invalid --list-extensions row: {line:?}").into()),
        };
        if name.is_empty() {
            return Err("empty extension name".into());
        }
        result.push(Extension {
            name: name.to_owned(),
            enabled,
        });
    }
    let mut sorted: Vec<&str> = result
        .iter()
        .map(|extension| extension.name.as_str())
        .collect();
    sorted.sort();
    if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("duplicate extension name".into());
    }
    Ok(result)
}

fn formats(
    names: &[String],
    direction: &str,
    extension_map: &[(String, Query, Vec<Extension>)],
) -> Vec<Format> {
    names
        .iter()
        .map(|name| {
            let (extension_name, query, extensions) = extension_map
                .iter()
                .find(|(extension_name, _, _)| extension_name == name)
                .expect("extension query for every format");
            let canonical = canonical(direction, name);
            Format {
                name: name.clone(),
                owner: format!("folio-formats::{direction}::{canonical}"),
                extension_file: format!("raw/extensions/{extension_name}.stdout"),
                extension_status: query.status,
                extensions: extensions.clone(),
            }
        })
        .collect()
}

fn canonical<'a>(direction: &str, name: &'a str) -> &'a str {
    match (direction, name) {
        ("reader", "bits") => "jats",
        ("writer", "asciidoctor") => "asciidoc",
        ("writer", "docbook4") => "docbook",
        ("writer", "epub3") => "epub",
        ("writer", "html5") => "html",
        ("writer", "jats") => "jats_archiving",
        _ => name,
    }
}

fn check_owners(direction: &str, formats: &[Format]) -> Result<(), Box<dyn Error>> {
    let mut seen = HashSet::new();
    for format in formats {
        if !seen.insert(format.owner.as_str()) {
            let permitted = matches!(
                (direction, format.name.as_str()),
                ("reader", "bits" | "jats")
                    | (
                        "writer",
                        "asciidoc"
                            | "asciidoctor"
                            | "docbook"
                            | "docbook4"
                            | "epub"
                            | "epub3"
                            | "html"
                            | "html5"
                            | "jats"
                            | "jats_archiving"
                    )
            );
            if !permitted {
                return Err(format!("duplicate {direction} ownership: {}", format.owner).into());
            }
        }
    }
    Ok(())
}

fn preserve_curated_manifest_sections(
    generated: &str,
    current: &str,
    keys: &[&str],
) -> Result<String, Box<dyn Error>> {
    fn array_span(source: &str, key: &str) -> Result<(usize, usize), Box<dyn Error>> {
        let key_token = format!("\"{key}\"");
        let key_start = source.find(&key_token).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("missing {key} key"),
            )
        })?;
        let after_key = key_start + key_token.len();
        let colon = source[after_key..].find(':').ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("missing colon after {key}"),
            )
        })? + after_key;
        let bytes = source.as_bytes();
        let mut start = colon + 1;
        while bytes.get(start).is_some_and(u8::is_ascii_whitespace) {
            start += 1;
        }
        if bytes.get(start) != Some(&b'[') {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{key} must be a JSON array"),
            )
            .into());
        }
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        for (index, byte) in bytes.iter().enumerate().skip(start) {
            if in_string {
                if escaped {
                    escaped = false;
                } else if *byte == b'\\' {
                    escaped = true;
                } else if *byte == b'"' {
                    in_string = false;
                }
                continue;
            }
            match byte {
                b'"' => in_string = true,
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok((start, index + 1));
                    }
                }
                _ => {}
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("unterminated JSON array for {key}"),
        )
        .into())
    }

    let mut result = generated.to_owned();
    for key in keys {
        let (generated_start, generated_end) = array_span(&result, key)?;
        let (current_start, current_end) = array_span(current, key)?;
        result.replace_range(
            generated_start..generated_end,
            &current[current_start..current_end],
        );
    }
    Ok(result)
}

fn manifest(
    readers: &[Format],
    writers: &[Format],
    extension_map: &[(String, Query, Vec<Extension>)],
) -> String {
    let readers_json = formats_json(readers);
    let writers_json = formats_json(writers);
    let reader_entries = format_entries(readers);
    let writer_entries = format_entries(writers);
    let text_writers = writers
        .iter()
        .filter(|format| {
            !is_binary_package(&format.name) && !is_bundle(&format.name) && format.name != "pdf"
        })
        .map(|format| format.name.as_str())
        .collect::<Vec<_>>();
    let text_writer_json = string_array(&text_writers);
    let query_states = extension_map
        .iter()
        .map(|(name, query, _)| {
            format!(
                "    {{\"format\":{},\"exit_code\":{},\"stdout\":{},\"stderr\":{}}}",
                json(name),
                query.status,
                json(&format!("raw/extensions/{name}.stdout")),
                json(&format!("raw/extensions/{name}.stderr"))
            )
        })
        .collect::<Vec<_>>()
        .join(",\n");
    let aliases = [
        ("reader", "bits", "jats", "alias for jats"),
        (
            "writer",
            "asciidoctor",
            "asciidoc",
            "deprecated synonym for asciidoc",
        ),
        (
            "writer",
            "docbook4",
            "docbook",
            "docbook/docbook4 describe DocBook 4 output",
        ),
        (
            "writer",
            "epub3",
            "epub",
            "epub or epub3 select EPUB v3 output",
        ),
        (
            "writer",
            "html5",
            "html",
            "html or html5 select HTML5 output",
        ),
        (
            "writer",
            "jats",
            "jats_archiving",
            "alias for jats_archiving",
        ),
    ]
    .iter()
    .map(|(direction, name, canonical, evidence)| {
        format!(
            "    {{\"direction\":{},\"name\":{},\"canonical\":{},\"evidence\":{}}}",
            json(direction),
            json(name),
            json(canonical),
            json(evidence)
        )
    })
    .collect::<Vec<_>>()
    .join(",\n");

    format!(
        r#"{{
  "reference": {{
    "version": "{VERSION}",
    "release_url": "{RELEASE_URL}",
    "manual_url": "{MANUAL_URL}",
    "linux_amd64_archive_sha256": "{ARCHIVE_SHA256}"
  }},
  "inventory": {{
    "reader_names": {readers_json},
    "writer_names": {writers_json},
    "reader_count": 52,
    "writer_count": 77,
    "directed_name_pairs": 4004
  }},
  "readers": [
{reader_entries}
  ],
  "writers": [
{writer_entries}
  ],
  "extension_queries": [
{query_states}
  ],
  "aliases": [
{aliases}
  ],
  "output_shapes": {{
    "text_stdout_default": {text_writer_json},
    "binary_package": ["docx", "epub", "epub2", "epub3", "odt", "pptx"],
    "binary_engine_conditional": ["pdf"],
    "multi_file_bundle": ["chunkedhtml", "dzslides", "revealjs", "s5", "slideous", "slidy"],
    "bundle_rules": {{"chunkedhtml":"zip when the output filename has an extension; directory when it does not"}},
    "stdout_restriction_without_force": ["docx", "odt", "epub2", "epub3", "pdf"],
    "manual_evidence": "Tagged MANUAL.txt: output-format list; -o/--output; Creating a PDF"
  }},
  "deprecated_non_aliases": [
    {{"direction":"reader","name":"markdown_github","related_format":"gfm","manual_note":"deprecated and less accurate; separately listed rather than asserted to be an alias"}},
    {{"direction":"writer","name":"markdown_github","related_format":"gfm","manual_note":"deprecated and less accurate; separately listed rather than asserted to be an alias"}}
  ],
  "pdf_engine_routes": [
    {{"intermediate":"latex or default","default_engine":"pdflatex","alternates":["xelatex","lualatex","tectonic","latexmk","pdflatex-dev","lualatex-dev"]}},
    {{"intermediate":"context","default_engine":"context","alternates":[]}},
    {{"intermediate":"html","default_engine":"weasyprint","alternates":["prince","wkhtmltopdf","pagedjs-cli"]}},
    {{"intermediate":"ms","default_engine":"groff","alternates":["pdfroff"]}},
    {{"intermediate":"typst","default_engine":"typst","alternates":[]}}
  ],
  "conversion_options": [
    {{"option":"-f/--from","default":"infer from input filename; stdin defaults to markdown","owner":"folio-cli::format_resolution + folio-formats::registry"}},
    {{"option":"-t/--to","default":"infer from output filename; stdout or unknown extension defaults to html","owner":"folio-cli::format_resolution + folio-formats::registry"}},
    {{"option":"+EXTENSION/-EXTENSION","default":"per-format signed defaults are the raw --list-extensions output","owner":"folio-formats::reader/writer::<format>"}},
    {{"option":"-s/--standalone","default":"false (fragment output unless enabled)","owner":"folio-formats::writer::<format> + template context"}},
    {{"option":"--template","default":"format-specific bundled template when standalone output requires one","owner":"folio-formats::template::<format>"}},
    {{"option":"--resource-path/--extract-media/--embed-resources","default":"resource-path defaults to working directory; extract-media is unset; embed-resources is false","owner":"folio-formats::resource::<reader/writer>"}},
    {{"option":"--self-contained","default":"deprecated synonym for --embed-resources --standalone","owner":"folio-formats::resource + folio-formats::writer::<html-format>"}},
    {{"option":"--citeproc/--bibliography/--csl","default":"citation processing is opt-in; bibliography rendering requires reference metadata","owner":"folio-formats::citations"}},
    {{"option":"--mathml/--webtex/--katex/--mathjax","default":"math rendering is target- and option-dependent","owner":"folio-formats::math::<writer>"}},
    {{"option":"--wrap/--columns","default":"wrap=auto; columns=72","owner":"folio-formats::writer::<text-format>"}},
    {{"option":"--ipynb-output","default":"best","owner":"folio-formats::writer::ipynb"}},
    {{"option":"--pdf-engine","default":"route-specific defaults in pdf_engine_routes; explicit engine options are passed through","owner":"folio-formats::writer::ms + folio-formats::writer::pdf"}},
    {{"option":"--pdf-engine-opt","default":"none; Pandoc passes explicitly supplied arguments to the selected engine","owner":"folio-formats::writer::pdf"}}
  ],
  "non_conversion_cli_features": [],
  "regeneration": "cargo run --locked --offline -p folio-pandoc-inventory -- --pandoc PATH --archive PATH --write",
  "verification": "cargo run --locked --offline -p folio-pandoc-inventory -- --pandoc PATH --archive PATH --check"
}}"#
    )
}

fn string_array(values: &[&str]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|value| json(value))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn is_binary_package(name: &str) -> bool {
    matches!(name, "docx" | "epub" | "epub2" | "epub3" | "odt" | "pptx")
}

fn is_bundle(name: &str) -> bool {
    matches!(
        name,
        "chunkedhtml" | "dzslides" | "revealjs" | "s5" | "slideous" | "slidy"
    )
}

fn formats_json(formats: &[Format]) -> String {
    format!(
        "[{}]",
        formats
            .iter()
            .map(|format| json(&format.name))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn format_entries(formats: &[Format]) -> String {
    formats.iter().map(|format| {
        let extensions = format.extensions.iter().map(|extension| format!(
            "{{\"name\":{},\"enabled\":{}}}", json(&extension.name), extension.enabled
        )).collect::<Vec<_>>().join(", ");
        format!(
            "    {{\"name\":{},\"owner\":{},\"extension_query\":{},\"exit_code\":{},\"extensions\":[{}]}}",
            json(&format.name), json(&format.owner), json(&format.extension_file), format.extension_status, extensions
        )
    }).collect::<Vec<_>>().join(",\n")
}

fn json(value: &str) -> String {
    let mut result = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            c if c < ' ' => result.push_str(&format!("\\u{:04x}", c as u32)),
            c => result.push(c),
        }
    }
    result.push('"');
    result
}

fn verify_archive(archive: &Path) -> Result<(), Box<dyn Error>> {
    let (program, args): (&str, &[&str]) =
        if Command::new("sha256sum").arg("--version").output().is_ok() {
            ("sha256sum", &[])
        } else {
            ("shasum", &["-a", "256"])
        };
    let output = Command::new(program).args(args).arg(archive).output()?;
    if !output.status.success() {
        return Err(format!("could not hash {}", archive.display()).into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let actual = text.split_whitespace().next().unwrap_or("");
    if actual != ARCHIVE_SHA256 {
        return Err(
            format!("archive SHA-256 mismatch: expected {ARCHIVE_SHA256}, got {actual}").into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(name: &str, owner: &str) -> Format {
        Format {
            name: name.to_owned(),
            owner: owner.to_owned(),
            extension_file: String::new(),
            extension_status: 0,
            extensions: Vec::new(),
        }
    }

    #[test]
    fn curated_manifest_sections_survive_inventory_regeneration() {
        let generated = r#"{"conversion_options":[{"owner":"generated"}],"non_conversion_cli_features":[{"owner":"generated"}],"inventory":{"count":1}}"#;
        let curated = r#"{"conversion_options":[{"status":"partial: keep [this]"}],"non_conversion_cli_features":[{"behavior":"manual"}],"inventory":{"count":2}}"#;
        let merged = preserve_curated_manifest_sections(
            generated,
            curated,
            &["conversion_options", "non_conversion_cli_features"],
        )
        .unwrap();
        assert!(merged.contains("partial: keep [this]"));
        assert!(merged.contains("\"behavior\":\"manual\""));
        assert!(merged.contains("\"count\":1"));
        assert!(!merged.contains("\"owner\":\"generated\""));
    }

    #[test]
    fn frozen_names_include_each_expected_direction_exactly_once() {
        assert_eq!(INPUTS.len(), 52);
        assert_eq!(OUTPUTS.len(), 77);
        assert_eq!(INPUTS.len() * OUTPUTS.len(), 4_004);
        assert!(INPUTS.contains(&"xlsx"));
        assert!(!OUTPUTS.contains(&"xlsx"));
        assert!(OUTPUTS.contains(&"pdf"));
        assert!(!INPUTS.contains(&"pdf"));
    }

    #[test]
    fn format_name_parser_rejects_duplicates_and_unsorted_output() {
        assert!(parse_names("reader", "markdown\nhtml\n").is_err());
        assert!(parse_names("reader", "html\nhtml\n").is_err());
        assert_eq!(
            parse_names("reader", "html\nmarkdown\n").unwrap(),
            ["html", "markdown"]
        );
    }

    #[test]
    fn extension_parser_retains_signed_defaults() {
        let parsed = parse_extensions("+tables\n-raw_html\n").unwrap();
        assert_eq!(parsed[0].name, "tables");
        assert!(parsed[0].enabled);
        assert_eq!(parsed[1].name, "raw_html");
        assert!(!parsed[1].enabled);
        assert!(parse_extensions("tables\n").is_err());
    }

    #[test]
    fn aliases_share_only_manual_documented_owners() {
        assert_eq!(canonical("reader", "bits"), "jats");
        assert_eq!(canonical("writer", "asciidoctor"), "asciidoc");
        assert_eq!(canonical("writer", "markdown_github"), "markdown_github");
        assert!(
            check_owners(
                "writer",
                &[
                    format("asciidoc", "writer::asciidoc"),
                    format("asciidoctor", "writer::asciidoc")
                ]
            )
            .is_ok()
        );
        assert!(
            check_owners(
                "writer",
                &[
                    format("one", "writer::duplicate"),
                    format("two", "writer::duplicate")
                ]
            )
            .is_err()
        );
    }

    #[test]
    fn output_shapes_are_direction_specific() {
        assert!(is_binary_package("pptx"));
        assert!(is_bundle("chunkedhtml"));
        assert!(!is_binary_package("pdf"));
        assert!(!is_bundle("pdf"));
    }
}
