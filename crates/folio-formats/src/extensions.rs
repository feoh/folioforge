//! The extensions that each format accepts, and which of them are on unless a
//! conversion changes them.

use crate::registry::{Direction, FormatError, FormatOptions};

/// Formats that share a list of extensions, each marked `+` when it is on by
/// default and `-` when it is off.
type Group = (&'static [&'static str], &'static str);

const READERS: &[Group] = &[
    (
        &["asciidoc", "man", "tikiwiki", "vimwiki"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -gfm_auto_identifiers",
    ),
    (
        &[
            "biblatex",
            "bibtex",
            "bits",
            "creole",
            "csljson",
            "csv",
            "docbook",
            "endnotexml",
            "fb2",
            "haddock",
            "jira",
            "json",
            "mdoc",
            "native",
            "pod",
            "pptx",
            "ris",
            "rtf",
            "t2t",
            "tsv",
            "xlsx",
            "xml",
        ],
        "-east_asian_line_breaks",
    ),
    (
        &["commonmark"],
        "-alerts -ascii_identifiers -attributes -autolink_bare_uris -bracketed_spans \
        -definition_lists -east_asian_line_breaks -emoji -fancy_lists -fenced_divs -footnotes \
        -gfm_auto_identifiers -hard_line_breaks -implicit_figures -implicit_header_references \
        -pipe_tables -raw_attribute +raw_html -rebase_relative_paths -smart -sourcepos \
        -strikeout -subscript -superscript -task_lists -tex_math_dollars -tex_math_gfm \
        -wikilinks_title_after_pipe -wikilinks_title_before_pipe -yaml_metadata_block",
    ),
    (
        &["commonmark_x"],
        "+alerts -ascii_identifiers +attributes -autolink_bare_uris +bracketed_spans \
        +definition_lists -east_asian_line_breaks +emoji +fancy_lists +fenced_divs +footnotes \
        +gfm_auto_identifiers -hard_line_breaks -implicit_figures +implicit_header_references \
        +pipe_tables +raw_attribute +raw_html -rebase_relative_paths +smart -sourcepos \
        +strikeout +subscript +superscript +task_lists +tex_math_dollars -tex_math_gfm \
        -wikilinks_title_after_pipe -wikilinks_title_before_pipe +yaml_metadata_block",
    ),
    (&["djot"], "-east_asian_line_breaks -sourcepos"),
    (
        &["docx"],
        "-ascii_identifiers +auto_identifiers -citations -east_asian_line_breaks \
        -empty_paragraphs -gfm_auto_identifiers -native_numbering -styles",
    ),
    (
        &["dokuwiki"],
        "-ascii_identifiers -auto_identifiers -east_asian_line_breaks -gfm_auto_identifiers \
        -raw_html +smart -tex_math_dollars",
    ),
    (
        &["epub"],
        "-ascii_identifiers -auto_identifiers -east_asian_line_breaks -empty_paragraphs \
        +epub_html_exts -gfm_auto_identifiers -line_blocks -literate_haskell +native_divs \
        +native_spans +raw_html -raw_tex -smart -task_lists -tex_math_dollars \
        -tex_math_double_backslash -tex_math_single_backslash",
    ),
    (
        &["fodt", "odt"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -empty_paragraphs \
        -gfm_auto_identifiers -native_numbering -styles -xrefs_name -xrefs_number",
    ),
    (
        &["gfm"],
        "+alerts -ascii_identifiers -attributes +autolink_bare_uris -bracketed_spans \
        -definition_lists -east_asian_line_breaks +emoji -fancy_lists -fenced_divs +footnotes \
        +gfm_auto_identifiers -hard_line_breaks -implicit_figures -implicit_header_references \
        +pipe_tables -raw_attribute +raw_html -rebase_relative_paths -smart -sourcepos \
        +strikeout -subscript -superscript +task_lists +tex_math_dollars +tex_math_gfm \
        -wikilinks_title_after_pipe -wikilinks_title_before_pipe +yaml_metadata_block",
    ),
    (
        &["html"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -empty_paragraphs \
        -epub_html_exts -gfm_auto_identifiers +line_blocks -literate_haskell +native_divs \
        +native_spans -raw_html -raw_tex -smart -task_lists -tex_math_dollars \
        -tex_math_double_backslash -tex_math_single_backslash",
    ),
    (
        &["ipynb"],
        "-abbreviations -alerts +all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers +auto_identifiers +autolink_bare_uris +backtick_code_blocks \
        -blank_before_blockquote -blank_before_header -bracketed_spans -citations \
        -definition_lists -east_asian_line_breaks -emoji -escaped_line_breaks -example_lists \
        -fancy_lists -fenced_code_attributes +fenced_code_blocks -fenced_divs -footnotes \
        -four_space_rule +gfm_auto_identifiers -grid_tables -gutenberg -hard_line_breaks \
        -header_attributes -table_attributes -ignore_line_breaks -implicit_figures \
        -implicit_header_references -inline_code_attributes -inline_notes \
        +intraword_underscores -latex_macros -line_blocks -link_attributes \
        +lists_without_preceding_blankline -literate_haskell -mark -markdown_attribute \
        -markdown_in_html_blocks -mmd_header_identifiers -mmd_link_attributes -mmd_title_block \
        -multiline_tables -native_divs -native_spans -old_dashes -pandoc_title_block \
        +pipe_tables -raw_attribute +raw_html -raw_tex -raw_markdown -rebase_relative_paths \
        -short_subsuperscripts +shortcut_reference_links -simple_tables -smart \
        +space_in_atx_header -spaced_reference_links -startnum +strikeout -subscript \
        -superscript +task_lists -table_captions +tex_math_dollars -tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        -yaml_metadata_block",
    ),
    (
        &["jats"],
        "+auto_identifiers -east_asian_line_breaks -element_citations",
    ),
    (
        &["latex"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -empty_paragraphs \
        -gfm_auto_identifiers +latex_macros -literate_haskell -raw_tex +smart -task_lists",
    ),
    (
        &["markdown", "opml"],
        "-abbreviations -alerts +all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers +auto_identifiers -autolink_bare_uris +backtick_code_blocks \
        +blank_before_blockquote +blank_before_header +bracketed_spans +citations \
        +definition_lists -east_asian_line_breaks -emoji +escaped_line_breaks +example_lists \
        +fancy_lists +fenced_code_attributes +fenced_code_blocks +fenced_divs +footnotes \
        -four_space_rule -gfm_auto_identifiers +grid_tables -gutenberg -hard_line_breaks \
        +header_attributes +table_attributes -ignore_line_breaks +implicit_figures \
        +implicit_header_references +inline_code_attributes +inline_notes \
        +intraword_underscores +latex_macros +line_blocks +link_attributes \
        -lists_without_preceding_blankline -literate_haskell -mark -markdown_attribute \
        +markdown_in_html_blocks -mmd_header_identifiers -mmd_link_attributes -mmd_title_block \
        +multiline_tables +native_divs +native_spans -old_dashes +pandoc_title_block \
        +pipe_tables +raw_attribute +raw_html +raw_tex -rebase_relative_paths \
        -short_subsuperscripts +shortcut_reference_links +simple_tables +smart \
        +space_in_atx_header -spaced_reference_links +startnum +strikeout +subscript \
        +superscript +task_lists +table_captions +tex_math_dollars -tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        +yaml_metadata_block",
    ),
    (
        &["markdown_github"],
        "-abbreviations +alerts +all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers +auto_identifiers +autolink_bare_uris +backtick_code_blocks \
        -blank_before_blockquote -blank_before_header -bracketed_spans -citations \
        -definition_lists -east_asian_line_breaks +emoji -escaped_line_breaks -example_lists \
        -fancy_lists -fenced_code_attributes +fenced_code_blocks -fenced_divs +footnotes \
        -four_space_rule +gfm_auto_identifiers -grid_tables -gutenberg -hard_line_breaks \
        -header_attributes -table_attributes -ignore_line_breaks -implicit_figures \
        -implicit_header_references -inline_code_attributes -inline_notes \
        +intraword_underscores -latex_macros -line_blocks -link_attributes \
        +lists_without_preceding_blankline -literate_haskell -mark -markdown_attribute \
        -markdown_in_html_blocks -mmd_header_identifiers -mmd_link_attributes -mmd_title_block \
        -multiline_tables -native_divs -native_spans -old_dashes -pandoc_title_block \
        +pipe_tables -raw_attribute +raw_html -raw_tex -rebase_relative_paths \
        -short_subsuperscripts +shortcut_reference_links -simple_tables -smart \
        +space_in_atx_header -spaced_reference_links -startnum +strikeout -subscript \
        -superscript +task_lists -table_captions -tex_math_dollars -tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        -yaml_metadata_block",
    ),
    (
        &["markdown_mmd"],
        "-abbreviations -alerts +all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers +auto_identifiers -autolink_bare_uris +backtick_code_blocks \
        -blank_before_blockquote -blank_before_header -bracketed_spans -citations \
        +definition_lists -east_asian_line_breaks -emoji -escaped_line_breaks -example_lists \
        -fancy_lists -fenced_code_attributes -fenced_code_blocks -fenced_divs +footnotes \
        -four_space_rule -gfm_auto_identifiers -grid_tables -gutenberg -hard_line_breaks \
        -header_attributes -table_attributes -ignore_line_breaks +implicit_figures \
        +implicit_header_references -inline_code_attributes -inline_notes \
        +intraword_underscores -latex_macros -line_blocks -link_attributes \
        -lists_without_preceding_blankline -literate_haskell -mark +markdown_attribute \
        -markdown_in_html_blocks +mmd_header_identifiers +mmd_link_attributes +mmd_title_block \
        -multiline_tables -native_divs -native_spans -old_dashes -pandoc_title_block \
        +pipe_tables +raw_attribute +raw_html -raw_tex -rebase_relative_paths \
        +short_subsuperscripts +shortcut_reference_links -simple_tables -smart \
        -space_in_atx_header +spaced_reference_links -startnum -strikeout +subscript \
        +superscript -task_lists -table_captions +tex_math_dollars +tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        -yaml_metadata_block",
    ),
    (
        &["markdown_phpextra"],
        "+abbreviations -alerts -all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers -auto_identifiers -autolink_bare_uris -backtick_code_blocks \
        -blank_before_blockquote -blank_before_header -bracketed_spans -citations \
        +definition_lists -east_asian_line_breaks -emoji -escaped_line_breaks -example_lists \
        -fancy_lists -fenced_code_attributes +fenced_code_blocks -fenced_divs +footnotes \
        -four_space_rule -gfm_auto_identifiers -grid_tables -gutenberg -hard_line_breaks \
        +header_attributes -table_attributes -ignore_line_breaks -implicit_figures \
        -implicit_header_references -inline_code_attributes -inline_notes \
        +intraword_underscores -latex_macros -line_blocks +link_attributes \
        -lists_without_preceding_blankline -literate_haskell -mark +markdown_attribute \
        -markdown_in_html_blocks -mmd_header_identifiers -mmd_link_attributes -mmd_title_block \
        -multiline_tables -native_divs -native_spans -old_dashes -pandoc_title_block \
        +pipe_tables -raw_attribute +raw_html -raw_tex -rebase_relative_paths \
        -short_subsuperscripts +shortcut_reference_links -simple_tables -smart \
        -space_in_atx_header +spaced_reference_links -startnum -strikeout -subscript \
        -superscript -task_lists -table_captions -tex_math_dollars -tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        -yaml_metadata_block",
    ),
    (
        &["markdown_strict"],
        "-abbreviations -alerts -all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers -auto_identifiers -autolink_bare_uris -backtick_code_blocks \
        -blank_before_blockquote -blank_before_header -bracketed_spans -citations \
        -definition_lists -east_asian_line_breaks -emoji -escaped_line_breaks -example_lists \
        -fancy_lists -fenced_code_attributes -fenced_code_blocks -fenced_divs -footnotes \
        -four_space_rule -gfm_auto_identifiers -grid_tables -gutenberg -hard_line_breaks \
        -header_attributes -table_attributes -ignore_line_breaks -implicit_figures \
        -implicit_header_references -inline_code_attributes -inline_notes \
        -intraword_underscores -latex_macros -line_blocks -link_attributes \
        -lists_without_preceding_blankline -literate_haskell -mark -markdown_attribute \
        -markdown_in_html_blocks -mmd_header_identifiers -mmd_link_attributes -mmd_title_block \
        -multiline_tables -native_divs -native_spans -old_dashes -pandoc_title_block \
        -pipe_tables -raw_attribute +raw_html -raw_tex -rebase_relative_paths \
        -short_subsuperscripts +shortcut_reference_links -simple_tables -smart \
        -space_in_atx_header +spaced_reference_links -startnum -strikeout -subscript \
        -superscript -task_lists -table_captions -tex_math_dollars -tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        -yaml_metadata_block",
    ),
    (
        &["mediawiki", "twiki"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -gfm_auto_identifiers \
        -smart",
    ),
    (
        &["muse"],
        "+amuse -ascii_identifiers +auto_identifiers -east_asian_line_breaks \
        -gfm_auto_identifiers",
    ),
    (
        &["org"],
        "-ascii_identifiers +auto_identifiers +citations -east_asian_line_breaks -fancy_lists \
        -gfm_auto_identifiers -smart -smart_quotes +special_strings +task_lists",
    ),
    (
        &["rst"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -gfm_auto_identifiers \
        -literate_haskell -smart",
    ),
    (
        &["textile"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -gfm_auto_identifiers \
        +old_dashes -raw_tex +smart",
    ),
    (
        &["typst"],
        "-ascii_identifiers -auto_identifiers +citations -east_asian_line_breaks \
        -gfm_auto_identifiers +smart",
    ),
];

const WRITERS: &[Group] = &[
    (
        &[
            "ansi",
            "asciidoc_legacy",
            "asciidoctor",
            "bbcode",
            "bbcode_fluxbb",
            "bbcode_hubzilla",
            "bbcode_phpbb",
            "bbcode_steam",
            "bbcode_xenforo",
            "biblatex",
            "bibtex",
            "chunkedhtml",
            "csljson",
            "docbook",
            "docbook4",
            "docbook5",
            "dzslides",
            "fb2",
            "haddock",
            "icml",
            "jira",
            "json",
            "markua",
            "ms",
            "native",
            "pptx",
            "revealjs",
            "rtf",
            "s5",
            "slideous",
            "slidy",
            "t2t",
            "tei",
            "texinfo",
            "vimdoc",
            "xml",
            "xwiki",
            "zimwiki",
        ],
        "-east_asian_line_breaks",
    ),
    (
        &["asciidoc", "man"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -gfm_auto_identifiers",
    ),
    (
        &["beamer", "latex"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -empty_paragraphs \
        -gfm_auto_identifiers +latex_macros -literate_haskell -raw_tex +smart -task_lists",
    ),
    (
        &["commonmark"],
        "-alerts -ascii_identifiers -attributes -autolink_bare_uris -bracketed_spans \
        -definition_lists -east_asian_line_breaks -emoji -fancy_lists -fenced_divs -footnotes \
        -gfm_auto_identifiers -hard_line_breaks -implicit_figures -implicit_header_references \
        -pipe_tables -raw_attribute +raw_html -rebase_relative_paths -smart -sourcepos \
        -strikeout -subscript -superscript -task_lists -tex_math_dollars -tex_math_gfm \
        -wikilinks_title_after_pipe -wikilinks_title_before_pipe -yaml_metadata_block",
    ),
    (
        &["commonmark_x"],
        "+alerts -ascii_identifiers +attributes -autolink_bare_uris +bracketed_spans \
        +definition_lists -east_asian_line_breaks +emoji +fancy_lists +fenced_divs +footnotes \
        +gfm_auto_identifiers -hard_line_breaks -implicit_figures +implicit_header_references \
        +pipe_tables +raw_attribute +raw_html -rebase_relative_paths +smart -sourcepos \
        +strikeout +subscript +superscript +task_lists +tex_math_dollars -tex_math_gfm \
        -wikilinks_title_after_pipe -wikilinks_title_before_pipe +yaml_metadata_block",
    ),
    (
        &["context"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -gfm_auto_identifiers -ntb \
        -raw_tex +smart -tagging",
    ),
    (&["djot"], "-east_asian_line_breaks -sourcepos"),
    (
        &["docx"],
        "-ascii_identifiers +auto_identifiers -citations -east_asian_line_breaks \
        -empty_paragraphs -gfm_auto_identifiers -native_numbering -styles",
    ),
    (
        &["dokuwiki"],
        "-ascii_identifiers -auto_identifiers -east_asian_line_breaks -gfm_auto_identifiers \
        -raw_html +smart -tex_math_dollars",
    ),
    (
        &["epub", "epub2", "epub3"],
        "-ascii_identifiers -auto_identifiers -east_asian_line_breaks -empty_paragraphs \
        +epub_html_exts -gfm_auto_identifiers -line_blocks -literate_haskell +native_divs \
        +native_spans +raw_html -raw_tex -smart -task_lists -tex_math_dollars \
        -tex_math_double_backslash -tex_math_single_backslash",
    ),
    (
        &["fodt", "odt"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -empty_paragraphs \
        -gfm_auto_identifiers -native_numbering -styles -xrefs_name -xrefs_number",
    ),
    (
        &["gfm"],
        "+alerts -ascii_identifiers -attributes +autolink_bare_uris -bracketed_spans \
        -definition_lists -east_asian_line_breaks +emoji -fancy_lists -fenced_divs +footnotes \
        +gfm_auto_identifiers -hard_line_breaks -implicit_figures -implicit_header_references \
        +pipe_tables -raw_attribute +raw_html -rebase_relative_paths -smart -sourcepos \
        +strikeout -subscript -superscript +task_lists +tex_math_dollars +tex_math_gfm \
        -wikilinks_title_after_pipe -wikilinks_title_before_pipe +yaml_metadata_block",
    ),
    (
        &["html", "html4", "html5"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -empty_paragraphs \
        -epub_html_exts -gfm_auto_identifiers +line_blocks -literate_haskell +native_divs \
        +native_spans -raw_html -raw_tex -smart -task_lists -tex_math_dollars \
        -tex_math_double_backslash -tex_math_single_backslash",
    ),
    (
        &["ipynb"],
        "-abbreviations -alerts +all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers +auto_identifiers +autolink_bare_uris +backtick_code_blocks \
        -blank_before_blockquote -blank_before_header -bracketed_spans -citations \
        -definition_lists -east_asian_line_breaks -emoji -escaped_line_breaks -example_lists \
        -fancy_lists -fenced_code_attributes +fenced_code_blocks -fenced_divs -footnotes \
        -four_space_rule +gfm_auto_identifiers -grid_tables -gutenberg -hard_line_breaks \
        -header_attributes -table_attributes -ignore_line_breaks -implicit_figures \
        -implicit_header_references -inline_code_attributes -inline_notes \
        +intraword_underscores -latex_macros -line_blocks -link_attributes \
        +lists_without_preceding_blankline -literate_haskell -mark -markdown_attribute \
        -markdown_in_html_blocks -mmd_header_identifiers -mmd_link_attributes -mmd_title_block \
        -multiline_tables -native_divs -native_spans -old_dashes -pandoc_title_block \
        +pipe_tables -raw_attribute +raw_html -raw_tex -raw_markdown -rebase_relative_paths \
        -short_subsuperscripts +shortcut_reference_links -simple_tables -smart \
        +space_in_atx_header -spaced_reference_links -startnum +strikeout -subscript \
        -superscript +task_lists -table_captions +tex_math_dollars -tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        -yaml_metadata_block",
    ),
    (
        &[
            "jats",
            "jats_archiving",
            "jats_articleauthoring",
            "jats_publishing",
        ],
        "+auto_identifiers -east_asian_line_breaks -element_citations",
    ),
    (
        &["markdown", "opml"],
        "-abbreviations -alerts +all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers +auto_identifiers -autolink_bare_uris +backtick_code_blocks \
        +blank_before_blockquote +blank_before_header +bracketed_spans +citations \
        +definition_lists -east_asian_line_breaks -emoji +escaped_line_breaks +example_lists \
        +fancy_lists +fenced_code_attributes +fenced_code_blocks +fenced_divs +footnotes \
        -four_space_rule -gfm_auto_identifiers +grid_tables -gutenberg -hard_line_breaks \
        +header_attributes +table_attributes -ignore_line_breaks +implicit_figures \
        +implicit_header_references +inline_code_attributes +inline_notes \
        +intraword_underscores +latex_macros +line_blocks +link_attributes \
        -lists_without_preceding_blankline -literate_haskell -mark -markdown_attribute \
        +markdown_in_html_blocks -mmd_header_identifiers -mmd_link_attributes -mmd_title_block \
        +multiline_tables +native_divs +native_spans -old_dashes +pandoc_title_block \
        +pipe_tables +raw_attribute +raw_html +raw_tex -rebase_relative_paths \
        -short_subsuperscripts +shortcut_reference_links +simple_tables +smart \
        +space_in_atx_header -spaced_reference_links +startnum +strikeout +subscript \
        +superscript +task_lists +table_captions +tex_math_dollars -tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        +yaml_metadata_block",
    ),
    (
        &["markdown_github"],
        "-abbreviations +alerts +all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers +auto_identifiers +autolink_bare_uris +backtick_code_blocks \
        -blank_before_blockquote -blank_before_header -bracketed_spans -citations \
        -definition_lists -east_asian_line_breaks +emoji -escaped_line_breaks -example_lists \
        -fancy_lists -fenced_code_attributes +fenced_code_blocks -fenced_divs +footnotes \
        -four_space_rule +gfm_auto_identifiers -grid_tables -gutenberg -hard_line_breaks \
        -header_attributes -table_attributes -ignore_line_breaks -implicit_figures \
        -implicit_header_references -inline_code_attributes -inline_notes \
        +intraword_underscores -latex_macros -line_blocks -link_attributes \
        +lists_without_preceding_blankline -literate_haskell -mark -markdown_attribute \
        -markdown_in_html_blocks -mmd_header_identifiers -mmd_link_attributes -mmd_title_block \
        -multiline_tables -native_divs -native_spans -old_dashes -pandoc_title_block \
        +pipe_tables -raw_attribute +raw_html -raw_tex -rebase_relative_paths \
        -short_subsuperscripts +shortcut_reference_links -simple_tables -smart \
        +space_in_atx_header -spaced_reference_links -startnum +strikeout -subscript \
        -superscript +task_lists -table_captions -tex_math_dollars -tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        -yaml_metadata_block",
    ),
    (
        &["markdown_mmd"],
        "-abbreviations -alerts +all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers +auto_identifiers -autolink_bare_uris +backtick_code_blocks \
        -blank_before_blockquote -blank_before_header -bracketed_spans -citations \
        +definition_lists -east_asian_line_breaks -emoji -escaped_line_breaks -example_lists \
        -fancy_lists -fenced_code_attributes -fenced_code_blocks -fenced_divs +footnotes \
        -four_space_rule -gfm_auto_identifiers -grid_tables -gutenberg -hard_line_breaks \
        -header_attributes -table_attributes -ignore_line_breaks +implicit_figures \
        +implicit_header_references -inline_code_attributes -inline_notes \
        +intraword_underscores -latex_macros -line_blocks -link_attributes \
        -lists_without_preceding_blankline -literate_haskell -mark +markdown_attribute \
        -markdown_in_html_blocks +mmd_header_identifiers +mmd_link_attributes +mmd_title_block \
        -multiline_tables -native_divs -native_spans -old_dashes -pandoc_title_block \
        +pipe_tables +raw_attribute +raw_html -raw_tex -rebase_relative_paths \
        +short_subsuperscripts +shortcut_reference_links -simple_tables -smart \
        -space_in_atx_header +spaced_reference_links -startnum -strikeout +subscript \
        +superscript -task_lists -table_captions +tex_math_dollars +tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        -yaml_metadata_block",
    ),
    (
        &["markdown_phpextra"],
        "+abbreviations -alerts -all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers -auto_identifiers -autolink_bare_uris -backtick_code_blocks \
        -blank_before_blockquote -blank_before_header -bracketed_spans -citations \
        +definition_lists -east_asian_line_breaks -emoji -escaped_line_breaks -example_lists \
        -fancy_lists -fenced_code_attributes +fenced_code_blocks -fenced_divs +footnotes \
        -four_space_rule -gfm_auto_identifiers -grid_tables -gutenberg -hard_line_breaks \
        +header_attributes -table_attributes -ignore_line_breaks -implicit_figures \
        -implicit_header_references -inline_code_attributes -inline_notes \
        +intraword_underscores -latex_macros -line_blocks +link_attributes \
        -lists_without_preceding_blankline -literate_haskell -mark +markdown_attribute \
        -markdown_in_html_blocks -mmd_header_identifiers -mmd_link_attributes -mmd_title_block \
        -multiline_tables -native_divs -native_spans -old_dashes -pandoc_title_block \
        +pipe_tables -raw_attribute +raw_html -raw_tex -rebase_relative_paths \
        -short_subsuperscripts +shortcut_reference_links -simple_tables -smart \
        -space_in_atx_header +spaced_reference_links -startnum -strikeout -subscript \
        -superscript -task_lists -table_captions -tex_math_dollars -tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        -yaml_metadata_block",
    ),
    (
        &["markdown_strict"],
        "-abbreviations -alerts -all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers -auto_identifiers -autolink_bare_uris -backtick_code_blocks \
        -blank_before_blockquote -blank_before_header -bracketed_spans -citations \
        -definition_lists -east_asian_line_breaks -emoji -escaped_line_breaks -example_lists \
        -fancy_lists -fenced_code_attributes -fenced_code_blocks -fenced_divs -footnotes \
        -four_space_rule -gfm_auto_identifiers -grid_tables -gutenberg -hard_line_breaks \
        -header_attributes -table_attributes -ignore_line_breaks -implicit_figures \
        -implicit_header_references -inline_code_attributes -inline_notes \
        -intraword_underscores -latex_macros -line_blocks -link_attributes \
        -lists_without_preceding_blankline -literate_haskell -mark -markdown_attribute \
        -markdown_in_html_blocks -mmd_header_identifiers -mmd_link_attributes -mmd_title_block \
        -multiline_tables -native_divs -native_spans -old_dashes -pandoc_title_block \
        -pipe_tables -raw_attribute +raw_html -raw_tex -rebase_relative_paths \
        -short_subsuperscripts +shortcut_reference_links -simple_tables -smart \
        -space_in_atx_header +spaced_reference_links -startnum -strikeout -subscript \
        -superscript -task_lists -table_captions -tex_math_dollars -tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        -yaml_metadata_block",
    ),
    (
        &["mediawiki"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -gfm_auto_identifiers \
        -smart",
    ),
    (
        &["muse"],
        "+amuse -ascii_identifiers +auto_identifiers -east_asian_line_breaks \
        -gfm_auto_identifiers",
    ),
    (
        &["opendocument"],
        "-east_asian_line_breaks -empty_paragraphs -native_numbering -xrefs_name -xrefs_number",
    ),
    (
        &["org"],
        "-ascii_identifiers +auto_identifiers +citations -east_asian_line_breaks -fancy_lists \
        -gfm_auto_identifiers -smart -smart_quotes +special_strings +task_lists",
    ),
    (
        &["plain"],
        "-abbreviations -alerts -all_symbols_escapable -angle_brackets_escapable \
        -ascii_identifiers -auto_identifiers -autolink_bare_uris -backtick_code_blocks \
        +blank_before_blockquote +blank_before_header -bracketed_spans -citations \
        +definition_lists -east_asian_line_breaks -emoji -escaped_line_breaks +example_lists \
        +fancy_lists -fenced_code_attributes -fenced_code_blocks -fenced_divs -footnotes \
        -four_space_rule -gfm_auto_identifiers +grid_tables -gutenberg -hard_line_breaks \
        -header_attributes -table_attributes -ignore_line_breaks +implicit_figures \
        -implicit_header_references -inline_code_attributes -inline_notes \
        +intraword_underscores +latex_macros -line_blocks -link_attributes \
        -lists_without_preceding_blankline -literate_haskell -mark -markdown_attribute \
        -markdown_in_html_blocks -mmd_header_identifiers -mmd_link_attributes -mmd_title_block \
        +multiline_tables -native_divs -native_spans -old_dashes -pandoc_title_block \
        -pipe_tables -raw_attribute -raw_html -raw_tex -rebase_relative_paths \
        -short_subsuperscripts -shortcut_reference_links +simple_tables -smart \
        -space_in_atx_header -spaced_reference_links +startnum +strikeout -subscript \
        -superscript -task_lists +table_captions -tex_math_dollars -tex_math_double_backslash \
        -tex_math_single_backslash -wikilinks_title_after_pipe -wikilinks_title_before_pipe \
        -yaml_metadata_block",
    ),
    (
        &["rst"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -gfm_auto_identifiers \
        -literate_haskell -smart",
    ),
    (
        &["textile"],
        "-ascii_identifiers +auto_identifiers -east_asian_line_breaks -gfm_auto_identifiers \
        +old_dashes -raw_tex +smart",
    ),
    (
        &["typst"],
        "-ascii_identifiers -auto_identifiers +citations -east_asian_line_breaks \
        -gfm_auto_identifiers +smart",
    ),
];

fn listed(direction: Direction, format: &str) -> impl Iterator<Item = (&'static str, bool)> {
    let groups = match direction {
        Direction::Input => READERS,
        Direction::Output => WRITERS,
    };
    groups
        .iter()
        .find(|(formats, _)| formats.contains(&format))
        .map_or("", |(_, extensions)| extensions)
        .split_whitespace()
        .map(|extension| (&extension[1..], extension.starts_with('+')))
}

pub fn accepts(direction: Direction, format: &str, extension: &str) -> bool {
    listed(direction, format).any(|(name, _)| name == extension)
}

/// The lines that `--list-extensions` prints for a format: each extension,
/// marked `+` when it is on by default and `-` when it is off. Those of the
/// reader count for a format that has both.
pub fn listing(format: &str) -> Option<String> {
    let groups = [READERS, WRITERS];
    let (_, extensions) = groups
        .into_iter()
        .flatten()
        .find(|(formats, _)| formats.contains(&format))?;
    Some(
        extensions
            .split_whitespace()
            .map(|line| format!("{line}\n"))
            .collect(),
    )
}

/// The extensions of one format as a conversion uses them.
#[derive(Clone, Debug, Default)]
pub struct Extensions(Vec<(&'static str, bool)>);

impl Extensions {
    pub fn defaults(direction: Direction, format: &str) -> Self {
        Self(listed(direction, format).collect())
    }

    /// The extensions of a reader. Naming one that the format lacks is an error.
    pub fn of_reader(format: &str, options: &FormatOptions) -> Result<Self, FormatError> {
        let mut extensions = Self::defaults(Direction::Input, format);
        for change in &options.extensions {
            if !extensions.set(&change.name, change.enabled) {
                return Err(FormatError::new(
                    format,
                    format!("unknown extension {:?}", change.name),
                ));
            }
        }
        Ok(extensions)
    }

    /// The extensions of a writer. Several writers share options, so changes
    /// to extensions that the format lacks have no effect.
    pub fn of_writer(format: &str, options: &FormatOptions) -> Self {
        let mut extensions = Self::defaults(Direction::Output, format);
        for change in &options.extensions {
            extensions.set(&change.name, change.enabled);
        }
        extensions
    }

    pub fn has(&self, name: &str) -> bool {
        self.0
            .iter()
            .any(|(listed, enabled)| *enabled && *listed == name)
    }

    pub(crate) fn identifiers(&self) -> crate::tiki::IdentifierOptions {
        crate::tiki::IdentifierOptions {
            auto: self.has("auto_identifiers"),
            gfm: self.has("gfm_auto_identifiers"),
            ascii: self.has("ascii_identifiers"),
        }
    }

    pub fn lists(&self, name: &str) -> bool {
        self.0.iter().any(|(listed, _)| *listed == name)
    }

    /// Add an extension that a format has only as part of another one.
    pub(crate) fn with(mut self, name: &'static str) -> Self {
        self.0.push((name, true));
        self
    }

    /// Whether the format has the extension to turn on or off.
    pub fn set(&mut self, name: &str, enabled: bool) -> bool {
        let state = self.0.iter_mut().find(|(listed, _)| *listed == name);
        state.map(|(_, state)| *state = enabled).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::{Extensions, READERS, WRITERS, accepts, listed};
    use crate::registry::{Direction, ExtensionOverride, FormatOptions};

    #[test]
    fn the_table_is_the_pinned_inventory() {
        let inventory: serde_json::Value =
            serde_json::from_str(include_str!("../../../compat/3.14/manifest.json")).unwrap();
        for (direction, formats, groups) in [
            (Direction::Input, "readers", READERS),
            (Direction::Output, "writers", WRITERS),
        ] {
            let mut named = 0;
            for format in inventory[formats].as_array().unwrap() {
                let name = format["name"].as_str().unwrap();
                let expected = format["extensions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|extension| {
                        (
                            extension["name"].as_str().unwrap(),
                            extension["enabled"].as_bool().unwrap(),
                        )
                    })
                    .collect::<Vec<_>>();
                named += usize::from(!expected.is_empty());
                assert_eq!(
                    listed(direction, name).collect::<Vec<_>>(),
                    expected,
                    "{name}"
                );
            }
            assert_eq!(
                groups.iter().map(|(names, _)| names.len()).sum::<usize>(),
                named
            );
        }
    }

    #[test]
    fn changes_apply_in_order_to_extensions_the_format_has() {
        let changes = |changes: &[(&str, bool)]| FormatOptions {
            extensions: changes
                .iter()
                .map(|(name, enabled)| ExtensionOverride {
                    name: (*name).into(),
                    enabled: *enabled,
                })
                .collect(),
            ..Default::default()
        };
        let options = changes(&[("smart", false), ("smart", true), ("raw_tex", true)]);
        let extensions = Extensions::of_writer("latex", &options);
        assert!(extensions.has("smart") && extensions.has("raw_tex"));
        assert!(!extensions.has("task_lists") && !extensions.has("tagging"));
        assert!(Extensions::of_reader("html", &changes(&[("tagging", true)])).is_err());
        assert!(accepts(Direction::Output, "context", "tagging"));
        assert!(!accepts(Direction::Input, "context", "tagging"));
    }
}
