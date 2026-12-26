use folio_core::resource::ResourceOptions;
use folio_formats::registry::{
    BufferedOutput, ExtensionOverride, FormatOptions, SyntaxHighlighting, Writer,
};
use folio_formats::{ConversionContext, latex::LatexWriter};
use std::path::PathBuf;

fn render(json: &[u8], options: &FormatOptions) -> String {
    let document = folio_formats::json::decode(json).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    LatexWriter
        .write(&document, options, &mut context, &mut output)
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn latex_writer_preserves_leading_space_before_overwide_words() {
    let output = render(
        include_bytes!("compat/xml/writer/leading-space-before-wide-word.json"),
        &FormatOptions::default(),
    );
    assert!(output.starts_with("\nwww"));
    assert!(output.contains("\\item\n\n  wwww"));
}

#[test]
fn latex_code_blocks_use_native_tokens_and_listings_modes() {
    let input = include_bytes!("compat/highlighting/rust-numbered.json");
    let highlighted = render(input, &FormatOptions::default());
    assert_eq!(
        highlighted,
        include_str!("compat/highlighting/rust-numbered.tex")
    );

    let listings = render(
        input,
        &FormatOptions {
            syntax_highlighting: SyntaxHighlighting::Idiomatic,
            ..FormatOptions::default()
        },
    );
    assert!(listings.starts_with("\\begin{lstlisting}[numbers=left, firstnumber=12]\n"));
    assert!(listings.contains("println!(\"answer={}\", answer);"));
    assert!(listings.ends_with("\\end{lstlisting}\n"));

    let plain = render(
        input,
        &FormatOptions {
            syntax_highlighting: SyntaxHighlighting::None,
            ..FormatOptions::default()
        },
    );
    assert!(plain.contains("\\begin{verbatim}\nfn main()"));
    assert!(!plain.contains("\\KeywordTok"));

    let standalone = render(
        input,
        &FormatOptions {
            standalone: true,
            ..FormatOptions::default()
        },
    );
    assert!(standalone.contains("\\usepackage{fancyvrb}\n"));
    assert!(standalone.contains("\\DefineVerbatimEnvironment{Highlighting}{Verbatim}{"));
}

#[test]
fn latex_writer_renders_the_independent_ordinary_document_probe() {
    let output = render(
        include_bytes!("compat/latex/writer/independent-probe.json"),
        &FormatOptions::default(),
    );
    for expected in [
        "\\section{Quarterly report}",
        "Revenue rose 12\\% year-over-year.",
        "\\begin{itemize}\n\\tightlist\n\\item\n  Review \\emph{risk} and \\textbf{cash} flow.",
        "Review \\emph{risk} and \\textbf{cash} flow.",
        "\\begin{Highlighting}",
        "\\KeywordTok{SELECT}\\NormalTok{ total }",
        "\\href{https://example.test/report?year=2025&view=full}{Source}",
    ] {
        assert!(
            output.contains(expected),
            "missing {expected:?} in {output:?}"
        );
    }
}

#[test]
fn latex_writer_matches_the_independent_ordinary_report_fixture() {
    let output = render(
        include_bytes!("compat/latex/writer/ordinary-report.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/ordinary-report.expected.tex")
    );
}

#[test]
fn latex_writer_keeps_image_dimensions_and_flattens_formatted_alt_text() {
    let output = render(
        include_bytes!("compat/latex/writer/sized-formatted-alt.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/sized-formatted-alt.expected.tex")
    );
}

#[test]
fn latex_writer_omits_lowercase_data_uri_images() {
    let render_image = |target: &str| {
        let input = format!(
            r#"{{"pandoc-api-version":[1,23,1,2],"meta":{{}},"blocks":[{{"t":"Para","c":[{{"t":"Image","c":[["",[],[]],[{{"t":"Str","c":"alt"}}],["{target}",""]]}}]}}]}}"#
        );
        render(input.as_bytes(), &FormatOptions::default())
    };

    assert_eq!(render_image("data:im"), "\n");
    assert_eq!(render_image("data:image/png;base64,aGVsbG8="), "\n");
    assert_eq!(
        render_image("DATA:image/png;base64,aGVsbG8="),
        "\\pandocbounded{\\includegraphics[keepaspectratio,alt={alt}]{DATA:image/png;base64,aGVsbG8=}}\n"
    );
    assert_eq!(
        render_image("https://example.invalid/image.png"),
        "\\pandocbounded{\\includegraphics[keepaspectratio,alt={alt}]{https://example.invalid/image.png}}\n"
    );
}

#[test]
fn latex_writer_braces_top_level_equals_in_definition_terms() {
    assert_eq!(
        render(
            include_bytes!("compat/sweep/latex-writer-sweep-99b5a91d.json"),
            &FormatOptions::default(),
        ),
        "\\begin{description}\n\\item[{=}]\na\n\\end{description}\n"
    );

    let embedded = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"DefinitionList","c":[[[{"t":"Str","c":"a=b"}],[[{"t":"Para","c":[{"t":"Str","c":"definition"}]}]]]]}]}"#;
    assert_eq!(
        render(embedded, &FormatOptions::default()),
        "\\begin{description}\n\\item[{a=b}]\ndefinition\n\\end{description}\n"
    );

    let emphasized = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"DefinitionList","c":[[[{"t":"Emph","c":[{"t":"Str","c":"a=b"}]}],[[{"t":"Para","c":[{"t":"Str","c":"definition"}]}]]]]}]}"#;
    assert_eq!(
        render(emphasized, &FormatOptions::default()),
        "\\begin{description}\n\\item[\\emph{a=b}]\ndefinition\n\\end{description}\n"
    );

    let code = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"DefinitionList","c":[[[{"t":"Code","c":[["",[],[]],"a=b"]}],[[{"t":"Para","c":[{"t":"Str","c":"definition"}]}]]]]}]}"#;
    assert_eq!(
        render(code, &FormatOptions::default()),
        "\\begin{description}\n\\item[\\texttt{a=b}]\ndefinition\n\\end{description}\n"
    );
}

#[test]
fn latex_writer_uses_ref_ids_for_bibliography_items() {
    let render_div = |identifier: &str, classes: &str| {
        let input = format!(
            r#"{{"pandoc-api-version":[1,23,1,2],"meta":{{}},"blocks":[{{"t":"Div","c":[["{identifier}",{classes},[]],[{{"t":"Para","c":[{{"t":"Str","c":"A"}}]}}]]}}]}}"#
        );
        render(input.as_bytes(), &FormatOptions::default())
    };

    assert_eq!(
        render_div("ref-a", "[]"),
        "\\bibitem[\\citeproctext]{ref-a}\nA\n"
    );
    assert_eq!(
        render_div("ref-a", "[\"other\"]"),
        "\\bibitem[\\citeproctext]{ref-a}\nA\n"
    );
    assert_eq!(
        render_div("ref-", "[]"),
        "\\bibitem[\\citeproctext]{ref-}\nA\n"
    );
    assert_eq!(
        render_div("entry-a", "[\"csl-entry\"]"),
        "\\protect\\phantomsection\\label{entry-a}\nA\n"
    );
    assert_eq!(
        render_div("Ref-a", "[]"),
        "\\protect\\phantomsection\\label{Ref-a}\nA\n"
    );
}

#[test]
fn latex_writer_wraps_csl_bib_body_headers() {
    let document = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Header","c":[1,["weir",["csl-bib-body","hanging-indent"],[]],[{"t":"Str","c":"Weir"}]]},{"t":"Para","c":[{"t":"Str","c":"text"}]},{"t":"Header","c":[2,["child",[],[]],[{"t":"Str","c":"Child"}]]},{"t":"Para","c":[{"t":"Str","c":"subtext"}]},{"t":"Header","c":[1,["next",[],[]],[{"t":"Str","c":"Next"}]]},{"t":"Para","c":[{"t":"Str","c":"outside"}]}]}"#;
    assert_eq!(
        render(document, &FormatOptions::default()),
        "\\begin{CSLReferences}{1}{1}\n\\section{Weir}\\label{weir}\n\ntext\n\n\\subsection{Child}\\label{child}\n\nsubtext\n\n\\end{CSLReferences}\n\n\\section{Next}\\label{next}\n\noutside\n"
    );
}

#[test]
fn latex_writer_enables_verbatim_footnotes_for_idiomatic_inline_code() {
    let document = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"x"},{"t":"Note","c":[{"t":"Para","c":[{"t":"Str","c":"a"},{"t":"Space"},{"t":"Code","c":[["",[],[]],"b"]}]}]}]}]}"#;
    let output = render(
        document,
        &FormatOptions {
            standalone: true,
            syntax_highlighting: SyntaxHighlighting::Idiomatic,
            ..FormatOptions::default()
        },
    );
    assert!(output.contains("\\usepackage{fancyvrb}"));
    assert!(output.contains("\\VerbatimFootnotes"));
    assert!(output.contains("\\lstinline!b!"));
}

#[test]
fn latex_writer_omits_empty_definition_lists() {
    assert_eq!(
        render(
            include_bytes!("compat/sweep/latex-writer-sweep-d73ab3a6.json"),
            &FormatOptions::default(),
        ),
        "\n"
    );
}

#[test]
fn latex_writer_separates_section_ids_before_nested_sections() {
    assert_eq!(
        render(
            include_bytes!("compat/sweep/latex-writer-sweep-ef723384.json"),
            &FormatOptions::default(),
        ),
        "\\protect\\phantomsection\\label{outer}\n\\subsection{t}\n\n\\subsection{n}\n"
    );
}

#[test]
fn latex_writer_wraps_long_image_alt_text_like_pandoc() {
    let output = render(
        include_bytes!("compat/latex/writer/long-alt.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/long-alt.expected.tex")
    );
}

#[test]
fn latex_writer_matches_empty_input() {
    let output = render(
        include_bytes!("compat/latex/writer/empty.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/empty.expected.tex")
    );
}

#[test]
fn latex_writer_preserves_opaque_tex_input_without_resolving_it() {
    let output = render(
        include_bytes!("compat/latex/writer/raw-tex-input.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/raw-tex-input.expected.tex")
    );
}

#[test]
fn latex_writer_omits_unsupported_raw_formats_as_pandoc_does() {
    let output = render(
        include_bytes!("compat/latex/writer/unsupported-raw-format.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/unsupported-raw-format.expected.tex")
    );
}

#[test]
fn latex_writer_forwards_nested_raw_environment_blocks() {
    let output = render(
        include_bytes!("compat/latex/writer/nested-environments.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/nested-environments.expected.tex")
    );
}

#[test]
fn latex_writer_preserves_figure_caption_and_label() {
    let output = render(
        include_bytes!("compat/latex/writer/figure-caption-label.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/figure-caption-label.expected.tex")
    );
}

#[test]
fn latex_writer_preserves_figure_float_placement() {
    assert_eq!(
        render(
            include_bytes!("compat/sweep/latex-writer-sweep-b62e63d6.json"),
            &FormatOptions::default(),
        ),
        "\\begin{figure}[htb]\n\\centering\n\\pandocbounded{\\includegraphics[keepaspectratio]{p}}\n\\caption{A}\\label{fig:gull}\n\\end{figure}\n"
    );
}

#[test]
fn latex_writer_separates_hyphens_before_smart_dashes() {
    assert_eq!(
        render(
            include_bytes!("compat/sweep/latex-writer-sweep-2ada62fc.json"),
            &FormatOptions::default(),
        ),
        "-\\/---\n"
    );

    let en_dash = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"-–"}]}]}"#;
    assert_eq!(
        render(en_dash.as_bytes(), &FormatOptions::default()),
        "-\\/--\n"
    );

    let two_hyphens_then_em_dash = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"--—"}]}]}"#;
    assert_eq!(
        render(
            two_hyphens_then_em_dash.as_bytes(),
            &FormatOptions::default()
        ),
        "-\\/-\\/---\n"
    );
}

#[test]
fn latex_writer_formats_task_markers_only_in_bullet_lists() {
    assert_eq!(
        render(
            include_bytes!("compat/sweep/latex-writer-sweep-ddb878da.json"),
            &FormatOptions::default(),
        ),
        "\\begin{enumerate}\n\\tightlist\n\\item\n  ☐\n\\end{enumerate}\n"
    );

    let bullet_list = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"☐"},{"t":"Space"},{"t":"Str","c":"task"}]}]]}]}"#;
    assert_eq!(
        render(bullet_list.as_bytes(), &FormatOptions::default()),
        "\\begin{itemize}\n\\tightlist\n\\item[$\\square$]\n  task\n\\end{itemize}\n"
    );
}

#[test]
fn latex_writer_preserves_ordered_list_numbering() {
    let output = render(
        include_bytes!("compat/latex/writer/ordered-list-attributes.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/ordered-list-attributes.expected.tex")
    );
}

#[test]
fn latex_writer_preserves_nested_ordered_list_counters() {
    let output = render(
        include_bytes!("compat/latex/writer/nested-ordered-list.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/nested-ordered-list.expected.tex")
    );
}

#[test]
fn latex_writer_sanitizes_internal_link_labels_like_pandoc() {
    assert_eq!(
        render(
            include_bytes!("compat/sweep/latex-writer-sweep-738fccff.json"),
            &FormatOptions::default(),
        ),
        "\\hyperref[aux20bux5cux2520uxe9ux3c]{}\n"
    );
    assert_eq!(
        render(
            include_bytes!("compat/sweep/latex-writer-sweep-d316ff71.json"),
            &FormatOptions::default(),
        ),
        "A er t\\footnote{\\hyperref[ux5cux23d]{c}}\n"
    );
}

#[test]
fn latex_writer_leaves_internal_links_unboxed_in_soul_spans() {
    assert_eq!(
        render(
            include_bytes!("compat/sweep/latex-writer-sweep-71ed238f.json"),
            &FormatOptions::default(),
        ),
        "\\ul{\\hyperref[]{m}}\n"
    );

    let external_link = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Underline","c":[{"t":"Link","c":[["",[],[]],[{"t":"Str","c":"label"}],["https://example.org/x",""]]}]}]}]}"#;
    assert_eq!(
        render(external_link.as_bytes(), &FormatOptions::default()),
        "\\ul{\\mbox{\\href{https://example.org/x}{label}}}\n"
    );
}

#[test]
fn latex_writer_uses_url_for_percent_decoded_plain_link_text() {
    let input = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Link","c":[["",[],[]],[{"t":"Str","c":"http://example.org/{id}|raw"}],["http://example.org/%7Bid%7D%7Craw",""]]}]}]}"#;
    assert_eq!(
        render(input.as_bytes(), &FormatOptions::default()),
        "\\url{http://example.org/\\%7Bid\\%7D\\%7Craw}\n"
    );
}

#[test]
fn latex_writer_preserves_safe_header_labels() {
    let output = render(
        include_bytes!("compat/latex/writer/header-label.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/header-label.expected.tex")
    );
}

#[test]
fn latex_writer_matches_the_nested_raw_math_and_div_probe() {
    let output = render(
        include_bytes!("compat/latex/writer/probes.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/probes.expected.tex")
    );
}

#[test]
fn latex_math_preserves_source_whitespace() {
    let display = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Math","c":[{"t":"DisplayMath"},"2\n"]}]}]}"#;
    assert_eq!(render(display, &FormatOptions::default()), "\\[2\n\\]\n");

    let inline = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Math","c":[{"t":"InlineMath"},"2\n"]}]}]}"#;
    assert_eq!(render(inline, &FormatOptions::default()), "\\(2\n\\)\n");

    let environment = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Math","c":[{"t":"DisplayMath"}," \n\\begin{align}a&=b\\end{align}\n "]}]}]}"#;
    assert_eq!(
        render(environment, &FormatOptions::default()),
        " \n\\begin{align}a&=b\\end{align}\n \n"
    );

    let commented = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Math","c":[{"t":"DisplayMath"},"2% note"]}]}]}"#;
    assert_eq!(
        render(commented, &FormatOptions::default()),
        "\\[2% note\n\\]\n"
    );
}

#[test]
fn latex_math_uses_dollar_delimiters_inside_soul_commands() {
    assert_eq!(
        render(
            include_bytes!("compat/sweep/latex-writer-sweep-8dc6e863.json"),
            &FormatOptions::default(),
        ),
        "\\st{$$x$$}\n"
    );

    let underline = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Underline","c":[{"t":"Math","c":[{"t":"DisplayMath"},"x"]}]}]}]}"#;
    assert_eq!(
        render(underline.as_bytes(), &FormatOptions::default()),
        "\\ul{$$x$$}\n"
    );

    let emphasis = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Emph","c":[{"t":"Math","c":[{"t":"DisplayMath"},"x"]}]}]}]}"#;
    assert_eq!(
        render(emphasis.as_bytes(), &FormatOptions::default()),
        "\\emph{\\[x\\]}\n"
    );
}

#[test]
fn latex_writer_flushes_table_notes_after_nested_tables() {
    let output = render(
        include_bytes!("compat/sweep/latex-writer-sweep-1ad76bcc.json"),
        &FormatOptions::default(),
    );
    let nested_table_end = output
        .find("n & n \\\\\n\\end{longtable}\n}\n")
        .expect("nested table closes in the first cell");
    let note_text = output
        .find("\\pandocfootnotetext{1}{")
        .expect("deferred note text is emitted");
    let following_cell = output
        .find("}} & \\subsection{i} & \\\\\n")
        .expect("the next cell follows the note text");
    assert!(nested_table_end < note_text && note_text < following_cell);
}

#[test]
fn latex_writer_defers_nested_notes_to_footnote_text() {
    assert_eq!(
        render(
            include_bytes!("compat/sweep/latex-writer-sweep-87840624.json"),
            &FormatOptions::default(),
        ),
        "\\footnote{\\pandocfootnotemark{1}}\n\\pandocfootnotetext{1}{h}\n"
    );
}

#[test]
fn latex_writer_keeps_text_after_nested_note_mark() {
    let input = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Note","c":[{"t":"Para","c":[{"t":"Note","c":[{"t":"Para","c":[{"t":"Str","c":"h"}]}]}]}]},{"t":"Str","c":"w"}]}]}"#;
    assert_eq!(
        render(input, &FormatOptions::default()),
        "\\footnote{\\pandocfootnotemark{1}}w\n\\pandocfootnotetext{1}{h}\n"
    );
}

#[test]
fn latex_writer_raw_tex_output_is_unchanged_by_writer_extension_overrides() {
    let document = include_bytes!("compat/latex/writer/probes.json");
    let expected = include_str!("compat/latex/writer/probes.expected.tex");
    for enabled in [false, true] {
        let options = FormatOptions {
            extensions: vec![ExtensionOverride {
                name: "raw_tex".into(),
                enabled,
            }],
            ..FormatOptions::default()
        };
        assert_eq!(render(document, &options), expected);
    }
}

#[test]
fn latex_writer_matches_the_captioned_tabular_probe() {
    let output = render(
        include_bytes!("compat/latex/writer/captioned-tabular.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/captioned-tabular.expected.tex")
    );
}

#[test]
fn latex_writer_matches_the_pinned_simple_plain_text_note_probe() {
    let output = render(
        include_bytes!("compat/latex/writer/simple-note.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/simple-note.expected.tex")
    );
}

#[test]
fn latex_writer_matches_pinned_formatted_note() {
    let output = render(r####"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"Read"},{"t":"Space"},{"t":"Str","c":"carefully"},{"t":"Note","c":[{"t":"Para","c":[{"t":"Strong","c":[{"t":"Str","c":"carefully"}]},{"t":"Space"},{"t":"Str","c":"plain"},{"t":"Space"},{"t":"Str","c":"note."}]}]},{"t":"Str","c":"."}]}]}"####.as_bytes(), &FormatOptions::default());
    assert_eq!(
        output,
        r####"Read carefully\footnote{\textbf{carefully} plain note.}.
"####
    );
}

#[test]
fn latex_writer_omits_linebreak_only_table_cells() {
    let output = render(
        include_bytes!("compat/sweep/latex-writer-sweep-4cf28221.json"),
        &FormatOptions::default(),
    );
    assert!(output.contains("r & & 4 \\\\\n"));
    assert!(!output.contains("\\vtop"));
}

#[test]
fn latex_writer_joins_figure_table_cells_without_trailing_break() {
    let output = render(
        include_bytes!("compat/sweep/latex-writer-sweep-68258ca2.json"),
        &FormatOptions::default(),
    );
    assert!(output.contains("\\end{figure} &\n\\pandocbounded{"));
    assert!(!output.contains("\\end{figure}\n&"));
}

#[test]
fn latex_writer_uses_inline_math_delimiters_in_table_cells() {
    let output = render(
        include_bytes!("compat/sweep/latex-writer-sweep-31908433.json"),
        &FormatOptions::default(),
    );
    assert!(output.contains("\\(x\\) & b \\\\\n"));
    assert!(!output.contains("\\[x\\]"));
}

#[test]
fn latex_writer_wraps_empty_fixed_width_header_cells() {
    let output = render(
        include_bytes!("compat/sweep/latex-writer-sweep-cda927d6.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output
            .matches("\\begin{minipage}[b]{\\linewidth}\\raggedright")
            .count(),
        4
    );
    assert!(output.contains("\\end{minipage} & \\begin{minipage"));
}

#[test]
fn latex_writer_accounts_for_default_width_in_spanning_cells() {
    let output = render(
        include_bytes!("compat/sweep/latex-writer-sweep-48abe6b5.json"),
        &FormatOptions::default(),
    );
    assert!(output.contains(r" * \real{0.7500} + 2\tabcolsep"));
}

#[test]
fn latex_writer_does_not_wrap_horizontal_rules_in_minipages() {
    let output = render(
        include_bytes!("compat/sweep/latex-writer-sweep-48abe6b5.json"),
        &FormatOptions::default(),
    );
    assert!(output.contains("x & \\begin{center}\\rule{0.5\\linewidth}{0.5pt}\\end{center}"));
    assert!(!output.contains("x & \\begin{minipage"));
}

#[test]
fn latex_writer_wraps_horizontal_rules_in_explicit_width_cells() {
    let output = render(
        include_bytes!("compat/line-layout/column-widths.json"),
        &FormatOptions::default(),
    );
    assert!(output.contains(
        "\\begin{minipage}[t]{\\linewidth}\\raggedright\n\\begin{center}\\rule{0.5\\linewidth}{0.5pt}"
    ));
}

#[test]
fn latex_writer_keeps_default_width_header_cells_inline() {
    let output = render(
        include_bytes!("compat/sweep/latex-writer-sweep-22d56302.json"),
        &FormatOptions::default(),
    );
    assert!(output.contains("e & a & e & \\begin{minipage}[b]{\\linewidth}"));
}

#[test]
fn latex_writer_matches_pinned_table_cell_span() {
    let output = render(r####"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Table","c":[["measurements",[],[]],[[{"t":"Str","c":"Values"}],[{"t":"Plain","c":[{"t":"Str","c":"Measured"},{"t":"Space"},{"t":"Str","c":"values"}]}]],[[{"t":"AlignLeft"},{"t":"ColWidthDefault"}],[{"t":"AlignRight"},{"t":"ColWidthDefault"}]],[["",[],[]],[[["",[],[]],[[["",[],[]],{"t":"AlignDefault"},1,1,[{"t":"Plain","c":[{"t":"Str","c":"Item"}]}]],[["",[],[]],{"t":"AlignDefault"},1,1,[{"t":"Plain","c":[{"t":"Str","c":"Value"}]}]]]]]],[[["",[],[]],0,[],[[["",[],[]],[[["",[],[]],{"t":"AlignDefault"},2,1,[{"t":"Plain","c":[{"t":"Str","c":"Sample"}]}]],[["",[],[]],{"t":"AlignDefault"},1,1,[{"t":"Plain","c":[{"t":"Str","c":"42"}]}]]]]]]],[["",[],[]],[]]]}]}"####.as_bytes(), &FormatOptions::default());
    assert_eq!(
        output,
        r####"\begin{longtable}[]{@{}lr@{}}
\caption[Values]{Measured values}\label{measurements}\tabularnewline
\toprule\noalign{}
Item & Value \\
\midrule\noalign{}
\endfirsthead
\toprule\noalign{}
Item & Value \\
\midrule\noalign{}
\endhead
\bottomrule\noalign{}
\endlastfoot
Sample & 42 \\
\end{longtable}
"####
    );
}

#[test]
fn latex_writer_minimal_and_standalone_are_well_formed_fragments() {
    let minimal = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"hello"}]}]}"#;
    assert_eq!(render(minimal, &FormatOptions::default()), "hello\n");
    let output = render(
        minimal,
        &FormatOptions {
            standalone: true,
            ..FormatOptions::default()
        },
    );
    assert!(output.starts_with("% Options for packages loaded elsewhere\n"));
    assert!(output.contains("\n]{article}\n"));
    assert!(
        output.contains("\\begin{document}\n\nhello\n"),
        "{output:?}"
    );
    assert!(output.contains("\\providecommand{\\tightlist}"));
    assert!(output.ends_with("\\end{document}\n"));
}
