use folio_core::model::{Block, Inline, MathType};
use folio_core::resource::ConversionContext;
use folio_formats::asciidoc::{AsciiDocLegacyWriter, AsciiDocWriter, AsciidoctorWriter};
use folio_formats::registry::{BufferedOutput, ExtensionOverride, FormatOptions, Writer};
use folio_formats::{json, registry::FormatError};

const PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/partial-probe.json");
const INDEPENDENT_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/independent-probe.json");
const INDEPENDENT_MODERN: &str = include_str!("compat/asciidoc/writer/asciidoc.expected");
const INDEPENDENT_LEGACY: &str = include_str!("compat/asciidoc/writer/asciidoc_legacy.expected");
const INDEPENDENT_ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/asciidoctor.expected");
const MODERN: &str = include_str!("compat/asciidoc/writer/partial-asciidoc.expected");
const LEGACY: &str = include_str!("compat/asciidoc/writer/partial-asciidoc_legacy.expected");
const ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/partial-asciidoctor.expected");
const INLINE_LINK_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/inline-link-probe.json");
const INLINE_LINK_MODERN: &str =
    include_str!("compat/asciidoc/writer/inline-link-asciidoc.expected");
const INLINE_LINK_LEGACY: &str =
    include_str!("compat/asciidoc/writer/inline-link-asciidoc_legacy.expected");
const INLINE_LINK_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/inline-link-asciidoctor.expected");
const LINKED_TARGETS_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/linked-targets-probe.json");
const LINKED_TARGETS_MODERN: &str =
    include_str!("compat/asciidoc/writer/linked-targets-asciidoc.expected");
const LINKED_TARGETS_LEGACY: &str =
    include_str!("compat/asciidoc/writer/linked-targets-asciidoc_legacy.expected");
const LINKED_TARGETS_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/linked-targets-asciidoctor.expected");
const CODE_BLOCK_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/code-block-probe.json");
const CODE_BLOCK_MODERN: &str = include_str!("compat/asciidoc/writer/code-block-asciidoc.expected");
const CODE_BLOCK_LEGACY: &str =
    include_str!("compat/asciidoc/writer/code-block-asciidoc_legacy.expected");
const CODE_BLOCK_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/code-block-asciidoctor.expected");
const INLINE_CODE_ATTRIBUTES_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/inline-code-attributes-probe.json");
const INLINE_CODE_ATTRIBUTES_MODERN: &str =
    include_str!("compat/asciidoc/writer/inline-code-attributes-asciidoc.expected");
const INLINE_CODE_ATTRIBUTES_LEGACY: &str =
    include_str!("compat/asciidoc/writer/inline-code-attributes-asciidoc_legacy.expected");
const INLINE_CODE_ATTRIBUTES_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/inline-code-attributes-asciidoctor.expected");
const ANCHOR_LINK_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/anchor-link-probe.json");
const ANCHOR_LINK_MODERN: &str =
    include_str!("compat/asciidoc/writer/anchor-link-asciidoc.expected");
const ANCHOR_LINK_LEGACY: &str =
    include_str!("compat/asciidoc/writer/anchor-link-asciidoc_legacy.expected");
const ANCHOR_LINK_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/anchor-link-asciidoctor.expected");
const TABLE_PIPE_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/table-pipe-probe.json");
const TABLE_PIPE_MODERN: &str = include_str!("compat/asciidoc/writer/table-pipe-asciidoc.expected");
const TABLE_PIPE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/table-pipe-asciidoc_legacy.expected");
const TABLE_PIPE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/table-pipe-asciidoctor.expected");
const TABLE_ATTRIBUTES_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/table-attributes-probe.json");
const TABLE_ATTRIBUTES_MODERN: &str =
    include_str!("compat/asciidoc/writer/table-attributes-asciidoc.expected");
const TABLE_ATTRIBUTES_LEGACY: &str =
    include_str!("compat/asciidoc/writer/table-attributes-asciidoc_legacy.expected");
const TABLE_ATTRIBUTES_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/table-attributes-asciidoctor.expected");
const MULTIPLE_TABLE_HEADER_ROWS_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/multiple-table-header-rows-probe.json");
const MULTIPLE_TABLE_HEADER_ROWS_MODERN: &str =
    include_str!("compat/asciidoc/writer/multiple-table-header-rows-asciidoc.expected");
const MULTIPLE_TABLE_HEADER_ROWS_LEGACY: &str =
    include_str!("compat/asciidoc/writer/multiple-table-header-rows-asciidoc_legacy.expected");
const MULTIPLE_TABLE_HEADER_ROWS_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/multiple-table-header-rows-asciidoctor.expected");
const INTERMEDIATE_TABLE_HEAD_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/intermediate-table-head-probe.json");
const INTERMEDIATE_TABLE_HEAD_MODERN: &str =
    include_str!("compat/asciidoc/writer/intermediate-table-head-asciidoc.expected");
const INTERMEDIATE_TABLE_HEAD_LEGACY: &str =
    include_str!("compat/asciidoc/writer/intermediate-table-head-asciidoc_legacy.expected");
const INTERMEDIATE_TABLE_HEAD_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/intermediate-table-head-asciidoctor.expected");
const RICH_TABLE_CELL_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/rich-inline-table-cell-probe.json");
const RICH_TABLE_CELL_MODERN: &str =
    include_str!("compat/asciidoc/writer/rich-inline-table-cell-asciidoc.expected");
const RICH_TABLE_CELL_LEGACY: &str =
    include_str!("compat/asciidoc/writer/rich-inline-table-cell-asciidoc_legacy.expected");
const RICH_TABLE_CELL_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/rich-inline-table-cell-asciidoctor.expected");
const CODE_BLOCK_TABLE_CELL_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/code-block-table-cell-probe.json");
const CODE_BLOCK_TABLE_CELL_MODERN: &str =
    include_str!("compat/asciidoc/writer/code-block-table-cell-asciidoc.expected");
const CODE_BLOCK_TABLE_CELL_LEGACY: &str =
    include_str!("compat/asciidoc/writer/code-block-table-cell-asciidoc_legacy.expected");
const CODE_BLOCK_TABLE_CELL_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/code-block-table-cell-asciidoctor.expected");
const MULTI_PARAGRAPH_TABLE_CELL_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/multi-paragraph-table-cell-probe.json");
const MULTI_PARAGRAPH_TABLE_CELL_MODERN: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-table-cell-asciidoc.expected");
const MULTI_PARAGRAPH_TABLE_CELL_LEGACY: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-table-cell-asciidoc_legacy.expected");
const MULTI_PARAGRAPH_TABLE_CELL_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-table-cell-asciidoctor.expected");
const COLSPAN_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/colspan-probe.json");
const ROWSPAN_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/rowspan-probe.json");
const ROWSPAN_MODERN: &str = include_str!("compat/asciidoc/writer/rowspan-asciidoc.expected");
const ROWSPAN_LEGACY: &str =
    include_str!("compat/asciidoc/writer/rowspan-asciidoc_legacy.expected");
const ROWSPAN_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/rowspan-asciidoctor.expected");
const COMBINED_TABLE_SPANS_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/combined-table-spans-probe.json");
const COMBINED_TABLE_SPANS_MODERN: &str =
    include_str!("compat/asciidoc/writer/combined-table-spans-asciidoc.expected");
const COMBINED_TABLE_SPANS_LEGACY: &str =
    include_str!("compat/asciidoc/writer/combined-table-spans-asciidoc_legacy.expected");
const COMBINED_TABLE_SPANS_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/combined-table-spans-asciidoctor.expected");
const COLSPAN_EXPECTED: &str = include_str!("compat/asciidoc/writer/colspan-asciidoc.expected");
const MULTIPLE_TABLE_BODIES_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/multiple-table-bodies-probe.json");
const MULTIPLE_TABLE_BODIES_MODERN: &str =
    include_str!("compat/asciidoc/writer/multiple-table-bodies-asciidoc.expected");
const MULTIPLE_TABLE_BODIES_LEGACY: &str =
    include_str!("compat/asciidoc/writer/multiple-table-bodies-asciidoc_legacy.expected");
const MULTIPLE_TABLE_BODIES_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/multiple-table-bodies-asciidoctor.expected");
const TABLE_FOOTER_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/table-footer-probe.json");
const TABLE_FOOTER_EXPECTED: &str =
    include_str!("compat/asciidoc/writer/table-footer-asciidoc.expected");
const HTTPS_IMAGE_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/https-image-probe.json");
const HTTPS_IMAGE_EXPECTED: &str =
    include_str!("compat/asciidoc/writer/https-image-asciidoc.expected");
const NOTE_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/note-probe.json");
const NOTE_MODERN: &str = include_str!("compat/asciidoc/writer/note-asciidoc.expected");
const NOTE_LEGACY: &str = include_str!("compat/asciidoc/writer/note-asciidoc_legacy.expected");
const NOTE_ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/note-asciidoctor.expected");
const MULTIBLOCK_FOOTNOTE_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/multiblock-footnote-probe.json");
const MULTIBLOCK_FOOTNOTE_MODERN: &str =
    include_str!("compat/asciidoc/writer/multiblock-footnote-asciidoc.expected");
const MULTIBLOCK_FOOTNOTE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/multiblock-footnote-asciidoc_legacy.expected");
const MULTIBLOCK_FOOTNOTE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/multiblock-footnote-asciidoctor.expected");
const TODO_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/todo-probe.json");
const TODO_MODERN: &str = include_str!("compat/asciidoc/writer/todo-asciidoc.expected");
const TODO_LEGACY: &str = include_str!("compat/asciidoc/writer/todo-asciidoc_legacy.expected");
const TODO_ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/todo-asciidoctor.expected");
const LIST_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/list-probe.json");
const LIST_MODERN: &str = include_str!("compat/asciidoc/writer/list-asciidoc.expected");
const LIST_LEGACY: &str = include_str!("compat/asciidoc/writer/list-asciidoc_legacy.expected");
const LIST_ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/list-asciidoctor.expected");
const MULTI_PARAGRAPH_LIST_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/multi-paragraph-list-item-probe.json");
const MULTI_PARAGRAPH_LIST_MODERN: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-list-item-asciidoc.expected");
const MULTI_PARAGRAPH_LIST_LEGACY: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-list-item-asciidoc_legacy.expected");
const MULTI_PARAGRAPH_LIST_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-list-item-asciidoctor.expected");
const CODE_BLOCK_LIST_ITEM_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/code-block-list-item-probe.json");
const CODE_BLOCK_LIST_ITEM_MODERN: &str =
    include_str!("compat/asciidoc/writer/code-block-list-item-asciidoc.expected");
const CODE_BLOCK_LIST_ITEM_LEGACY: &str =
    include_str!("compat/asciidoc/writer/code-block-list-item-asciidoc_legacy.expected");
const CODE_BLOCK_LIST_ITEM_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/code-block-list-item-asciidoctor.expected");
const MULTI_PARAGRAPH_NESTED_LIST_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/multi-paragraph-nested-list-item-probe.json");
const MULTI_PARAGRAPH_NESTED_LIST_MODERN: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-nested-list-item-asciidoc.expected");
const MULTI_PARAGRAPH_NESTED_LIST_LEGACY: &str = include_str!(
    "compat/asciidoc/writer/multi-paragraph-nested-list-item-asciidoc_legacy.expected"
);
const MULTI_PARAGRAPH_NESTED_LIST_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-nested-list-item-asciidoctor.expected");
const ORDERED_LIST_ATTRIBUTES_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/ordered-list-attributes-probe.json");
const ORDERED_LIST_ATTRIBUTES_MODERN: &str =
    include_str!("compat/asciidoc/writer/ordered-list-attributes-asciidoc.expected");
const ORDERED_LIST_ATTRIBUTES_LEGACY: &str =
    include_str!("compat/asciidoc/writer/ordered-list-attributes-asciidoc_legacy.expected");
const ORDERED_LIST_ATTRIBUTES_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/ordered-list-attributes-asciidoctor.expected");
const LIST_WRAP_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/list-wrap-probe.json");
const LIST_WRAP_MODERN: &str = include_str!("compat/asciidoc/writer/list-wrap-asciidoc.expected");
const LIST_WRAP_LEGACY: &str =
    include_str!("compat/asciidoc/writer/list-wrap-asciidoc_legacy.expected");
const LIST_WRAP_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/list-wrap-asciidoctor.expected");
const NESTED_LIST_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/nested-list-probe.json");
const NESTED_LIST_MODERN: &str =
    include_str!("compat/asciidoc/writer/nested-list-asciidoc.expected");
const NESTED_LIST_LEGACY: &str =
    include_str!("compat/asciidoc/writer/nested-list-asciidoc_legacy.expected");
const NESTED_LIST_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/nested-list-asciidoctor.expected");
const DEFINITION_LIST_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/definition-list-probe.json");
const DEFINITION_LIST_MODERN: &str =
    include_str!("compat/asciidoc/writer/definition-list-asciidoc.expected");
const DEFINITION_LIST_LEGACY: &str =
    include_str!("compat/asciidoc/writer/definition-list-asciidoc_legacy.expected");
const DEFINITION_LIST_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/definition-list-asciidoctor.expected");
const MULTI_PARAGRAPH_DEFINITION_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/multi-paragraph-definition-probe.json");
const MULTI_PARAGRAPH_DEFINITION_MODERN: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-definition-asciidoc.expected");
const MULTI_PARAGRAPH_DEFINITION_LEGACY: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-definition-asciidoc_legacy.expected");
const MULTI_PARAGRAPH_DEFINITION_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-definition-asciidoctor.expected");
const MATH_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/math-probe.json");
const MATH_MODERN: &str = include_str!("compat/asciidoc/writer/math-asciidoc.expected");
const MATH_LEGACY: &str = include_str!("compat/asciidoc/writer/math-asciidoc_legacy.expected");
const MATH_ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/math-asciidoctor.expected");
const STYLE_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/style-probe.json");
const STYLE_MODERN: &str = include_str!("compat/asciidoc/writer/style-asciidoc.expected");
const STYLE_LEGACY: &str = include_str!("compat/asciidoc/writer/style-asciidoc_legacy.expected");
const STYLE_ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/style-asciidoctor.expected");
const QUOTE_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/quote-probe.json");
const QUOTE_MODERN: &str = include_str!("compat/asciidoc/writer/quote-asciidoc.expected");
const QUOTE_LEGACY: &str = include_str!("compat/asciidoc/writer/quote-asciidoc_legacy.expected");
const QUOTE_ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/quote-asciidoctor.expected");
const MULTI_PARAGRAPH_QUOTE_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/multi-paragraph-quote-probe.json");
const MULTI_PARAGRAPH_QUOTE_MODERN: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-quote-asciidoc.expected");
const MULTI_PARAGRAPH_QUOTE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-quote-asciidoc_legacy.expected");
const MULTI_PARAGRAPH_QUOTE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/multi-paragraph-quote-asciidoctor.expected");
const ADMONITION_DIV_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/admonition-div-probe.json");
const ADMONITION_DIV_EXPECTED: &str =
    include_str!("compat/asciidoc/writer/admonition-div-asciidoc.expected");
const RAW_INLINE_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/raw-inline-probe.json");
const RAW_INLINE_MODERN: &str = include_str!("compat/asciidoc/writer/raw-inline-asciidoc.expected");
const RAW_INLINE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/raw-inline-asciidoc_legacy.expected");
const RAW_INLINE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/raw-inline-asciidoctor.expected");
const QUOTED_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/quoted-probe.json");
const QUOTED_MODERN: &str = include_str!("compat/asciidoc/writer/quoted-asciidoc.expected");
const QUOTED_LEGACY: &str = include_str!("compat/asciidoc/writer/quoted-asciidoc_legacy.expected");
const QUOTED_ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/quoted-asciidoctor.expected");
const TYPOGRAPHY_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/typography-probe.json");
const TYPOGRAPHY_MODERN: &str = include_str!("compat/asciidoc/writer/typography-asciidoc.expected");
const TYPOGRAPHY_LEGACY: &str =
    include_str!("compat/asciidoc/writer/typography-asciidoc_legacy.expected");
const TYPOGRAPHY_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/typography-asciidoctor.expected");
const RAW_BLOCK_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/raw-block-probe.json");
const RAW_BLOCK_MODERN: &str = include_str!("compat/asciidoc/writer/raw-block-asciidoc.expected");
const RAW_BLOCK_LEGACY: &str =
    include_str!("compat/asciidoc/writer/raw-block-asciidoc_legacy.expected");
const RAW_BLOCK_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/raw-block-asciidoctor.expected");
const RAW_INCLUDE_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/raw-include-probe.json");
const RAW_INCLUDE_MODERN: &str =
    include_str!("compat/asciidoc/writer/raw-include-asciidoc.expected");
const RAW_INCLUDE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/raw-include-asciidoc_legacy.expected");
const RAW_INCLUDE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/raw-include-asciidoctor.expected");
const FIGURE_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/figure-probe.json");
const FIGURE_MODERN: &str = include_str!("compat/asciidoc/writer/figure-asciidoc.expected");
const FIGURE_LEGACY: &str = include_str!("compat/asciidoc/writer/figure-asciidoc_legacy.expected");
const FIGURE_ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/figure-asciidoctor.expected");
const LINE_BLOCK_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/line-block-probe.json");
const LINE_BLOCK_MODERN: &str = include_str!("compat/asciidoc/writer/line-block-asciidoc.expected");
const LINE_BLOCK_LEGACY: &str =
    include_str!("compat/asciidoc/writer/line-block-asciidoc_legacy.expected");
const LINE_BLOCK_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/line-block-asciidoctor.expected");
const HORIZONTAL_RULE_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/horizontal-rule-probe.json");
const HORIZONTAL_RULE_MODERN: &str =
    include_str!("compat/asciidoc/writer/horizontal-rule-asciidoc.expected");
const HORIZONTAL_RULE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/horizontal-rule-asciidoc_legacy.expected");
const HORIZONTAL_RULE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/horizontal-rule-asciidoctor.expected");
const TWO_COLUMN_TABLE_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/two-column-table-probe.json");
const TWO_COLUMN_TABLE_MODERN: &str =
    include_str!("compat/asciidoc/writer/two-column-table-asciidoc.expected");
const TWO_COLUMN_TABLE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/two-column-table-asciidoc_legacy.expected");
const TWO_COLUMN_TABLE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/two-column-table-asciidoctor.expected");
const CAPTIONED_TABLE_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/captioned-table-probe.json");
const CAPTIONED_TABLE_MODERN: &str =
    include_str!("compat/asciidoc/writer/captioned-table-asciidoc.expected");
const CAPTIONED_TABLE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/captioned-table-asciidoc_legacy.expected");
const CAPTIONED_TABLE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/captioned-table-asciidoctor.expected");
const ALIGNED_TABLE_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/aligned-table-probe.json");
const ALIGNED_TABLE_MODERN: &str =
    include_str!("compat/asciidoc/writer/aligned-table-asciidoc.expected");
const ALIGNED_TABLE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/aligned-table-asciidoc_legacy.expected");
const ALIGNED_TABLE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/aligned-table-asciidoctor.expected");
const WEIGHTED_TABLE_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/weighted-table-probe.json");
const WEIGHTED_TABLE_MODERN: &str =
    include_str!("compat/asciidoc/writer/weighted-table-asciidoc.expected");
const WEIGHTED_TABLE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/weighted-table-asciidoc_legacy.expected");
const WEIGHTED_TABLE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/weighted-table-asciidoctor.expected");
const CELL_ALIGNED_TABLE_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/cell-aligned-table-probe.json");
const CELL_ALIGNED_TABLE_MODERN: &str =
    include_str!("compat/asciidoc/writer/cell-aligned-table-asciidoc.expected");
const CELL_ALIGNED_TABLE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/cell-aligned-table-asciidoc_legacy.expected");
const CELL_ALIGNED_TABLE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/cell-aligned-table-asciidoctor.expected");
const LONG_CAPTION_TABLE_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/long-caption-table-probe.json");
const LONG_CAPTION_TABLE_MODERN: &str =
    include_str!("compat/asciidoc/writer/long-caption-table-asciidoc.expected");
const LONG_CAPTION_TABLE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/long-caption-table-asciidoc_legacy.expected");
const LONG_CAPTION_TABLE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/long-caption-table-asciidoctor.expected");
const LITERAL_PUNCTUATION_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/literal-punctuation-probe.json");
const LITERAL_PUNCTUATION_MODERN: &str =
    include_str!("compat/asciidoc/writer/literal-punctuation-asciidoc.expected");
const LITERAL_PUNCTUATION_LEGACY: &str =
    include_str!("compat/asciidoc/writer/literal-punctuation-asciidoc_legacy.expected");
const LITERAL_PUNCTUATION_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/literal-punctuation-asciidoctor.expected");
const LINE_BREAK_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/line-break-probe.json");
const LINE_BREAK_MODERN: &str = include_str!("compat/asciidoc/writer/line-break-asciidoc.expected");
const LINE_BREAK_LEGACY: &str =
    include_str!("compat/asciidoc/writer/line-break-asciidoc_legacy.expected");
const LINE_BREAK_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/line-break-asciidoctor.expected");
const STANDALONE_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/standalone-probe.json");
const STANDALONE_MODERN: &str = include_str!("compat/asciidoc/writer/standalone-asciidoc.expected");
const STANDALONE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/standalone-asciidoc_legacy.expected");
const STANDALONE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/standalone-asciidoctor.expected");
const WRAP_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/wrap-probe.json");
const WRAP_AUTO: &str = include_str!("compat/asciidoc/writer/wrap-asciidoc-auto.expected");
const WRAP_NONE: &str = include_str!("compat/asciidoc/writer/wrap-asciidoc-none.expected");
const WRAP_PRESERVE: &str = include_str!("compat/asciidoc/writer/wrap-asciidoc-preserve.expected");
const WRAP_COLUMNS_8: &str =
    include_str!("compat/asciidoc/writer/wrap-asciidoc-columns-8.expected");
const ATTRIBUTES_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/attributes-probe.json");
const ATTRIBUTES_MODERN: &str = include_str!("compat/asciidoc/writer/attributes-asciidoc.expected");
const ATTRIBUTES_LEGACY: &str =
    include_str!("compat/asciidoc/writer/attributes-asciidoc_legacy.expected");
const ATTRIBUTES_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/attributes-asciidoctor.expected");
const CITATION_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/citation-probe.json");
const CITATION_MODERN: &str = include_str!("compat/asciidoc/writer/citation-asciidoc.expected");
const CITATION_LEGACY: &str =
    include_str!("compat/asciidoc/writer/citation-asciidoc_legacy.expected");
const CITATION_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/citation-asciidoctor.expected");
const FIELD_GUIDE_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/ordinary-field-guide.json");
const FIELD_GUIDE_MODERN: &str =
    include_str!("compat/asciidoc/writer/ordinary-field-guide-asciidoc.expected");
const FIELD_GUIDE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/ordinary-field-guide-asciidoc_legacy.expected");
const FIELD_GUIDE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/ordinary-field-guide-asciidoctor.expected");
const ORDINARY_PUNCTUATION_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/ordinary-punctuation-probe.json");
const ORDINARY_PUNCTUATION_MODERN: &str =
    include_str!("compat/asciidoc/writer/ordinary-punctuation-asciidoc.expected");
const ORDINARY_PUNCTUATION_LEGACY: &str =
    include_str!("compat/asciidoc/writer/ordinary-punctuation-asciidoc_legacy.expected");
const ORDINARY_PUNCTUATION_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/ordinary-punctuation-asciidoctor.expected");
const UNICODE_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/unicode-probe.json");
const UNICODE_MODERN: &str = include_str!("compat/asciidoc/writer/unicode-asciidoc.expected");
const UNICODE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/unicode-asciidoc_legacy.expected");
const UNICODE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/unicode-asciidoctor.expected");
const CUSTOM_TEMPLATE_PROBE: &[u8] =
    include_bytes!("compat/asciidoc/writer/custom-template-probe.json");
const CUSTOM_TEMPLATE_MODERN: &str =
    include_str!("compat/asciidoc/writer/custom-template-asciidoc.expected");
const CUSTOM_TEMPLATE_LEGACY: &str =
    include_str!("compat/asciidoc/writer/custom-template-asciidoc_legacy.expected");
const CUSTOM_TEMPLATE_ASCIIDOCTOR: &str =
    include_str!("compat/asciidoc/writer/custom-template-asciidoctor.expected");
const DIVS_PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/divs-probe.json");
const DIVS_MODERN: &str = include_str!("compat/asciidoc/writer/divs-asciidoc.expected");
const DIVS_LEGACY: &str = include_str!("compat/asciidoc/writer/divs-asciidoc_legacy.expected");
const DIVS_ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/divs-asciidoctor.expected");

fn render(
    writer: &dyn Writer,
    document: &folio_core::model::Document,
) -> Result<String, FormatError> {
    render_with_options(writer, document, &FormatOptions::default())
}

fn render_with_options(
    writer: &dyn Writer,
    document: &folio_core::model::Document,
    options: &FormatOptions,
) -> Result<String, FormatError> {
    let mut output = BufferedOutput::default();
    writer.write(
        document,
        options,
        &mut ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::env::current_dir().expect("working directory"),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .expect("valid resource context"),
        &mut output,
    )?;
    Ok(String::from_utf8(output.main).expect("AsciiDoc output is UTF-8"))
}

#[test]
fn typed_writers_match_the_pinned_safe_subset_and_preserve_dialect_difference() {
    let document = json::decode(PROBE).expect("valid independent Pandoc JSON fixture");
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), MODERN);
    assert_eq!(render(&AsciiDocLegacyWriter, &document).unwrap(), LEGACY);
    assert_eq!(render(&AsciidoctorWriter, &document).unwrap(), ASCIIDOCTOR);
    assert_eq!(MODERN, ASCIIDOCTOR);
    assert_ne!(MODERN, LEGACY);
}

#[test]
fn typed_writers_match_the_independent_required_probe_in_all_dialects() {
    let document = json::decode(INDEPENDENT_PROBE).expect("valid independent Pandoc JSON fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        INDEPENDENT_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        INDEPENDENT_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        INDEPENDENT_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_literal_punctuation_substitutions() {
    let document =
        json::decode(LITERAL_PUNCTUATION_PROBE).expect("valid literal punctuation fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        LITERAL_PUNCTUATION_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        LITERAL_PUNCTUATION_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        LITERAL_PUNCTUATION_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_hard_line_break_output_for_each_dialect() {
    let document = json::decode(LINE_BREAK_PROBE).expect("valid hard line-break fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        LINE_BREAK_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        LINE_BREAK_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        LINE_BREAK_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_emphasis_strong_and_link_output_for_each_dialect() {
    let document = json::decode(INLINE_LINK_PROBE).expect("valid independent Pandoc JSON fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        INLINE_LINK_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        INLINE_LINK_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        INLINE_LINK_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_query_mailto_and_percent_encoded_links() {
    let document = json::decode(LINKED_TARGETS_PROBE).expect("valid linked-targets fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        LINKED_TARGETS_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        LINKED_TARGETS_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        LINKED_TARGETS_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_source_and_literal_code_blocks() {
    let document = json::decode(CODE_BLOCK_PROBE).expect("valid code-block fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        CODE_BLOCK_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        CODE_BLOCK_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        CODE_BLOCK_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pandocs_ignored_inline_code_attributes() {
    let document =
        json::decode(INLINE_CODE_ATTRIBUTES_PROBE).expect("valid inline-code attribute probe");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        INLINE_CODE_ATTRIBUTES_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        INLINE_CODE_ATTRIBUTES_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        INLINE_CODE_ATTRIBUTES_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_raw_inline_passthrough_and_omission() {
    let document = json::decode(RAW_INLINE_PROBE).expect("valid raw-inline fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        RAW_INLINE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        RAW_INLINE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        RAW_INLINE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pandoc_quoted_text_in_all_dialects() {
    let document = json::decode(QUOTED_PROBE).expect("valid quote fixture");
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), QUOTED_MODERN);
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        QUOTED_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        QUOTED_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pandoc_script_and_small_caps_styles() {
    let document = json::decode(TYPOGRAPHY_PROBE).expect("valid typography fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        TYPOGRAPHY_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        TYPOGRAPHY_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        TYPOGRAPHY_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pandoc_raw_block_passthrough_and_lossy_fallback() {
    let document = json::decode(RAW_BLOCK_PROBE).expect("valid raw-block fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        RAW_BLOCK_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        RAW_BLOCK_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        RAW_BLOCK_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_preserve_raw_include_directives_without_resolving_them() {
    let document = json::decode(RAW_INCLUDE_PROBE).expect("valid raw-include fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        RAW_INCLUDE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        RAW_INCLUDE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        RAW_INCLUDE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_simple_figure_output_for_each_dialect() {
    let document = json::decode(FIGURE_PROBE).expect("valid figure fixture");
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), FIGURE_MODERN);
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        FIGURE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        FIGURE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_reject_unsafe_figure_targets() {
    let mut document = json::decode(FIGURE_PROBE).expect("valid figure fixture");
    let Block::Figure(_, _, content) = &mut document.blocks[0] else {
        panic!("fixture begins with a figure");
    };
    let [Block::Plain(inlines)] = content.as_mut_slice() else {
        panic!("figure contains one plain block");
    };
    let [Inline::Image(_, _, target)] = inlines.as_mut_slice() else {
        panic!("figure contains one image");
    };
    target.url = "../secret.png".to_owned();
    assert!(render(&AsciiDocWriter, &document).is_err());
    assert!(render(&AsciiDocLegacyWriter, &document).is_err());
    assert!(render(&AsciidoctorWriter, &document).is_err());
}

#[test]
fn typed_writers_match_pinned_line_block_output_for_each_dialect() {
    let document = json::decode(LINE_BLOCK_PROBE).expect("valid line-block fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        LINE_BLOCK_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        LINE_BLOCK_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        LINE_BLOCK_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_horizontal_rule_output() {
    let document = json::decode(HORIZONTAL_RULE_PROBE).expect("valid horizontal-rule fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        HORIZONTAL_RULE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        HORIZONTAL_RULE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        HORIZONTAL_RULE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_simple_delimited_block_quotes() {
    let document = json::decode(QUOTE_PROBE).expect("valid block quote fixture");
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), QUOTE_MODERN);
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        QUOTE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        QUOTE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_multi_paragraph_block_quotes() {
    let document = json::decode(MULTI_PARAGRAPH_QUOTE_PROBE)
        .expect("valid multi-paragraph block quote fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        MULTI_PARAGRAPH_QUOTE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        MULTI_PARAGRAPH_QUOTE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        MULTI_PARAGRAPH_QUOTE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_note_admonition_div_output() {
    let document = json::decode(ADMONITION_DIV_PROBE).expect("valid admonition div fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        ADMONITION_DIV_EXPECTED
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        ADMONITION_DIV_EXPECTED
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        ADMONITION_DIV_EXPECTED
    );
}

#[test]
fn typed_writers_match_pinned_admonition_div_roles() {
    let cases = [
        ("tip", "[TIP]\n====\nOperational note.\n====\n"),
        ("important", "[IMPORTANT]\n====\nOperational note.\n====\n"),
        ("warning", "[WARNING]\n====\nOperational note.\n====\n"),
        ("caution", "[CAUTION]\n====\nOperational note.\n====\n"),
    ];
    for (class, expected) in cases {
        let mut document =
            json::decode(ADMONITION_DIV_PROBE).expect("valid admonition div fixture");
        let Block::Div(attr, _) = &mut document.blocks[0] else {
            panic!("fixture contains a div")
        };
        attr.classes = vec![class.to_owned()];
        assert_eq!(
            render(&AsciiDocWriter, &document).unwrap(),
            expected,
            "{class}"
        );
        assert_eq!(
            render(&AsciiDocLegacyWriter, &document).unwrap(),
            expected,
            "{class}"
        );
        assert_eq!(
            render(&AsciidoctorWriter, &document).unwrap(),
            expected,
            "{class}"
        );
    }
}

#[test]
fn typed_writers_match_sidebar_and_multiblock_div_projections() {
    let document = json::decode(DIVS_PROBE).expect("valid divs probe");
    for (writer, expected) in [
        (&AsciiDocWriter as &dyn Writer, DIVS_MODERN),
        (&AsciiDocLegacyWriter, DIVS_LEGACY),
        (&AsciidoctorWriter, DIVS_ASCIIDOCTOR),
    ] {
        assert_eq!(render(writer, &document).unwrap(), expected);
    }
}

#[test]
fn typed_writers_match_generic_div_fallback_and_render_supported_child_blocks() {
    let mut document = json::decode(ADMONITION_DIV_PROBE).expect("valid admonition div fixture");
    let Block::Div(attr, _) = &mut document.blocks[0] else {
        panic!("fixture contains a div")
    };
    attr.classes = vec!["example".to_owned()];
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        "Operational note.\n"
    );

    let mut document = json::decode(ADMONITION_DIV_PROBE).expect("valid admonition div fixture");
    let Block::Div(attr, _) = &mut document.blocks[0] else {
        panic!("fixture contains a div")
    };
    attr.identifier = "note-id".to_owned();
    attr.key_values = vec![("role".to_owned(), "ignored".to_owned())];
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        "[[note-id]]\n[NOTE]\n====\nOperational note.\n====\n"
    );

    let mut document = json::decode(ADMONITION_DIV_PROBE).expect("valid admonition div fixture");
    let Block::Div(attr, _) = &mut document.blocks[0] else {
        panic!("fixture contains a div")
    };
    attr.identifier = "unsafe id".to_owned();
    assert!(render(&AsciiDocWriter, &document).is_err());

    let mut document = json::decode(ADMONITION_DIV_PROBE).expect("valid admonition div fixture");
    let Block::Div(_, blocks) = &mut document.blocks[0] else {
        panic!("fixture contains a div")
    };
    *blocks = vec![Block::HorizontalRule];
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        "[NOTE]\n====\n'''''\n====\n"
    );
}

#[test]
fn typed_writers_match_pinned_strikeout_and_underline_roles() {
    let document = json::decode(STYLE_PROBE).expect("valid style fixture");
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), STYLE_MODERN);
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        STYLE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        STYLE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_ordered_list_styles_and_start_values() {
    let document = json::decode(ORDERED_LIST_ATTRIBUTES_PROBE).expect("valid list fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        ORDERED_LIST_ATTRIBUTES_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        ORDERED_LIST_ATTRIBUTES_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        ORDERED_LIST_ATTRIBUTES_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_supported_simple_list_output() {
    let document = json::decode(LIST_PROBE).expect("valid list fixture");
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), LIST_MODERN);
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        LIST_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        LIST_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_multi_paragraph_list_items() {
    let document = json::decode(MULTI_PARAGRAPH_LIST_PROBE).expect("valid list fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        MULTI_PARAGRAPH_LIST_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        MULTI_PARAGRAPH_LIST_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        MULTI_PARAGRAPH_LIST_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_source_blocks_in_list_items() {
    let document = json::decode(CODE_BLOCK_LIST_ITEM_PROBE).expect("valid code-list fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        CODE_BLOCK_LIST_ITEM_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        CODE_BLOCK_LIST_ITEM_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        CODE_BLOCK_LIST_ITEM_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_paragraphs_before_and_after_nested_list_blocks() {
    let document = json::decode(MULTI_PARAGRAPH_NESTED_LIST_PROBE)
        .expect("valid paragraph and nested-list fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        MULTI_PARAGRAPH_NESTED_LIST_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        MULTI_PARAGRAPH_NESTED_LIST_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        MULTI_PARAGRAPH_NESTED_LIST_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_inline_and_display_math_dialects() {
    let document = json::decode(MATH_PROBE).expect("valid math fixture");
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), MATH_MODERN);
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        MATH_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        MATH_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_reject_unsafe_math_delimiters() {
    let mut document = json::decode(MATH_PROBE).expect("valid math fixture");
    let Block::Para(inlines) = &mut document.blocks[0] else {
        panic!("fixture begins with a paragraph");
    };
    let [Inline::Math(MathType::InlineMath, math)] = inlines.as_mut_slice() else {
        panic!("fixture begins with inline math");
    };
    *math = "x]include::/etc/passwd[]".to_owned();
    assert!(render(&AsciiDocWriter, &document).is_err());
    assert!(render(&AsciiDocLegacyWriter, &document).is_err());
    assert!(render(&AsciidoctorWriter, &document).is_err());
}

#[test]
fn typed_writers_match_plain_definition_lists() {
    let document = json::decode(DEFINITION_LIST_PROBE).expect("valid definition-list fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        DEFINITION_LIST_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        DEFINITION_LIST_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        DEFINITION_LIST_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_multi_paragraph_definitions() {
    let document = json::decode(MULTI_PARAGRAPH_DEFINITION_PROBE)
        .expect("valid multi-paragraph definition fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        MULTI_PARAGRAPH_DEFINITION_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        MULTI_PARAGRAPH_DEFINITION_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        MULTI_PARAGRAPH_DEFINITION_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_simple_nested_bullet_and_ordered_lists() {
    let document = json::decode(NESTED_LIST_PROBE).expect("valid nested list fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        NESTED_LIST_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        NESTED_LIST_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        NESTED_LIST_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pandocs_multiblock_footnote_fallback() {
    let document = json::decode(MULTIBLOCK_FOOTNOTE_PROBE).expect("valid multiblock footnote");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        MULTIBLOCK_FOOTNOTE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        MULTIBLOCK_FOOTNOTE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        MULTIBLOCK_FOOTNOTE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_preserve_the_pandoc_todo_role() {
    let document = json::decode(TODO_PROBE).expect("valid TODO fixture");
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), TODO_MODERN);
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        TODO_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        TODO_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pinned_simple_footnote_output() {
    let document = json::decode(NOTE_PROBE).expect("valid footnote fixture");
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), NOTE_MODERN);
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        NOTE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        NOTE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_explicit_table_cell_alignment() {
    let document =
        json::decode(CELL_ALIGNED_TABLE_PROBE).expect("valid cell-aligned table fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        CELL_ALIGNED_TABLE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        CELL_ALIGNED_TABLE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        CELL_ALIGNED_TABLE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_relative_table_column_widths() {
    let document = json::decode(WEIGHTED_TABLE_PROBE).expect("valid weighted table fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        WEIGHTED_TABLE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        WEIGHTED_TABLE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        WEIGHTED_TABLE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_default_left_center_and_right_table_columns() {
    let document = json::decode(ALIGNED_TABLE_PROBE).expect("valid aligned table fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        ALIGNED_TABLE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        ALIGNED_TABLE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        ALIGNED_TABLE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_simple_long_table_captions() {
    let document =
        json::decode(LONG_CAPTION_TABLE_PROBE).expect("valid long-caption table fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        LONG_CAPTION_TABLE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        LONG_CAPTION_TABLE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        LONG_CAPTION_TABLE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pandocs_short_caption_omission_for_tables() {
    let document = json::decode(CAPTIONED_TABLE_PROBE).expect("valid captioned table fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        CAPTIONED_TABLE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        CAPTIONED_TABLE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        CAPTIONED_TABLE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_flatten_multiple_simple_table_bodies_like_pandoc() {
    let document = json::decode(MULTIPLE_TABLE_BODIES_PROBE).expect("valid table fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        MULTIPLE_TABLE_BODIES_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        MULTIPLE_TABLE_BODIES_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        MULTIPLE_TABLE_BODIES_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_supported_default_two_column_tables() {
    let document = json::decode(TWO_COLUMN_TABLE_PROBE).expect("valid two-column table fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        TWO_COLUMN_TABLE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        TWO_COLUMN_TABLE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        TWO_COLUMN_TABLE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_horizontal_table_column_spans() {
    let document = json::decode(COLSPAN_PROBE).expect("valid column-span table fixture");
    for writer in [
        &AsciiDocWriter as &dyn Writer,
        &AsciiDocLegacyWriter as &dyn Writer,
        &AsciidoctorWriter as &dyn Writer,
    ] {
        assert_eq!(render(writer, &document).unwrap(), COLSPAN_EXPECTED);
    }
}

#[test]
fn typed_writers_match_table_footer_projection() {
    let document = json::decode(TABLE_FOOTER_PROBE).expect("valid table footer fixture");
    for writer in [
        &AsciiDocWriter as &dyn Writer,
        &AsciiDocLegacyWriter as &dyn Writer,
        &AsciidoctorWriter as &dyn Writer,
    ] {
        assert_eq!(render(writer, &document).unwrap(), TABLE_FOOTER_EXPECTED);
    }
}

#[test]
fn typed_writers_match_vertical_table_cell_spans() {
    let document = json::decode(ROWSPAN_PROBE).expect("valid row-span table fixture");
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), ROWSPAN_MODERN);
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        ROWSPAN_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        ROWSPAN_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_combined_horizontal_and_vertical_table_spans() {
    let document =
        json::decode(COMBINED_TABLE_SPANS_PROBE).expect("valid combined table-span fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        COMBINED_TABLE_SPANS_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        COMBINED_TABLE_SPANS_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        COMBINED_TABLE_SPANS_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_reject_overflowing_row_spans_and_unfilled_table_rows() {
    let mut document = json::decode(COLSPAN_PROBE).expect("valid column-span table fixture");
    {
        let Block::Table(table) = &mut document.blocks[0] else {
            panic!("fixture table")
        };
        table.bodies[0].body_rows[0].cells[0].row_span = 2;
    }
    assert!(render(&AsciiDocWriter, &document).is_err());

    {
        let Block::Table(table) = &mut document.blocks[0] else {
            panic!("fixture table")
        };
        table.bodies[0].body_rows[0].cells[0].row_span = 1;
        table.bodies[0].body_rows[0].cells[0].column_span = 1;
    }
    assert!(render(&AsciiDocWriter, &document).is_err());
}

#[test]
fn typed_writers_escape_table_delimiters_in_the_supported_single_column_shape() {
    let document = json::decode(TABLE_PIPE_PROBE).expect("valid table fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        TABLE_PIPE_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        TABLE_PIPE_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        TABLE_PIPE_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_source_blocks_in_table_cells() {
    let document =
        json::decode(CODE_BLOCK_TABLE_CELL_PROBE).expect("valid source-block table cell fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        CODE_BLOCK_TABLE_CELL_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        CODE_BLOCK_TABLE_CELL_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        CODE_BLOCK_TABLE_CELL_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_pandocs_ignored_table_attributes() {
    let document = json::decode(TABLE_ATTRIBUTES_PROBE).expect("valid table-attributes probe");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        TABLE_ATTRIBUTES_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        TABLE_ATTRIBUTES_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        TABLE_ATTRIBUTES_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_multiple_simple_table_header_rows() {
    let document = json::decode(MULTIPLE_TABLE_HEADER_ROWS_PROBE)
        .expect("valid multiple table-header rows probe");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        MULTIPLE_TABLE_HEADER_ROWS_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        MULTIPLE_TABLE_HEADER_ROWS_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        MULTIPLE_TABLE_HEADER_ROWS_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_intermediate_table_head_rows() {
    let document =
        json::decode(INTERMEDIATE_TABLE_HEAD_PROBE).expect("valid intermediate table-head probe");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        INTERMEDIATE_TABLE_HEAD_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        INTERMEDIATE_TABLE_HEAD_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        INTERMEDIATE_TABLE_HEAD_ASCIIDOCTOR
    );
}

#[test]
fn typed_writers_match_inline_markup_and_pipe_escaping_in_table_cells() {
    let document = json::decode(RICH_TABLE_CELL_PROBE).expect("valid rich table-cell probe");
    for (writer, expected) in [
        (&AsciiDocWriter as &dyn Writer, RICH_TABLE_CELL_MODERN),
        (&AsciiDocLegacyWriter, RICH_TABLE_CELL_LEGACY),
        (&AsciidoctorWriter, RICH_TABLE_CELL_ASCIIDOCTOR),
    ] {
        assert_eq!(render(writer, &document).unwrap(), expected);
    }
}

#[test]
fn typed_writers_match_multiblock_table_cells_in_all_dialects() {
    let document =
        json::decode(MULTI_PARAGRAPH_TABLE_CELL_PROBE).expect("valid multi-paragraph cell probe");
    for (writer, expected) in [
        (
            &AsciiDocWriter as &dyn Writer,
            MULTI_PARAGRAPH_TABLE_CELL_MODERN,
        ),
        (&AsciiDocLegacyWriter, MULTI_PARAGRAPH_TABLE_CELL_LEGACY),
        (&AsciidoctorWriter, MULTI_PARAGRAPH_TABLE_CELL_ASCIIDOCTOR),
    ] {
        assert_eq!(render(writer, &document).unwrap(), expected);
    }

    let mut unsafe_document =
        json::decode(MULTI_PARAGRAPH_TABLE_CELL_PROBE).expect("valid multi-paragraph cell probe");
    let Block::Table(table) = &mut unsafe_document.blocks[0] else {
        panic!("probe table")
    };
    let Block::Para(inlines) = &mut table.bodies[0].body_rows[0].cells[0].blocks[0] else {
        panic!("paragraph in table cell")
    };
    inlines[0] = Inline::RawInline("asciidoc".into(), "|injected".into());
    assert!(render(&AsciiDocWriter, &unsafe_document).is_err());
}

#[test]
fn typed_writers_match_pinned_custom_anchor_and_internal_link_output() {
    let document = json::decode(ANCHOR_LINK_PROBE).expect("valid anchor/link fixture");
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        ANCHOR_LINK_MODERN
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        ANCHOR_LINK_LEGACY
    );
    assert_eq!(
        render(&AsciidoctorWriter, &document).unwrap(),
        ANCHOR_LINK_ASCIIDOCTOR
    );
}

#[test]
fn code_block_writer_rejects_delimiter_and_unsafe_class_injection() {
    let mut document = json::decode(CODE_BLOCK_PROBE).expect("valid code-block fixture");
    {
        let Block::CodeBlock(_, code) = &mut document.blocks[0] else {
            panic!("fixture code block")
        };
        *code = "----\nunsafe delimiter\n".to_owned();
    }
    assert!(render(&AsciiDocWriter, &document).is_err());

    {
        let Block::CodeBlock(_, code) = &mut document.blocks[0] else {
            panic!("fixture code block")
        };
        *code = "safe code\n".to_owned();
    }
    let without_id = render(&AsciiDocWriter, &document).unwrap();
    let Block::CodeBlock(attr, _) = &mut document.blocks[0] else {
        panic!("fixture code block")
    };
    attr.identifier = "ignored-id".to_owned();
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), without_id);

    let Block::CodeBlock(attr, _) = &mut document.blocks[0] else {
        panic!("fixture code block")
    };
    attr.classes.push("unsafe],class".to_owned());
    assert!(render(&AsciiDocWriter, &document).is_err());
}

#[test]
fn typed_writers_match_restricted_https_image_output() {
    let document = json::decode(HTTPS_IMAGE_PROBE).expect("valid HTTPS image fixture");
    for writer in [
        &AsciiDocWriter as &dyn Writer,
        &AsciiDocLegacyWriter as &dyn Writer,
        &AsciidoctorWriter as &dyn Writer,
    ] {
        assert_eq!(render(writer, &document).unwrap(), HTTPS_IMAGE_EXPECTED);
    }

    let mut unsafe_document = document;
    let Block::Para(inlines) = &mut unsafe_document.blocks[0] else {
        panic!("fixture image paragraph")
    };
    let [Inline::Str(_), Inline::Space, Inline::Image(_, _, target)] = inlines.as_mut_slice()
    else {
        panic!("fixture image")
    };
    target.url = "file:///etc/passwd".to_owned();
    assert!(render(&AsciiDocWriter, &unsafe_document).is_err());
}

#[test]
fn inline_link_writer_rejects_unsafe_targets() {
    let mut urls = vec![
        "javascript:alert(1)".to_owned(),
        "https://:443/".to_owned(),
        "https://example.com:abc/".to_owned(),
        "https://example.com:+443/".to_owned(),
        "https://example.com:65536/".to_owned(),
        "mailto:@".to_owned(),
        "mailto:.docs@example.com".to_owned(),
        "mailto:docs..team@example.com".to_owned(),
        "mailto:docs,team@example.com".to_owned(),
        "mailto:docs;team@example.com".to_owned(),
        "mailto:docs%2Cteam@example.com".to_owned(),
        "https://example.org/path%2".to_owned(),
    ];
    urls.push(format!("mailto:{}@example.com", "a".repeat(65)));
    urls.push(format!("https://{}.example/", "a".repeat(64)));
    urls.push(format!(
        "https://{}.{}/",
        "a".repeat(63),
        ["b".repeat(63), "c".repeat(63), "d".repeat(62)].join(".")
    ));
    for url in urls {
        let mut document =
            json::decode(INLINE_LINK_PROBE).expect("valid independent Pandoc JSON fixture");
        let Block::Para(inlines) = &mut document.blocks[0] else {
            panic!("fixture paragraph")
        };
        let Some(folio_core::model::Inline::Link(_, _, target)) = inlines.last_mut() else {
            panic!("fixture link")
        };
        target.url = url.clone();
        assert!(
            render(&AsciiDocWriter, &document).is_err(),
            "accepted {url:?}"
        );
    }
}

#[test]
fn typed_writers_reject_unsupported_extensions_and_match_supported_overrides() {
    let document = json::decode(INDEPENDENT_PROBE).expect("valid independent fixture");
    let writers: [(&dyn Writer, &str, &str, bool); 3] = [
        (&AsciiDocWriter, INDEPENDENT_MODERN, STANDALONE_MODERN, true),
        (
            &AsciiDocLegacyWriter,
            INDEPENDENT_LEGACY,
            STANDALONE_LEGACY,
            false,
        ),
        (
            &AsciidoctorWriter,
            INDEPENDENT_ASCIIDOCTOR,
            STANDALONE_ASCIIDOCTOR,
            false,
        ),
    ];
    let standalone_document = json::decode(STANDALONE_PROBE).expect("valid standalone probe");
    let standalone = FormatOptions {
        standalone: true,
        ..FormatOptions::default()
    };
    for (writer, expected, standalone_expected, modern) in writers {
        assert_eq!(
            render_with_options(writer, &standalone_document, &standalone).unwrap(),
            standalone_expected
        );
        let invalid = FormatOptions {
            extensions: vec![ExtensionOverride {
                name: "raw_tex".to_owned(),
                enabled: true,
            }],
            ..FormatOptions::default()
        };
        assert!(render_with_options(writer, &document, &invalid).is_err());
        if !modern {
            let unsupported = FormatOptions {
                extensions: vec![ExtensionOverride {
                    name: "auto_identifiers".to_owned(),
                    enabled: false,
                }],
                ..FormatOptions::default()
            };
            assert!(render_with_options(writer, &document, &unsupported).is_err());
            for enabled in [false, true] {
                let east_asian = FormatOptions {
                    extensions: vec![ExtensionOverride {
                        name: "east_asian_line_breaks".to_owned(),
                        enabled,
                    }],
                    ..FormatOptions::default()
                };
                assert_eq!(
                    render_with_options(writer, &document, &east_asian).unwrap(),
                    expected
                );
            }
        }
    }

    for extension in [
        "ascii_identifiers",
        "auto_identifiers",
        "east_asian_line_breaks",
        "gfm_auto_identifiers",
    ] {
        for enabled in [false, true] {
            let options = FormatOptions {
                extensions: vec![ExtensionOverride {
                    name: extension.to_owned(),
                    enabled,
                }],
                ..FormatOptions::default()
            };
            let output = render_with_options(&AsciiDocWriter, &document, &options).unwrap();
            if extension == "auto_identifiers" && !enabled {
                assert!(output.contains("[[section]]\n== Section"));
            } else {
                assert_eq!(output, INDEPENDENT_MODERN);
            }
        }
    }
}

#[test]
fn typed_writers_apply_custom_templates_variables_and_includes() {
    let document = json::decode(CUSTOM_TEMPLATE_PROBE).expect("valid custom-template probe");
    let fixture_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/compat/asciidoc/writer");
    let template = folio_formats::template::TemplateOptions {
        template: Some(fixture_dir.join("custom-asciidoc.template")),
        variables: vec![("series".to_owned(), "Field Guide".to_owned())],
        before_body: vec![fixture_dir.join("custom-before.asciidoc")],
        after_body: vec![fixture_dir.join("custom-after.asciidoc")],
        ..Default::default()
    };
    let options = FormatOptions {
        standalone: true,
        template,
        ..FormatOptions::default()
    };
    for (writer, expected) in [
        (&AsciiDocWriter as &dyn Writer, CUSTOM_TEMPLATE_MODERN),
        (&AsciiDocLegacyWriter, CUSTOM_TEMPLATE_LEGACY),
        (&AsciidoctorWriter, CUSTOM_TEMPLATE_ASCIIDOCTOR),
    ] {
        assert_eq!(
            render_with_options(writer, &document, &options).unwrap(),
            expected
        );
    }
}

#[test]
fn typed_writers_preserve_unicode_text_in_all_dialects() {
    let document = json::decode(UNICODE_PROBE).expect("valid Unicode probe");
    for (writer, expected) in [
        (&AsciiDocWriter as &dyn Writer, UNICODE_MODERN),
        (&AsciiDocLegacyWriter, UNICODE_LEGACY),
        (&AsciidoctorWriter, UNICODE_ASCIIDOCTOR),
    ] {
        assert_eq!(render(writer, &document).unwrap(), expected);
    }
}

#[test]
fn typed_writers_escape_ordinary_punctuation_like_pandoc() {
    let document =
        json::decode(ORDINARY_PUNCTUATION_PROBE).expect("valid ordinary punctuation probe");
    for (writer, expected) in [
        (&AsciiDocWriter as &dyn Writer, ORDINARY_PUNCTUATION_MODERN),
        (&AsciiDocLegacyWriter, ORDINARY_PUNCTUATION_LEGACY),
        (&AsciidoctorWriter, ORDINARY_PUNCTUATION_ASCIIDOCTOR),
    ] {
        assert_eq!(render(writer, &document).unwrap(), expected);
    }
}

#[test]
fn typed_writers_render_an_independently_authored_ordinary_field_guide() {
    let document = json::decode(FIELD_GUIDE_PROBE).expect("valid ordinary field-guide fixture");
    for (writer, expected) in [
        (&AsciiDocWriter as &dyn Writer, FIELD_GUIDE_MODERN),
        (&AsciiDocLegacyWriter, FIELD_GUIDE_LEGACY),
        (&AsciidoctorWriter, FIELD_GUIDE_ASCIIDOCTOR),
    ] {
        assert_eq!(render(writer, &document).unwrap(), expected);
    }
}

#[test]
fn typed_writers_match_pandoc_citation_visible_text() {
    let document = json::decode(CITATION_PROBE).expect("valid citation probe");
    for (writer, expected) in [
        (&AsciiDocWriter as &dyn Writer, CITATION_MODERN),
        (&AsciiDocLegacyWriter, CITATION_LEGACY),
        (&AsciidoctorWriter, CITATION_ASCIIDOCTOR),
    ] {
        assert_eq!(render(writer, &document).unwrap(), expected);
    }
}

#[test]
fn typed_writers_match_pandoc_attribute_projection() {
    let document = json::decode(ATTRIBUTES_PROBE).expect("valid attributes probe");
    for (writer, expected) in [
        (&AsciiDocWriter as &dyn Writer, ATTRIBUTES_MODERN),
        (&AsciiDocLegacyWriter, ATTRIBUTES_LEGACY),
        (&AsciidoctorWriter, ATTRIBUTES_ASCIIDOCTOR),
    ] {
        assert_eq!(render(writer, &document).unwrap(), expected);
    }
}

#[test]
fn typed_writers_match_pandocs_no_auto_wrap_for_lists() {
    let document = json::decode(LIST_WRAP_PROBE).expect("valid list wrap probe");
    let options = FormatOptions {
        columns: 28,
        ..FormatOptions::default()
    };
    for (writer, expected) in [
        (&AsciiDocWriter as &dyn Writer, LIST_WRAP_MODERN),
        (&AsciiDocLegacyWriter, LIST_WRAP_LEGACY),
        (&AsciidoctorWriter, LIST_WRAP_ASCIIDOCTOR),
    ] {
        assert_eq!(
            render_with_options(writer, &document, &options).unwrap(),
            expected
        );
    }
}

#[test]
fn typed_writers_match_pinned_wrap_modes_and_column_widths() {
    let document = json::decode(WRAP_PROBE).expect("valid wrap probe");
    for writer in [
        &AsciiDocWriter as &dyn Writer,
        &AsciiDocLegacyWriter,
        &AsciidoctorWriter,
    ] {
        for (wrap, columns, expected) in [
            (folio_formats::writer::WrapMode::Auto, 72, WRAP_AUTO),
            (folio_formats::writer::WrapMode::None, 8, WRAP_NONE),
            (folio_formats::writer::WrapMode::Preserve, 72, WRAP_PRESERVE),
            (folio_formats::writer::WrapMode::Auto, 8, WRAP_COLUMNS_8),
        ] {
            let options = FormatOptions {
                wrap,
                columns,
                ..FormatOptions::default()
            };
            assert_eq!(
                render_with_options(writer, &document, &options).unwrap(),
                expected
            );
        }
    }
}

#[test]
fn typed_writers_match_fragment_and_standalone_empty_document_termination() {
    let document = folio_core::model::Document::empty();
    let standalone = FormatOptions {
        standalone: true,
        ..FormatOptions::default()
    };
    for writer in [
        &AsciiDocWriter as &dyn Writer,
        &AsciiDocLegacyWriter,
        &AsciidoctorWriter,
    ] {
        assert_eq!(render(writer, &document).unwrap(), "\n");
        assert_eq!(
            render_with_options(writer, &document, &standalone).unwrap(),
            ""
        );
    }
}

#[test]
fn typed_writers_reject_unrepresentable_table_column_widths() {
    let mut document = json::decode(WEIGHTED_TABLE_PROBE).expect("valid weighted table fixture");
    {
        let Block::Table(table) = &mut document.blocks[0] else {
            panic!("fixture contains a table");
        };
        table.columns[0].width = Some(0.0);
    }
    assert!(render(&AsciiDocWriter, &document).is_err());
    assert!(render(&AsciiDocLegacyWriter, &document).is_err());
    assert!(render(&AsciidoctorWriter, &document).is_err());

    {
        let Block::Table(table) = &mut document.blocks[0] else {
            panic!("fixture contains a table");
        };
        table.columns[0].width = Some(0.255);
        table.columns[1].width = Some(0.745);
    }
    for writer in [
        &AsciiDocWriter as &dyn Writer,
        &AsciiDocLegacyWriter,
        &AsciidoctorWriter,
    ] {
        let output = render(writer, &document).unwrap();
        assert!(output.contains("cols=\"26%,75%\""));
    }
}

#[test]
fn typed_writers_match_raw_block_passthrough_and_omission() {
    let mut document = folio_core::model::Document::empty();
    document
        .blocks
        .push(Block::RawBlock("html".to_owned(), "unsupported".to_owned()));
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), "\n");
    assert_eq!(render(&AsciiDocLegacyWriter, &document).unwrap(), "\n");
    assert_eq!(render(&AsciidoctorWriter, &document).unwrap(), "\n");

    document.blocks = vec![Block::RawBlock(
        "asciidoc".to_owned(),
        "include::/etc/passwd[]".to_owned(),
    )];
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        "include::/etc/passwd[]\n"
    );

    document.blocks = vec![Block::Para(vec![folio_core::model::Inline::Str(
        "literal *markup*".to_owned(),
    )])];
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        "literal ++*++markup++*++\n"
    );
    assert_eq!(
        render(&AsciiDocLegacyWriter, &document).unwrap(),
        "literal ++*++markup++*++\n"
    );

    document.blocks = vec![Block::Para(vec![folio_core::model::Inline::Note(vec![
        Block::HorizontalRule,
    ])])];
    assert_eq!(
        render(&AsciiDocWriter, &document).unwrap(),
        "[multiblock footnote omitted]\n"
    );
}
