//! Tables whose rows are filled up to a grid that the input does not warrant.
use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::registry::{FormatOptions, FormatRegistry};

const COLUMNS: usize = 25;
const ROWS: usize = 25;

/// A context whose tables may have 500 cells.
fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: ResourceQuotas {
            max_nodes: 100,
            ..ResourceQuotas::default()
        },
        source: None,
    })
    .unwrap()
}

fn read(format: &str, source: &str) -> Result<(), String> {
    let mut context = context();
    let document = FormatRegistry::builtins()
        .reader(format)
        .unwrap()
        .read(source.as_bytes(), &FormatOptions::default(), &mut context)
        .map_err(|error| error.message)?;
    match context.validate_document(&document).first() {
        Some(diagnostic) => Err(diagnostic.message.clone()),
        None => Ok(()),
    }
}

/// One wide row, then `rows` short ones.
fn ragged(format: &str, columns: usize, rows: usize) -> String {
    let wide = |cell: &str| cell.repeat(columns);
    let short = |row: &str| row.repeat(rows);
    match format {
        "html" => format!(
            "<table><tr>{}</tr>{}</table>",
            wide("<td>"),
            short("<tr><td>")
        ),
        "docbook" => format!(
            "<article><informaltable><tgroup cols=\"{columns}\"><tbody><row>{}</row>{}</tbody></tgroup></informaltable></article>",
            wide("<entry/>"),
            short("<row><entry/></row>")
        ),
        "jats" => format!(
            "<article><body><table-wrap><table><tbody><tr>{}</tr>{}</tbody></table></table-wrap></body></article>",
            wide("<td/>"),
            short("<tr><td/></tr>")
        ),
        "rtf" => {
            let row = |cells: usize| {
                format!(
                    "\\trowd {}\\pard\\intbl {}\\row ",
                    "\\cellx100 ".repeat(cells),
                    "\\cell ".repeat(cells)
                )
            };
            format!("{{\\rtf1 {}{}}}", row(columns), row(1).repeat(rows))
        }
        "man" => format!(
            ".TS\n{}.\n{}\n{}.TE\n",
            wide("l "),
            wide("a\t"),
            short("b\n")
        ),
        "mediawiki" => format!("{{|\n{}{}|}}", wide("|\n"), short("|-\n|\n")),
        "tikiwiki" => format!("||{}a\n{}b|c||\n\n", wide("a|"), short("b|c\n")),
        "muse" => format!("{} a\n{}", wide("a | "), short("a | a\n")),
        "t2t" => format!("{}|\n{}", wide("| a "), short("| a |\n")),
        "markdown" | "gfm" | "commonmark_x" => {
            format!("{}|\n{}|\n{}", wide("|"), wide("|-"), short("||\n"))
        }
        _ => format!("{}|\n{}", wide("|a"), short("|a|\n")),
    }
}

#[test]
fn short_rows_cannot_ask_for_more_cells_than_the_limit() {
    for format in [
        "html",
        "docbook",
        "jats",
        "rtf",
        "man",
        "mediawiki",
        "tikiwiki",
        "muse",
        "t2t",
        "markdown",
        "gfm",
        "commonmark_x",
        "org",
        "textile",
        "dokuwiki",
        "jira",
        "creole",
        "twiki",
        "vimwiki",
        "djot",
    ] {
        let error = read(format, &ragged(format, COLUMNS, ROWS)).expect_err(format);
        assert!(error.contains("cells than the limit"), "{format}: {error}");
        read(format, &ragged(format, 4, 4)).unwrap_or_else(|error| panic!("{format}: {error}"));
    }
}

#[test]
fn tables_share_the_limit() {
    let table = format!("{}\n", ragged("gfm", 20, 10));
    read("gfm", &table).unwrap();
    let error = read("gfm", &table.repeat(20)).unwrap_err();
    assert!(error.contains("limit"), "{error}");
}

#[test]
fn spans_are_cut_to_a_grid_within_the_limit() {
    let table = |rows: usize| {
        format!(
            "<table>{}</table>",
            "<tr><td colspan=60 rowspan=1000></td></tr>".repeat(rows)
        )
    };
    let error = read("html", &table(ROWS)).unwrap_err();
    assert!(error.contains("cells than the limit"), "{error}");
    read(
        "html",
        "<table><tr><td colspan=60 rowspan=1000></td></tr></table>",
    )
    .unwrap();
    // Here the spans of the first row decide how many columns there are.
    let wide = "{|\n| colspan=1000000000 rowspan=1000000000 | a\n|}";
    let error = read("mediawiki", wide).unwrap_err();
    assert!(error.contains("cells than the limit"), "{error}");
    read("mediawiki", "{|\n| colspan=60 rowspan=1000000000 | a\n|}").unwrap();
}

#[test]
fn writers_end_spans_with_the_table() {
    let cell = r#"[["",[],[]],{"t":"AlignDefault"},2147483647,2147483647,[]]"#;
    let row = format!(r#"[["",[],[]],[{cell}]]"#);
    let source = format!(
        r#"{{"pandoc-api-version":[1,23,1,2],"meta":{{}},"blocks":[{{"t":"Table","c":[["",[],[]],[null,[]],[[{{"t":"AlignDefault"}},{{"t":"ColWidthDefault"}}]],[["",[],[]],[]],[[["",[],[]],0,[],[{}]]],[["",[],[]],[]]]}}]}}"#,
        vec![row; 400].join(",")
    );
    let registry = FormatRegistry::builtins();
    let options = FormatOptions::default();
    for format in ["ansi", "context"] {
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let document = registry
            .reader("json")
            .unwrap()
            .read(source.as_bytes(), &options, &mut context)
            .unwrap();
        let mut output = folio_formats::registry::BufferedOutput::default();
        let start = std::time::Instant::now();
        registry
            .writer(format)
            .unwrap()
            .write(&document, &options, &mut context, &mut output)
            .unwrap();
        // Far more than it needs; it took minutes to go through the spans.
        assert!(start.elapsed().as_secs() < 20, "{format}");
    }
}

#[test]
fn rows_under_dashes_have_a_cell_for_each_column() {
    let simple = format!(
        "{}\n{}\n{}\n",
        "a ".repeat(60),
        "- ".repeat(60),
        "b\n".repeat(60)
    );
    let error = read("markdown", &simple).unwrap_err();
    assert!(error.contains("cells than the limit"), "{error}");
    let rule = "= ".repeat(60);
    let simple = format!(
        "{rule}\n{}\n{rule}\n{}{rule}\n",
        "a ".repeat(60),
        "b\n".repeat(60)
    );
    let error = read("rst", &simple).unwrap_err();
    assert!(error.contains("cells than the limit"), "{error}");
}
