use folio_core::model::{Document, Inline, MetaValue};
use folio_formats::template::{
    TemplateContext, TemplateEngine, TemplateOptions, TemplateResolver, TemplateValue,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> PathBuf {
    let id = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "folioforge-template-test-{}-{id}",
        std::process::id()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn missing_variables_literal_dollars_and_metadata_escaping_are_distinct() {
    let mut context = TemplateContext::new();
    context.insert_variable("plain", "<value>");
    context.insert_metadata("escaped", TemplateValue::String("<value>".into()));
    let output = TemplateEngine::new()
        .render("$$ $plain$ $missing$ $escaped$", &context, |value| {
            value.replace('<', "&lt;").replace('>', "&gt;")
        })
        .unwrap();
    assert_eq!(output, "$ <value>  &lt;value&gt;");
}

#[test]
fn nested_conditionals_loops_separators_and_parent_scope_render() {
    let mut context = TemplateContext::new();
    context.insert_variable("title", "Document");
    context.insert(
        "authors",
        TemplateValue::List(vec![
            TemplateValue::Map(BTreeMap::from([(
                "name".into(),
                TemplateValue::String("Ada".into()),
            )])),
            TemplateValue::Map(BTreeMap::from([(
                "name".into(),
                TemplateValue::String("Lin".into()),
            )])),
        ]),
    );
    let output = TemplateEngine::new()
        .render(
            "$if(absent)$bad$elseif(authors)$\n$for(authors)$$if(it.name)$$title$:$it.name$$else$unknown$endif$$sep$, $endfor$\n$else$empty$endif$",
            &context,
            str::to_owned,
        )
        .unwrap();
    assert_eq!(output, "\nDocument:Ada, Document:Lin\n");
}

#[test]
fn indentation_directive_indents_multiline_variable_expansion() {
    let mut context = TemplateContext::new();
    context.insert_variable("paragraph", "first line\nsecond line\n");
    let output = TemplateEngine::new()
        .render("  $^$$paragraph$", &context, str::to_owned)
        .unwrap();
    assert_eq!(output, "  first line\n  second line\n");
}

#[test]
fn partials_support_nested_includes_and_list_application() {
    let mut context = TemplateContext::new();
    context.insert(
        "items",
        TemplateValue::List(vec![
            TemplateValue::String("first".into()),
            TemplateValue::String("second".into()),
        ]),
    );
    context.insert_variable("it", "nested");
    let mut engine = TemplateEngine::new();
    engine.add_partial("entry", "[$it$]");
    engine.add_partial("wrapper", "<${entry()}>");
    let output = engine
        .render("${items:entry()}:${wrapper()}", &context, str::to_owned)
        .unwrap();
    assert_eq!(output, "[first][second]:<[nested]>");
}

#[test]
fn partial_recursion_is_bounded() {
    let mut engine = TemplateEngine::new().with_max_render_depth(3);
    engine.add_partial("loop", "${loop()}");
    let error = engine
        .render("${loop()}", &TemplateContext::new(), str::to_owned)
        .unwrap_err();
    assert!(error.message.contains("recursion limit"));
}

#[test]
fn context_precedence_and_document_metadata_conversion_are_explicit() {
    let mut document = Document::empty();
    document
        .metadata
        .insert("title".into(), MetaValue::String("document title".into()));
    document.metadata.insert(
        "author".into(),
        MetaValue::Inlines(vec![
            Inline::Str("Ada".into()),
            Inline::Space,
            Inline::Str("Lovelace".into()),
        ]),
    );
    document
        .metadata
        .insert("lang".into(), MetaValue::String("fr".into()));

    let context = TemplateContext::from_document(
        &document,
        "<p>generated</p>",
        "before",
        "after",
        &[(
            "title".into(),
            MetaValue::String("metadata override".into()),
        )],
        &[("title".into(), "variable override".into())],
        None,
    );
    assert_eq!(
        context.value("title"),
        Some(&TemplateValue::String("variable override".into()))
    );
    assert_eq!(
        context.value("author"),
        Some(&TemplateValue::String("Ada Lovelace".into()))
    );
    assert_eq!(
        context.value("body"),
        Some(&TemplateValue::String("<p>generated</p>".into()))
    );
    assert_eq!(
        context.value("before-body"),
        Some(&TemplateValue::String("before".into()))
    );
    assert_eq!(
        context.value("include-before"),
        Some(&TemplateValue::String("before".into()))
    );
    assert_eq!(
        context.value("after-body"),
        Some(&TemplateValue::String("after".into()))
    );
    assert_eq!(
        context.value("include-after"),
        Some(&TemplateValue::String("after".into()))
    );
    assert_eq!(
        context.value("lang"),
        Some(&TemplateValue::String("fr".into()))
    );

    let escaped = TemplateEngine::new()
        .render("$title$", &context, str::to_owned)
        .unwrap();
    assert_eq!(escaped, "variable override");
    let metadata_only = TemplateContext::from_document(
        &document,
        "body",
        "",
        "",
        &[("title".into(), MetaValue::String("<metadata>".into()))],
        &[],
        Some("en-GB"),
    );
    assert_eq!(
        metadata_only.value("lang"),
        Some(&TemplateValue::String("en-GB".into()))
    );
    let escaped = TemplateEngine::new()
        .render("$title$", &metadata_only, |value| {
            value.replace('<', "&lt;").replace('>', "&gt;")
        })
        .unwrap();
    assert_eq!(escaped, "&lt;metadata&gt;");
}

#[test]
fn plain_template_context_precedence_and_list_interpolation_match_pandoc_314() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/templates/metadata.json")).unwrap();
    let directory = temp_dir();
    let template_path = directory.join("variables.plain.template");
    fs::write(
        &template_path,
        include_str!("compat/templates/templates/variables.plain.template"),
    )
    .unwrap();
    let before_path = directory.join("before.txt");
    let after_path = directory.join("after.txt");
    fs::write(&before_path, "PRE").unwrap();
    fs::write(&after_path, "POST").unwrap();
    let options = TemplateOptions {
        template: Some(template_path),
        before_body: vec![before_path],
        after_body: vec![after_path],
        metadata: vec![
            ("title".into(), MetaValue::String("Metadata".into())),
            ("lang".into(), MetaValue::String("fr".into())),
        ],
        variables: vec![("title".into(), "Variable".into())],
        ..Default::default()
    };
    let output = options
        .render(&document, "body\n", "plain", false, str::to_owned)
        .unwrap();
    assert_eq!(output, include_str!("compat/templates/variables.plain.out"));
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn html_and_latex_template_expansions_match_pandoc_314_probes() {
    let fixture = include_bytes!("compat/templates/metadata.json");
    let document = folio_formats::json::decode(fixture).unwrap();
    let context = TemplateContext::from_document(&document, "<p>body</p>", "", "", &[], &[], None);
    let engine = TemplateEngine::new();
    let html = engine
        .render(
            include_str!("compat/templates/metadata.html"),
            &context,
            str::to_owned,
        )
        .unwrap();
    let latex = engine
        .render(
            include_str!("compat/templates/metadata.tex"),
            &TemplateContext::from_document(&document, "body", "", "", &[], &[], None),
            str::to_owned,
        )
        .unwrap();
    assert_eq!(html, include_str!("compat/templates/metadata.html.out"));
    assert_eq!(latex, include_str!("compat/templates/metadata.tex.out"));
}

#[test]
fn template_options_render_bundled_defaults_and_explicit_context_inputs() {
    let fixture = include_bytes!("compat/templates/metadata.json");
    let document = folio_formats::json::decode(fixture).unwrap();
    let bundled = TemplateOptions::default()
        .render(&document, "Body\n", "plain", true, str::to_owned)
        .unwrap();
    assert_eq!(bundled, "Reference\nAda; Lin\n\n\nBody\n");

    let directory = temp_dir();
    let template_path = directory.join("custom.template");
    let before_path = directory.join("before.txt");
    let after_path = directory.join("after.txt");
    fs::write(
        &template_path,
        "$lang$|$before-body$|$title$|$body$|$after-body$",
    )
    .unwrap();
    fs::write(&before_path, "before").unwrap();
    fs::write(&after_path, "after").unwrap();
    let options = TemplateOptions {
        template: Some(template_path),
        metadata: vec![("title".into(), MetaValue::String("<override>".into()))],
        before_body: vec![before_path],
        after_body: vec![after_path],
        language: Some("fr".into()),
        ..Default::default()
    };
    let rendered = options
        .render(&document, "body", "plain", false, |value| {
            value.replace('<', "&lt;").replace('>', "&gt;")
        })
        .unwrap();
    assert_eq!(rendered, "fr|before|&lt;override&gt;|body|after");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn ansi_template_context_sanitizes_user_values_but_preserves_writer_body_controls() {
    let directory = temp_dir();
    let template_path = directory.join("ansi.template");
    fs::write(&template_path, "$title$|$body$").unwrap();
    let options = TemplateOptions {
        template: Some(template_path),
        variables: vec![("title".into(), "unsafe\u{001b}[31m".into())],
        ..Default::default()
    };
    let rendered = options
        .render(
            &Document::empty(),
            "\u{001b}[1mbody\u{001b}[0m",
            "ansi",
            false,
            str::to_owned,
        )
        .unwrap();
    assert_eq!(rendered, "unsafe␛[31m|\u{001b}[1mbody\u{001b}[0m");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn ansi_standalone_requires_an_explicit_template_until_a_default_exists() {
    assert!(
        TemplateOptions::default()
            .render(&Document::empty(), "", "ansi", true, str::to_owned)
            .is_err()
    );
}

#[test]
fn resolver_obeys_explicit_user_data_and_bundled_precedence() {
    let first = temp_dir();
    let second = temp_dir();
    fs::create_dir_all(first.join("templates")).unwrap();
    fs::create_dir_all(second.join("templates")).unwrap();
    fs::write(first.join("templates/default.html"), "first").unwrap();
    fs::write(second.join("templates/default.html"), "second").unwrap();
    fs::write(second.join("templates/custom.html"), "custom").unwrap();

    let mut resolver = TemplateResolver::new().user_data_dir(&first);
    resolver.add_data_dir(&second);
    resolver.add_bundled("default.html", "bundled");
    assert_eq!(
        resolver.resolve(None, "default.html", "html").unwrap(),
        "first"
    );
    assert_eq!(
        resolver
            .resolve(Some(std::path::Path::new("custom")), "default.html", "html")
            .unwrap(),
        "custom"
    );

    let explicit = first.join("direct.template");
    fs::write(&explicit, "explicit").unwrap();
    assert_eq!(
        resolver
            .resolve(Some(&explicit), "default.html", "html")
            .unwrap(),
        "explicit"
    );

    fs::remove_dir_all(first).unwrap();
    fs::remove_dir_all(second).unwrap();
    assert_eq!(
        resolver.resolve(None, "default.html", "html").unwrap(),
        "bundled"
    );
}

#[test]
fn resolver_loads_nested_partials_from_the_data_directory() {
    let directory = temp_dir();
    fs::create_dir_all(directory.join("templates")).unwrap();
    fs::write(directory.join("templates/outer.html"), "<${inner()}>").unwrap();
    fs::write(directory.join("templates/inner.html"), "$title$").unwrap();
    let resolver = TemplateResolver::new().user_data_dir(&directory);
    let engine = resolver.engine_for("${outer()}", "html").unwrap();
    let mut context = TemplateContext::new();
    context.insert_variable("title", "nested partial");
    assert_eq!(
        engine
            .render("${outer()}", &context, str::to_owned)
            .unwrap(),
        "<nested partial>"
    );
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn resolver_retries_extensionless_template_names_and_errors_when_missing() {
    let directory = temp_dir();
    fs::create_dir_all(directory.join("templates")).unwrap();
    fs::write(directory.join("templates/special.tex"), "tex template").unwrap();
    let resolver = TemplateResolver::new().user_data_dir(&directory);
    assert_eq!(
        resolver
            .resolve(Some(std::path::Path::new("special")), "default.tex", "tex")
            .unwrap(),
        "tex template"
    );
    assert!(
        resolver
            .resolve(Some(std::path::Path::new("missing")), "default.tex", "tex")
            .is_err()
    );
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn comments_may_contain_template_delimiters_without_evaluating_them() {
    let output = TemplateEngine::new()
        .render(
            "before$-- ignore $missing$ and $$ --$after",
            &TemplateContext::new(),
            str::to_owned,
        )
        .unwrap();
    assert_eq!(output, "beforeafter");
}

#[test]
fn malformed_template_directives_fail_with_bounded_errors() {
    let error = TemplateEngine::new()
        .render("$if(title)$missing", &TemplateContext::new(), str::to_owned)
        .unwrap_err();
    assert!(error.message.contains("endif"));

    let deeply_nested = "$if(a)$".repeat(130) + &"$endif$".repeat(130);
    assert!(
        TemplateEngine::new()
            .render(&deeply_nested, &TemplateContext::new(), str::to_owned)
            .is_err()
    );
}
