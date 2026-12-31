use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

mod archive;
mod benchmark;
mod default_look;
mod epub_identity;
mod extension_cases;
mod matrix_fixtures;
mod next;
mod parity;
mod parity_results;
mod provenance;
mod sbom;
mod sweep;
mod variants;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
/// Reference digests and normalization notes; the cases themselves live in `CASES_DIR`.
const CASES: &str = include_str!("../../../compat/3.14/conformance-cases.json");
const REFERENCE_INVENTORY: &str = include_str!("../../../compat/3.14/manifest.json");
const CASES_DIR: &str = "compat/3.14/cases";
/// Options that print something and end, so that nothing is converted.
const PRINTING_OPTIONS: [&str; 9] = [
    "--completion",
    "--list-extensions",
    "--list-highlight-languages",
    "--list-highlight-styles",
    "--list-input-formats",
    "--list-output-formats",
    "--print-default-data-file",
    "--print-default-template",
    "--print-highlight-style",
];
const STRUCTURAL_NORMALIZER: &str = r#"
import html.parser, json, re, sys, zipfile, xml.parsers.expat as expat
kind, filename = sys.argv[1:]
data = open(filename, 'rb').read()
def xml_events(payload):
    parser=expat.ParserCreate(); parser.ordered_attributes=True; events=[]
    def start(name, attrs): events.append(['start', name, sorted(zip(attrs[::2], attrs[1::2]))])
    def end(name): events.append(['end', name])
    def chars(text):
        if events and events[-1][0]=='text': events[-1][1]+=text
        else: events.append(['text', text])
    parser.StartElementHandler=start; parser.EndElementHandler=end
    parser.CharacterDataHandler=chars
    parser.CommentHandler=lambda text: events.append(['comment', text])
    parser.ProcessingInstructionHandler=lambda target, text: events.append(['pi', target, text])
    parser.XmlDeclHandler=lambda version, encoding, standalone: events.append(['xml-decl', version, encoding, standalone])
    parser.StartDoctypeDeclHandler=lambda name, system, public, subset: events.append(['doctype-start', name, system, public, subset])
    parser.EndDoctypeDeclHandler=lambda: events.append(['doctype-end'])
    parser.EntityDeclHandler=lambda *args: events.append(['entity-decl', *args])
    try: parser.Parse(payload, True)
    except expat.ExpatError as error:
        if 'junk after document element' not in str(error): raise
        events.clear(); parser=expat.ParserCreate(); parser.ordered_attributes=True
        parser.StartElementHandler=start; parser.EndElementHandler=end
        parser.CharacterDataHandler=chars; parser.CommentHandler=lambda text: events.append(['comment', text])
        parser.ProcessingInstructionHandler=lambda target, text: events.append(['pi', target, text])
        parser.Parse(b'<fragment>'+payload+b'</fragment>', True)
    return events
if kind == 'html':
    class Parser(html.parser.HTMLParser):
        void={'area','base','br','col','embed','hr','img','input','link','meta','param','source','track','wbr'}
        flow={'html','head','body','blockquote','div','section','ul','ol','li','dl','table','thead','tbody','tfoot','tr','figure'}
        def __init__(self):
            super().__init__(convert_charrefs=True); self.nodes=[]; self.stack=[]
        def handle_starttag(self, tag, attrs):
            self.nodes.append(['start', tag, sorted(attrs)])
            if tag not in self.void: self.stack.append(tag)
        def handle_startendtag(self, tag, attrs):
            self.nodes.append(['start', tag, sorted(attrs)])
            if tag not in self.void: self.nodes.append(['end', tag])
        def handle_endtag(self, tag):
            self.nodes.append(['end', tag])
            for index in range(len(self.stack) - 1, -1, -1):
                if self.stack[index] == tag:
                    del self.stack[index:]
                    break
        def handle_data(self, text):
            if any(tag in {'pre','code','textarea','script','style'} for tag in self.stack):
                self.nodes.append(['text', text]); return
            collapsed=re.sub(r'[ \t\r\n\f]+', ' ', text)
            if not collapsed.strip() and (not self.stack or self.stack[-1] in self.flow): return
            self.nodes.append(['text', collapsed])
        def handle_comment(self, text): self.nodes.append(['comment', text])
        def handle_decl(self, text): self.nodes.append(['decl', text])
        def handle_pi(self, text): self.nodes.append(['pi', text])
        def handle_entityref(self, name): self.nodes.append(['entity', name])
        def handle_charref(self, name): self.nodes.append(['charref', name])
    parser=Parser(); parser.feed(data.decode('utf-8')); parser.close(); result=parser.nodes
elif kind == 'xml':
    result=xml_events(data)
elif kind == 'icml':
    result=[event for event in xml_events(data) if event[0] != 'comment' and (event[0] != 'text' or event[1].strip())]
    from collections import Counter
    definitions={}
    sources=[]; hyperlinks=[]; hyperlink_ids=[]; destinations=[]; destination_keys={}; applied=[]
    for event in result:
        if event[0] != 'start': continue
        tag=event[1]; attrs=dict(event[2])
        if tag in ('CharacterStyle','ParagraphStyle'):
            definitions.setdefault(tag, []).append(attrs.get('Self'))
        if tag == 'HyperlinkTextDestination':
            destinations.append(attrs.get('Self'))
            destination_keys[attrs.get('Self')]=attrs.get('DestinationUniqueKey')
        if tag == 'HyperlinkURLDestination':
            destinations.append(attrs.get('Self'))
            destination_keys[attrs.get('Self')]=attrs.get('DestinationUniqueKey')
        if tag == 'HyperlinkTextSource': sources.append(attrs.get('Self'))
        if tag == 'Hyperlink':
            hyperlinks.append(attrs)
            hyperlink_ids.append(attrs.get('Self'))
        for name in ('AppliedCharacterStyle','AppliedParagraphStyle'):
            if name in attrs: applied.append((name,attrs[name]))
    for tag, ids in definitions.items():
        duplicates=[name for name,count in Counter(ids).items() if count > 1]
        if duplicates: raise ValueError('duplicate '+tag+' definitions: '+repr(duplicates))
    if definitions:
        defined={name for ids in definitions.values() for name in ids}
        missing=[name for _,name in applied if name not in defined and name != 'ParagraphStyle/$ID/[No paragraph style]']
        if missing: raise ValueError('unresolved style references: '+repr(missing))
    if len(destinations) != len(set(destinations)): raise ValueError('duplicate hyperlink destination IDs')
    if len(hyperlink_ids) != len(set(hyperlink_ids)): raise ValueError('duplicate hyperlink IDs')
    if len(sources) != len(set(sources)):  raise ValueError('duplicate hyperlink source IDs')
    by_source={item.get('Source'):item for item in hyperlinks}
    if len(by_source) != len(hyperlinks): raise ValueError('duplicate hyperlink source associations')
    missing_sources=[source for source in sources if source not in by_source]
    if missing_sources: raise ValueError('hyperlink sources without a URL or cross-reference: '+repr(missing_sources))
    for source, hyperlink in by_source.items():
        if source not in sources: raise ValueError('hyperlink references unknown source: '+repr(source))
    # The referenced destination object is checked from each Hyperlink's ordered
    # Destination child text, using the exact ICML object references in the file.
    current=None; reading_destination=False; destination_text={}
    for event in result:
        if event[0]=='start' and event[1]=='Hyperlink': current=dict(event[2]).get('Source')
        elif current and event[0]=='start' and event[1]=='Destination': reading_destination=True
        elif current and reading_destination and event[0]=='text': destination_text[current]=destination_text.get(current,'')+event[1]
        elif current and event[0]=='end' and event[1]=='Destination': reading_destination=False
        elif current and event[0]=='end' and event[1]=='Hyperlink': current=None
    for source in sources:
        target=destination_text.get(source,'')
        if not target or target not in set(destinations): raise ValueError('hyperlink source does not resolve to a destination: '+repr(source)+' -> '+repr(target))
        expected_type='HyperlinkTextDestination/' if by_source[source].get('Name','').startswith('#') else 'HyperlinkURLDestination/'
        if not target.startswith(expected_type): raise ValueError('hyperlink source resolves to the wrong destination type: '+repr(source)+' -> '+repr(target))
        if by_source[source].get('DestinationUniqueKey') != destination_keys.get(target): raise ValueError('hyperlink destination key does not match referenced Self: '+repr(source)+' -> '+repr(target))

elif kind == 'zip':
    with zipfile.ZipFile(filename) as archive:
        names=archive.namelist()
        if len(names)!=len(set(names)): raise ValueError('duplicate ZIP member names')
        # EPUB and ODF readers look for the media type at a fixed place.
        if 'mimetype' in names:
            member=archive.getinfo('mimetype')
            if names[0]!='mimetype' or member.header_offset!=0: raise ValueError('mimetype is not the first ZIP member')
            if member.compress_type!=zipfile.ZIP_STORED: raise ValueError('mimetype is compressed')
            if member.extra: raise ValueError('mimetype has an extra field')
        result={}
        for name in sorted(names):
            payload=archive.read(name)
            if name.lower().endswith(('.xml','.rels','.xhtml','.opf','.ncx')):
                try: result[name]=xml_events(payload)
                except expat.ExpatError: result[name]={'invalid_xml_hex':payload.hex()}
            else: result[name]={'bytes_hex':payload.hex()}
else: raise SystemExit('unsupported structural comparison kind: '+kind)
print(json.dumps(result, ensure_ascii=False, separators=(',', ':')))
"#;

/// Longest any one converter, comparison or inspection process may run.
static PROCESS_SECONDS: AtomicU64 = AtomicU64::new(120);

fn process_timeout() -> Duration {
    Duration::from_secs(PROCESS_SECONDS.load(Ordering::Relaxed))
}

#[derive(Debug)]
struct Case {
    id: String,
    reader: String,
    writer: String,
    input: PathBuf,
    json_document: PathBuf,
    /// Text that replaces the input when the case runs; see `extension_cases`.
    passage: Option<String>,
    compare_as: String,
    features: Vec<String>,
    writer_spec: Option<String>,
    extension_baseline: Option<String>,
    reader_options: Vec<String>,
    writer_options: Vec<String>,
    normalization_exceptions: Vec<String>,
    pandoc_data_dirs: Vec<PathBuf>,
    /// PDF engines this case applies to; empty means every engine.
    pdf_engines: Vec<String>,
    expected_exit: i32,
    candidate_exit: Option<i32>,
    expected_errors: Vec<String>,
    expected_warnings: Vec<String>,
    expect_empty_stderr: bool,
    expected_output_contains: Vec<String>,
    /// Plain words in the source that the pinned reference drops from its
    /// output. This is what makes an observed loss a proven reference loss.
    reference_loss_text: Vec<String>,
    expected_matrix_diff: Option<String>,
    expected_matrix_diff_reason: Option<String>,
    /// Why Folioforge is known to differ on this case. The case must then
    /// differ: a match fails the run until the field is removed.
    known_gap: Option<String>,
}

impl Case {
    fn writer_spec(&self) -> &str {
        self.writer_spec.as_deref().unwrap_or(&self.writer)
    }
}

#[derive(Debug)]
struct Config {
    pandoc: PathBuf,
    archive: PathBuf,
    folioforge: PathBuf,
    pdf_engine: Option<PathBuf>,
    pdf_tools_dir: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shard {
    index: usize,
    count: usize,
}

fn shard_for(index: usize, shard: Shard) -> bool {
    index % shard.count == shard.index
}

fn reference_pairs() -> Result<Vec<(String, String)>, String> {
    let manifest: Value = serde_json::from_str(REFERENCE_INVENTORY)
        .map_err(|error| format!("invalid reference inventory: {error}"))?;
    let names = |key: &str| -> Result<Vec<String>, String> {
        manifest["inventory"][key]
            .as_array()
            .ok_or_else(|| format!("reference inventory lacks {key}"))?
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("reference inventory {key} contains a non-name"))
            })
            .collect()
    };
    let readers = names("reader_names")?;
    let writers = names("writer_names")?;
    Ok(readers
        .into_iter()
        .flat_map(|reader| {
            writers
                .iter()
                .cloned()
                .map(move |writer| (reader.clone(), writer))
        })
        .collect())
}

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = env::temp_dir().join(format!(
            "folioforge-compat-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    /// Writes a case's generated input to a directory of its own.
    fn write_passage(&self, case_id: &str, text: &str) -> Result<PathBuf, String> {
        let directory = self.0.join(case_id);
        let path = directory.join("passage");
        fs::create_dir_all(&directory)
            .and_then(|()| fs::write(&path, text))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        Ok(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Config {
    fn execution_paths(&self) -> Vec<PathBuf> {
        self.pdf_engine
            .iter()
            .filter_map(|path| path.parent().map(Path::to_owned))
            .chain(self.pdf_tools_dir.iter().cloned())
            .collect()
    }

    /// ConTeXt builds its format file on first use. Two runs that build it at the
    /// same time in the new home directory leave a broken file.
    fn jobs(&self, wanted: usize) -> usize {
        let is_context = self
            .pdf_engine
            .as_ref()
            .is_some_and(|engine| engine.file_stem().is_some_and(|name| name == "context"));
        if is_context { 1 } else { wanted }
    }

    /// Only PDF output may find the tools beside the engine: with rsvg-convert
    /// on its path, Pandoc also puts a PNG of each SVG picture into packages.
    fn paths_for(&self, writer: &str) -> Vec<PathBuf> {
        if base_format(writer) == "pdf" {
            self.execution_paths()
        } else {
            Vec::new()
        }
    }
}

fn sha256(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 1024 * 1024];
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

/// A JSON value that refuses an object with a repeated key. `serde_json::Value`
/// keeps the last one, which once hid four cases that a textual merge had spliced
/// into their neighbours.
struct Strict(Value);

impl<'de> serde::Deserialize<'de> for Strict {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct StrictVisitor;

        impl<'de> serde::de::Visitor<'de> for StrictVisitor {
            type Value = Strict;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a JSON value")
            }
            fn visit_bool<E>(self, value: bool) -> Result<Strict, E> {
                Ok(Strict(Value::Bool(value)))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Strict, E> {
                Ok(Strict(Value::from(value)))
            }
            fn visit_u64<E>(self, value: u64) -> Result<Strict, E> {
                Ok(Strict(Value::from(value)))
            }
            fn visit_f64<E>(self, value: f64) -> Result<Strict, E> {
                Ok(Strict(Value::from(value)))
            }
            fn visit_str<E>(self, value: &str) -> Result<Strict, E> {
                Ok(Strict(Value::String(value.to_owned())))
            }
            fn visit_unit<E>(self) -> Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut sequence: A,
            ) -> Result<Strict, A::Error> {
                let mut items = Vec::new();
                while let Some(Strict(item)) = sequence.next_element()? {
                    items.push(item);
                }
                Ok(Strict(Value::Array(items)))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut entries: A,
            ) -> Result<Strict, A::Error> {
                let mut object = Map::new();
                while let Some(key) = entries.next_key::<String>()? {
                    let Strict(value) = entries.next_value()?;
                    if object.contains_key(&key) {
                        return Err(serde::de::Error::custom(format!(
                            "key {key:?} appears twice in one object"
                        )));
                    }
                    object.insert(key, value);
                }
                Ok(Strict(Value::Object(object)))
            }
        }

        deserializer.deserialize_any(StrictVisitor)
    }
}

/// Every case row: one JSON array per `compat/3.14/cases/<format>.<direction>.json`,
/// read in file-name order. Rows still listed under `cases` in the manifest come
/// first, so a branch that predates the split keeps working until its cases move.
fn case_rows(root: &Path) -> Result<Vec<Value>, String> {
    let Strict(manifest) = serde_json::from_str(CASES)
        .map_err(|error| format!("invalid conformance case manifest: {error}"))?;
    let mut rows = match manifest.get("cases") {
        None => Vec::new(),
        Some(Value::Array(rows)) => rows.clone(),
        Some(_) => return Err("conformance case manifest field 'cases' must be an array".into()),
    };
    let directory = root.join(CASES_DIR);
    let mut files = fs::read_dir(&directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
    files.retain(|path| {
        path.extension()
            .is_some_and(|extension| extension == "json")
    });
    files.sort();
    for file in files {
        let text = fs::read_to_string(&file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
        match serde_json::from_str::<Strict>(&text).map(|Strict(value)| value) {
            Ok(Value::Array(file_rows)) => rows.extend(file_rows),
            Ok(_) => {
                return Err(format!(
                    "{} must hold a JSON array of cases",
                    file.display()
                ));
            }
            Err(error) => return Err(format!("invalid case file {}: {error}", file.display())),
        }
    }
    Ok(rows)
}

fn parse_cases() -> Result<Vec<Case>, String> {
    let root = Path::new(ROOT)
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| "cannot locate workspace root from xtask manifest".to_owned())?;
    let rows = extension_cases::expand(root, case_rows(root)?)?;
    let mut seen = BTreeSet::new();
    for row in &rows {
        if let Some(id) = row.get("id").and_then(Value::as_str)
            && !seen.insert(id)
        {
            return Err(format!(
                "conformance case id {id:?} is defined more than once"
            ));
        }
    }
    rows.iter()
        .map(|row| {
            let string = |key: &str| {
                row.get(key)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| format!("case lacks string field {key:?}"))
            };
            let path = |key: &str| -> Result<PathBuf, String> {
                let value = string(key)?;
                let result = root.join(value);
                if !result.is_file() {
                    return Err(format!("case input does not exist: {}", result.display()));
                }
                Ok(result)
            };
            let strings = |key: &str| -> Result<Vec<String>, String> {
                let items = row
                    .get(key)
                    .and_then(Value::as_array)
                    .ok_or_else(|| format!("case field {key:?} must be an array of strings"))?;
                items
                    .iter()
                    .enumerate()
                    .map(|(index, value)| {
                        value
                            .as_str()
                            .map(str::to_owned)
                            .ok_or_else(|| format!("case field {key:?}/{index} must be a string"))
                    })
                    .collect()
            };
            let optional_string = |key: &str| -> Result<Option<String>, String> {
                match row.get(key) {
                    None => Ok(None),
                    Some(Value::String(value)) => Ok(Some(value.clone())),
                    Some(_) => Err(format!("case field {key:?} must be a string")),
                }
            };
            let writer_spec = match row.get("writer_spec") {
                None => None,
                Some(Value::String(value)) => Some(value.clone()),
                Some(_) => return Err("case field 'writer_spec' must be a string".into()),
            };
            let reader_options = match row.get("reader_options") {
                None => Vec::new(),
                Some(Value::Array(values)) => values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| {
                        value.as_str().map(str::to_owned).ok_or_else(|| {
                            format!("case field 'reader_options'/{index} must be a string")
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                Some(_) => return Err("case field 'reader_options' must be an array".into()),
            };
            let writer_options = match row.get("writer_options") {
                None => Vec::new(),
                Some(Value::Array(values)) => values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| {
                        value.as_str().map(str::to_owned).ok_or_else(|| {
                            format!("case field 'writer_options'/{index} must be a string")
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                Some(_) => return Err("case field 'writer_options' must be an array".into()),
            };
            let normalization_exceptions = match row.get("normalization_exceptions") {
                None => Vec::new(),
                Some(Value::Array(values)) => values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| {
                        value.as_str().map(str::to_owned).ok_or_else(|| {
                            format!(
                                "case field 'normalization_exceptions'/{index} must be a string"
                            )
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                Some(_) => {
                    return Err("case field 'normalization_exceptions' must be an array".into());
                }
            };
            let pandoc_data_dirs = match row.get("pandoc_data_dirs") {
                None => Vec::new(),
                Some(Value::Array(values)) => values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| {
                        let path = value.as_str().ok_or_else(|| {
                            format!("case field 'pandoc_data_dirs'/{index} must be a string")
                        })?;
                        let path = root.join(path);
                        if !path.is_dir() {
                            return Err(format!(
                                "case Pandoc data directory does not exist: {}",
                                path.display()
                            ));
                        }
                        Ok(path)
                    })
                    .collect::<Result<Vec<_>, String>>()?,
                Some(_) => return Err("case field 'pandoc_data_dirs' must be an array".into()),
            };
            let reference_loss_text = match row.get("reference_loss_text") {
                None => Vec::new(),
                Some(_) => strings("reference_loss_text")?,
            };
            if !reference_loss_text.is_empty() {
                check_reference_loss_text(&string("compare_as")?, &reference_loss_text)
                    .map_err(|error| format!("case {:?}: {error}", row["id"]))?;
            }
            Ok(Case {
                id: string("id")?,
                reader: string("reader")?,
                writer: string("writer")?,
                input: path("input")?,
                json_document: path("json_document")?,
                passage: optional_string("passage")?,
                compare_as: string("compare_as")?,
                features: strings("feature_ids")?,
                writer_spec,
                extension_baseline: optional_string("extension_baseline")?,
                reader_options,
                writer_options,
                normalization_exceptions,
                pandoc_data_dirs,
                pdf_engines: match row.get("pdf_engines") {
                    None => Vec::new(),
                    Some(_) => strings("pdf_engines")?,
                },
                expected_exit: row
                    .get("expected_exit")
                    .and_then(Value::as_i64)
                    .unwrap_or(0) as i32,
                candidate_exit: row
                    .get("candidate_exit")
                    .and_then(Value::as_i64)
                    .map(|exit| exit as i32),
                expected_errors: strings("expected_errors")?,
                expected_warnings: strings("expected_warnings")?,
                expect_empty_stderr: match row.get("expect_empty_stderr") {
                    None => false,
                    Some(Value::Bool(value)) => *value,
                    Some(_) => {
                        return Err("case field 'expect_empty_stderr' must be a boolean".into());
                    }
                },
                expected_output_contains: match row.get("expected_output_contains") {
                    None => Vec::new(),
                    Some(_) => strings("expected_output_contains")?,
                },
                reference_loss_text,
                expected_matrix_diff: optional_string("expected_matrix_diff")?,
                expected_matrix_diff_reason: optional_string("expected_matrix_diff_reason")?,
                known_gap: match optional_string("known_gap")? {
                    Some(reason) if reason.trim().is_empty() => {
                        return Err(format!("case {:?}: known_gap needs a reason", row["id"]));
                    }
                    reason => reason,
                },
            })
        })
        .collect()
}

fn parse_config(args: &[OsString]) -> Result<(Config, Vec<String>), String> {
    let mut pandoc = None;
    let mut archive = None;
    let mut folioforge = None;
    let mut pdf_engine = None;
    let mut pdf_tools_dir = None;
    let mut positionals = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index]
            .to_str()
            .ok_or_else(|| "arguments must be UTF-8".to_owned())?;
        if matches!(
            arg,
            "--pandoc"
                | "--reference"
                | "--archive"
                | "--folioforge"
                | "--pdf-engine"
                | "--pdf-tools-dir"
        ) {
            index += 1;
            let value = args
                .get(index)
                .and_then(|value| value.to_str())
                .ok_or_else(|| format!("{arg} requires a UTF-8 path"))?;
            let target = match arg {
                "--pandoc" | "--reference" => &mut pandoc,
                "--archive" => &mut archive,
                "--folioforge" => &mut folioforge,
                "--pdf-engine" => &mut pdf_engine,
                _ => &mut pdf_tools_dir,
            };
            if target.replace(PathBuf::from(value)).is_some() {
                return Err(format!("{arg} may be specified only once"));
            }
        } else if let Some(value) = arg
            .strip_prefix("--pandoc=")
            .or_else(|| arg.strip_prefix("--reference="))
        {
            pandoc = Some(PathBuf::from(value));
        } else if let Some(value) = arg.strip_prefix("--archive=") {
            archive = Some(PathBuf::from(value));
        } else if let Some(value) = arg.strip_prefix("--folioforge=") {
            folioforge = Some(PathBuf::from(value));
        } else if let Some(value) = arg.strip_prefix("--pdf-engine=") {
            pdf_engine = Some(PathBuf::from(value));
        } else if let Some(value) = arg.strip_prefix("--pdf-tools-dir=") {
            pdf_tools_dir = Some(PathBuf::from(value));
        } else if arg.starts_with('-') {
            return Err(format!("unknown option {arg:?}"));
        } else {
            positionals.push(arg.to_owned());
        }
        index += 1;
    }
    let pandoc = pandoc
        .or_else(|| next::cached(next::CACHED_PANDOC))
        .ok_or_else(|| "supply --pandoc PATH for the pinned Pandoc 3.14 executable".to_owned())?;
    let archive = archive
        .or_else(|| next::cached(next::CACHED_ARCHIVE))
        .ok_or_else(|| "supply --archive PATH to verify the official Pandoc archive".to_owned())?;
    let folioforge =
        folioforge.unwrap_or_else(|| Path::new(ROOT).join("../../target/debug/folioforge"));
    let absolute = |path: PathBuf| -> Result<PathBuf, String> {
        if path.is_absolute() {
            Ok(path)
        } else {
            env::current_dir()
                .map(|directory| directory.join(path))
                .map_err(|error| format!("cannot determine current directory: {error}"))
        }
    };
    Ok((
        Config {
            pandoc: absolute(pandoc)?,
            archive: absolute(archive)?,
            folioforge: absolute(folioforge)?,
            pdf_engine: pdf_engine.map(absolute).transpose()?,
            pdf_tools_dir: pdf_tools_dir.map(absolute).transpose()?,
        },
        positionals,
    ))
}

fn verify_config(config: &Config, home: &Path) -> Result<(), String> {
    let manifest: Value = serde_json::from_str(CASES)
        .map_err(|error| format!("invalid conformance case manifest: {error}"))?;
    let expected_hash = manifest["reference"]["archive_sha256"]
        .as_str()
        .ok_or_else(|| "reference archive digest is missing from the case manifest".to_owned())?;
    let expected_binary = manifest["reference"]["binary_sha256"]
        .as_str()
        .ok_or_else(|| "reference binary digest is missing from the case manifest".to_owned())?;
    if sha256(&config.archive)? != expected_hash {
        return Err(format!(
            "reference archive hash mismatch (expected {expected_hash})"
        ));
    }
    if !config.pandoc.is_file() {
        return Err(format!(
            "Pandoc executable not found: {}",
            config.pandoc.display()
        ));
    }
    if sha256(&config.pandoc)? != expected_binary {
        return Err(format!(
            "reference executable hash mismatch (expected {expected_binary})"
        ));
    }
    let data_dir = home.join("pandoc-data");
    fs::create_dir_all(&data_dir)
        .map_err(|error| format!("cannot create isolated Pandoc data directory: {error}"))?;
    eprintln!("PANDOC_DATA_DIR {} (isolated, empty)", data_dir.display());
    if !config.folioforge.is_file() {
        return Err(format!(
            "Folioforge executable not found: {} (build with cargo build -p folio-cli)",
            config.folioforge.display()
        ));
    }
    fs::create_dir_all(home).map_err(|error| format!("cannot create isolated HOME: {error}"))?;
    if let Some(engine) = &config.pdf_engine {
        if !engine.is_file() {
            return Err(format!("PDF engine not found: {}", engine.display()));
        }
        println!("PDF_ENGINE {} sha256={}", engine.display(), sha256(engine)?);
    }
    if let Some(tools) = &config.pdf_tools_dir {
        for tool in ["pdftotext", "pdfinfo", "pdfimages"] {
            let path = tools.join(tool);
            if !path.is_file() {
                if tool == "pdfimages" {
                    continue; // Only raster cases need this tool.
                }
                return Err(format!("PDF inspection tool not found: {}", path.display()));
            }
            println!("PDF_TOOL {} sha256={}", path.display(), sha256(&path)?);
        }
    }
    let output = run_reference(
        &config.pandoc,
        home,
        &config.execution_paths(),
        &["--version".into()],
        None,
        &[],
    )?;
    let version = String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned();
    let expected_version = manifest["reference"]["version"]
        .as_str()
        .ok_or_else(|| "reference version is missing from the case manifest".to_owned())?;
    if version != format!("pandoc {expected_version}") {
        return Err(format!(
            "expected pandoc {expected_version}, got {version:?}"
        ));
    }
    Ok(())
}

fn path_value(paths: impl IntoIterator<Item = PathBuf>) -> Result<String, String> {
    env::join_paths(paths)
        .map(|value| value.to_string_lossy().into_owned())
        .map_err(|error| format!("invalid executable search path: {error}"))
}
fn reference_env(
    pandoc: &Path,
    home: &Path,
    extra_paths: &[PathBuf],
) -> Result<BTreeMap<String, String>, String> {
    let mut env = base_env(home);
    let paths = std::iter::once(pandoc.parent().unwrap_or(Path::new(".")).to_owned())
        .chain(extra_paths.iter().cloned());
    env.insert("PATH".into(), path_value(paths)?);
    let data_dir = home.join("pandoc-data");
    env.insert(
        "PANDOC_DATA_DIR".into(),
        data_dir.to_string_lossy().into_owned(),
    );
    Ok(env)
}
fn candidate_env(home: &Path, extra_paths: &[PathBuf]) -> Result<BTreeMap<String, String>, String> {
    let mut env = base_env(home);
    env.insert("PATH".into(), path_value(extra_paths.iter().cloned())?);
    Ok(env)
}
fn base_env(home: &Path) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert("HOME".into(), home.to_string_lossy().into_owned());
    env.insert(
        "XDG_DATA_HOME".into(),
        home.join("xdg").to_string_lossy().into_owned(),
    );
    env.insert("LANG".into(), "C.UTF-8".into());
    env.insert("LC_ALL".into(), "C.UTF-8".into());
    env.insert("TZ".into(), "UTC".into());
    // Pandoc fetches remote images. A proxy that refuses every connection keeps
    // results from depending on the network and on what a server answers.
    for name in ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"] {
        env.insert(name.into(), "http://127.0.0.1:9".into());
    }
    env
}

/// Like `Command::output`, but kills the process once `timeout` has passed.
fn output_within(command: &mut Command, timeout: Duration) -> io::Result<Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Both pipes are drained while waiting, so a large output cannot block the child.
    let drain = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            pipe.read_to_end(&mut bytes).map(|_| bytes)
        })
    };
    let stdout = drain(Box::new(child.stdout.take().expect("stdout is piped")));
    let stderr = drain(Box::new(child.stderr.take().expect("stderr is piped")));
    let deadline = Instant::now() + timeout;
    let mut pause = Duration::from_millis(1);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("no result after {} s", timeout.as_secs()),
            ));
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(5));
    };
    let collect = |thread: std::thread::JoinHandle<io::Result<Vec<u8>>>| {
        thread
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("output reader panicked")))
    };
    Ok(Output {
        status,
        stdout: collect(stdout)?,
        stderr: collect(stderr)?,
    })
}

fn run_reference(
    pandoc: &Path,
    home: &Path,
    extra_paths: &[PathBuf],
    args: &[String],
    input: Option<&Path>,
    pandoc_data_dirs: &[PathBuf],
) -> Result<Output, String> {
    let mut command = Command::new(pandoc);
    command.args(args).env_clear();
    if let Some(input) = input {
        command
            .current_dir(input.parent().unwrap_or(Path::new(ROOT)))
            .arg(input);
    }
    for (key, value) in reference_env(pandoc, home, extra_paths)? {
        command.env(key, value);
    }
    if !pandoc_data_dirs.is_empty() {
        command.env(
            "PANDOC_DATA_DIRS",
            env::join_paths(pandoc_data_dirs)
                .map_err(|error| format!("invalid Pandoc data directories: {error}"))?,
        );
    }
    output_within(&mut command, process_timeout()).map_err(|error| {
        format!(
            "failed to run pinned reference {}: {error}",
            pandoc.display()
        )
    })
}

/// How the error starts if there was no process at all, which says nothing
/// about the document.
const CANNOT_START: &str = "cannot start Folioforge";

fn run_candidate(
    binary: &Path,
    home: &Path,
    extra_paths: &[PathBuf],
    args: &[String],
    input: &Path,
    pandoc_data_dirs: &[PathBuf],
) -> Result<Output, String> {
    let mut command = Command::new(binary);
    command
        .args(args)
        .arg(input)
        .current_dir(input.parent().unwrap_or(Path::new(ROOT)))
        .env_clear()
        .envs(candidate_env(home, extra_paths)?);
    if !pandoc_data_dirs.is_empty() {
        command.env(
            "PANDOC_DATA_DIRS",
            env::join_paths(pandoc_data_dirs)
                .map_err(|error| format!("invalid Pandoc data directories: {error}"))?,
        );
    }
    let output = output_within(&mut command, process_timeout()).map_err(|error| {
        let problem = if error.kind() == io::ErrorKind::TimedOut {
            "failed to run Folioforge"
        } else {
            CANNOT_START
        };
        format!("{problem} {}: {error}", binary.display())
    })?;
    Ok(output)
}

fn check_expected(case: &Case, output: &Output, side: &str, on_route: bool) -> Result<(), String> {
    let status = output.status.code().unwrap_or(-1);
    let expected_exit = if side == "Folioforge" {
        case.candidate_exit.unwrap_or(case.expected_exit)
    } else {
        case.expected_exit
    };
    if status != expected_exit {
        return Err(format!(
            "{} {} expected exit {}, got {}: {}",
            side,
            case.id,
            expected_exit,
            status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    if case.expect_empty_stderr && !stderr.is_empty() {
        return Err(format!(
            "{side} {} expected empty stderr: {stderr}",
            case.id
        ));
    }
    for expected in &case.expected_errors {
        if !stderr.contains(expected) {
            return Err(format!(
                "{} {} missing expected error {:?}: {}",
                side, case.id, expected, stderr
            ));
        }
    }
    for expected in &case.expected_warnings {
        if !stderr.contains(expected) {
            return Err(format!(
                "{} {} missing expected warning {:?}: {}",
                side, case.id, expected, stderr
            ));
        }
    }
    if on_route && !case.expected_output_contains.is_empty() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        for expected in &case.expected_output_contains {
            if !stdout.contains(expected) {
                return Err(format!(
                    "{side} {} missing expected output {expected:?}",
                    case.id
                ));
            }
        }
    }
    Ok(())
}

fn json_difference(expected: &Value, actual: &Value, pointer: &str) -> Option<String> {
    match (expected, actual) {
        (Value::Object(left), Value::Object(right)) => {
            let keys: BTreeSet<_> = left.keys().chain(right.keys()).collect();
            for key in keys {
                let child = format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1"));
                match (left.get(key), right.get(key)) {
                    (Some(a), Some(b)) => {
                        if let Some(diff) = json_difference(a, b, &child) {
                            return Some(diff);
                        }
                    }
                    (Some(_), None) => {
                        return Some(format!("{child}: missing from Folioforge output"));
                    }
                    (None, Some(_)) => {
                        return Some(format!("{child}: unexpected in Folioforge output"));
                    }
                    (None, None) => unreachable!(),
                }
            }
            None
        }
        (Value::Array(left), Value::Array(right)) => {
            for index in 0..left.len().min(right.len()) {
                if let Some(diff) =
                    json_difference(&left[index], &right[index], &format!("{pointer}/{index}"))
                {
                    return Some(diff);
                }
            }
            if left.len() != right.len() {
                Some(format!(
                    "{pointer}: array length differs (reference {}, Folioforge {})",
                    left.len(),
                    right.len()
                ))
            } else {
                None
            }
        }
        _ if expected == actual => None,
        _ => Some(format!(
            "{pointer}: reference {}, Folioforge {}",
            expected, actual
        )),
    }
}

fn compare_json(expected: &[u8], actual: &[u8]) -> Result<Option<String>, String> {
    let expected: Value = serde_json::from_slice(expected)
        .map_err(|error| format!("reference emitted invalid JSON: {error}"))?;
    let actual: Value = serde_json::from_slice(actual)
        .map_err(|error| format!("Folioforge emitted invalid JSON: {error}"))?;
    Ok(json_difference(&expected, &actual, ""))
}

/// Cells without an identifier get a random version 4 UUID on every run.
fn normalize_generated_cell_ids(notebook: &mut Value) {
    for cell in notebook["cells"].as_array_mut().into_iter().flatten() {
        if let Some(id) = cell.get_mut("id")
            && id.as_str().is_some_and(is_random_uuid)
        {
            *id = Value::from("generated");
        }
    }
}

fn is_random_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            14 => byte == b'4',
            19 => matches!(byte, b'8' | b'9' | b'a' | b'b'),
            _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte),
        })
}

fn compare_ipynb(expected: &[u8], actual: &[u8]) -> Result<Option<String>, String> {
    let mut expected: Value = serde_json::from_slice(expected)
        .map_err(|error| format!("reference emitted invalid notebook JSON: {error}"))?;
    let mut actual: Value = serde_json::from_slice(actual)
        .map_err(|error| format!("Folioforge emitted invalid notebook JSON: {error}"))?;
    normalize_generated_cell_ids(&mut expected);
    normalize_generated_cell_ids(&mut actual);
    Ok(json_difference(&expected, &actual, ""))
}

fn compare_text(expected: &[u8], actual: &[u8]) -> Option<String> {
    if expected == actual {
        return None;
    }
    let position = expected
        .iter()
        .zip(actual)
        .position(|(left, right)| left != right)
        .unwrap_or_else(|| expected.len().min(actual.len()));
    Some(format!(
        "text differs at byte {position} (reference {} bytes, Folioforge {} bytes)",
        expected.len(),
        actual.len()
    ))
}

fn normalize_structural(
    kind: &str,
    bytes: &[u8],
    scratch: &Scratch,
    label: &str,
) -> Result<Value, String> {
    let input = scratch.0.join(format!("{label}.{kind}"));
    fs::write(&input, bytes).map_err(|error| format!("cannot stage {kind} output: {error}"))?;
    let mut command = Command::new("python3");
    command
        .arg("-c")
        .arg(STRUCTURAL_NORMALIZER)
        .arg(kind)
        .arg(&input)
        .env_clear()
        .env("PATH", env::var_os("PATH").unwrap_or_default());
    let output = output_within(&mut command, process_timeout())
        .map_err(|error| format!("{} comparison requires python3: {error}", kind))?;
    if !output.status.success() {
        return Err(format!(
            "cannot structurally parse {kind} output: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("normalizer returned invalid JSON: {error}"))
}

/// Replace the text of the named elements, which holds a time of conversion.
fn mask_element_text(events: &mut Value, names: &[&str]) -> Result<(), String> {
    let events = events
        .as_array_mut()
        .ok_or_else(|| "timestamp normalization requires XML events".to_owned())?;
    let mut masked = false;
    for event in events {
        match (event[0].as_str(), event[1].as_str()) {
            (Some("start"), name) => masked = name.is_some_and(|name| names.contains(&name)),
            (Some("text"), _) if masked => {
                event[1] = Value::String("<generated timestamp>".into());
            }
            _ => masked = false,
        }
    }
    Ok(())
}

/// The place in the document that a link of an HTML engine names. Such an engine
/// writes the address of its input, a file whose name is new in each run.
fn target_in_temporary_source(link: &str) -> Option<&str> {
    let (path, target) = link.strip_prefix("file:///")?.split_once('#')?;
    let is_run = |text: &str| {
        text.split_once('-').is_some_and(|(process, count)| {
            [process, count]
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        })
    };
    let (directory, name) = path.rsplit_once('/')?;
    let is_pandoc = name
        .strip_prefix("toPdfViaTempFile")
        .and_then(|rest| rest.strip_suffix(".html"))
        .is_some_and(is_run);
    let is_folioforge = name == "document.html"
        && directory
            .rsplit('/')
            .next()
            .and_then(|parent| parent.strip_prefix("folioforge-pdf-"))
            .is_some_and(is_run);
    (is_pandoc || is_folioforge).then_some(target)
}

fn apply_normalization_exceptions(
    kind: &str,
    exceptions: &[String],
    mut normalized: Value,
) -> Result<Value, String> {
    for exception in exceptions {
        match exception.as_str() {
            "docx-core-created-modified-timestamps" | "pptx-core-created-modified-timestamps"
                if kind == "zip" =>
            {
                let events = normalized
                    .get_mut("docProps/core.xml")
                    .and_then(Value::as_array_mut)
                    .ok_or_else(|| {
                        "timestamp normalization requires docProps/core.xml".to_owned()
                    })?;
                let mut timestamp_element = false;
                for event in events {
                    let Some(parts) = event.as_array_mut() else {
                        continue;
                    };
                    if parts.first().and_then(Value::as_str) == Some("start") {
                        timestamp_element = matches!(
                            parts.get(1).and_then(Value::as_str),
                            Some("dcterms:created" | "dcterms:modified")
                        );
                    } else if timestamp_element
                        && parts.first().and_then(Value::as_str) == Some("text")
                    {
                        parts[1] = Value::String("<generated timestamp>".into());
                        timestamp_element = false;
                    } else if parts.first().and_then(Value::as_str) == Some("end") {
                        timestamp_element = false;
                    }
                }
            }
            "fodt-meta-timestamps" if kind == "xml" => {
                mask_element_text(&mut normalized, &["dc:date", "meta:creation-date"])?;
            }
            "odt-meta-timestamps" if kind == "zip" => {
                let meta = normalized
                    .get_mut("meta.xml")
                    .ok_or_else(|| "timestamp normalization requires meta.xml".to_owned())?;
                mask_element_text(meta, &["dc:date", "meta:creation-date"])?;
            }
            "epub-generated-identity" if kind == "zip" => epub_identity::mask(&mut normalized)?,
            "pdf-temporary-source-links" if matches!(kind, "pdf" | "pdf-raster") => {
                let links = normalized
                    .get_mut("links")
                    .and_then(Value::as_array_mut)
                    .ok_or_else(|| "link normalization requires links".to_owned())?;
                for link in links {
                    if let Some(target) = link.as_str().and_then(target_in_temporary_source) {
                        *link = Value::String(format!("<temporary source>#{target}"));
                    }
                }
            }
            _ => {
                return Err(format!(
                    "unsupported normalization exception {exception:?} for {kind}"
                ));
            }
        }
    }
    Ok(normalized)
}

#[cfg(test)]
fn compare(
    kind: &str,
    expected: &[u8],
    actual: &[u8],
    scratch: &Scratch,
    label: &str,
    config: &Config,
) -> Result<(), String> {
    compare_with_normalizations(kind, expected, actual, scratch, label, config, &[])
}

fn compare_with_normalizations(
    kind: &str,
    expected: &[u8],
    actual: &[u8],
    scratch: &Scratch,
    label: &str,
    config: &Config,
    normalization_exceptions: &[String],
) -> Result<(), String> {
    normalized_difference(
        kind,
        expected,
        actual,
        scratch,
        label,
        config,
        normalization_exceptions,
    )?
    .map_or(Ok(()), Err)
}

/// A comparison error is not evidence that the two outputs differ.
fn normalized_difference(
    kind: &str,
    expected: &[u8],
    actual: &[u8],
    scratch: &Scratch,
    label: &str,
    config: &Config,
    normalization_exceptions: &[String],
) -> Result<Option<String>, String> {
    match kind {
        "json" => compare_json(expected, actual),
        "ipynb" => compare_ipynb(expected, actual),
        "text" => Ok(compare_text(expected, actual)),
        "html" | "xml" | "icml" | "zip" => {
            let left =
                normalize_structural(kind, expected, scratch, &format!("{label}-reference"))?;
            let right =
                normalize_structural(kind, actual, scratch, &format!("{label}-folioforge"))?;
            let left = apply_normalization_exceptions(kind, normalization_exceptions, left)?;
            let right = apply_normalization_exceptions(kind, normalization_exceptions, right)?;
            Ok(json_difference(&left, &right, ""))
        }
        "zip-default-look" | "xml-default-look" => {
            let kind = kind.trim_end_matches("-default-look");
            let normalized = |bytes, side: &str| {
                let output =
                    normalize_structural(kind, bytes, scratch, &format!("{label}-{side}"))?;
                apply_normalization_exceptions(kind, normalization_exceptions, output)
            };
            let left = normalized(expected, "reference")?;
            let right = normalized(actual, "folioforge")?;
            let compare = |left: &Value, right: &Value| json_difference(left, right, "");
            default_look::difference(kind, left, right, compare)
        }
        "pdf" | "pdf-raster" => {
            let tools = config.pdf_tools_dir.as_deref().ok_or_else(|| {
                "PDF comparison requires --pdf-tools-dir with pinned pdftotext/pdfinfo".to_owned()
            })?;
            let include_raster = kind == "pdf-raster";
            let left = pdf_facts(
                expected,
                scratch,
                &format!("{label}-reference"),
                tools,
                include_raster,
            )?;
            let right = pdf_facts(
                actual,
                scratch,
                &format!("{label}-folioforge"),
                tools,
                include_raster,
            )?;
            let normalized = |facts: &[u8]| {
                let facts = serde_json::from_slice(facts)
                    .map_err(|error| format!("invalid PDF facts: {error}"))?;
                apply_normalization_exceptions(kind, normalization_exceptions, facts)
            };
            Ok(json_difference(
                &normalized(&left)?,
                &normalized(&right)?,
                "",
            ))
        }
        other => Err(format!("unsupported comparison kind {other:?}")),
    }
}

fn pdf_facts(
    bytes: &[u8],
    scratch: &Scratch,
    label: &str,
    tools_dir: &Path,
    include_raster: bool,
) -> Result<Vec<u8>, String> {
    let path = scratch.0.join(format!("{label}.pdf"));
    fs::write(&path, bytes).map_err(|error| format!("cannot stage PDF: {error}"))?;
    let text = Command::new(tools_dir.join("pdftotext"))
        .args(["-layout"])
        .arg(&path)
        .arg("-")
        .output()
        .map_err(|error| format!("cannot run pinned pdftotext: {error}"))?;
    let info = Command::new(tools_dir.join("pdfinfo"))
        .arg(&path)
        .output()
        .map_err(|error| format!("cannot run pinned pdfinfo: {error}"))?;
    let links = Command::new(tools_dir.join("pdfinfo"))
        .arg("-url")
        .arg(&path)
        .output()
        .map_err(|error| format!("cannot inspect PDF links: {error}"))?;
    if !text.status.success() || !info.status.success() || !links.status.success() {
        return Err(format!(
            "PDF inspection failed: {}",
            String::from_utf8_lossy(&info.stderr)
        ));
    }
    let info_text = String::from_utf8_lossy(&info.stdout);
    let pages = info_text
        .lines()
        .find_map(|line| {
            line.strip_prefix("Pages:")
                .map(str::trim)
                .and_then(|value| value.parse::<usize>().ok())
        })
        .ok_or_else(|| "pdfinfo did not report page count".to_owned())?;
    let extracted_text = String::from_utf8_lossy(&text.stdout)
        .split('\u{c}')
        .enumerate()
        .map(|(index, page)| {
            let mut words = page.split_whitespace().collect::<Vec<_>>();
            if words
                .last()
                .is_some_and(|word| word.parse::<usize>() == Ok(index + 1))
            {
                words.pop();
            }
            words.join(" ")
        })
        .collect::<Vec<_>>()
        .join(" ");
    let mut facts = Map::new();
    facts.insert("text".into(), Value::String(extracted_text));
    let urls = String::from_utf8_lossy(&links.stdout)
        .lines()
        .skip(1)
        .filter_map(|line| line.split_whitespace().last())
        .map(|url| Value::String(url.to_owned()))
        .collect();
    facts.insert("links".into(), Value::Array(urls));
    facts.insert("pages".into(), Value::String(pages.to_string()));
    for line in info_text.lines() {
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim();
            if key == "Page size" {
                facts.insert(key.to_owned(), Value::String(value.trim().to_owned()));
            }
        }
    }
    if include_raster {
        let images = Command::new(tools_dir.join("pdfimages"))
            .arg("-list")
            .arg(&path)
            .output()
            .map_err(|error| format!("cannot run pinned pdfimages: {error}"))?;
        if !images.status.success() {
            return Err(format!(
                "PDF raster inspection failed for {label}: {}",
                String::from_utf8_lossy(&images.stderr)
            ));
        }
        let rasters = pdf_raster_facts(&String::from_utf8_lossy(&images.stdout))
            .map_err(|error| format!("{label}: {error}"))?;
        facts.insert("rasters".into(), Value::Array(rasters));
    }
    serde_json::to_vec(&Value::Object(facts)).map_err(|error| error.to_string())
}

fn pdf_raster_facts(listing: &str) -> Result<Vec<Value>, String> {
    // pdfimages lists drawn occurrences, including repeated uses of an object.
    // Ignore PDF object numbers and encodings, not raster order or dimensions.
    let mut rasters = Vec::new();
    for row in listing.lines().skip(2) {
        let mut columns = row.split_whitespace();
        let get = |column: Option<&str>| column.and_then(|value| value.parse::<u64>().ok());
        let page = get(columns.next());
        let kind = columns.nth(1);
        let width = get(columns.next());
        let height = get(columns.next());
        let (Some(page), Some(kind), Some(width), Some(height)) = (page, kind, width, height)
        else {
            return Err(format!("unrecognized pdfimages row: {row}"));
        };
        rasters.push(
            serde_json::json!({"page": page, "kind": kind, "width": width, "height": height}),
        );
    }
    if rasters.is_empty() {
        return Err("expected at least one drawn raster image".to_owned());
    }
    Ok(rasters)
}

fn command_args(route: &str, reader: &str, writer: &str) -> Vec<String> {
    match route {
        "reader" => vec![format!("--from={reader}"), "--to=json".into()],
        "writer" => vec!["--from=json".into(), format!("--to={writer}")],
        _ => vec![format!("--from={reader}"), format!("--to={writer}")],
    }
}

fn resolve_writer_option(option: &str, case_directory: &Path) -> String {
    let Some(path) = option.strip_prefix("--reference-doc=") else {
        return option.to_owned();
    };
    let path = Path::new(path);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        let repository_path = Path::new(ROOT).join("../../").join(path);
        if repository_path.is_file() {
            repository_path
        } else {
            case_directory.join(path)
        }
    };
    format!("--reference-doc={}", absolute.display())
}

fn pdf_engine_ready(config: &Config, include_raster: bool) -> bool {
    config
        .pdf_engine
        .as_ref()
        .is_some_and(|path| path.is_file())
        && config.pdf_tools_dir.as_ref().is_some_and(|directory| {
            ["pdftotext", "pdfinfo"]
                .iter()
                .all(|tool| directory.join(tool).is_file())
                && (!include_raster || directory.join("pdfimages").is_file())
        })
}

/// Whether a case applies to the selected PDF engine. Cases for options that
/// only some engines accept name those engines.
fn case_supports_engine(engines: &[String], selected: Option<&Path>) -> bool {
    engines.is_empty()
        || selected
            .and_then(Path::file_stem)
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| {
                engines
                    .iter()
                    .any(|engine| engine.eq_ignore_ascii_case(stem))
            })
}

/// What a matrix report must not contain: failed cases, differences of the
/// reader fixtures other than the recorded ones, and pairs without an adapter
/// or a fixture.
fn matrix_faults(report: &Value) -> Vec<String> {
    let rows = |key: &str| report[key].as_array().into_iter().flatten();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let cases = rows("cases")
        .filter(|row| {
            row["status"] == "failed"
                || row["status"] == "diff" && matrix_fixtures::is_unexpected_difference(row)
        })
        .map(|row| format!("{}: {}", text(&row["case_id"]), text(&row["detail"])));
    let pairs = rows("pairs")
        .filter(|row| row["status"] == "missing_adapter" || row["status"] == "missing_fixture")
        .map(|row| {
            format!(
                "{}→{}: {}",
                text(&row["reader"]),
                text(&row["writer"]),
                text(&row["detail"])
            )
        });
    cases.chain(pairs).collect()
}

/// The status of a case for PDF engines that this run did not select.
const OTHER_ENGINE_ONLY: &str = "other_engine_only";

/// Whether a pair could not be compared for want of an engine. Cases for other
/// engines do not count, unless the pair has no case for the selected one.
fn lacks_engine(rows: &[&Value]) -> bool {
    rows.iter()
        .any(|row| row["status"] == "conditional_unavailable")
        || rows.iter().all(|row| row["status"] == OTHER_ENGINE_ONLY)
}

fn ensure_matrix_gate(report: &Value) -> Result<(), String> {
    let faults = matrix_faults(report);
    match faults.first() {
        None => Ok(()),
        Some(first) => Err(format!(
            "{} matrix case(s) or pair(s) failed; the first is {first}",
            faults.len()
        )),
    }
}

#[derive(Clone, Copy)]
struct CaseOutcome {
    reference_empty: bool,
    candidate_empty: bool,
    reference_loss_verified: bool,
    extension_evidence: Option<extension_cases::Evidence>,
}

/// Whether ROUTE runs the case from its own reader to its own writer. `reader`
/// and `writer` replace the other side with JSON.
fn declared_route(case: &Case, route: &str) -> bool {
    match route {
        "reader" => case.writer_spec() == "json",
        "writer" => case.reader == "json",
        _ => true,
    }
}

/// Whether a feature ID says its fixture probes a loss. Whole words only, so
/// that `glossary` does not.
fn names_loss(feature: &str) -> bool {
    feature
        .split('-')
        .any(|word| matches!(word, "loss" | "lossy"))
}

/// Rejects loss evidence whose absence from the output would prove nothing:
/// punctuation may only be escaped, and package bytes are compressed.
fn check_reference_loss_text(compare_as: &str, lost: &[String]) -> Result<(), String> {
    if matches!(compare_as, "zip" | "pdf" | "pdf-raster") {
        return Err(format!(
            "reference_loss_text cannot be checked in {compare_as} output"
        ));
    }
    for text in lost {
        if text.trim().is_empty() || !text.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') {
            return Err(format!(
                "reference_loss_text {text:?} must be plain ASCII words"
            ));
        }
    }
    Ok(())
}

/// Checks that every pinned lost text is in the source and absent from the
/// reference output, ignoring case and line wrapping.
fn verify_reference_loss(lost: &[String], source: &[u8], reference: &[u8]) -> Result<(), String> {
    let words = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .to_ascii_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (source, reference) = (words(source), words(reference));
    for text in lost {
        let text = words(text.as_bytes());
        if !source.contains(&text) {
            return Err(format!("reference_loss_text {text:?} is not in the source"));
        }
        if reference.contains(&text) {
            return Err(format!(
                "reference_loss_text {text:?} is still in Pandoc's output"
            ));
        }
    }
    Ok(())
}

/// Why a case did not pass. Only a Folioforge difference can be a known gap; a
/// reference that misbehaves is a broken case.
#[derive(Debug)]
enum CaseFailure {
    Reference(String),
    Candidate(String),
}

impl From<String> for CaseFailure {
    fn from(message: String) -> Self {
        Self::Candidate(message)
    }
}

/// Applies the case's `known_gap` to its result and returns the report status
/// and message for a case that did not pass.
fn settle(
    case: &Case,
    route: &str,
    result: Result<CaseOutcome, CaseFailure>,
) -> Result<CaseOutcome, (&'static str, String)> {
    match (case.known_gap.as_deref(), result) {
        (Some(gap), Err(CaseFailure::Candidate(error))) => {
            eprintln!("KNOWN GAP {}: {gap}", case.id);
            Err(("diff", format!("known gap: {gap}: {error}")))
        }
        // Another route may not show the difference.
        (Some(_), Ok(_)) if declared_route(case, route) => {
            let error = "matches the reference now; remove known_gap from this case";
            Err(("failed", error.to_owned()))
        }
        (_, Err(CaseFailure::Reference(error) | CaseFailure::Candidate(error))) => {
            Err(("failed", error))
        }
        (_, Ok(outcome)) => Ok(outcome),
    }
}

/// Runs WORK on every item with up to JOBS threads, keeping the items' order.
fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    jobs: usize,
    work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|scope| {
        for _ in 0..jobs.clamp(1, items.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else { break };
                    let result = work(item);
                    done.lock()
                        .expect("no worker panicked")
                        .push((index, result));
                }
            });
        }
    });
    let mut done = done.into_inner().expect("no worker panicked");
    done.sort_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, result)| result).collect()
}

fn default_jobs() -> usize {
    std::thread::available_parallelism().map_or(1, |count| count.get().min(4))
}

fn run_case(
    config: &Config,
    home: &Path,
    scratch: &Scratch,
    case: &Case,
    route: &str,
) -> Result<CaseOutcome, CaseFailure> {
    let (reader, writer, input) = match route {
        "reader" => (case.reader.as_str(), "json", case.input.as_path()),
        "writer" => ("json", case.writer_spec(), case.json_document.as_path()),
        _ => (
            case.reader.as_str(),
            case.writer_spec(),
            case.input.as_path(),
        ),
    };
    let passage = case
        .passage
        .as_deref()
        .map(|text| scratch.write_passage(&case.id, text))
        .transpose()?;
    let input = passage.as_deref().unwrap_or(input);
    let mut pandoc_args = command_args(route, reader, writer);
    let mut folioforge_args = command_args(route, reader, writer);
    pandoc_args.extend(case.reader_options.iter().cloned());
    folioforge_args.extend(case.reader_options.iter().cloned());
    let case_document_path = Path::new(ROOT).join("../../").join(&case.json_document);
    let case_directory = case_document_path.parent().unwrap_or(Path::new(ROOT));
    let writer_options = case
        .writer_options
        .iter()
        .map(|option| resolve_writer_option(option, case_directory))
        .collect::<Vec<_>>();
    pandoc_args.extend(writer_options.iter().cloned());
    folioforge_args.extend(writer_options);
    if base_format(writer) == "pdf" {
        let engine = config
            .pdf_engine
            .as_ref()
            .ok_or_else(|| "PDF conversion requires an explicit --pdf-engine path".to_owned())?;
        // A case can give the engine by its name alone, which is not the same
        // to Pandoc: it converts SVG images only then.
        let is_named = |option: &String| option.starts_with("--pdf-engine=");
        if !case.writer_options.iter().any(is_named) {
            let option = format!("--pdf-engine={}", engine.display());
            pandoc_args.push(option.clone());
            folioforge_args.push(option);
        }
    }
    let extra_paths = config.paths_for(writer);
    let reference = run_reference(
        &config.pandoc,
        home,
        &extra_paths,
        &pandoc_args,
        Some(input),
        &case.pandoc_data_dirs,
    )
    .map_err(CaseFailure::Reference)?;
    let native = run_candidate(
        &config.folioforge,
        home,
        &extra_paths,
        &folioforge_args,
        input,
        &case.pandoc_data_dirs,
    )?;
    // The declared exits and messages hold only on the case's own route. On
    // another one the two programs need only agree with each other.
    let on_route = declared_route(case, route);
    let succeeds = if on_route {
        check_expected(case, &reference, "Pandoc", on_route).map_err(CaseFailure::Reference)?;
        check_expected(case, &native, "Folioforge", on_route)?;
        case.expected_exit == 0 && case.candidate_exit.is_none_or(|exit| exit == 0)
    } else {
        let (expected, actual) = (reference.status.code(), native.status.code());
        let declared = (Some(case.expected_exit), case.candidate_exit);
        if expected != actual && (expected, actual) != declared {
            return Err(CaseFailure::Candidate(format!(
                "{} route {reader}→{writer}: Pandoc exits {expected:?}, Folioforge {actual:?}: {}",
                case.id,
                String::from_utf8_lossy(&native.stderr)
            )));
        }
        reference.status.success() && native.status.success()
    };
    // A reader route always emits Pandoc JSON, even for a pair case whose
    // `compare_as` describes the writer's output format. Only an option that
    // prints something and ends converts nothing, on any route.
    let only_prints = case.writer_options.iter().any(|option| {
        let name = option.split('=').next().unwrap_or_default();
        PRINTING_OPTIONS.contains(&name)
    });
    let compare_as = if route == "reader" && !only_prints {
        "json"
    } else {
        case.compare_as.as_str()
    };
    if succeeds {
        compare_with_normalizations(
            compare_as,
            &reference.stdout,
            &native.stdout,
            scratch,
            &case.id,
            config,
            &case.normalization_exceptions,
        )
        .map_err(|diff| {
            format!(
                "{} route {reader}→{writer} failed [{}]: {diff}",
                case.id,
                case.features.join(", ")
            )
        })?;
    }
    let extension_evidence = if !case
        .features
        .iter()
        .any(|feature| feature == extension_cases::FEATURE)
    {
        None
    } else if !on_route || case.extension_baseline.is_none() {
        Some(extension_cases::Evidence::InvocationOnly)
    } else {
        // Keep the input path, working directory and options identical: relative
        // path extensions may behave differently with stdin or a second file.
        let baseline = case
            .extension_baseline
            .as_deref()
            .expect("override has a baseline");
        let baseline_arg = if case.writer_spec.is_some() {
            (1, format!("--to={baseline}"))
        } else {
            (0, format!("--from={baseline}"))
        };
        pandoc_args[baseline_arg.0] = baseline_arg.1.clone();
        let baseline = run_reference(
            &config.pandoc,
            home,
            &extra_paths,
            &pandoc_args,
            Some(input),
            &case.pandoc_data_dirs,
        )
        .map_err(CaseFailure::Reference)?;
        check_expected(case, &baseline, "Pandoc default", on_route)
            .map_err(CaseFailure::Reference)?;
        let difference = normalized_difference(
            compare_as,
            &baseline.stdout,
            &reference.stdout,
            scratch,
            &format!("{}-oracle-contrast", case.id),
            config,
            &case.normalization_exceptions,
        )
        .map_err(|error| {
            format!(
                "{} cannot compare Pandoc extension states: {error}",
                case.id
            )
        })?;
        Some(if difference.is_some() {
            folioforge_args[baseline_arg.0] = baseline_arg.1;
            let native_baseline = run_candidate(
                &config.folioforge,
                home,
                &extra_paths,
                &folioforge_args,
                input,
                &case.pandoc_data_dirs,
            )?;
            check_expected(case, &native_baseline, "Folioforge", on_route)?;
            compare_with_normalizations(
                compare_as,
                &baseline.stdout,
                &native_baseline.stdout,
                scratch,
                &format!("{}-default", case.id),
                config,
                &case.normalization_exceptions,
            )
            .map_err(|diff| format!("{} extension default failed: {diff}", case.id))?;
            extension_cases::Evidence::EffectVerified
        } else {
            extension_cases::Evidence::NoEffectObserved
        })
    };
    let reference_loss_verified = !case.reference_loss_text.is_empty() && on_route;
    if reference_loss_verified {
        let source =
            fs::read(input).map_err(|error| format!("cannot read {}: {error}", input.display()))?;
        verify_reference_loss(&case.reference_loss_text, &source, &reference.stdout)
            .map_err(|error| CaseFailure::Reference(format!("{}: {error}", case.id)))?;
    }
    println!(
        "PASS {} {route} {reader}→{writer} [{}]{}",
        case.id,
        case.features.join(", "),
        extension_evidence.map_or_else(String::new, |evidence| format!(" ({})", evidence.as_str()))
    );
    Ok(CaseOutcome {
        reference_empty: reference.stdout.is_empty(),
        candidate_empty: native.stdout.is_empty(),
        reference_loss_verified,
        extension_evidence,
    })
}

/// Runs one format's cases and returns the machine-readable report that
/// `compat ledger --results` reads.
fn conformance_report(
    config: &Config,
    home: &Path,
    scratch: &Scratch,
    selected: &[&Case],
    route: &str,
) -> Result<Value, String> {
    let rows = in_parallel(selected, config.jobs(default_jobs()), |case| {
        let needs_engine = route != "reader" && base_format(&case.writer) == "pdf";
        let (status, detail, outcome) =
            if !case_supports_engine(&case.pdf_engines, config.pdf_engine.as_deref()) {
                let detail = format!("applies only to {}", case.pdf_engines.join(", "));
                println!("SKIP {}: {detail}", case.id);
                ("other_engine_only", Some(detail), None)
            } else if needs_engine && !pdf_engine_ready(config, case.compare_as == "pdf-raster") {
                let detail = "PDF engine and inspection tools must be selected";
                eprintln!("UNAVAILABLE {}: {detail}", case.id);
                ("conditional_unavailable", Some(detail.to_owned()), None)
            } else {
                let result = run_case(config, home, scratch, case, route);
                match settle(case, route, result) {
                    Err((status, error)) => {
                        if status == "failed" {
                            eprintln!("FAIL {}: {error}", case.id);
                        }
                        (status, Some(error), None)
                    }
                    Ok(outcome)
                        if case.expected_exit == 0
                            && outcome.reference_empty
                            && outcome.candidate_empty =>
                    {
                        (
                            "observed_empty",
                            Some("Pandoc and Folioforge both emitted an empty output".to_owned()),
                            Some(outcome),
                        )
                    }
                    Ok(outcome) => ("passed", None, Some(outcome)),
                }
            };
        serde_json::json!({
            "case_id": case.id,
            "route": route,
            "reader": base_format(&case.reader),
            "writer": base_format(&case.writer),
            "features": case.features,
            "status": status,
            "detail": detail,
            "reference_output_empty": outcome.is_some_and(|value| value.reference_empty),
            "folioforge_output_empty": outcome.is_some_and(|value| value.candidate_empty),
            "reference_loss_verified": outcome.is_some_and(|value| value.reference_loss_verified),
            "extension_evidence": outcome.and_then(|value| value.extension_evidence).map(extension_cases::Evidence::as_str),
        })
    });
    Ok(serde_json::json!({
        "schema_version": 1,
        "kind": "conformance",
        "route": route,
        "reference": {
            "binary_sha256": sha256(&config.pandoc)?,
            "archive_sha256": sha256(&config.archive)?,
        },
        "candidate": {"binary_sha256": sha256(&config.folioforge)?},
        "engine": {
            "pdf_engine": config.pdf_engine.as_ref().map(|path| path.to_string_lossy().into_owned()),
            "pdf_engine_sha256": config.pdf_engine.as_ref().map(|path| sha256(path)).transpose()?,
        },
        "case_count": rows.len(),
        "cases": rows,
    }))
}

fn write_report(path: &Path, report: &Value) -> Result<(), String> {
    let encoded = serde_json::to_vec_pretty(report).map_err(|error| error.to_string())?;
    fs::write(path, encoded)
        .map_err(|error| format!("cannot write report {}: {error}", path.display()))
}

/// A conformance command fails when any of its cases did not pass, including a
/// PDF case that could not run without an engine.
fn ensure_conformance_gate(report: &Value) -> Result<(), String> {
    let count = |status: &str| {
        report["cases"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["status"] == status)
            .count()
    };
    match (count("failed"), count("conditional_unavailable")) {
        (0, 0) => Ok(()),
        (failed, unavailable) => Err(format!(
            "{failed} conformance case(s) failed, {unavailable} need an explicit --pdf-engine and --pdf-tools-dir"
        )),
    }
}

fn native_names(
    binary: &Path,
    home: &Path,
    extra_paths: &[PathBuf],
    option: &str,
) -> Result<BTreeSet<String>, String> {
    let output = Command::new(binary)
        .arg(option)
        .env_clear()
        .envs(candidate_env(home, extra_paths)?)
        .output()
        .map_err(|error| format!("cannot query Folioforge registry: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Folioforge {option} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect())
}

/// The format name of a reader or writer spec, without its `+ext`/`-ext` overrides.
/// Format names never contain `+` or `-`.
fn base_format(spec: &str) -> &str {
    spec.split(['+', '-']).next().unwrap_or(spec)
}

/// A case belongs to NAME when its spec is NAME itself or NAME with extension
/// overrides, so `reader rst` also runs the `rst+ascii_identifiers` cases. A NAME
/// that carries overrides selects only that exact spec.
fn spec_matches(spec: &str, name: &str) -> bool {
    spec == name || (base_format(name) == name && base_format(spec) == name)
}

fn select_cases<'a>(cases: &'a [Case], command: &str, names: &[String]) -> Vec<&'a Case> {
    cases
        .iter()
        .filter(|case| match command {
            "reader" => spec_matches(&case.reader, &names[0]),
            "writer" => case.reader == "json" && spec_matches(case.writer_spec(), &names[0]),
            "pair" => {
                spec_matches(&case.reader, &names[0]) && spec_matches(case.writer_spec(), &names[1])
            }
            _ => true,
        })
        .collect()
}

fn matrix_report(args: &[OsString]) -> Result<(), String> {
    let mut reports_dir = None;
    let mut report_path = None;
    let mut markdown_path = None;
    let mut index = 0;
    while index < args.len() {
        let option = args[index]
            .to_str()
            .ok_or_else(|| "arguments must be UTF-8".to_owned())?;
        index += 1;
        let value = args
            .get(index)
            .and_then(|value| value.to_str())
            .ok_or_else(|| format!("{option} requires a path"))?;
        index += 1;
        match option {
            "--reports-dir" if reports_dir.is_none() => reports_dir = Some(PathBuf::from(value)),
            "--report" if report_path.is_none() => report_path = Some(PathBuf::from(value)),
            "--markdown" if markdown_path.is_none() => markdown_path = Some(PathBuf::from(value)),
            _ => {
                return Err(format!(
                    "unknown or repeated matrix-report option {option:?}"
                ));
            }
        }
    }
    let reports_dir =
        reports_dir.ok_or_else(|| "matrix-report requires --reports-dir".to_owned())?;
    let report_path = report_path.ok_or_else(|| "matrix-report requires --report".to_owned())?;
    let markdown_path =
        markdown_path.ok_or_else(|| "matrix-report requires --markdown".to_owned())?;
    let mut files = fs::read_dir(&reports_dir)
        .map_err(|error| format!("cannot read {}: {error}", reports_dir.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("cannot read {}: {error}", reports_dir.display()))?;
    files.retain(|path| {
        path.extension()
            .is_some_and(|extension| extension == "json")
    });
    files.sort();
    if files.is_empty() {
        return Err(format!(
            "no shard reports found in {}",
            reports_dir.display()
        ));
    }
    let mut shard_reports = Vec::new();
    let mut shard_count = None;
    let mut shard_indexes = BTreeSet::new();
    let mut candidate_hash = None;
    let mut pandoc_version = None;
    let mut candidate_version = None;
    let mut engine_facts = None;
    let mut pair_rows = BTreeMap::<(String, String), Value>::new();
    let mut cases = Vec::new();
    for path in &files {
        let bytes =
            fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let report: Value = serde_json::from_slice(&bytes)
            .map_err(|error| format!("invalid shard report {}: {error}", path.display()))?;
        if report["schema_version"] != 1 {
            return Err(format!(
                "unsupported shard report schema in {}",
                path.display()
            ));
        }
        let index = report["shard"]["index"]
            .as_u64()
            .ok_or_else(|| format!("{} has no shard index", path.display()))?
            as usize;
        let count = report["shard"]["count"]
            .as_u64()
            .ok_or_else(|| format!("{} has no shard count", path.display()))?
            as usize;
        if count == 0 || index >= count || !shard_indexes.insert(index) {
            return Err(format!(
                "invalid or duplicate shard {index}/{count} in {}",
                path.display()
            ));
        }
        if shard_count
            .replace(count)
            .is_some_and(|previous| previous != count)
        {
            return Err("shard reports disagree about shard count".into());
        }
        let candidate = report["candidate"]["binary_sha256"]
            .as_str()
            .ok_or_else(|| format!("{} lacks candidate binary hash", path.display()))?;
        if candidate_hash
            .replace(candidate.to_owned())
            .is_some_and(|previous| previous != candidate)
        {
            return Err("shard reports were produced by different Folioforge binaries".into());
        }
        let version = report["reference"]["pandoc_version"]
            .as_str()
            .ok_or_else(|| format!("{} lacks Pandoc version", path.display()))?;
        if pandoc_version
            .replace(version.to_owned())
            .is_some_and(|previous| previous != version)
        {
            return Err("shard reports were produced with different Pandoc versions".into());
        }
        let version = report["candidate"]["version"]
            .as_str()
            .ok_or_else(|| format!("{} lacks Folioforge version", path.display()))?;
        if candidate_version
            .replace(version.to_owned())
            .is_some_and(|previous| previous != version)
        {
            return Err("shard reports were produced with different Folioforge versions".into());
        }
        let engine = report["engine"].clone();
        if engine_facts
            .replace(engine.clone())
            .is_some_and(|previous| previous != engine)
        {
            return Err(
                "shard reports used different PDF engine or inspection-tool settings".into(),
            );
        }
        let pair_values = report["pairs"]
            .as_array()
            .ok_or_else(|| format!("{} lacks pair rows", path.display()))?;
        for pair in pair_values {
            let reader = pair["reader"]
                .as_str()
                .ok_or_else(|| format!("{} has a pair without a reader", path.display()))?;
            let writer = pair["writer"]
                .as_str()
                .ok_or_else(|| format!("{} has a pair without a writer", path.display()))?;
            if pair_rows
                .insert((reader.to_owned(), writer.to_owned()), pair.clone())
                .is_some()
            {
                return Err(format!(
                    "pair {reader}→{writer} appears in more than one shard"
                ));
            }
        }
        if let Some(rows) = report["cases"].as_array() {
            cases.extend(rows.iter().cloned());
        }
        shard_reports.push(serde_json::json!({"index": index, "status": report["status"], "reference_pairs": report["shard"]["pair_count"], "case_count": report["case_count"]}));
    }
    let expected_pairs = reference_pairs()?;
    let expected_count = shard_count.unwrap_or_default();
    let missing_shards = (0..expected_count)
        .filter(|index| !shard_indexes.contains(index))
        .collect::<Vec<_>>();
    let mut pairs = Vec::with_capacity(expected_pairs.len());
    for (reader, writer) in expected_pairs {
        pairs.push(
            pair_rows
                .remove(&(reader.clone(), writer.clone()))
                .unwrap_or_else(|| {
                    serde_json::json!({
                        "reader": reader,
                        "writer": writer,
                        "status": "not_run",
                        "detail": "the shard containing this pair did not produce a report",
                        "case_ids": [],
                    })
                }),
        );
    }
    if !pair_rows.is_empty() {
        return Err("shard reports contain pairs outside the pinned reference inventory".into());
    }
    let mut counts = BTreeMap::<String, usize>::new();
    for pair in &pairs {
        *counts
            .entry(pair["status"].as_str().unwrap_or("unknown").to_owned())
            .or_default() += 1;
    }
    let failed = cases
        .iter()
        .filter(|case| case["status"] == "failed")
        .count();
    let (fixture_diffs, known_diffs) = cases
        .iter()
        .filter(|case| case["status"] == "diff")
        .partition::<Vec<_>, _>(|case| case["source"] == matrix_fixtures::SOURCE);
    let (fixture_diffs, known_diffs) = (fixture_diffs.len(), known_diffs.len());
    let manifest: Value = serde_json::from_str(REFERENCE_INVENTORY)
        .map_err(|error| format!("invalid reference inventory: {error}"))?;
    let failures = matrix_fixtures::failure_groups(&manifest, &pairs, &cases);
    let partial = !missing_shards.is_empty()
        || counts.get("match").copied().unwrap_or(0) != pairs.len()
        || failed > 0;
    let reason = partial.then(|| {
        format!(
            "{} of {} shards missing; {} of {} pairs matched; {} fixture diff(s); {} known diff(s); {} unexpected comparison failure(s)",
            missing_shards.len(),
            expected_count,
            counts.get("match").copied().unwrap_or(0),
            pairs.len(),
            fixture_diffs,
            known_diffs,
            failed
        )
    });
    let pair_count = pairs.len();
    let case_count = cases.len();
    let missing_shard_count = missing_shards.len();
    let report = serde_json::json!({
        "schema_version": 1,
        "status": if partial { "partial" } else { "complete" },
        "partial_reason": reason,
        "reference": {"pandoc_version": pandoc_version.unwrap_or_else(|| "unknown".into()), "pair_count": pairs.len()},
        "candidate": {"version": candidate_version.unwrap_or_else(|| "unknown".into()), "binary_sha256": candidate_hash.unwrap_or_else(|| "unknown".into())},
        "engine": engine_facts.unwrap_or(Value::Null),
        "shards": {"expected": expected_count, "received": shard_reports.len(), "missing": missing_shards, "reports": shard_reports},
        "counts": counts,
        "case_count": cases.len(),
        "failed_case_count": failed,
        "known_diff_case_count": known_diffs,
        "fixture_diff_case_count": fixture_diffs,
        "failures": failures,
        "pairs": pairs,
        "cases": cases,
    });
    if let Some(parent) = report_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    fs::write(
        &report_path,
        serde_json::to_vec_pretty(&report).map_err(|error| error.to_string())?,
    )
    .map_err(|error| format!("cannot write {}: {error}", report_path.display()))?;
    let engine = if report["engine"]["pdf_engine"].is_null() {
        "PDF engine not configured".to_owned()
    } else {
        format!(
            "PDF engine {} (sha256 {})",
            report["engine"]["pdf_engine"].as_str().unwrap_or("unknown"),
            report["engine"]["pdf_engine_sha256"]
                .as_str()
                .unwrap_or("unknown")
        )
    };
    let mut markdown = format!(
        "# Compatibility matrix report\n\n**Status:** {}  \n**Pandoc:** {}  \n**Folioforge:** {} ({})  \n**Engines:** {}  \n**Shards:** {}/{}  \n**Cases:** {} ({} failed, {} known diff, {} fixture diff)\n\n",
        report["status"].as_str().unwrap_or("unknown"),
        report["reference"]["pandoc_version"]
            .as_str()
            .unwrap_or("unknown"),
        report["candidate"]["version"].as_str().unwrap_or("unknown"),
        report["candidate"]["binary_sha256"]
            .as_str()
            .unwrap_or("unknown"),
        engine,
        report["shards"]["received"],
        report["shards"]["expected"],
        report["case_count"],
        report["failed_case_count"],
        report["known_diff_case_count"],
        report["fixture_diff_case_count"]
    );
    markdown.push_str("| Pair status | Count |\n|---|---:|\n");
    for (status, count) in &counts {
        markdown.push_str(&format!("| {status} | {count} |\n"));
    }
    markdown.push_str(&matrix_fixtures::failures_markdown(&report["failures"]));
    markdown.push_str("\n## Every pair\n");
    markdown
        .push_str("\n| Reader | Writer | Status | Fixtures | Detail |\n|---|---|---|---|---|\n");
    for pair in report["pairs"]
        .as_array()
        .expect("report pairs are an array")
    {
        let fixture_ids = pair["case_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        let detail = matrix_fixtures::cell(pair["detail"].as_str().unwrap_or(""));
        markdown.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            pair["reader"].as_str().unwrap_or("unknown"),
            pair["writer"].as_str().unwrap_or("unknown"),
            pair["status"].as_str().unwrap_or("unknown"),
            fixture_ids,
            detail
        ));
    }
    if let Some(parent) = markdown_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    fs::write(&markdown_path, markdown)
        .map_err(|error| format!("cannot write {}: {error}", markdown_path.display()))?;
    println!(
        "{}: {} pairs, {} cases, {} missing shard(s)",
        report["status"], pair_count, case_count, missing_shard_count
    );
    Ok(())
}

fn run_compat(args: &[OsString]) -> Result<(), String> {
    if args.first().and_then(|value| value.to_str()) == Some("matrix-report") {
        return matrix_report(&args[1..]);
    }
    let mut filtered = Vec::new();
    let mut shard_index = None;
    let mut shard_count = None;
    let mut report_path = None;
    let mut result_paths = Vec::new();
    let mut jobs = None;
    let mut filter = matrix_fixtures::PairFilter::default();
    let mut cursor = 0;
    while cursor < args.len() {
        let arg = args[cursor]
            .to_str()
            .ok_or_else(|| "arguments must be UTF-8".to_owned())?;
        if matches!(
            arg,
            "--shard-index"
                | "--shard-count"
                | "--report"
                | "--results"
                | "--jobs"
                | "--readers"
                | "--writers"
        ) {
            cursor += 1;
            let value = args
                .get(cursor)
                .and_then(|value| value.to_str())
                .ok_or_else(|| format!("{arg} requires a value"))?;
            match arg {
                "--shard-index" => {
                    shard_index =
                        Some(value.parse::<usize>().map_err(|_| {
                            "--shard-index must be a nonnegative integer".to_owned()
                        })?)
                }
                "--shard-count" => {
                    shard_count = Some(
                        value
                            .parse::<usize>()
                            .map_err(|_| "--shard-count must be a positive integer".to_owned())?,
                    )
                }
                "--results" => result_paths.push(PathBuf::from(value)),
                "--report" => report_path = Some(PathBuf::from(value)),
                "--jobs" => {
                    jobs = Some(
                        value
                            .parse::<usize>()
                            .ok()
                            .filter(|jobs| *jobs > 0)
                            .ok_or("--jobs must be a positive integer")?,
                    )
                }
                _ => filter.set(arg, value)?,
            }
        } else if arg == "--either" {
            filter.either = true;
        } else {
            filtered.push(args[cursor].clone());
        }
        cursor += 1;
    }
    let shard = match (shard_index, shard_count) {
        (None, None) => Shard { index: 0, count: 1 },
        (Some(index), Some(count)) if count > 0 && index < count => Shard { index, count },
        _ => {
            return Err(
                "use --shard-index N and --shard-count M together, with M > 0 and N < M".into(),
            );
        }
    };
    let (config, positionals) = parse_config(&filtered)?;
    if positionals.is_empty() {
        return Err("usage: compat {reader NAME|writer NAME|pair FROM TO|matrix|ledger} [--pandoc PATH --archive TAR --folioforge BIN]".into());
    }
    let command = positionals[0].as_str();
    let names = &positionals[1..];
    match (command, names.len()) {
        ("reader" | "writer", 1) | ("pair", 2) | ("matrix" | "ledger", 0) => {}
        _ => return Err(format!("invalid compat command arguments: {positionals:?}")),
    }
    if command == "ledger" && report_path.is_some() {
        return Err(
            "compat ledger writes its report to stdout; use --results for its inputs".into(),
        );
    }
    if command == "ledger" && result_paths.is_empty() {
        return Err(
            "compat ledger needs --results PATH from compat matrix --report; without results every row reads untested. To find work, run xtask next"
                .into(),
        );
    }
    if command != "ledger" && !result_paths.is_empty() {
        return Err("--results applies only to compat ledger".into());
    }
    if command != "matrix" && (jobs.is_some() || filter.is_active()) {
        return Err("--jobs, --readers, --writers and --either apply only to matrix".into());
    }
    let cases = parse_cases()?;
    let scratch =
        Scratch::new().map_err(|error| format!("cannot create scratch directory: {error}"))?;
    let home = scratch.0.join("home");
    verify_config(&config, &home)?;
    if command == "ledger" {
        return parity::run(&config, &home, &cases, &result_paths);
    }

    if command != "matrix" {
        let selected = select_cases(&cases, command, names);
        if selected.is_empty() {
            return Err(format!(
                "no conformance cases registered for {command} {names:?}"
            ));
        }
        let report = conformance_report(&config, &home, &scratch, &selected, command)?;
        if let Some(path) = report_path {
            write_report(&path, &report)?;
        }
        return ensure_conformance_gate(&report);
    }

    let pairs = reference_pairs()?;
    filter.check(&pairs)?;
    let selected_pairs = pairs
        .iter()
        .enumerate()
        .filter(|(index, (reader, writer))| {
            shard_for(*index, shard) && filter.accepts(reader, writer)
        })
        .map(|(_, pair)| pair.clone())
        .collect::<Vec<_>>();
    let selected_cases = cases
        .iter()
        .filter(|case| {
            selected_pairs.iter().any(|(reader, writer)| {
                reader == base_format(&case.reader) && writer == base_format(&case.writer)
            })
        })
        .collect::<Vec<_>>();
    let fixtures = matrix_fixtures::load(&Path::new(ROOT).join("../.."))?;
    let fixture_pairs = selected_pairs
        .iter()
        .filter_map(|(reader, writer)| {
            let fixture = fixtures.iter().find(|fixture| &fixture.reader == reader)?;
            Some((fixture, writer.as_str()))
        })
        .collect::<Vec<_>>();
    let represented_pairs = selected_cases
        .iter()
        .map(|case| {
            (
                base_format(&case.reader).to_owned(),
                base_format(&case.writer).to_owned(),
            )
        })
        .chain(
            fixture_pairs
                .iter()
                .map(|(fixture, writer)| (fixture.reader.clone(), (*writer).to_owned())),
        )
        .collect::<BTreeSet<_>>();
    let unrepresented_pairs = selected_pairs
        .iter()
        .filter(|pair| !represented_pairs.contains(*pair))
        .cloned()
        .collect::<Vec<_>>();
    let unrepresented = unrepresented_pairs.len();
    let candidate_readers = native_names(
        &config.folioforge,
        &home,
        &config.execution_paths(),
        "--list-input-formats",
    )?;
    let candidate_writers = native_names(
        &config.folioforge,
        &home,
        &config.execution_paths(),
        "--list-output-formats",
    )?;
    let jobs = jobs.unwrap_or_else(default_jobs);
    let registered_cases = selected_cases
        .iter()
        .filter(|case| {
            candidate_readers.contains(base_format(&case.reader))
                && candidate_writers.contains(base_format(&case.writer))
        })
        .collect::<Vec<_>>();
    let mut results = in_parallel(&registered_cases, config.jobs(jobs), |case| {
        let (status, detail, outcome) = if base_format(&case.writer) == "pdf"
            && !pdf_engine_ready(&config, case.compare_as == "pdf-raster")
        {
            (
                "conditional_unavailable",
                Some("PDF engine and inspection tools must be selected".to_owned()),
                None,
            )
        } else if !case_supports_engine(&case.pdf_engines, config.pdf_engine.as_deref()) {
            (
                OTHER_ENGINE_ONLY,
                Some(format!(
                    "case applies only to {}",
                    case.pdf_engines.join(", ")
                )),
                None,
            )
        } else {
            let result = run_case(&config, &home, &scratch, case, command);
            match settle(case, command, result) {
                Err((_, error)) if case.expected_matrix_diff.as_deref() == Some(error.as_str()) => {
                    let reason = case
                        .expected_matrix_diff_reason
                        .as_deref()
                        .unwrap_or("recorded partial compatibility difference");
                    eprintln!("KNOWN DIFF {}: {error}", case.id);
                    ("diff", Some(format!("{reason}: {error}")), None)
                }
                Err((status, error)) => {
                    if status == "failed" {
                        eprintln!("FAIL {}: {error}", case.id);
                    }
                    (status, Some(error), None)
                }
                Ok(outcome)
                    if case.expected_exit == 0
                        && outcome.reference_empty
                        && outcome.candidate_empty =>
                {
                    (
                        "observed_empty",
                        Some(
                            "Pandoc and Folioforge both emitted an empty output for this fixture"
                                .to_owned(),
                        ),
                        Some(outcome),
                    )
                }
                Ok(outcome) => {
                    let lossy_features = case
                        .features
                        .iter()
                        .filter(|feature| names_loss(feature))
                        .cloned()
                        .collect::<Vec<_>>();
                    if lossy_features.is_empty() {
                        ("passed", None, Some(outcome))
                    } else {
                        (
                            "observed_lossy",
                            Some(format!(
                                "fixture explicitly probes expected loss: {}",
                                lossy_features.join(", ")
                            )),
                            Some(outcome),
                        )
                    }
                }
            }
        };
        serde_json::json!({
            "case_id": case.id,
            "reader": base_format(&case.reader),
            "writer": base_format(&case.writer),
            "features": case.features,
            "status": status,
            "detail": detail,
            "reference_output_empty": outcome.is_some_and(|value| value.reference_empty),
            "folioforge_output_empty": outcome.is_some_and(|value| value.candidate_empty),
            "reference_loss_verified": outcome.is_some_and(|value| value.reference_loss_verified),
            "extension_evidence": outcome.and_then(|value| value.extension_evidence).map(extension_cases::Evidence::as_str),
        })
    });
    let registered_fixture_pairs = fixture_pairs
        .iter()
        .filter(|(fixture, writer)| {
            candidate_readers.contains(&fixture.reader) && candidate_writers.contains(*writer)
        })
        .copied()
        .collect::<Vec<_>>();
    let fixture_rows =
        matrix_fixtures::run_pairs(&config, &home, &scratch, &registered_fixture_pairs, jobs)?;
    for row in &fixture_rows {
        let status = row["status"].as_str().unwrap_or("unknown");
        if matches!(status, "diff" | "failed") {
            println!(
                "{} {}→{}: {}",
                status.to_uppercase(),
                row["reader"].as_str().unwrap_or("unknown"),
                row["writer"].as_str().unwrap_or("unknown"),
                row["detail"].as_str().unwrap_or("")
            );
        }
    }
    let fixture_diffs = fixture_rows
        .iter()
        .filter(|row| row["status"] == "diff")
        .count();
    results.extend(fixture_rows);
    let pair_results = selected_pairs
        .iter()
        .map(|(reader, writer)| {
            let case_rows = results
                .iter()
                .filter(|row| {
                    row["reader"].as_str() == Some(reader.as_str())
                        && row["writer"].as_str() == Some(writer.as_str())
                })
                .collect::<Vec<_>>();
            let missing_reader = !candidate_readers.contains(reader);
            let missing_writer = !candidate_writers.contains(writer);
            let failure_details = case_rows
                .iter()
                .filter(|row| row["status"] == "failed" || row["status"] == "diff")
                .filter_map(|row| {
                    Some(format!(
                        "{}: {}",
                        row["case_id"].as_str()?,
                        row["detail"].as_str()?
                    ))
                })
                .collect::<Vec<_>>();
            let observations = case_rows
                .iter()
                .filter(|row| {
                    row["status"]
                        .as_str()
                        .is_some_and(|status| status.starts_with("observed_"))
                })
                .map(|row| {
                    serde_json::json!({
                        "case_id": row["case_id"],
                        "classification": row["status"],
                        "reason": row["detail"],
                        "features": row["features"],
                    })
                })
                .collect::<Vec<_>>();
            let observation_details = observations
                .iter()
                .filter_map(|row| {
                    Some(format!(
                        "{}: {}",
                        row["case_id"].as_str()?,
                        row["reason"].as_str()?
                    ))
                })
                .collect::<Vec<_>>();
            let (status, detail) = if missing_reader || missing_writer {
                let mut missing = Vec::new();
                if missing_reader {
                    missing.push(format!("reader {reader}"));
                }
                if missing_writer {
                    missing.push(format!("writer {writer}"));
                }
                (
                    "missing_adapter",
                    Some(format!("missing {}", missing.join(" and "))),
                )
            } else if case_rows.is_empty() {
                (
                    "missing_fixture",
                    Some("no conformance case covers this registered pair".to_owned()),
                )
            } else if !failure_details.is_empty() {
                ("diff", Some(failure_details.join("; ")))
            } else if lacks_engine(&case_rows) {
                (
                    "conditional_unavailable",
                    Some(
                        "a required conversion engine or inspection tool is unavailable".to_owned(),
                    ),
                )
            } else if case_rows
                .iter()
                .all(|row| row["status"] == "observed_empty")
            {
                ("observed_empty", Some(observation_details.join("; ")))
            } else if case_rows
                .iter()
                .any(|row| row["status"] == "observed_both_failed")
            {
                ("observed_both_failed", Some(observation_details.join("; ")))
            } else if case_rows
                .iter()
                .any(|row| row["status"] == "observed_lossy")
            {
                ("observed_lossy", Some(observation_details.join("; ")))
            } else {
                ("match", None)
            };
            serde_json::json!({
                "reader": reader,
                "writer": writer,
                "status": status,
                "detail": detail,
                "case_ids": case_rows.iter().map(|row| row["case_id"].clone()).collect::<Vec<_>>(),
                "observations": observations,
            })
        })
        .collect::<Vec<_>>();
    if filter.is_active() {
        for pair in &pair_results {
            if pair["status"] == "missing_adapter" {
                println!(
                    "MISSING_ADAPTER {}→{}",
                    pair["reader"].as_str().unwrap_or("unknown"),
                    pair["writer"].as_str().unwrap_or("unknown")
                );
            }
        }
    }
    let passed = results
        .iter()
        .filter(|row| row["status"] == "passed")
        .count();
    let failed = results
        .iter()
        .filter(|row| row["status"] == "failed")
        .count();
    let conditional = results
        .iter()
        .filter(|row| row["status"] == "conditional_unavailable")
        .count();
    let other_engine = results
        .iter()
        .filter(|row| row["status"] == OTHER_ENGINE_ONLY)
        .collect::<Vec<_>>();
    for row in &other_engine {
        println!(
            "SKIP {}: {}",
            row["case_id"].as_str().unwrap_or("unknown"),
            row["detail"].as_str().unwrap_or_default()
        );
    }
    let mut pair_status_counts = BTreeMap::<String, usize>::new();
    for row in &pair_results {
        *pair_status_counts
            .entry(row["status"].as_str().unwrap_or("unknown").to_owned())
            .or_default() += 1;
    }
    let partial = shard.count > 1
        || filter.is_active()
        || pair_status_counts.get("match").copied().unwrap_or(0) < pair_results.len();
    let reference_version = serde_json::from_str::<Value>(CASES)
        .ok()
        .and_then(|value| value["reference"]["version"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned());
    let candidate_version = Command::new(&config.folioforge)
        .arg("--version")
        .env_clear()
        .envs(candidate_env(&home, &config.execution_paths())?)
        .output()
        .map_err(|error| format!("cannot query Folioforge version: {error}"))?;
    if !candidate_version.status.success() {
        return Err(format!(
            "Folioforge --version failed: {}",
            String::from_utf8_lossy(&candidate_version.stderr)
        ));
    }
    let candidate_version = String::from_utf8_lossy(&candidate_version.stdout)
        .lines()
        .next()
        .unwrap_or("unknown")
        .to_owned();
    let report = serde_json::json!({
        "schema_version": 1,
        "status": if partial { "partial" } else { "complete" },
        "partial_reason": if partial { serde_json::json!("shard is incomplete, a route lacks an adapter or fixture, a comparison differs, or a conditional engine is unavailable") } else { Value::Null },
        "reference_pair_count": pairs.len(), "shard": {"index": shard.index, "count": shard.count, "pair_count": selected_pairs.len()},
        "reference": {"pandoc_version": reference_version, "binary_sha256": sha256(&config.pandoc)?},
        "candidate": {"version": candidate_version, "binary_sha256": sha256(&config.folioforge)?},
        "engine": {
            "pdf_engine": config.pdf_engine.as_ref().map(|path| path.to_string_lossy().into_owned()),
            "pdf_engine_sha256": config.pdf_engine.as_ref().filter(|path| path.is_file()).map(|path| sha256(path)).transpose()?,
            "pdf_tools_dir": config.pdf_tools_dir.as_ref().map(|path| path.to_string_lossy().into_owned()),
        },
        "case_count": results.len(), "represented_pair_count": represented_pairs.len(), "passed": passed, "failed": failed, "conditional_unavailable": conditional, "other_engine_only": other_engine.len(),
        "fixture_diff_case_count": fixture_diffs,
        "pair_status_counts": pair_status_counts,
        "unrepresented_pair_count": unrepresented, "unrepresented_pairs": unrepresented_pairs,
        "pairs": pair_results, "cases": results
    });
    println!(
        "Matrix shard {}/{}: {} reference pairs; {} cases ({} passed, {} failed, {} fixture diffs, {} conditional unavailable); partial status: {}",
        shard.index,
        shard.count,
        selected_pairs.len(),
        results.len(),
        passed,
        failed,
        fixture_diffs,
        conditional,
        report["status"]
    );
    println!(
        "Pair status: {}",
        serde_json::to_string(&report["pair_status_counts"]).map_err(|error| error.to_string())?
    );
    if let Some(path) = report_path {
        write_report(&path, &report)?;
    }
    ensure_matrix_gate(&report)
}

fn run_sbom(args: &[OsString]) -> Result<(), String> {
    let mut output = None;
    let mut target = None;
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        if argument == "--output" {
            let path = args
                .next()
                .ok_or_else(|| "--output requires a path".to_owned())?;
            output = Some(PathBuf::from(path));
        } else if argument == "--target" {
            target = Some(
                args.next()
                    .ok_or_else(|| "--target requires a Rust target triple".to_owned())?
                    .to_string_lossy()
                    .into_owned(),
            );
        } else {
            return Err(format!("unknown sbom argument {argument:?}"));
        }
    }
    let output =
        output.ok_or_else(|| "usage: xtask sbom --output PATH [--target TRIPLE]".to_owned())?;
    sbom::write(&output, target.as_deref())?;
    println!("Wrote CycloneDX SBOM to {}", output.display());
    Ok(())
}

fn run_package_zip(args: &[OsString]) -> Result<(), String> {
    let mut input_dir = None;
    let mut output = None;
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        if argument == "--input-dir" {
            input_dir =
                Some(PathBuf::from(args.next().ok_or_else(|| {
                    "--input-dir requires a directory".to_owned()
                })?));
        } else if argument == "--output" {
            output = Some(PathBuf::from(
                args.next()
                    .ok_or_else(|| "--output requires a path".to_owned())?,
            ));
        } else {
            return Err(format!("unknown package-zip argument {argument:?}"));
        }
    }
    let input_dir = input_dir
        .ok_or_else(|| "usage: xtask package-zip --input-dir DIR --output PATH".to_owned())?;
    let output = output
        .ok_or_else(|| "usage: xtask package-zip --input-dir DIR --output PATH".to_owned())?;
    archive::write_zip(&input_dir, &output)?;
    println!("Wrote deterministic ZIP package to {}", output.display());
    Ok(())
}

fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), String> {
    let mut args = args.into_iter();
    match args
        .next()
        .and_then(|arg| arg.into_string().ok())
        .as_deref()
    {
        Some("compat") => run_compat(&args.collect::<Vec<_>>()),
        Some("next") => next::run(&args.collect::<Vec<_>>()),
        Some("sweep") => sweep::run(&args.collect::<Vec<_>>()),
        Some("variants") => variants::run(&args.collect::<Vec<_>>()),
        Some("gate") => next::gate(&args.collect::<Vec<_>>()),
        Some("benchmark") => benchmark::run(&args.collect::<Vec<_>>()),
        Some("sbom") => run_sbom(&args.collect::<Vec<_>>()),
        Some("package-zip") => run_package_zip(&args.collect::<Vec<_>>()),
        Some("--help" | "-h") | None => {
            println!(
                "Usage: cargo run -p xtask -- next [--task SLUG] [--skip GAP]... [--pdf-engine PATH --pdf-tools-dir DIR]\n       cargo run -p xtask -- gate\n       cargo run -p xtask -- sweep [--writers A,B] [--readers A,B] [--standalone] [--jobs N] [--report PATH]\n       cargo run -p xtask -- sweep --check [--writers A,B] [--readers A,B]\n       cargo run -p xtask -- sweep --pin REPORT\n       cargo run -p xtask -- variants CASE [--writers A,B] [--against FOLIOFORGE]\n       cargo run -p xtask -- compat {{reader NAME|writer NAME|pair FROM TO|matrix|ledger}} --pandoc PATH --archive TAR [--folioforge BIN] [--shard-index N --shard-count M] [--report PATH] [--jobs N] [--readers A,B] [--writers A,B] [--either]\n       cargo run -p xtask -- compat ledger --pandoc PATH --archive TAR [--folioforge BIN] --results REPORT_OR_DIR...\n       cargo run -p xtask -- compat matrix-report --reports-dir DIR --report compat/report.json --markdown compat/report.md\n       cargo run -p xtask -- benchmark --pandoc PATH --archive TAR [--smoke] (see benchmarks/README.md)\n       cargo run -p xtask -- sbom --output PATH [--target TRIPLE]\n       cargo run -p xtask -- package-zip --input-dir DIR --output PATH\n\n`next` prints one open gap for a task, with its reproduction and check. `sweep` compares both programs on every document fixture and writer and every reader input, and shrinks what differs. `gate` runs the format, lint and test checks that a merge needs. --pandoc and --archive default to the cached pinned copies.\n\nThe runner requires the checksum-pinned official Pandoc 3.14 Linux amd64 archive and a built Folioforge CLI. Matrix shards partition the pinned reference inventory, not the candidate registry. Reports remain partial when pairs are uncovered or conditional engines are unavailable."
            );
            Ok(())
        }
        Some(command) => Err(format!("unknown xtask command {command:?}")),
    }
}

fn main() {
    if let Err(error) = run(env::args_os().skip(1)) {
        eprintln!("xtask: {error}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Case, CaseFailure, CaseOutcome, Config, Scratch, Shard, Strict, Value,
        apply_normalization_exceptions, base_format, case_supports_engine,
        check_reference_loss_text, compare, compare_json, compare_text, ensure_conformance_gate,
        ensure_matrix_gate, in_parallel, json_difference, matrix_report, names_loss, parse_cases,
        pdf_engine_ready, reference_pairs, settle, shard_for, spec_matches, verify_reference_loss,
    };
    use std::process::Command;
    use std::{
        ffi::OsString,
        path::{Path, PathBuf},
    };

    #[test]
    fn docx_timestamp_exception_changes_only_created_and_modified_text() {
        let normalized = serde_json::json!({
            "docProps/core.xml": [
                ["start", "dc:title", []], ["text", "retained"], ["end", "dc:title"],
                ["start", "dcterms:created", []], ["text", "created-value"], ["end", "dcterms:created"],
                ["start", "dcterms:modified", []], ["text", "modified-value"], ["end", "dcterms:modified"]
            ]
        });
        let result = apply_normalization_exceptions(
            "zip",
            &["docx-core-created-modified-timestamps".to_owned()],
            normalized,
        )
        .unwrap();
        assert_eq!(result["docProps/core.xml"][1][1], "retained");
        assert_eq!(result["docProps/core.xml"][4][1], "<generated timestamp>");
        assert_eq!(result["docProps/core.xml"][7][1], "<generated timestamp>");
    }

    #[test]
    fn temporary_source_exception_keeps_every_other_part_of_a_link() {
        let links = serde_json::json!({"text": "kept", "links": [
            "file:///work/options/toPdfViaTempFile171682-0.html#tides",
            "file:///tmp/folioforge-pdf-171729-0/document.html#tides",
            "file:///tmp/folioforge-pdf-171729-0/document.html#other",
            "file:///tmp/notes/document.html#tides",
            "file:///tmp/folioforge-pdf-171729-0/other.html#tides",
            "file:///tmp/toPdfViaTempFile.html#tides",
            "https://example.org/toPdfViaTempFile1-0.html#tides"
        ]});
        let exceptions = ["pdf-temporary-source-links".to_owned()];
        let result = apply_normalization_exceptions("pdf", &exceptions, links.clone()).unwrap();
        assert_eq!(result["text"], "kept");
        assert_eq!(result["links"][0], "<temporary source>#tides");
        assert_eq!(result["links"][1], "<temporary source>#tides");
        assert_eq!(result["links"][2], "<temporary source>#other");
        for index in 3..7 {
            assert_eq!(result["links"][index], links["links"][index]);
        }
        assert!(apply_normalization_exceptions("zip", &exceptions, links).is_err());
    }

    #[test]
    fn fodt_timestamp_exception_changes_only_the_two_generated_dates() {
        let normalized = serde_json::json!([
            ["start", "meta:creation-date", []],
            ["text", "10:00:01"],
            ["end", "meta:creation-date"],
            ["start", "dc:date", []],
            ["text", "10:00:02"],
            ["end", "dc:date"],
            ["start", "text:date", []],
            ["text", "kept"],
            ["end", "text:date"]
        ]);
        let result =
            apply_normalization_exceptions("xml", &["fodt-meta-timestamps".to_owned()], normalized)
                .unwrap();
        assert_eq!(result[1][1], "<generated timestamp>");
        assert_eq!(result[4][1], "<generated timestamp>");
        assert_eq!(result[7][1], "kept");
    }

    #[test]
    fn missing_conditional_pdf_engine_or_tools_are_not_ready() {
        let scratch = Scratch::new().unwrap();
        let mut config = config();
        assert!(!pdf_engine_ready(&config, false));
        let engine = scratch.0.join("engine");
        std::fs::write(&engine, b"engine").unwrap();
        let tools = scratch.0.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        config.pdf_engine = Some(engine);
        config.pdf_tools_dir = Some(tools.clone());
        assert!(!pdf_engine_ready(&config, false));
        std::fs::write(tools.join("pdftotext"), b"tool").unwrap();
        std::fs::write(tools.join("pdfinfo"), b"tool").unwrap();
        assert!(pdf_engine_ready(&config, false));
        assert!(!pdf_engine_ready(&config, true));
        std::fs::write(tools.join("pdfimages"), b"tool").unwrap();
        assert!(pdf_engine_ready(&config, true));
    }

    #[test]
    fn pdf_raster_facts_distinguish_repeated_draws_from_an_empty_page() {
        let listing = "page num type width height color comp bpc enc interp object ID x-ppi y-ppi size ratio\n\
            ---------------------------------------------------------------------------------\n";
        assert!(super::pdf_raster_facts(listing).is_err());
        let draws = format!(
            "{listing}\
            1 0 image 7 5 rgb 3 8 image no 4 0 14 14 31B 30%\n\
            1 1 image 9 6 rgb 3 8 jpeg no 5 0 18 18 336B 207%\n\
            1 2 image 7 5 rgb 3 8 image no 4 0 14 14 31B 30%\n"
        );
        assert_eq!(
            super::pdf_raster_facts(&draws).unwrap(),
            [
                serde_json::json!({"page": 1, "kind": "image", "width": 7, "height": 5}),
                serde_json::json!({"page": 1, "kind": "image", "width": 9, "height": 6}),
                serde_json::json!({"page": 1, "kind": "image", "width": 7, "height": 5}),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_process_past_its_timeout_is_killed() {
        use super::output_within;
        let started = std::time::Instant::now();
        let error = output_within(
            Command::new("sleep").arg("30"),
            std::time::Duration::from_millis(50),
        )
        .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        let output = output_within(
            Command::new("sh").args(["-c", "head -c 300000 /dev/zero; exit 3"]),
            std::time::Duration::from_secs(30),
        )
        .unwrap();
        assert_eq!(
            (output.stdout.len(), output.status.code()),
            (300_000, Some(3))
        );
    }

    #[test]
    fn engine_specific_cases_run_only_on_named_engines() {
        let engines = ["pdflatex".to_owned(), "xelatex".to_owned()];
        assert!(case_supports_engine(
            &engines,
            Some(Path::new("/usr/bin/pdflatex"))
        ));
        assert!(!case_supports_engine(
            &engines,
            Some(Path::new("/usr/bin/context"))
        ));
        assert!(!case_supports_engine(&engines, None));
        assert!(case_supports_engine(
            &[],
            Some(Path::new("/usr/bin/context"))
        ));
    }

    #[test]
    fn conformance_gate_fails_on_a_mismatch_or_a_missing_engine() {
        let report = |status: &str| serde_json::json!({"cases": [{"status": status}]});
        assert!(ensure_conformance_gate(&report("passed")).is_ok());
        assert!(ensure_conformance_gate(&report("observed_empty")).is_ok());
        assert!(ensure_conformance_gate(&report("other_engine_only")).is_ok());
        assert!(ensure_conformance_gate(&report("failed")).is_err());
        assert!(ensure_conformance_gate(&report("conditional_unavailable")).is_err());
    }

    /// A case for another PDF engine says nothing of the pair, unless the pair
    /// has no other case.
    #[test]
    fn cases_for_other_engines_leave_a_pair_comparable() {
        let row = |status: &str| serde_json::json!({ "status": status });
        let [passed, other, unavailable] = [
            "passed",
            super::OTHER_ENGINE_ONLY,
            "conditional_unavailable",
        ]
        .map(row);
        assert!(!super::lacks_engine(&[&passed, &other]));
        assert!(super::lacks_engine(&[&other, &other]));
        assert!(super::lacks_engine(&[&passed, &unavailable]));
    }

    #[test]
    fn a_known_gap_must_differ_and_cannot_hide_a_broken_reference() {
        let mut case = parse_cases().unwrap().swap_remove(0);
        case.known_gap = None;
        let outcome = CaseOutcome {
            reference_empty: false,
            candidate_empty: false,
            reference_loss_verified: false,
            extension_evidence: None,
        };
        let differs = || Err(CaseFailure::Candidate("/a differs".to_owned()));
        let settled = |case: &Case, result| settle(case, "pair", result).err().unwrap();
        assert_eq!(settled(&case, differs()).0, "failed");
        case.known_gap = Some("not implemented".to_owned());
        let (status, detail) = settled(&case, differs());
        assert_eq!(status, "diff");
        assert!(detail.contains("not implemented") && detail.contains("/a differs"));
        let (status, detail) = settled(&case, Ok(outcome));
        assert_eq!(status, "failed");
        assert!(detail.contains("remove known_gap"));
        let broken = Err(CaseFailure::Reference("no answer".to_owned()));
        assert_eq!(settled(&case, broken).0, "failed");
    }

    #[test]
    fn parallel_work_keeps_its_order() {
        let items = (0..50).collect::<Vec<_>>();
        assert_eq!(in_parallel(&items, 8, |item| *item), items);
        assert!(in_parallel(&[] as &[u8], 8, |item| *item).is_empty());
    }

    #[test]
    fn reference_loss_text_must_be_in_the_source_and_not_in_the_output() {
        let lost = ["gone word".to_owned()];
        assert!(verify_reference_loss(&lost, b"a gone word b", b"a b").is_ok());
        assert!(verify_reference_loss(&lost, b"a b", b"a b").is_err());
        assert!(verify_reference_loss(&lost, b"gone word", b"<p>Gone\nword</p>").is_err());
        assert!(check_reference_loss_text("text", &lost).is_ok());
        assert!(check_reference_loss_text("zip", &lost).is_err());
        // Its absence could mean only that the writer escaped it.
        assert!(check_reference_loss_text("html", &["<b>".to_owned()]).is_err());
    }

    #[test]
    fn every_case_named_for_a_loss_pins_its_evidence() {
        assert!(names_loss("profile-loss") && names_loss("lossy-raw-html"));
        assert!(!names_loss("latex-reader-glossary"));
        let unproven = parse_cases()
            .unwrap()
            .into_iter()
            .filter(|case| case.features.iter().any(|feature| names_loss(feature)))
            .filter(|case| !matches!(case.compare_as.as_str(), "zip" | "pdf"))
            .filter(|case| case.reference_loss_text.is_empty())
            .map(|case| case.id)
            .collect::<Vec<_>>();
        assert_eq!(unproven, Vec::<String>::new());
    }

    #[test]
    fn matrix_gate_fails_on_any_conformance_mismatch() {
        let report = |case: Value, pair: &str| {
            serde_json::json!({
                "cases": [case],
                "pairs": [{"reader": "rst", "writer": "chunkedhtml", "status": pair, "detail": "d"}],
            })
        };
        let case = |id: &str, reader: &str, writer: &str, status: &str, detail: &str| {
            serde_json::json!({"case_id": id, "reader": reader, "writer": writer,
                "status": status, "detail": detail})
        };
        let passed = case("a", "rst", "html", "passed", "");
        assert!(ensure_matrix_gate(&report(passed.clone(), "match")).is_ok());
        // A recorded gap is a difference too, but not one of a fixture.
        let known = case("html-writer-x", "json", "html", "diff", "line 1");
        assert!(ensure_matrix_gate(&report(known, "diff")).is_ok());
        let refused = "exit status: reference 0, Folioforge 1: folioforge: failed writing stdout: pdf: raw markup is unsupported because PDF engines execute intermediate source";
        let raw = |reader: &str, detail: &str| {
            let id = format!("matrix-fixture-{reader}-pdf");
            report(case(&id, reader, "pdf", "diff", detail), "diff")
        };
        assert!(ensure_matrix_gate(&raw("json", refused)).is_ok());
        assert!(ensure_matrix_gate(&raw("json", "page 1 differs")).is_err());
        assert!(ensure_matrix_gate(&raw("rst", refused)).is_err());
        let failed = case("a", "rst", "html", "failed", "line 1");
        assert!(ensure_matrix_gate(&report(failed, "diff")).is_err());
        let image = case(
            "matrix-fixture-rst-chunkedhtml",
            "rst",
            "chunkedhtml",
            "diff",
            "/a.png: missing from Folioforge output",
        );
        let error = ensure_matrix_gate(&report(image, "diff")).unwrap_err();
        assert!(error.contains("/a.png"), "{error}");
        for status in ["missing_adapter", "missing_fixture"] {
            let error = ensure_matrix_gate(&report(passed.clone(), status)).unwrap_err();
            assert!(error.contains("rst→chunkedhtml"), "{error}");
        }
    }

    #[test]
    fn matrix_report_aggregates_pinned_pairs_and_writes_human_table() {
        let scratch = Scratch::new().unwrap();
        let shards = scratch.0.join("shards");
        std::fs::create_dir_all(&shards).unwrap();
        let pairs = reference_pairs()
            .unwrap()
            .into_iter()
            .map(|(reader, writer)| {
                serde_json::json!({
                    "reader": reader,
                    "writer": writer,
                    "status": "missing_adapter",
                    "detail": "adapter not registered",
                    "case_ids": [],
                })
            })
            .collect::<Vec<_>>();
        let shard = serde_json::json!({
            "schema_version": 1,
            "status": "partial",
            "shard": {"index": 0, "count": 1, "pair_count": 4004},
            "reference": {"pandoc_version": "3.14"},
            "candidate": {"version": "folioforge 0.1.0", "binary_sha256": "a".repeat(64)},
            "engine": {"pdf_engine": null, "pdf_engine_sha256": null, "pdf_tools_dir": null},
            "pairs": pairs,
            "cases": [],
        });
        std::fs::write(
            shards.join("shard-0.json"),
            serde_json::to_vec(&shard).unwrap(),
        )
        .unwrap();
        let report_path = scratch.0.join("compat/report.json");
        let markdown_path = scratch.0.join("compat/report.md");
        let args = [
            OsString::from("--reports-dir"),
            shards.into_os_string(),
            OsString::from("--report"),
            report_path.clone().into_os_string(),
            OsString::from("--markdown"),
            markdown_path.clone().into_os_string(),
        ];
        matrix_report(&args).unwrap();
        let report: Value = serde_json::from_slice(&std::fs::read(report_path).unwrap()).unwrap();
        assert_eq!(report["status"], "partial");
        assert_eq!(report["reference"]["pair_count"], 4004);
        assert_eq!(report["counts"]["missing_adapter"], 4004);
        assert!(
            std::fs::read_to_string(markdown_path)
                .unwrap()
                .contains("| Reader | Writer | Status | Fixtures | Detail |")
        );
    }

    #[test]
    fn reference_inventory_is_4004_pairs_and_shards_partition_it_exactly() {
        let pairs = reference_pairs().unwrap();
        assert_eq!(pairs.len(), 4004);
        for count in [1, 2, 7, 64, 4004, 4005] {
            let shard = |index| Shard { index, count };
            let all = (0..count)
                .flat_map(|index| {
                    (0..pairs.len()).filter(move |pair_index| shard_for(*pair_index, shard(index)))
                })
                .collect::<Vec<_>>();
            let mut all = all;
            all.sort_unstable();
            assert_eq!(all, (0..pairs.len()).collect::<Vec<_>>());
        }
        assert!(!shard_for(0, Shard { index: 1, count: 2 }));
        assert!(shard_for(1, Shard { index: 1, count: 2 }));
    }

    #[test]
    fn a_case_object_with_a_repeated_key_is_rejected() {
        let spliced =
            r#"[{"id": "pdf-writer", "writer": "pdf", "id": "djot-reader", "writer": "json"}]"#;
        let error = serde_json::from_str::<Strict>(spliced)
            .err()
            .expect("a repeated key must not parse");
        assert!(error.to_string().contains(r#"key "id" appears twice"#));
        assert!(serde_json::from_str::<Strict>(r#"[{"id": "one"}, {"id": "two"}]"#).is_ok());
    }

    #[test]
    fn extension_override_cases_are_selected_with_their_format() {
        assert_eq!(base_format("rst+ascii_identifiers"), "rst");
        assert_eq!(base_format("dokuwiki-smart"), "dokuwiki");
        assert_eq!(base_format("commonmark_x"), "commonmark_x");
        assert!(spec_matches("rst+ascii_identifiers", "rst"));
        assert!(spec_matches("rst", "rst"));
        assert!(!spec_matches("rst", "rtf"));
        // An explicit spec selects only itself.
        assert!(spec_matches(
            "rst+ascii_identifiers",
            "rst+ascii_identifiers"
        ));
        assert!(!spec_matches("rst", "rst+ascii_identifiers"));
        assert!(!spec_matches(
            "rst-auto_identifiers",
            "rst+ascii_identifiers"
        ));
    }

    #[test]
    fn signed_json_writer_selectors_use_the_effective_writer_spec() {
        let cases = super::parse_cases().unwrap();
        let signed = "json+east_asian_line_breaks".to_owned();
        for (route, names) in [
            ("writer", vec![signed.clone()]),
            ("pair", vec!["json".into(), signed]),
        ] {
            let selected = super::select_cases(&cases, route, &names);
            assert_eq!(selected.len(), 1);
            assert_eq!(
                selected[0].id,
                "ext-writer-json-east_asian_line_breaks-override"
            );
            assert!(super::declared_route(selected[0], route));
            assert!(!super::declared_route(selected[0], "reader"));
        }
        assert!(
            super::select_cases(&cases, "writer", &["json".into()])
                .iter()
                .any(|case| case.writer_spec() == "json+east_asian_line_breaks")
        );
    }

    fn config() -> Config {
        Config {
            pandoc: PathBuf::new(),
            archive: PathBuf::new(),
            folioforge: PathBuf::new(),
            pdf_engine: None,
            pdf_tools_dir: None,
        }
    }

    fn has_python3() -> bool {
        Command::new("python3").arg("--version").output().is_ok()
    }

    #[test]
    fn identical_json_outputs_pass() {
        assert!(
            compare_json(
                br#"{"blocks":[{"t":"Para","c":[{"t":"Str","c":"kept"}]}]}"#,
                br#"{"blocks":[{"t":"Para","c":[{"t":"Str","c":"kept"}]}]}"#
            )
            .unwrap()
            .is_none()
        );
    }

    #[test]
    fn deleted_text_fails_with_a_pointer_diff() {
        let expected: Value =
            serde_json::from_str(r#"{"blocks":[{"t":"Str","c":"sentinel"}]}"#).unwrap();
        let actual: Value = serde_json::from_str(r#"{"blocks":[{"t":"Str","c":""}]}"#).unwrap();
        assert!(
            json_difference(&expected, &actual, "")
                .unwrap()
                .contains("/blocks/0/c")
        );
    }

    #[test]
    fn reordered_table_cells_fail_because_array_order_is_semantic() {
        let left = br#"{"blocks":[{"t":"Table","c":[["left","right"]]}]}"#;
        let right = br#"{"blocks":[{"t":"Table","c":[["right","left"]]}]}"#;
        assert!(
            compare_json(left, right)
                .unwrap()
                .unwrap()
                .contains("/blocks/0/c/0/0")
        );
    }

    #[test]
    fn wrong_target_dialect_fails_exact_text_comparison() {
        assert!(compare_text(b"<p>x</p>\n", b"\\text{x}\n").is_some());
    }

    #[test]
    fn html_xml_trees_ignore_attribute_order_but_keep_content_and_child_order() {
        if !has_python3() {
            eprintln!("skipping structural normalizer test: python3 unavailable");
            return;
        }
        let scratch = Scratch::new().unwrap();
        let config = config();
        assert!(
            compare(
                "html",
                b"<img id='a' alt='x'>",
                b"<img alt='x' id='a'/>",
                &scratch,
                "html-attrs",
                &config
            )
            .is_ok()
        );
        assert!(
            compare(
                "html",
                b"<p>kept</p>",
                b"<p>deleted</p>",
                &scratch,
                "html-text",
                &config
            )
            .is_err()
        );
        assert!(
            compare(
                "html",
                b"<p>one</p>\n<p>two</p>",
                b"<p>one</p><p>two</p>",
                &scratch,
                "html-flow-whitespace",
                &config
            )
            .is_ok()
        );
        assert!(
            compare(
                "html",
                b"<body><p>one </p><p>two</p></body>",
                b"<body><p>one</p><p>two</p></body>",
                &scratch,
                "html-phrasing-whitespace",
                &config
            )
            .is_err()
        );
        assert!(
            compare(
                "html",
                b"<pre><code>a  b</code></pre>",
                b"<pre><code>a b</code></pre>",
                &scratch,
                "html-preformatted-whitespace",
                &config
            )
            .is_err()
        );
        assert!(
            compare(
                "xml",
                b"<t a='1' b='2'><x>one</x><y>two</y></t>",
                b"<t b='2' a='1'><x>one</x><y>two</y></t>",
                &scratch,
                "xml-attrs",
                &config
            )
            .is_ok()
        );
        assert!(
            compare(
                "xml",
                b"<t><x>one</x><y>two</y></t>",
                b"<t><y>two</y><x>one</x></t>",
                &scratch,
                "xml-order",
                &config
            )
            .is_err()
        );
    }

    #[test]
    fn zip_comparison_detects_missing_media_member() {
        if !has_python3() {
            eprintln!("skipping ZIP structural test: python3 unavailable");
            return;
        }
        let scratch = Scratch::new().unwrap();
        let reference = scratch.0.join("reference.zip");
        let candidate = scratch.0.join("candidate.zip");
        let create = |path: &std::path::Path, include_image: bool| {
            let script = "import sys,zipfile; z=zipfile.ZipFile(sys.argv[1],'w'); z.writestr('EPUB/text/ch.xhtml','<p>sentinel</p>'); z.writestr('EPUB/media/image.png','fixture') if sys.argv[2]=='yes' else None; z.close()";
            let result = Command::new("python3")
                .arg("-c")
                .arg(script)
                .arg(path)
                .arg(if include_image { "yes" } else { "no" })
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        create(&reference, true);
        create(&candidate, false);
        let reference = std::fs::read(reference).unwrap();
        let candidate = std::fs::read(candidate).unwrap();
        let error = compare(
            "zip",
            &reference,
            &candidate,
            &scratch,
            "zip-media",
            &config(),
        )
        .unwrap_err();
        assert!(error.contains("EPUB~1media~1image.png"), "{error}");
    }

    #[test]
    fn zip_comparison_requires_a_stored_mimetype_at_the_start() {
        if !has_python3() {
            eprintln!("skipping ZIP structural test: python3 unavailable");
            return;
        }
        let scratch = Scratch::new().unwrap();
        let create = |name: &str, order: &[&str], compression: &str| {
            let path = scratch.0.join(name);
            let script = "import sys,zipfile\nwith zipfile.ZipFile(sys.argv[1],'w') as z:\n for name in sys.argv[3:]: z.writestr(name,'application/epub+zip',compress_type=int(sys.argv[2]))";
            let result = Command::new("python3")
                .args(["-c", script])
                .arg(&path)
                .arg(compression)
                .args(order)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            std::fs::read(path).unwrap()
        };
        let check = |reference: &[u8], candidate: &[u8]| {
            compare("zip", reference, candidate, &scratch, "mimetype", &config())
        };
        let correct = create("correct.epub", &["mimetype", "a.txt"], "0");
        let late = create("late.epub", &["a.txt", "mimetype"], "0");
        let compressed = create("compressed.epub", &["mimetype", "a.txt"], "8");
        assert!(check(&correct, &correct).is_ok());
        let error = check(&correct, &late).unwrap_err();
        assert!(error.contains("not the first ZIP member"), "{error}");
        let error = check(&correct, &compressed).unwrap_err();
        assert!(error.contains("mimetype is compressed"), "{error}");
    }

    #[test]
    fn removed_media_fails_with_named_asset_diff() {
        let expected = serde_json::json!({"images/a.png":{"bytes_hex":"89504e47"},"text":"same"});
        let actual = serde_json::json!({"text":"same"});
        assert!(
            json_difference(&expected, &actual, "")
                .unwrap()
                .contains("images~1a.png")
        );
    }
}
