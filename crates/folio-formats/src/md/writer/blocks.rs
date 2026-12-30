//! Block rendering for every Markdown-family dialect.
use super::html;
use super::markdown_attribute::{ends_in_tag, with_markdown_attribute};
use super::{MAX_DEPTH, Renderer, Variant, escape};
use crate::docx::writer::tables::stringify_blocks;
use crate::highlight::{CustomSyntaxDefinition, find_custom_syntax};
use crate::layout::{
    Doc, Node, blankline, blanklines, blocks as shape, cat, cr, hang, nest, prefixed, space, text,
};
use crate::registry::FormatError;
use crate::writer::{WrapMode, sanitize_terminal_text};
use folio_core::model::{
    Attr, Block, Caption, DiagnosticCode, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle,
};

pub(super) fn is_empty_attr(attr: &Attr) -> bool {
    attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty()
}

/// Keep a bare Markua marker when a csl-block span follows it.
fn csl_block_after_bare_marker(inlines: &[Inline], marker_length: usize) -> bool {
    let mut length = 0;
    for inline in inlines {
        match inline {
            Inline::Str(source) if source.is_empty() => continue,
            Inline::Str(source) if length + source.len() <= marker_length => {
                length += source.len();
            }
            Inline::Span(attr, _) if length == marker_length => {
                return attr.classes.iter().any(|class| class == "csl-block");
            }
            _ => return false,
        }
    }
    false
}

/// Raw content in the writer's own family passes through.
pub(super) fn is_markdown(format: &str, variant: Variant) -> bool {
    let format = format.to_ascii_lowercase();
    if variant == Variant::Plain {
        return format == "plain";
    }
    format == "markdown"
        || (variant != Variant::CommonMark && format.starts_with("markdown_"))
        || (variant != Variant::Markdown && (format.starts_with("commonmark") || format == "gfm"))
}

pub(super) fn is_html(format: &str) -> bool {
    ["html", "html4", "html5"]
        .iter()
        .any(|name| format.eq_ignore_ascii_case(name))
}

pub(super) fn is_tex(format: &str) -> bool {
    ["tex", "latex"]
        .iter()
        .any(|name| format.eq_ignore_ascii_case(name))
}

fn longest_run(source: &str, mark: char) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for ch in source.chars() {
        current = if ch == mark { current + 1 } else { 0 };
        longest = longest.max(current);
    }
    longest
}

/// Number of divs inside, by which an outer fence is longer.
fn div_count(blocks: &[Block], budget: usize) -> usize {
    if budget == 0 {
        return 0;
    }
    let of = |blocks: &[Block]| div_count(blocks, budget - 1);
    blocks
        .iter()
        .map(|block| match block {
            Block::Div(_, inner) => 1 + of(inner),
            Block::BlockQuote(_) => 0,
            Block::BulletList(_) | Block::OrderedList(..) | Block::DefinitionList(_) => 0,
            Block::Figure(_, _, content) => of(content),
            _ => 0,
        })
        .sum()
}

/// Language names that the reference highlighter knows in any case. A fence
/// has a space before a known language only.
const LANGUAGE_NAMES: &[&str] = &[
    ".desktop",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "abc",
    "abnf",
    "actionscript",
    "ada",
    "agda",
    "apache",
    "asciidoc",
    "asn1",
    "asp",
    "ats",
    "awk",
    "bash",
    "bibtex",
    "boo",
    "c",
    "c#",
    "c++",
    "cabal",
    "changelog",
    "clojure",
    "cmake",
    "cobol",
    "coffee",
    "coldfusion",
    "comments",
    "commonlisp",
    "context",
    "cpp",
    "crystal",
    "cs",
    "css",
    "csv",
    "curry",
    "d",
    "dart",
    "debiancontrol",
    "default",
    "desktop",
    "diff",
    "djangotemplate",
    "dockerfile",
    "dosbat",
    "dot",
    "doxygen",
    "doxygenlua",
    "dtd",
    "eiffel",
    "elixir",
    "elixireex",
    "elixirheex",
    "elm",
    "email",
    "erlang",
    "f",
    "f03",
    "f08",
    "f90",
    "f95",
    "fasm",
    "fortranfixed",
    "fortranfree",
    "fsharp",
    "gap",
    "gcc",
    "gdscript",
    "gleam",
    "glsl",
    "gnuassembler",
    "go",
    "gpr",
    "graphql",
    "groovy",
    "h",
    "haml",
    "hamlet",
    "haskell",
    "haxe",
    "html",
    "hx",
    "idl",
    "idris",
    "ini",
    "isocpp",
    "j",
    "java",
    "javadoc",
    "javascript",
    "javascriptreact",
    "jinja",
    "jira",
    "json",
    "jsp",
    "julia",
    "k",
    "kotlin",
    "latex",
    "lex",
    "lilypond",
    "literatecurry",
    "literatehaskell",
    "llvm",
    "logfile",
    "lua",
    "m",
    "m4",
    "makefile",
    "mandoc",
    "markdown",
    "mathematica",
    "matlab",
    "maxima",
    "mediawiki",
    "mermaid",
    "meson",
    "metafont",
    "mips",
    "modelines",
    "modula2",
    "modula3",
    "monobasic",
    "mustache",
    "nasm",
    "nginx",
    "nim",
    "ninja",
    "nix",
    "noweb",
    "objective-c",
    "objectivec",
    "objectivecpp",
    "ocaml",
    "ocamllex",
    "ocamlyacc",
    "octave",
    "odin",
    "opencl",
    "orgmode",
    "pascal",
    "perl",
    "php",
    "pike",
    "postscript",
    "povray",
    "powershell",
    "prolog",
    "protobuf",
    "pure",
    "purebasic",
    "purescript",
    "python",
    "q",
    "qmd",
    "qml",
    "quarto",
    "r",
    "racket",
    "raku",
    "rdoc",
    "relaxng",
    "relaxngcompact",
    "rest",
    "rhtml",
    "rmarkdown",
    "rmd",
    "roff",
    "rtf",
    "ruby",
    "rust",
    "s",
    "sas",
    "sass",
    "scala",
    "scheme",
    "sci",
    "scss",
    "sed",
    "sgml",
    "sml",
    "sparql",
    "spdxcomments",
    "sql",
    "sqlmysql",
    "sqlpostgresql",
    "stan",
    "stata",
    "swift",
    "systemverilog",
    "tcl",
    "tcsh",
    "terraform",
    "texinfo",
    "textile",
    "tlaplus",
    "todo",
    "toml",
    "typescript",
    "typst",
    "v",
    "verilog",
    "vhdl",
    "vue",
    "xml",
    "xorg",
    "xslt",
    "xul",
    "yacc",
    "yaml",
    "zig",
    "zsh",
];

/// File name extensions and short aliases by which the reference highlighter knows a
/// language, as in the class `setup.py`. Their case matters.
const LANGUAGE_EXTENSIONS: &[&str] = &[
    "1",
    "1m",
    "2",
    "3",
    "3x",
    "4",
    "5",
    "6",
    "7",
    "8",
    "ABC",
    "ADO",
    "C",
    "Cmakelists.txt",
    "D",
    "DDL",
    "DEM",
    "DI",
    "DO",
    "DOH",
    "F",
    "F03",
    "F08",
    "F90",
    "F95",
    "FOR",
    "FPP",
    "H",
    "HX",
    "Hx",
    "ILY",
    "INI",
    "JSP",
    "LY",
    "LYI",
    "M",
    "MAC",
    "PL",
    "PL6",
    "QMD",
    "Qmd",
    "R",
    "RHTML",
    "RMD",
    "RNG",
    "Rd",
    "Rmd",
    "S",
    "SAS",
    "SQL",
    "Sas",
    "V",
    "a",
    "abc",
    "abnf",
    "ad",
    "ada",
    "adb",
    "ado",
    "adoc",
    "ads",
    "agda",
    "ai",
    "as",
    "asciidoc",
    "ashx",
    "asm",
    "asn",
    "asn1",
    "asp",
    "aspx",
    "awk",
    "bash",
    "bat",
    "bbx",
    "bib",
    "boo",
    "brd",
    "c",
    "c++",
    "cabal",
    "cast",
    "cbl",
    "cbx",
    "cc",
    "ccm",
    "cf",
    "cfc",
    "cfg",
    "cfm",
    "cfml",
    "chs",
    "cjs",
    "cl",
    "clj",
    "cljc",
    "cljs",
    "cls",
    "cmake",
    "cmakelists.txt",
    "cmd",
    "cnf",
    "cob",
    "coco",
    "coffee",
    "conf",
    "copy",
    "cpp",
    "cppm",
    "cpy",
    "cr",
    "cs",
    "csh",
    "cson",
    "css",
    "csv",
    "cts",
    "ctx",
    "cu",
    "cuh",
    "curry",
    "cxx",
    "cxxm",
    "d",
    "dae",
    "daml",
    "dart",
    "dats",
    "dbm",
    "dcg",
    "ddl",
    "def",
    "dem",
    "desktop",
    "di",
    "diff",
    "do",
    "doh",
    "dot",
    "dox",
    "doxygen",
    "dtd",
    "dtx",
    "e",
    "ebuild",
    "eclass",
    "eex",
    "el",
    "elm",
    "email",
    "eml",
    "emlx",
    "eps",
    "erb",
    "erl",
    "ex",
    "exs",
    "f",
    "f03",
    "f08",
    "f90",
    "f95",
    "fasm",
    "fb2",
    "flex",
    "for",
    "fpp",
    "frag",
    "fs",
    "fsi",
    "fsx",
    "g",
    "gd",
    "gemspec",
    "geom",
    "gi",
    "gleam",
    "glsl",
    "gltf",
    "go",
    "gpr",
    "gradle",
    "graphql",
    "groovy",
    "gs",
    "gvy",
    "h",
    "h++",
    "hX",
    "haml",
    "hamlet",
    "handlebars",
    "hats",
    "hbs",
    "hcc",
    "heex",
    "hh",
    "hpp",
    "hs",
    "htm",
    "html",
    "hulk",
    "hx",
    "hxx",
    "i3",
    "idl",
    "idr",
    "ig",
    "ijs",
    "ijt",
    "ijx",
    "ily",
    "inc",
    "ini",
    "inl",
    "ino",
    "ixx",
    "j2",
    "java",
    "jinja",
    "jinja2",
    "jira",
    "jl",
    "js",
    "json",
    "jsp",
    "jsx",
    "k",
    "kcfg",
    "kdelnk",
    "ksy",
    "kt",
    "kts",
    "l",
    "lbx",
    "lex",
    "lhs",
    "lisp",
    "ll",
    "log",
    "lsp",
    "lst",
    "ltx",
    "lua",
    "ly",
    "lyi",
    "m",
    "m3",
    "m4",
    "mac",
    "markdown",
    "mbox",
    "mbx",
    "md",
    "mediawiki",
    "mermaid",
    "meta",
    "mf",
    "mg",
    "mjs",
    "mk",
    "mkiv",
    "mklx",
    "mkvi",
    "mkxl",
    "ml",
    "mli",
    "mll",
    "mly",
    "mm",
    "mmd",
    "moc",
    "mod",
    "mp",
    "mpp",
    "mps",
    "mts",
    "mustache",
    "nb",
    "nginx",
    "nim",
    "nimble",
    "nims",
    "ninja",
    "nix",
    "nw",
    "octave",
    "odin",
    "org",
    "p",
    "p6",
    "page",
    "pas",
    "patch",
    "pb",
    "pbi",
    "pco",
    "pde",
    "pgf",
    "pike",
    "pl",
    "pl6",
    "pls",
    "pm",
    "pm6",
    "pov",
    "pp",
    "pro",
    "prolog",
    "ps",
    "ps1",
    "pure",
    "purs",
    "py",
    "pyi",
    "pyw",
    "q",
    "qmd",
    "qml",
    "qrc",
    "r",
    "rake",
    "raku",
    "rb",
    "rc",
    "rdf",
    "rej",
    "rhtml",
    "rjs",
    "rkt",
    "rmd",
    "rnc",
    "rng",
    "rockspec",
    "rq",
    "rs",
    "rss",
    "rst",
    "rtf",
    "rxml",
    "s",
    "sage",
    "sas",
    "sass",
    "sats",
    "sbt",
    "scala",
    "scb",
    "sce",
    "sch",
    "scheme",
    "sci",
    "scm",
    "scss",
    "sed",
    "sgml",
    "sh",
    "shtm",
    "shtml",
    "sml",
    "sparql",
    "sqb",
    "sql",
    "ss",
    "stan",
    "sty",
    "sv",
    "svg",
    "svh",
    "swift",
    "tcl",
    "tcs",
    "tcsh",
    "tes",
    "tex",
    "texi",
    "textile",
    "tf",
    "tikz",
    "tk",
    "tla",
    "tmac",
    "toml",
    "ts",
    "txt",
    "typ",
    "ui",
    "v",
    "vb",
    "vert",
    "vhd",
    "vhdl",
    "vl",
    "vs",
    "vue",
    "w",
    "wsdl",
    "xbel",
    "xbl",
    "xml",
    "xsd",
    "xsl",
    "xslt",
    "xspf",
    "xul",
    "y",
    "y++",
    "yaml",
    "yml",
    "ypp",
    "yy",
    "zig",
    "zsh",
];

fn is_known_language(class: &str, definitions: &[CustomSyntaxDefinition]) -> bool {
    let extension = class
        .rsplit_once('.')
        .map_or(class, |(_, extension)| extension);
    LANGUAGE_NAMES
        .binary_search(&class.to_lowercase().as_str())
        .is_ok()
        || LANGUAGE_EXTENSIONS.binary_search(&extension).is_ok()
        || find_custom_syntax(definitions, class).is_some()
}

/// A task-list box at the start of an item, which here may stand alone.
fn task_item(inlines: &[Inline]) -> Option<(bool, &[Inline])> {
    match inlines {
        [Inline::Str(mark)] if mark == "☐" => Some((false, &[])),
        [Inline::Str(mark)] if mark == "☒" => Some((true, &[])),
        _ => shape::task_item(inlines),
    }
}

fn line_ends(count: usize) -> Doc {
    let mut ends = Doc::default();
    (0..count).for_each(|_| ends.push(Node::NewLine));
    ends
}

/// Line ends that are text, except for the last: the end of a container does
/// not drop them.
fn text_line_ends(count: usize) -> Doc {
    cat![Node::Lines("\n".repeat(count)), Node::NewLine]
}

fn is_line_ends(node: &Node) -> bool {
    matches!(node, Node::Lines(lines) if lines.bytes().all(|byte| byte == b'\n'))
}

/// Keep the line ends of a block that has no text as text, except for the
/// last. A blank line before the block would have absorbed them.
fn keep_opening_line_ends(part: Doc) -> Doc {
    let count = part
        .nodes()
        .iter()
        .take_while(|node| **node == Node::NewLine)
        .count();
    let only_line_ends = part.nodes()[count..]
        .iter()
        .all(|node| matches!(node, Node::Blank(_)));
    if count < 2 || !only_line_ends {
        return part;
    }
    let mut kept = text_line_ends(count - 1);
    part.nodes()[count..]
        .iter()
        .for_each(|node| kept.push(node.clone()));
    kept
}

/// The term of a definition list is not wrapped, however long it is.
fn on_one_line(term: &Doc) -> Doc {
    Node::Lines(term.render(None)).into()
}

/// Drop the line ends at the end of raw text, which `Doc::chomp` keeps.
fn without_final_line_ends(mut contents: Doc) -> Doc {
    while let Some(Node::Lines(text)) = contents.nodes_mut().last_mut() {
        text.truncate(text.trim_end_matches('\n').len());
        if !text.is_empty() {
            break;
        }
        contents.nodes_mut().pop();
        contents = contents.chomp();
    }
    contents
}

fn plain_as_paragraphs(blocks: &[Block]) -> Vec<Block> {
    let paragraph = |block: &Block| match block {
        Block::Plain(inlines) => Block::Para(inlines.clone()),
        block => block.clone(),
    };
    blocks.iter().map(paragraph).collect()
}

/// Whether every item starts with plain text, looking into nested lists.
fn is_tight(items: &[Vec<Block>]) -> bool {
    items.iter().all(|item| match item.first() {
        None | Some(Block::Plain(_)) => true,
        Some(Block::BulletList(inner) | Block::OrderedList(_, inner)) => is_tight(inner),
        _ => false,
    })
}

/// The block that writes first, inside of divs and figures around it.
fn opening_block(blocks: &[Block]) -> Option<&Block> {
    match blocks.first() {
        Some(Block::Div(_, inner) | Block::Figure(_, _, inner)) => opening_block(inner),
        first => first,
    }
}

/// Whether a Markua aside or blurb writes first.
fn opens_with_aside(blocks: &[Block]) -> bool {
    match blocks.first() {
        Some(Block::Div(attr, inner)) => {
            attr.classes
                .iter()
                .any(|class| matches!(class.as_str(), "aside" | "blurb"))
                || opens_with_aside(inner)
        }
        Some(Block::Figure(_, _, inner)) => opens_with_aside(inner),
        _ => false,
    }
}

/// Contents beside a mark, where a break before the first block shows.
fn keep_first_break(contents: Doc) -> Doc {
    match contents.nodes().first() {
        Some(Node::Blank(_) | Node::NewLine) => cat![Node::Text(String::new()), contents],
        Some(Node::Lines(raw)) if raw.starts_with('\n') => {
            cat![Node::Text(String::new()), contents]
        }
        // A single line end of raw text leaves the line of the mark and an
        // empty one.
        Some(Node::Lines(raw)) if raw.is_empty() => {
            cat![Node::Text(String::new()), Node::NewLine, contents]
        }
        _ => contents,
    }
}

/// Contents of a block whose mark comes before each of their lines.
fn open_container(contents: Doc, blocks: &[Block]) -> Doc {
    match opening_block(blocks) {
        Some(Block::Table(_)) => {
            cat![Node::Text(String::new()), begin_beside(contents, blocks)]
        }
        _ => keep_first_break(contents),
    }
}

/// The first line of the alert that a div stands for.
fn alert_mark(attr: &Attr) -> String {
    let kind = attr.classes.first().map_or("", String::as_str);
    format!("[!{}]", kind.to_uppercase())
}

/// Contents that continue a line after a list marker: a quote mark is printed
/// beside the marker, while the cells of an indented table start on the next line.
fn begin_beside(mut contents: Doc, blocks: &[Block]) -> Doc {
    let mut marks = String::new();
    let opening = opening_block(blocks);
    let mut first = (blocks.first(), contents.nodes().first());
    loop {
        first = match first {
            (Some(Block::BlockQuote(inner)), Some(Node::Prefixed(prefix, quoted))) => {
                marks.push_str(prefix);
                (inner.first(), quoted.nodes().first())
            }
            (Some(Block::Div(attr, _)), Some(Node::Prefixed(prefix, noted))) if matches!(noted.nodes().first(), Some(Node::Text(mark)) if *mark == alert_mark(attr)) =>
            {
                marks.push_str(prefix);
                (None, None)
            }
            // The mark of an aside is not printed beside another one.
            (Some(Block::Div(_, inner)), Some(Node::Prefixed(prefix, noted)))
                if matches!(prefix.as_str(), "A> " | "B> ") =>
            {
                (inner.first(), noted.nodes().first())
            }
            (Some(Block::Div(_, inner) | Block::Figure(_, _, inner)), node) => {
                (inner.first(), node)
            }
            _ => break,
        };
    }
    // So is the indentation of code, also behind raw blocks that are left out.
    if matches!(contents.nodes().first(), Some(Node::Prefixed(..)))
        && matches!(blocks.first(), Some(Block::RawBlock(..)))
    {
        let written = blocks
            .iter()
            .find(|block| !matches!(block, Block::RawBlock(..)));
        first = (written, contents.nodes().first());
    }
    if let (Some(Block::CodeBlock(_, code)), Some(Node::Prefixed(prefix, _))) = first
        && !code.is_empty()
    {
        marks.push_str(prefix);
    }
    if !marks.is_empty() {
        return cat![marks, contents];
    }
    match (opening, contents.nodes_mut().first()) {
        (Some(Block::Table(_)), Some(Node::Prefixed(_, table)))
            if matches!(table.nodes().first(), Some(Node::Rect(..))) =>
        {
            cat![cr(), contents]
        }
        _ => contents,
    }
}

impl Renderer<'_> {
    /// Render a block sequence, keeping adjacent lists and code apart.
    pub(super) fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        self.blocks_in(blocks, 0..blocks.len())
    }

    /// Render part of a block sequence, with what follows it in view.
    pub(super) fn blocks_in(
        &mut self,
        blocks: &[Block],
        range: std::ops::Range<usize>,
    ) -> Result<Doc, FormatError> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error(format!(
                "block nesting exceeds the writer limit of {MAX_DEPTH}"
            )));
        }
        self.depth += 1;
        let mut out = Doc::default();
        for (index, block) in blocks.iter().enumerate().take(range.end).skip(range.start) {
            let next = blocks.get(index + 1);
            let part = match (block, next) {
                // Text before a list or other block still needs its blank line,
                // except inside an item, where both stay tight.
                (Block::Plain(inlines), Some(next))
                    if (!self.in_list
                        || (self.on("fenced_divs") && matches!(next, Block::Div(..))))
                        && !matches!(next, Block::RawBlock(..)) =>
                {
                    self.paragraph(inlines)?
                }
                // Its line end makes a last line of spaces a blank line.
                (Block::RawBlock(format, raw), Some(next))
                    if self.variant == Variant::CommonMark
                        && is_html(format)
                        && !raw.ends_with('\n')
                        && !matches!(next, Block::RawBlock(..) | Block::Plain(_)) =>
                {
                    self.raw_block(format, &format!("{raw}\n"))
                }
                // Blank lines at the start of code merge with the gap before it.
                (Block::CodeBlock(attr, code), _)
                    if !out.is_empty() && self.variant == Variant::Plain =>
                {
                    self.code_block(attr, code.trim_start_matches('\n'))
                }
                _ => self.block(block)?,
            };
            let part = if index == 0 {
                keep_opening_line_ends(part)
            } else {
                part
            };
            // A blank line would swallow the line ends of an empty raw block.
            let written = part.nodes().iter().any(|node| *node != Node::NewLine);
            // Behind a raw block that ends in blank lines, the line ends of
            // an empty one add to them.
            let after_raw = !written
                && index > 0
                && matches!(&blocks[index - 1], Block::RawBlock(_, raw) if raw.ends_with('\n'));
            // The line ends of an empty raw Markdown block are text: they add to
            // a blank line before them, and no further one follows.
            let literal = self.literal_line_ends(block);
            if let Some(count) = literal {
                // The last one can merge with what follows.
                if count > 1 || matches!(out.nodes().last(), None | Some(Node::Blank(_))) {
                    out.push(Node::Lines("\n".repeat(count - 1)));
                }
                if self.variant == Variant::CommonMark {
                    out.push(blankline());
                } else {
                    out.push(Node::NewLine);
                }
            } else {
                match out.nodes().last() {
                    Some(Node::Blank(blank)) if after_raw && !part.is_empty() => {
                        let blank = blank + part.nodes().len();
                        out.nodes_mut().pop();
                        out.push(Node::Blank(blank));
                    }
                    _ => out.push(part),
                }
            }
            if written
                && matches!(block, Block::RawBlock(format, raw)
                    if !raw.ends_with('\n')
                        && !self.fences_raw(format)
                        && self.variant != Variant::Markua
                        && !(is_html(format)
                            && self.on("markdown_attribute")
                            && ends_in_tag(raw)))
                && next.is_some_and(|next| !matches!(next, Block::RawBlock(..) | Block::Plain(_)))
            {
                // A line end rather than a blank line: it does not absorb the
                // empty lines that code can start with.
                out.push(Node::NewLine);
            }
            if let Some(next) = next
                && self.needs_separator(block, next)
            {
                // The separator is a raw block of its own, which CommonMark
                // ends with a blank line.
                out.push(self.separator());
                if self.variant == Variant::CommonMark {
                    out.push(blankline());
                } else {
                    out.push(Node::NewLine);
                    out.push(Node::NewLine);
                }
            }
        }
        self.depth -= 1;
        Ok(out)
    }

    /// The number of line ends of a raw Markdown block of nothing else.
    fn literal_line_ends(&self, block: &Block) -> Option<usize> {
        match block {
            Block::RawBlock(format, raw)
                if self.variant != Variant::Markua
                    && !raw.is_empty()
                    && raw.trim_matches('\n').is_empty()
                    && is_markdown(format, self.variant) =>
            {
                Some(raw.len())
            }
            _ => None,
        }
    }

    fn needs_separator(&self, block: &Block, next: &Block) -> bool {
        if matches!(self.variant, Variant::Markua | Variant::Plain) {
            return false;
        }
        match (block, next) {
            (Block::BulletList(_), Block::BulletList(_))
            | (Block::OrderedList(..), Block::OrderedList(..))
            | (Block::DefinitionList(_), Block::DefinitionList(_)) => true,
            (
                Block::BulletList(_) | Block::OrderedList(..) | Block::DefinitionList(_),
                Block::CodeBlock(attr, _),
            ) => self.indents_code(attr),
            _ => false,
        }
    }

    fn separator(&self) -> Doc {
        text(if self.on("raw_html") {
            "<!-- -->"
        } else {
            "&nbsp;"
        })
    }

    fn block(&mut self, block: &Block) -> Result<Doc, FormatError> {
        Ok(match block {
            Block::Plain(inlines) => cat![self.lead(inlines)?, cr()],
            Block::Para(inlines) => self.paragraph(inlines)?,
            Block::LineBlock(lines) => self.line_block(lines)?,
            Block::CodeBlock(attr, code) => self.code_block(attr, code),
            Block::RawBlock(format, raw) => self.raw_block(format, raw),
            Block::BlockQuote(inner) => {
                let contents = self.blocks(inner)?;
                // In literate Haskell a mark in the first column starts code.
                let mark = if self.on("literate_haskell") {
                    " > "
                } else if self.variant == Variant::Plain {
                    "  "
                } else {
                    "> "
                };
                let contents = contents.chomp();
                if contents.is_empty() {
                    return Ok(cat![mark, blankline()]);
                }
                let opens_plain_blank = self.variant == Variant::Plain
                    && matches!(
                        inner.first(),
                        Some(Block::CodeBlock(_, code))
                            if code.starts_with('\n') && !code.trim_matches('\n').is_empty()
                    );
                let opens_header = self.variant == Variant::Markua
                    && matches!(
                        opening_block(inner),
                        Some(Block::Header(_, attr, _)) if is_empty_attr(attr)
                    );
                let opens_blank = matches!(inner.first(), Some(Block::CodeBlock(..)))
                    && self.variant == Variant::Markua;
                let opens_aside = self.variant == Variant::Markua && opens_with_aside(inner);
                let opens_conditional_break = matches!(contents.nodes().first(), Some(Node::Cr));
                let opens_line_ends = contents.nodes().first().is_some_and(is_line_ends);
                let contents = if opens_plain_blank {
                    cat![Node::Text(String::new()), contents]
                } else if opens_line_ends {
                    keep_first_break(contents)
                } else if opens_header {
                    cat![Node::Text(String::new()), Node::NewLine, contents]
                } else if opens_aside {
                    // Its mark shows from the second line on.
                    cat![Node::Text(String::new()), begin_beside(contents, inner)]
                } else if opens_blank {
                    cat![Node::Text(String::new()), contents]
                } else if opens_conditional_break {
                    // The conditional break is visible behind the mark.
                    cat![Node::Text(String::new()), Node::NewLine, contents]
                } else {
                    open_container(contents, inner)
                };
                cat![prefixed(mark, contents), blankline()]
            }
            Block::BulletList(items) => self.bullet_list(items)?,
            Block::OrderedList(attributes, items) => self.ordered_list(*attributes, items)?,
            Block::DefinitionList(items) => self.definition_list(items)?,
            Block::Header(level, attr, inlines) => self.header(*level, attr, inlines)?,
            Block::HorizontalRule => {
                let rule = if self.variant == Variant::Markua {
                    "* * *".to_owned()
                } else {
                    "-".repeat(self.options.columns.max(3))
                };
                cat![blankline(), rule, blankline()]
            }
            Block::Table(table) => self.table(table)?,
            Block::Figure(attr, caption, content) => self.figure(attr, caption, content)?,
            Block::Div(attr, inner) => self.div(attr, inner)?,
        })
    }

    fn paragraph(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        Ok(cat![self.lead(inlines)?, blankline()])
    }

    /// Inlines that start a line, escaped so they do not read as a block.
    fn lead(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let contents = self.unspaced_lead(inlines)?;
        let after_space = matches!(inlines.first(), Some(Inline::Space | Inline::SoftBreak));
        // The space shows as a line end before a word that is too long for the line.
        Ok(
            if self.variant == Variant::Markua && after_space && !contents.is_empty() {
                cat![space(), contents]
            } else {
                contents
            },
        )
    }

    /// Like [`Self::lead`], but Markua drops a space at the start.
    fn unspaced_lead(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        if self.variant == Variant::Plain {
            return self.inlines(inlines);
        }
        let blank = |inline: &&Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
        let leading = inlines.iter().take_while(blank).count();
        let outer = self.lead_depth.replace(self.depth + 1);
        let paragraph_inlines = &inlines[leading..];
        let hash_period = leading == 0
            && self.variant != Variant::Markua
            && matches!(
                paragraph_inlines.first(),
                Some(Inline::Str(source))
                    if source == "#."
                        && paragraph_inlines.get(1).is_none_or(|next| {
                            matches!(next, Inline::Space | Inline::SoftBreak | Inline::LineBreak)
                        })
            );
        let contents = (|| -> Result<Doc, FormatError> {
            if hash_period {
                let mut contents = text(&escape::escape_marker("#."));
                contents.push(self.inlines(&paragraph_inlines[1..])?);
                Ok(contents)
            } else {
                self.inlines(paragraph_inlines)
            }
        })();
        self.lead_depth = outer;
        let mut contents = contents?;
        if matches!(
            paragraph_inlines.first(),
            Some(Inline::RawInline(format, raw)) if self.raw_inline(format, raw).is_empty()
        ) {
            return Ok(contents);
        }
        // Only a mark in the first inline is escaped, so not one behind a space
        // or an empty string. The space itself shows only before a list marker that
        // more text follows.
        let empty = |inline: &&Inline| matches!(inline, Inline::Str(text) if text.is_empty());
        let start = inlines
            .iter()
            .take_while(|inline| blank(inline) || empty(inline))
            .count();
        if self.variant != Variant::Markua && start > 0 {
            let marker = leading > 0
                && inlines
                    .get(start)
                    .is_some_and(|inline| super::inlines::reads_as_marker(inline, false))
                && inlines.get(start + 1).is_some_and(|inline| blank(&inline));
            return Ok(if marker {
                cat![text(" "), contents]
            } else if leading > 0 {
                cat![space(), contents]
            } else {
                contents
            });
        }
        let first_line = contents.render(None);
        let first_line = first_line.split('\n').next().unwrap_or_default();
        let starts_block_marker = {
            let mut chars = first_line.chars();
            let first = chars.next();
            let alone = chars.next().is_none_or(|ch| ch == ' ');
            alone && first.is_some_and(|first| self.starts_block(&first.to_string()))
        };
        // Pandoc looks for a block marker in text only, not in what a formula, a
        // citation or a span starts with.
        if !matches!(paragraph_inlines.first(), Some(Inline::Str(_)))
            && (escape::ordered_marker_length(first_line).is_some() || starts_block_marker)
        {
            return Ok(contents);
        }
        let marker = escape::ordered_marker_length(first_line);
        let keep_markua_csl_marker = self.variant == Variant::Markua
            && marker.is_some_and(|length| {
                first_line.len() == length && csl_block_after_bare_marker(paragraph_inlines, length)
            });
        let markua_separator = self.variant == Variant::Markua
            && leading == 0
            && matches!(paragraph_inlines.first(), Some(Inline::Str(marker)) if marker == "#.")
            && matches!(
                paragraph_inlines.get(1),
                Some(Inline::Space | Inline::SoftBreak)
            )
            && paragraph_inlines[2..].iter().any(|inline| match inline {
                Inline::Space | Inline::SoftBreak => false,
                Inline::Str(text) => !text.is_empty(),
                _ => true,
            });
        let script_starts_with_break = matches!(
            inlines[leading..].get(1),
            Some(Inline::Superscript(inner) | Inline::Subscript(inner))
                if matches!(inner.first(), Some(Inline::Space | Inline::SoftBreak | Inline::LineBreak))
        );
        if let Some(length) = marker {
            let split_marker = matches!(
                paragraph_inlines.first(),
                Some(Inline::Str(first)) if first.len() < length
            );
            if split_marker {
                return Ok(contents);
            }
            if self.variant == Variant::Markua {
                if keep_markua_csl_marker {
                    return Ok(contents);
                }
                if !script_starts_with_break {
                    escape::drop_text(&mut contents, length);
                    contents.trim_start();
                }
                if markua_separator {
                    let separator = if matches!(paragraph_inlines.get(1), Some(Inline::SoftBreak))
                        && self.options.wrap == WrapMode::Preserve
                    {
                        cr()
                    } else {
                        space()
                    };
                    contents = cat![separator, contents];
                }
            } else {
                let escaped = escape::escape_marker(&first_line[..length]);
                escape::drop_text(&mut contents, length);
                contents = cat![escaped, contents];
            }
        } else if self.variant != Variant::Markua {
            let mut chars = first_line.chars();
            let first = chars.next();
            let alone = chars.next().is_none_or(|ch| ch == ' ');
            if alone && first.is_some_and(|first| self.starts_block(&first.to_string())) {
                contents = cat!["\\", contents];
            }
        }
        Ok(contents)
    }

    /// Whether a mark standing alone at the start of a line would open a block.
    pub(super) fn starts_block(&self, mark: &str) -> bool {
        self.variant != Variant::Markua
            && match mark {
                "+" | "-" | "#" => true,
                "%" => self.on("pandoc_title_block") && self.on("all_symbols_escapable"),
                _ => false,
            }
    }

    fn line_block(&mut self, lines: &[Vec<Inline>]) -> Result<Doc, FormatError> {
        if lines.is_empty() {
            return Ok(Doc::default());
        }
        if self.on("line_blocks") && self.variant != Variant::Plain {
            let mut out = Doc::default();
            for line in lines {
                let contents = self.inlines(line)?;
                out.push(if contents.is_empty() {
                    cat!["| ", cr()]
                } else {
                    cat![hang(2, "| ", contents), cr()]
                });
            }
            return Ok(cat![out, blankline()]);
        }
        if self.variant == Variant::Plain {
            let mut out = Doc::default();
            for line in lines {
                let contents = self.inlines(line)?;
                out.push(if contents.is_empty() {
                    blankline()
                } else {
                    cat![contents, cr()]
                });
            }
            return Ok(cat![out, blankline()]);
        }
        let mut inlines = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                inlines.push(Inline::LineBreak);
            }
            inlines.extend(line.iter().cloned());
        }
        let contents = self.inlines(&inlines)?;
        Ok(cat![contents, blankline()])
    }

    // Code and raw blocks

    pub(super) fn indents_code(&self, attr: &Attr) -> bool {
        self.variant != Variant::Markua
            && (is_empty_attr(attr)
                || !(self.variant == Variant::CommonMark
                    || self.on("backtick_code_blocks")
                    || self.on("fenced_code_blocks")))
    }

    fn code_block(&mut self, attr: &Attr, code: &str) -> Doc {
        let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
        if self.on("literate_haskell") && has_class("haskell") && has_class("literate") {
            return cat![prefixed("> ", text(code)), blankline()];
        }
        if self.indents_code(attr) {
            let sanitized;
            let code = if self.variant == Variant::Plain {
                sanitized = sanitize_terminal_text(code);
                &sanitized
            } else {
                code
            };
            // A blank line before the block absorbs its leading empty lines.
            let length = code.len();
            let code = code.trim_end_matches('\n');
            let line_ends = length - code.len();
            let mut out = Doc::default();
            if code.is_empty() {
                (0..line_ends).for_each(|_| out.push(Node::NewLine));
                return cat![out, blankline()];
            }
            let indent = " ".repeat(self.tab_stop());
            for (index, line) in code.split('\n').enumerate() {
                if index > 0 {
                    out.push(Node::NewLine);
                }
                if !line.is_empty() {
                    out.push(format!("{indent}{line}"));
                }
            }
            // The indentation drops two of the line ends; the others are text.
            if line_ends > 2 {
                out.push(Node::Lines("\n".repeat(line_ends - 1)));
            }
            return cat![out, blankline()];
        }
        let mark = if self.variant != Variant::CommonMark
            && self.variant != Variant::Markua
            && !self.on("backtick_code_blocks")
        {
            '~'
        } else {
            '`'
        };
        let run = code
            .lines()
            .map(|line| {
                let line = line.trim();
                if line.chars().all(|ch| ch == mark) {
                    line.len()
                } else {
                    0
                }
            })
            .max()
            .unwrap_or(0);
        let fence = mark.to_string().repeat(3.max(run + 1));
        let (before, info) = if self.variant == Variant::Markua {
            (
                cat![blankline(), self.markua_attr(attr), cr()],
                String::new(),
            )
        } else {
            (Doc::default(), self.fence_info(attr))
        };
        let mut out = cat![before, fence.as_str(), info, cr()];
        if !code.is_empty() {
            out.push(text(code));
            out.push(cr());
        }
        cat![out, fence, blankline()]
    }

    fn fence_info(&self, attr: &Attr) -> String {
        if self.on("fenced_code_attributes") || self.on("attributes") {
            return match (attr.classes.as_slice(), attr.identifier.is_empty()) {
                ([class], true) if attr.key_values.is_empty() => format!(" {class}"),
                _ => format!(
                    " {}",
                    escape::attributes(attr, &self.options.identifier_prefix)
                ),
            };
        }
        let definitions = &self.options.syntax_definition;
        let mut classes = attr.classes.iter();
        match classes.find(|class| is_known_language(class, definitions)) {
            Some(language) => format!(" {language}"),
            None => attr.classes.first().cloned().unwrap_or_default(),
        }
    }

    /// Whether raw content is kept only through the `raw_attribute` syntax.
    fn fences_raw(&self, format: &str) -> bool {
        self.on("raw_attribute")
            && !is_markdown(format, self.variant)
            && !(is_html(format) && self.keeps_html_blocks())
            && !(is_tex(format) && self.on("raw_tex"))
    }

    fn keeps_html_blocks(&self) -> bool {
        self.variant == Variant::CommonMark || self.on("raw_html") || self.on("markdown_attribute")
    }

    fn raw_block(&mut self, format: &str, raw: &str) -> Doc {
        let content = raw.trim_end_matches('\n');
        let newlines = raw.len() - content.len();
        if self.variant == Variant::Markua {
            return if format == "markua" {
                cat![text(content), cr()]
            } else {
                Doc::default()
            };
        }
        // A raw block without text is nothing but its line ends and one more.
        if content.is_empty()
            && self.variant != Variant::CommonMark
            && (is_markdown(format, self.variant) && raw.is_empty()
                || is_html(format) && self.keeps_html_blocks()
                || is_tex(format) && self.on("raw_tex"))
        {
            return line_ends(newlines + 1);
        }
        // Without text, it still keeps the line ends around it from merging.
        let kept = |content: Doc| {
            if raw.is_empty() || !content.is_empty() {
                content
            } else {
                Node::NewLine.into()
            }
        };
        let end = match newlines {
            _ if self.variant == Variant::CommonMark => blankline(),
            0 => cr(),
            // They are text, so line ends that code starts with add to them.
            count => text_line_ends(count),
        };
        if is_markdown(format, self.variant) {
            let commonmark = self.variant == Variant::CommonMark;
            // From the third line end on they are text: all but the last stay
            // at the end of a container and of the document.
            if newlines > 2 {
                let last = if commonmark {
                    blankline()
                } else {
                    line_ends(1)
                };
                return cat![Node::Lines(raw[..raw.len() - 1].to_owned()), last];
            }
            let end = match newlines {
                0 => end,
                // Text that ends in a blank line needs no other one.
                count if commonmark => blanklines(count.saturating_sub(2).max(1)),
                count => line_ends(count.max(2)),
            };
            // A line end at its start is text, which no blank line before it absorbs.
            let contents = if content.starts_with('\n') {
                Node::Lines(content.to_owned()).into()
            } else {
                text(content)
            };
            return cat![kept(contents), end];
        }
        if is_html(format) && self.keeps_html_blocks() {
            // CommonMark writes a trailing blank line as a reference.
            let ends_in_blank_line = newlines > 1
                || newlines == 1
                    && content
                        .trim_end_matches(|ch: char| ch.is_whitespace() && ch != '\n')
                        .ends_with('\n');
            let raw = if self.variant == Variant::CommonMark && ends_in_blank_line {
                raw.to_owned()
            } else {
                content.to_owned()
            };
            let end = if self.on("markdown_attribute") && ends_in_tag(&raw) {
                cr()
            } else {
                end
            };
            let raw = if self.on("markdown_attribute") {
                with_markdown_attribute(&raw)
            } else {
                raw
            };
            return cat![kept(self.html_block(&raw)), end];
        }
        if is_tex(format) && self.on("raw_tex") {
            return cat![kept(text(content)), end];
        }
        if self.on("raw_attribute") {
            let fence = "`".repeat(3.max(longest_run(content, '`') + 1));
            let trailing = if content.is_empty() && newlines > 0 {
                blanklines(newlines)
            } else if newlines > 1 {
                blanklines(newlines - 1)
            } else {
                cr()
            };
            return cat![
                format!("{fence}{{={format}}}"),
                cr(),
                text(content),
                trailing,
                fence,
                cr(),
            ];
        }
        Doc::default()
    }

    // Lists

    fn bullet_list(&mut self, items: &[Vec<Block>]) -> Result<Doc, FormatError> {
        let marker = if self.variant == Variant::Markua {
            "* ".to_owned()
        } else if self.on("four_space_rule") {
            format!("-{}", " ".repeat(self.tab_stop().saturating_sub(1).max(1)))
        } else {
            "- ".to_owned()
        };
        let tight = is_tight(items);
        let mut out = Doc::default();
        for item in items {
            let contents = self.item(item)?;
            out.push(self.list_item(&marker, item, contents, tight));
        }
        Ok(cat![out, blankline()])
    }

    fn item(&mut self, item: &[Block]) -> Result<Doc, FormatError> {
        let outer = std::mem::replace(&mut self.in_list, true);
        let task = self
            .on("task_lists")
            .then(|| match item.first() {
                Some(Block::Plain(inlines) | Block::Para(inlines)) => task_item(inlines),
                _ => None,
            })
            .flatten();
        let contents = if let Some((done, rest)) = task {
            let mut blocks = item.to_vec();
            if let Some(Block::Plain(inlines) | Block::Para(inlines)) = blocks.first_mut() {
                *inlines = rest.to_vec();
            }
            cat![
                // Pandoc leaves out the box in plain text.
                match done {
                    _ if self.variant == Variant::Plain => "",
                    true => "[x]",
                    false => "[ ]",
                },
                space(),
                self.blocks(&blocks)?
            ]
        } else {
            self.blocks(item)?
        };
        self.in_list = outer;
        Ok(contents)
    }

    fn list_item(&self, marker: &str, item: &[Block], contents: Doc, tight: bool) -> Doc {
        let contents = contents.chomp();
        // Markua puts attributes and fences on a line of their own.
        let contents = if self.variant == Variant::Plain {
            match opening_block(item) {
                Some(Block::DefinitionList(_)) => contents,
                _ => begin_beside(contents, item),
            }
        } else if self.variant == Variant::Markua {
            match opening_block(item) {
                Some(Block::Header(_, attr, _)) if is_empty_attr(attr) => cat![cr(), contents],
                Some(Block::BlockQuote(_)) => begin_beside(contents, item),
                _ => contents,
            }
        } else {
            begin_beside(contents, item)
        };
        // The four-space rule indents bullet lists through their markers.
        let indent = if self.on("four_space_rule") && !marker.starts_with('-') {
            self.tab_stop()
        } else {
            marker.len()
        };
        cat![
            hang(indent, marker, keep_first_break(contents)),
            if tight { cr() } else { blankline() },
        ]
    }

    fn ordered_list(
        &mut self,
        attributes: ListAttributes,
        items: &[Vec<Block>],
    ) -> Result<Doc, FormatError> {
        let markua = self.variant == Variant::Markua;
        let commonmark = self.variant == Variant::CommonMark;
        let fancy = self.on("fancy_lists") || markua;
        let attributes = ListAttributes {
            start: if self.on("startnum") || commonmark || markua {
                attributes.start
            } else {
                1
            },
            style: if fancy {
                attributes.style
            } else {
                ListNumberStyle::Decimal
            },
            delimiter: match attributes.delimiter {
                delimiter if self.on("fancy_lists") => delimiter,
                ListNumberDelimiter::OneParen | ListNumberDelimiter::TwoParens
                    if commonmark || markua =>
                {
                    ListNumberDelimiter::OneParen
                }
                _ => ListNumberDelimiter::Period,
            },
        };
        let tight = is_tight(items);
        let mut out = Doc::default();
        for (marker, item) in shape::list_markers(attributes, items.len())
            .into_iter()
            .zip(items)
        {
            // Only one space goes before code, which can be indented.
            let opens_code = matches!(item.first(), Some(Block::CodeBlock(..)));
            let gap = if markua || opens_code {
                1
            } else {
                self.tab_stop().saturating_sub(marker.len()).max(1)
            };
            let marker = format!("{marker}{}", " ".repeat(gap));
            let contents = self.item(item)?;
            out.push(self.list_item(&marker, item, contents, tight));
        }
        Ok(cat![out, blankline()])
    }

    fn definition_list(
        &mut self,
        items: &[(Vec<Inline>, Vec<Vec<Block>>)],
    ) -> Result<Doc, FormatError> {
        let native = self.on("definition_lists") || self.variant == Variant::Markua;
        let outer = std::mem::replace(&mut self.in_list, true);
        let mut out = Doc::default();
        for (term, definitions) in items {
            let leading_softbreak = self.options.wrap == WrapMode::Preserve
                && matches!(term.first(), Some(Inline::SoftBreak))
                && (matches!(term.get(1), Some(Inline::Space))
                    || matches!(term.get(1), Some(Inline::Str(text)) if !text.is_empty()));
            let term_inlines = if leading_softbreak {
                &term[1..]
            } else {
                term.as_slice()
            };
            let plain = self.variant == Variant::Plain;
            let trailing_space_before_dropped_raw = plain
                && matches!(
                    term.as_slice(),
                    [.., Inline::Space | Inline::SoftBreak, Inline::RawInline(format, raw)]
                        if self.raw_inline(format, raw).is_empty()
                );
            // A preserved line end is not a space.
            let preserve = self.options.wrap == WrapMode::Preserve;
            let blanks = term_inlines
                .iter()
                .skip_while(|inline| preserve && matches!(inline, Inline::SoftBreak))
                .take_while(|inline| {
                    matches!(inline, Inline::Space)
                        || !preserve && matches!(inline, Inline::SoftBreak)
                })
                .count();
            // Markua drops a list marker, but not the space behind it.
            let after_marker = match term_inlines {
                [Inline::Str(marker), Inline::Space, rest @ ..]
                    if self.variant == Variant::Markua
                        && escape::ordered_marker_length(marker) == Some(marker.len()) =>
                {
                    Some(rest)
                }
                _ => None,
            };
            let mut label = if let Some(rest) = after_marker {
                cat![text(" "), self.inlines(rest)?]
            } else if trailing_space_before_dropped_raw {
                let mut label = self.inlines(&term_inlines[..term_inlines.len() - 2])?;
                label.push(crate::layout::text(" "));
                label
            } else if blanks > 0 && (native || blanks < term_inlines.len()) {
                // The space before the text stays, and so does the text.
                cat![
                    text(&" ".repeat(blanks)),
                    self.inlines(&term_inlines[blanks..])?
                ]
            } else if matches!(term_inlines.first(), Some(Inline::Span(attr, _)) if *attr == Attr::empty())
            {
                self.inlines(term_inlines)?
            } else {
                self.lead(term_inlines)?
            };
            if native {
                label.keep_trailing_spaces();
                let tight = matches!(
                    definitions.first().and_then(|blocks| blocks.first()),
                    Some(Block::Plain(_))
                );
                let mark = if plain { " " } else { ":" };
                let width = if self.on("four_space_rule") {
                    self.tab_stop().max(2)
                } else {
                    2
                };
                let mark = format!("{mark}{}", " ".repeat(width - 1));
                out.push(on_one_line(&label));
                out.push(if tight { cr() } else { blankline() });
                for definition in definitions {
                    let contents = self.blocks(definition)?.chomp();
                    let opens_header = self.variant == Variant::Markua
                        && matches!(opening_block(definition), Some(Block::Header(_, attr, _)) if is_empty_attr(attr));
                    let contents = if opens_header {
                        cat![cr(), contents]
                    } else {
                        contents
                    };
                    out.push(if plain && contents.is_empty() {
                        Doc::from(mark.as_str())
                    } else if plain {
                        nest(width, open_container(contents, definition))
                    } else {
                        let contents = begin_beside(contents, definition);
                        let opens_line_end = matches!(
                            contents.nodes().first(),
                            Some(Node::Lines(raw)) if raw.is_empty()
                        );
                        hang(
                            width,
                            mark.as_str(),
                            if opens_line_end {
                                keep_first_break(contents)
                            } else {
                                contents
                            },
                        )
                    });
                    out.push(if tight { cr() } else { blankline() });
                }
                out.push(blankline());
            } else {
                out.push(cat![on_one_line(&label.chomp()), "  ", Node::NewLine]);
                for definition in definitions.iter().filter(|blocks| !blocks.is_empty()) {
                    let mut contents = self.blocks(&plain_as_paragraphs(definition))?;
                    // The line end after the term takes in the first one of raw text.
                    if let Some(Node::Lines(raw)) = contents.nodes_mut().first_mut()
                        && raw.starts_with('\n')
                        && definition
                            .first()
                            .is_some_and(|first| self.literal_line_ends(first).is_some())
                    {
                        raw.remove(0);
                    }
                    out.push(
                        if matches!(definition.first(), Some(Block::CodeBlock(..))) {
                            contents.nestle()
                        } else {
                            contents
                        },
                    );
                    out.push(blankline());
                }
                out.push(blankline());
            }
        }
        self.in_list = outer;
        let before = if native { blankline() } else { Doc::default() };
        Ok(cat![before, out, blankline()])
    }

    // Headings

    fn header(&mut self, level: i64, attr: &Attr, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let missing_level = level <= 0;
        let level = usize::try_from(level).unwrap_or(1).clamp(1, 1024);
        if self.variant == Variant::Plain {
            return self.plain_header(level, inlines);
        }
        let automatic = self.automatic_identifier(inlines, &attr.identifier);
        let keeps_breaks =
            self.variant == Variant::CommonMark && shape::contains_line_break(inlines);
        let flattened;
        let inlines = if keeps_breaks {
            inlines
        } else {
            flattened = shape::without_breaks(inlines);
            &flattened
        };
        let contents = self.inlines(inlines)?.nowrap();
        let setext = level < 3 && self.options.markup.setext_headings;
        let plain = attr.classes.is_empty() && attr.key_values.is_empty();
        let implied = plain && automatic;
        let suffix = if self.variant == Variant::Markua && setext {
            escape::markua_attributes(attr, &self.options.identifier_prefix)
        } else if is_empty_attr(attr) || implied || self.variant == Variant::Markua {
            String::new()
        } else if self.on("mmd_header_identifiers") {
            format!(" [{}]", attr.identifier)
        } else if self.on("header_attributes") || self.on("attributes") {
            format!(
                " {}",
                escape::attributes(attr, &self.options.identifier_prefix)
            )
        } else {
            String::new()
        };
        if !missing_level && (level < 3 && keeps_breaks || setext) {
            let mark = if level == 1 { "=" } else { "-" };
            let width = contents.offset();
            return Ok(cat![
                contents,
                suffix,
                cr(),
                mark.repeat(width),
                blankline()
            ]);
        }
        let before = if self.variant == Variant::Markua && !is_empty_attr(attr) {
            cat![self.markua_attr(attr), cr()]
        } else {
            Doc::default()
        };
        if self.on("literate_haskell") {
            // A `#` in the first column is not literate Haskell.
            self.warn_of_literate_heading(level, &contents);
            return Ok(cat![contents, blankline()]);
        }
        Ok(cat![
            before,
            "#".repeat(if missing_level { 0 } else { level }),
            " ",
            contents,
            suffix,
            blankline(),
        ])
    }

    fn plain_header(&mut self, level: usize, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let inlines = shape::without_breaks(inlines);
        let gutenberg = self.on("gutenberg");
        let contents = if gutenberg && level == 1 {
            self.in_capitals(&inlines)?
        } else {
            self.inlines(&inlines)?
        };
        let contents = contents.nowrap();
        if gutenberg && level < 3 {
            return Ok(cat![blanklines(4 - level), contents, blanklines(3 - level)]);
        }
        if contents.is_empty() {
            return Ok(blankline());
        }
        if self.on("literate_haskell") {
            self.warn_of_literate_heading(level, &contents);
        }
        Ok(cat![contents, blankline()])
    }

    fn warn_of_literate_heading(&mut self, level: usize, contents: &Doc) {
        let advice = if level < 3 {
            " Consider using --markdown-headings=setext."
        } else {
            ""
        };
        self.context.warn(
            DiagnosticCode::HeadingFallback(level),
            format!(
                "Rendering heading '{}' as a paragraph.\n  ATX headings cannot be used in \
                 literate Haskell, because '#' is not\n  allowed in column 1.{advice}",
                contents.render(None)
            ),
            None,
        );
    }

    // Figures and divs

    fn figure(
        &mut self,
        attr: &Attr,
        caption: &Caption,
        content: &[Block],
    ) -> Result<Doc, FormatError> {
        let keeps_attributes = self.on("link_attributes");
        if let [Block::Plain(inlines)] = content
            && let [Inline::Image(image, alt, target)] = inlines.as_slice()
            && self.on("implicit_figures")
            && self.variant != Variant::Markua
            && image.identifier.is_empty()
            && attr.classes.is_empty()
            && attr.key_values.is_empty()
            // As in Pandoc, a longer caption is squeezed into one label.
            && let label = crate::wiki::blocks_to_inlines(&caption.long)
            && let label_text = shape::stringify(&label)
            && let caption_text = stringify_blocks(&caption.long)
            // A stated alternative text that says nothing new does not count.
            && let image = (Attr {
                key_values: image
                    .key_values
                    .iter()
                    .filter(|(key, value)| {
                        key != "alt" || !value.is_empty() && value != caption_text.trim()
                    })
                    .cloned()
                    .collect(),
                ..image.clone()
            })
            && (keeps_attributes || (attr.identifier.is_empty() && is_empty_attr(&image)))
        {
            let mut combined = Attr {
                identifier: attr.identifier.clone(),
                ..image.clone()
            };
            let alt_text = shape::stringify(alt);
            let stated = combined.key_values.iter().any(|(key, _)| key == "alt");
            if !stated && !alt.is_empty() && alt_text != label_text {
                combined.key_values.insert(0, ("alt".into(), alt_text));
            }
            let mut target = target.clone();
            if let Some(title) = target.title.strip_prefix("fig:") {
                target.title = title.to_owned();
            }
            if is_empty_attr(&combined) || keeps_attributes || !self.on("raw_html") {
                let image = self.image(&combined, &label, &target)?;
                return Ok(cat![image, blankline()]);
            }
            // The caption is lost where only the image itself can be written.
            let inline = Inline::Image(combined, label, target);
            let html = html::inline(&inline, self.options, self.context)?;
            return Ok(cat![self.html_block(&html), blankline()]);
        }
        if self.on("raw_html") && self.variant != Variant::Markua {
            let figure = Block::Figure(attr.clone(), caption.clone(), content.to_vec());
            let html = html::block(&figure, self.options, self.context)?;
            return Ok(cat![text(&html), blankline()]);
        }
        let mut blocks = if self.in_list {
            content.to_vec()
        } else {
            plain_as_paragraphs(content)
        };
        let class = |name: &str| Attr {
            classes: vec![name.to_owned()],
            ..Attr::empty()
        };
        // The caption is lost where nothing would tell it from the text.
        let marks_divs = self.on("fenced_divs") || self.on("native_divs");
        if self.on("implicit_figures") && !marks_divs && self.variant != Variant::Markua {
            return self.blocks(&blocks);
        }
        if !caption.long.is_empty() {
            blocks.push(Block::Div(class("caption"), caption.long.clone()));
        }
        let mut attr = attr.clone();
        attr.classes.insert(0, "figure".to_owned());
        self.div(&attr, &blocks)
    }

    /// `> [!NOTE]` for a div shaped like the one readers make of an alert.
    fn alert(&mut self, attr: &Attr, inner: &[Block]) -> Result<Option<Doc>, FormatError> {
        let kind = attr.classes.first().map_or("", String::as_str);
        let Some((Block::Div(title, _), body)) = inner.split_first() else {
            return Ok(None);
        };
        if !self.on("alerts")
            || !matches!(kind, "note" | "tip" | "important" | "warning" | "caution")
            || title.classes != ["title"]
        {
            return Ok(None);
        }
        let mark = alert_mark(attr);
        let contents = self.blocks(body)?.chomp();
        Ok(Some(cat![
            prefixed("> ", cat![mark, cr(), contents]),
            blankline(),
        ]))
    }

    fn div(&mut self, attr: &Attr, inner: &[Block]) -> Result<Doc, FormatError> {
        if let Some(alert) = self.alert(attr, inner)? {
            return Ok(alert);
        }
        let contents = self.blocks(inner)?;
        if matches!(self.variant, Variant::CommonMark | Variant::Markdown)
            && attr.classes.iter().any(|class| class == "sourceCode")
            && matches!(inner, [Block::CodeBlock(..)])
        {
            return Ok(cat![contents.chomp(), blankline()]);
        }
        if self.variant == Variant::Markua {
            let marker = if attr.classes.iter().any(|class| class == "blurb") {
                "B> "
            } else if attr.classes.iter().any(|class| class == "aside") {
                "A> "
            } else {
                return Ok(cat![contents.chomp(), blankline()]);
            };
            let contents = contents.chomp();
            return Ok(cat![prefixed(marker, contents), blankline()]);
        }
        let mut unchomped = contents.clone();
        if self.on("fenced_divs") {
            let contents = match self.without_last_line_ends(inner, &contents) {
                Some(contents) => contents,
                None => without_final_line_ends(contents.chomp()),
            };
            let fence = ":".repeat(3 + div_count(inner, MAX_DEPTH));
            let info = match (attr.classes.as_slice(), attr.identifier.is_empty()) {
                ([class], true)
                    if attr.key_values.is_empty()
                        && matches!(self.variant, Variant::Markdown | Variant::Plain)
                        && !class.contains(char::is_whitespace) =>
                {
                    class.clone()
                }
                _ => escape::attributes(attr, &self.options.identifier_prefix),
            };
            return Ok(cat![
                format!("{fence} {info}"),
                cr(),
                contents,
                cr(),
                fence,
                blankline(),
            ]);
        }
        let native = self.on("native_divs")
            || (self.on("markdown_in_html_blocks")
                && self.on("raw_html")
                && self.variant != Variant::Plain);
        let tagged = native
            || (self.on("raw_html")
                && (self.variant == Variant::CommonMark || self.on("markdown_attribute")));
        if tagged {
            // The blank line after the tag absorbs line ends without text.
            if unchomped.nodes().first().is_some_and(is_line_ends)
                && inner
                    .first()
                    .and_then(|first| self.literal_line_ends(first))
                    .is_none()
            {
                unchomped.nodes_mut().remove(0);
            }
            let open = html::open_tag_doc("div", attr, !native && self.on("markdown_attribute"));
            return Ok(cat![
                open,
                blankline(),
                unchomped,
                blankline(),
                "</div>",
                blankline(),
            ]);
        }
        let unmarked = if self.variant == Variant::Plain {
            unchomped
        } else if inner
            .last()
            .is_some_and(|last| self.literal_line_ends(last).is_some())
        {
            // The last line end can merge with the blank line after the Div.
            let mut contents = contents;
            let mut count = 0;
            while contents.nodes().last() == Some(&Node::NewLine) {
                contents.nodes_mut().pop();
                count += 1;
            }
            if count > 1 {
                contents.push(Node::Lines("\n".repeat(count - 1)));
            }
            return Ok(cat![contents, blankline()]);
        } else {
            contents.chomp()
        };
        Ok(cat![unmarked, blankline()])
    }

    /// The contents of a Div that ends in a raw block of nothing but line ends:
    /// only those of that block are dropped.
    fn without_last_line_ends(&self, blocks: &[Block], contents: &Doc) -> Option<Doc> {
        self.literal_line_ends(blocks.last()?)?;
        let mut contents = contents.clone();
        contents.nodes_mut().pop();
        if contents.nodes().last().is_some_and(is_line_ends) {
            contents.nodes_mut().pop();
        }
        Some(contents)
    }

    // Notes

    /// Render collected notes; notes found while rendering join the queue.
    pub(super) fn notes(&mut self) -> Result<Doc, FormatError> {
        let mut out = Doc::default();
        while let Some(note) = self.notes.get(self.written_notes).cloned() {
            self.written_notes += 1;
            let index = self.written_notes;
            let prefix = &self.options.identifier_prefix;
            let contents = self.blocks(&note)?.chomp();
            let starts_with_text =
                matches!(note.first(), None | Some(Block::Plain(_) | Block::Para(_)));
            let gap = if note.is_empty() {
                Doc::default()
            } else if starts_with_text {
                // Pandoc fills up to the tab stop as if all markers were `[^1]:`.
                let width = format!("[^{prefix}{index}]:").chars().count();
                Doc::from(" ".repeat(self.tab_stop().saturating_sub(width).max(1)))
            } else if self.variant == Variant::Markua
                && matches!(note.first(), Some(Block::CodeBlock(..)))
            {
                blankline()
            } else {
                cr()
            };
            if self.on("footnotes") || self.variant == Variant::Markua {
                let tab = self.tab_stop();
                out.push(cat![
                    format!("[^{prefix}{index}]:"),
                    gap,
                    nest(tab, contents)
                ]);
            } else {
                out.push(cat![format!("[{prefix}{index}]"), gap, contents]);
            }
            out.push(blankline());
        }
        Ok(if out.is_empty() {
            out
        } else {
            cat![blanklines(1), out]
        })
    }
}
