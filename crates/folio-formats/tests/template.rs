use folio_core::model::{Document, MetaValue};
use folio_core::resource::{ConversionContext, ResourceOptions};
use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::template::{Template, TemplateContext, TemplateOptions};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let id = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "folioforge-template-test-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str, content: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(format: &str, document: &Document, template: TemplateOptions) -> Result<String, String> {
    let options = FormatOptions {
        standalone: true,
        template,
        ..FormatOptions::default()
    };
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: ".".into(),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer(format)
        .unwrap()
        .write(document, &options, &mut context, &mut output)
        .map_err(|error| error.to_string())?;
    Ok(String::from_utf8(output.main).unwrap())
}

fn metadata_document() -> Document {
    folio_formats::json::decode(include_bytes!("compat/templates/metadata.json")).unwrap()
}

fn render(source: &str) -> Result<String, String> {
    Template::parse(source, &|_| Ok("a${ loop() }".to_owned()))
        .and_then(|template| template.render(TemplateContext::new()))
        .map(|doc| doc.render(None))
        .map_err(|error| error.to_string())
}

/// Every construct of the language, checked against the output of Pandoc 3.14.
#[test]
fn language_probes_match_the_reference() {
    let probes: serde_json::Value =
        serde_json::from_str(include_str!("compat/templates/language/probes.json")).unwrap();
    let directory = TempDir::new();
    for (name, source) in probes["partials"].as_object().unwrap() {
        directory.file(name, source.as_str().unwrap());
    }
    for (index, probe) in probes["probes"].as_array().unwrap().iter().enumerate() {
        let document = &probes["documents"][probe["document"].as_str().unwrap()];
        let document = folio_formats::json::decode(document.to_string().as_bytes()).unwrap();
        let source = probe["template"].as_str().unwrap();
        let options = TemplateOptions {
            template: Some(directory.file(&format!("probe-{index}.t"), source)),
            ..TemplateOptions::default()
        };
        let result = write("plain", &document, options);
        match probe["expected"].as_str() {
            Some(expected) => assert_eq!(result.unwrap(), expected, "template:\n{source}"),
            None => assert!(result.is_err(), "template:\n{source}"),
        }
    }
}

#[test]
fn metadata_and_variables_reach_custom_templates() {
    let directory = TempDir::new();
    let mut variables = TemplateContext::new();
    variables.append("title", "Variable");
    let options = TemplateOptions {
        template: Some(directory.file(
            "variables.plain.template",
            include_str!("compat/templates/templates/variables.plain.template"),
        )),
        before_body: vec![directory.file("before.txt", "PRE")],
        after_body: vec![directory.file("after.txt", "POST")],
        metadata: vec![
            ("title".into(), MetaValue::String("Metadata".into())),
            ("lang".into(), MetaValue::String("fr".into())),
        ],
        variables,
        ..TemplateOptions::default()
    };
    let output = write("plain", &metadata_document(), options).unwrap();
    assert_eq!(output, include_str!("compat/templates/variables.plain.out"));
}

#[test]
fn metadata_is_written_in_the_markup_of_the_format() {
    let directory = TempDir::new();
    let mut document = metadata_document();
    document
        .metadata
        .insert("title".into(), MetaValue::String("50% & more".into()));
    let mut variables = TemplateContext::new();
    variables.append("raw", "a & b");
    let options = TemplateOptions {
        template: Some(directory.file("t.latex", "$title$|$raw$")),
        variables,
        ..TemplateOptions::default()
    };
    let output = write("latex", &document, options).unwrap();
    assert_eq!(output, "50\\% \\& more|a & b");
}

#[test]
fn repeated_variables_and_includes_form_lists() {
    let directory = TempDir::new();
    let mut variables = TemplateContext::new();
    variables.append("w", "1");
    variables.append("w", "2");
    variables.append("header-includes", "first");
    let options = TemplateOptions {
        template: Some(directory.file("t", "$w[,]$ $header-includes[;]$")),
        in_header: vec![directory.file("h.txt", "second\n")],
        variables,
        ..TemplateOptions::default()
    };
    let output = write("plain", &Document::empty(), options);
    assert_eq!(output.unwrap(), "1,2 first;second");
}

#[test]
fn templates_come_from_their_path_then_data_directories_then_the_defaults() {
    let directory = TempDir::new();
    let data = TempDir::new();
    data.file("templates/default.plain", "data $body$");
    data.file("templates/named.plain", "named ${ part() }");
    data.file("templates/part.plain", "part\n");
    let local = directory.file("named.plain", "local ${ part() }");
    let options = |template: Option<&Path>, data: Option<&TempDir>| TemplateOptions {
        template: template.map(Path::to_owned),
        data_dir: data.map(|data| data.0.clone()),
        ..TemplateOptions::default()
    };
    let write = |options| write("plain", &Document::empty(), options);
    assert_eq!(write(options(None, Some(&data))).unwrap(), "data ");
    assert_eq!(write(options(None, None)).unwrap(), "");
    let named = Path::new("named");
    assert_eq!(
        write(options(Some(named), Some(&data))).unwrap(),
        "named part"
    );
    assert_eq!(
        write(options(Some(&local), Some(&data))).unwrap(),
        "local part"
    );
    assert!(write(options(Some(&local), None)).is_err());
    assert!(write(options(Some(named), None)).is_err());
}

#[test]
fn malformed_templates_are_rejected_with_a_position() {
    for (source, message) in [
        (
            "$if(title)$missing",
            "unexpected end of input (line 1, column 19)",
        ),
        ("a\n$5$", "unexpected '5' (line 2, column 2)"),
        ("$endif$", "unexpected '$' (line 1, column 1)"),
        ("$a/unknown$", "unknown pipe unknown"),
        (
            "$for(a)$x$sep$",
            "unexpected end of input (line 1, column 15)",
        ),
    ] {
        assert_eq!(render(source), Err(message.to_owned()), "{source}");
    }
}

#[test]
fn hostile_templates_are_bounded() {
    let nested = "$if(a)$".repeat(10_000);
    assert!(render(&nested).is_err());
    let nested = format!("$if(a)$x{}$endif$", "$elseif(a)$y".repeat(10_000));
    assert!(render(&nested).is_err());
    assert_eq!(
        render("${ loop() }").unwrap(),
        format!("{}(loop)", "a".repeat(50))
    );
    let doubling = Template::parse("${ x() }", &|_| Ok("${ x() }${ x() }".to_owned()));
    assert!(doubling.is_err());
}

#[test]
fn metadata_in_roff_templates_cannot_start_a_request() {
    use folio_core::model::Inline;
    let padding = "aaaa ".repeat(14);
    for lead in ["", " ", "\n", padding.as_str()] {
        let mut inlines = vec![Inline::Str(String::new())];
        inlines.extend(folio_formats::template::words(&format!("{lead}.so secret")));
        let mut document = Document::empty();
        for name in ["include-before", "title", "date", "abstract"] {
            document
                .metadata
                .insert(name.into(), MetaValue::Inlines(inlines.clone()));
        }
        document.metadata.insert(
            "author".into(),
            MetaValue::List(vec![MetaValue::Inlines(inlines.clone()); 2]),
        );
        for format in ["man", "ms"] {
            let output = write(format, &document, TemplateOptions::default()).unwrap();
            assert!(output.contains(".so secret"), "{format} {lead:?}");
            assert!(
                !output.lines().any(|line| line.starts_with(".so")),
                "{format} {lead:?}:\n{output}"
            );
        }
    }
}

#[test]
fn a_variable_keeps_its_value_wherever_a_template_reads_it() {
    let mut context = TemplateContext::new();
    context.insert("x", "X");
    context.insert("list", vec!["1", "2"]);
    for (source, expected) in [
        ("$x$", "X"),
        ("$x$$x$", "XX"),
        ("$if(x)$$x$$endif$", "X"),
        ("$x$$if(x)$!$endif$", "X!"),
        ("$for(list)$$x$$list$$endfor$", "X1X2"),
        ("$for(list)$$list$$sep$$x$$endfor$", "1X2"),
        ("$x/uppercase$$x$", "XX"),
        ("$list$$for(list)$$it$$endfor$", "1212"),
    ] {
        let output = Template::parse(source, &|_| Ok(String::new()))
            .and_then(|template| template.render(context.clone()))
            .unwrap()
            .render(None);
        assert_eq!(output, expected, "{source}");
    }
}
