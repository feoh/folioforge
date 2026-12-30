//! Target-specific math representations shared by format adapters.
//!
//! Math remains TeX in the document model. Conversion happens only at the
//! writer boundary; unsupported input is returned to the adapter for a visible
//! fallback rather than dropped.

use folio_core::model::{Block, Diagnostic, DiagnosticCode, Document, Inline, MathType, MetaValue};
use folio_core::resource::ConversionContext;
use quick_xml::Reader;
use quick_xml::events::Event;
use std::cell::RefCell;

const MAX_MATH_XML_BYTES: usize = 16 * 1024 * 1024;
const MAX_MATH_XML_DEPTH: usize = 256;

#[derive(Default)]
struct XmlNode {
    name: String,
    attributes: Vec<(String, String)>,
    children: Vec<XmlNode>,
    text: String,
}
impl XmlNode {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find_map(|(key, value)| (key == name).then_some(value.as_str()))
    }

    fn inner_text(&self) -> String {
        let mut text = self.text.clone();
        for child in &self.children {
            text.push_str(&child.inner_text());
        }
        text
    }
}

fn parse_math_xml(source: &str) -> Result<XmlNode, String> {
    if source.len() > MAX_MATH_XML_BYTES {
        return Err("math XML exceeds the size limit".to_owned());
    }
    let mut reader = Reader::from_str(source);
    reader.config_mut().trim_text(false);
    let mut stack = vec![XmlNode::default()];
    loop {
        match reader.read_event().map_err(|error| error.to_string())? {
            Event::Start(element) => {
                if stack.len() >= MAX_MATH_XML_DEPTH {
                    return Err("math XML exceeds the nesting limit".to_owned());
                }
                stack.push(xml_element(&element, reader.decoder())?);
            }
            Event::Empty(element) => {
                let node = xml_element(&element, reader.decoder())?;
                stack
                    .last_mut()
                    .expect("root frame exists")
                    .children
                    .push(node);
            }
            Event::End(_) => {
                if stack.len() <= 1 {
                    return Err("unexpected end tag in math XML".to_owned());
                }
                let node = stack.pop().expect("checked stack depth");
                stack
                    .last_mut()
                    .expect("root frame exists")
                    .children
                    .push(node);
            }
            Event::Text(text) => {
                let decoded = text.decode().map_err(|error| error.to_string())?;
                let unescaped =
                    quick_xml::escape::unescape(&decoded).map_err(|error| error.to_string())?;
                stack
                    .last_mut()
                    .expect("root frame exists")
                    .text
                    .push_str(&unescaped);
            }
            Event::CData(text) => {
                stack
                    .last_mut()
                    .expect("root frame exists")
                    .text
                    .push_str(&text.decode().map_err(|error| error.to_string())?);
            }
            Event::DocType(_) => return Err("DOCTYPE is not allowed in math XML".to_owned()),
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err("unclosed element in math XML".to_owned());
    }
    let mut root = stack.pop().expect("root frame exists");
    if root.children.len() != 1 {
        return Err("math XML must contain exactly one root element".to_owned());
    }
    Ok(root.children.remove(0))
}

fn xml_element(
    element: &quick_xml::events::BytesStart<'_>,
    decoder: quick_xml::encoding::Decoder,
) -> Result<XmlNode, String> {
    let name = local_name(element.name().as_ref());
    let mut attributes = Vec::new();
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|error| error.to_string())?;
        let key = local_name(attribute.key.as_ref());
        let value = attribute
            .decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0, decoder)
            .map_err(|error| error.to_string())?
            .into_owned();
        attributes.push((key, value));
    }
    Ok(XmlNode {
        name,
        attributes,
        ..XmlNode::default()
    })
}

fn local_name(qualified: &[u8]) -> String {
    let name = std::str::from_utf8(qualified).unwrap_or_default();
    name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase()
}

/// Tell the user that a formula stays TeX, in the words of Pandoc.
pub(crate) fn warn_unconverted(context: &mut ConversionContext, source: &str, reason: String) {
    context.warn(
        DiagnosticCode::MathConversionFallback,
        format!("Could not convert TeX math {source}, rendering as TeX"),
        (!reason.is_empty()).then_some(reason),
    );
}

/// Put the `earlier` warnings back before those since then, without the
/// formulas that they name already: a field that is rendered a second time
/// does not repeat its warnings.
pub(crate) fn drop_repeated_warnings(context: &mut ConversionContext, earlier: Vec<Diagnostic>) {
    let is_repeated = |warning: &Diagnostic| {
        warning.code == DiagnosticCode::MathConversionFallback
            && earlier.iter().any(|known| known.message == warning.message)
    };
    let mut later = context.take_warnings();
    later.retain(|warning| !is_repeated(warning));
    for warning in earlier.into_iter().chain(later) {
        context.warn(warning.code, warning.message, warning.cause);
    }
}

/// Formulas that a writer without access to the context leaves as TeX, each
/// with the reason.
#[derive(Default)]
pub(crate) struct UnconvertedMath(RefCell<Vec<(String, String)>>);

impl UnconvertedMath {
    pub fn record(&self, source: &str, reason: String) {
        self.0.borrow_mut().push((source.to_owned(), reason));
    }

    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }

    /// Forget what was recorded after the first `length` formulas.
    pub fn truncate(&self, length: usize) {
        self.0.borrow_mut().truncate(length);
    }

    /// Forget the first `count` formulas.
    pub fn remove_first(&self, count: usize) {
        self.0.borrow_mut().drain(..count);
    }

    pub fn warn(&self, context: &mut ConversionContext) {
        for (source, reason) in self.0.take() {
            warn_unconverted(context, &source, reason);
        }
    }
}

/// Find TeX expressions that the MathML backend cannot render faithfully.
pub fn conversion_warnings(document: &Document) -> Vec<(String, String)> {
    conversion_warnings_with(document, false, |source, kind| {
        tex_to_mathml(source, kind).map(|_| ())
    })
}

/// Find TeX expressions the plain HTML math renderer cannot represent.
pub fn plain_html_conversion_warnings(document: &Document) -> Vec<(String, String)> {
    conversion_warnings_with(document, false, |source, _| {
        tex_to_plain_html(source).map(|_| ())
    })
}

/// Find TeX expressions that `convert` rejects, with the reasons. The metadata
/// counts when a template shows it, and the description of an image does not:
/// it is plain text in an attribute.
pub(crate) fn conversion_warnings_with(
    document: &Document,
    with_metadata: bool,
    convert: fn(&str, MathType) -> Result<(), String>,
) -> Vec<(String, String)> {
    fn visit_inlines(
        inlines: &[Inline],
        warnings: &mut Vec<(String, String)>,
        convert: fn(&str, MathType) -> Result<(), String>,
    ) {
        for inline in inlines {
            match inline {
                Inline::Math(kind, source) => {
                    if let Err(error) = convert(source, *kind) {
                        warnings.push((source.clone(), error));
                    }
                }
                Inline::Emph(children)
                | Inline::Underline(children)
                | Inline::Strong(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children)
                | Inline::Quoted(_, children)
                | Inline::Link(_, children, _)
                | Inline::Span(_, children)
                | Inline::Cite(_, children) => visit_inlines(children, warnings, convert),
                Inline::Note(blocks) => visit_blocks(blocks, warnings, convert),
                Inline::Str(_)
                | Inline::Code(_, _)
                | Inline::Space
                | Inline::SoftBreak
                | Inline::LineBreak
                | Inline::Image(..)
                | Inline::RawInline(_, _) => {}
            }
        }
    }

    fn visit_metadata(
        value: &MetaValue,
        warnings: &mut Vec<(String, String)>,
        convert: fn(&str, MathType) -> Result<(), String>,
    ) {
        match value {
            MetaValue::Map(values) => {
                for value in values.values() {
                    visit_metadata(value, warnings, convert);
                }
            }
            MetaValue::List(values) => {
                for value in values {
                    visit_metadata(value, warnings, convert);
                }
            }
            MetaValue::Inlines(inlines) => visit_inlines(inlines, warnings, convert),
            MetaValue::Blocks(blocks) => visit_blocks(blocks, warnings, convert),
            MetaValue::Bool(_) | MetaValue::String(_) => {}
        }
    }

    fn visit_caption(
        caption: &folio_core::model::Caption,
        warnings: &mut Vec<(String, String)>,
        convert: fn(&str, MathType) -> Result<(), String>,
    ) {
        if let Some(short) = &caption.short {
            visit_inlines(short, warnings, convert);
        }
        visit_blocks(&caption.long, warnings, convert);
    }

    fn visit_blocks(
        blocks: &[Block],
        warnings: &mut Vec<(String, String)>,
        convert: fn(&str, MathType) -> Result<(), String>,
    ) {
        for block in blocks {
            match block {
                Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                    visit_inlines(inlines, warnings, convert);
                }
                Block::LineBlock(lines) => {
                    for line in lines {
                        visit_inlines(line, warnings, convert);
                    }
                }
                Block::BlockQuote(children) | Block::Div(_, children) => {
                    visit_blocks(children, warnings, convert);
                }
                Block::BulletList(items) | Block::OrderedList(_, items) => {
                    for item in items {
                        visit_blocks(item, warnings, convert);
                    }
                }
                Block::DefinitionList(items) => {
                    for (term, definitions) in items {
                        visit_inlines(term, warnings, convert);
                        for definition in definitions {
                            visit_blocks(definition, warnings, convert);
                        }
                    }
                }
                Block::Figure(_, caption, content) => {
                    visit_caption(caption, warnings, convert);
                    visit_blocks(content, warnings, convert);
                }
                Block::Table(table) => {
                    visit_caption(&table.caption, warnings, convert);
                    for row in
                        table
                            .head
                            .rows
                            .iter()
                            .chain(table.bodies.iter().flat_map(|body| {
                                body.intermediate_head.iter().chain(&body.body_rows)
                            }))
                            .chain(&table.foot.rows)
                    {
                        for cell in &row.cells {
                            visit_blocks(&cell.blocks, warnings, convert);
                        }
                    }
                }
                Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
            }
        }
    }

    let mut warnings = Vec::new();
    if with_metadata {
        for value in document.metadata.values() {
            visit_metadata(value, &mut warnings, convert);
        }
    }
    visit_blocks(&document.blocks, &mut warnings, convert);
    warnings
}

/// Render TeX as MathML with a TeX annotation for lossless HTML-to-AST reads.
pub fn tex_to_mathml(source: &str, kind: MathType) -> Result<String, String> {
    if source.len() > MAX_MATH_XML_BYTES {
        return Err("TeX source exceeds the math conversion size limit".to_owned());
    }
    let display = match kind {
        MathType::InlineMath => latex2mathml::DisplayStyle::Inline,
        MathType::DisplayMath => latex2mathml::DisplayStyle::Block,
    };
    if (source.contains("\\text") || source.contains("\\operatorname"))
        && source
            .chars()
            .any(|character| matches!(character, '<' | '>' | '&'))
    {
        return Err("unsafe special character in TeX text command".to_owned());
    }
    let converted =
        latex2mathml::latex_to_mathml(source, display).map_err(|error| error.to_string())?;
    if let Some(start) = converted.find("[PARSE ERROR:") {
        let error = converted[start..]
            .split_once("</mtext>")
            .map(|(error, _)| error)
            .unwrap_or(&converted[start..]);
        return Err(format!("unsupported TeX construct: {error}"));
    }
    if converted.contains("</mro>") {
        return Err("malformed MathML generated from TeX".to_owned());
    }
    let converted = converted
        .replace("<mo><</mo>", "<mo>&lt;</mo>")
        .replace("<mo>></mo>", "<mo>&gt;</mo>")
        .replace(
            "<mtd>",
            "<mtd columnalign=\"center\" style=\"text-align: center\">",
        );
    let converted_root = parse_math_xml(&converted)
        .map_err(|error| format!("invalid MathML generated from TeX: {error}"))?;
    if converted_root.name != "math" {
        return Err("TeX converter did not produce a MathML root".to_owned());
    }
    let (_, body) = converted
        .split_once('>')
        .expect("latex2mathml returns a math element");
    let body = body
        .strip_suffix("</math>")
        .expect("latex2mathml closes its math element");
    let body = if converted_root.children.len() == 1 {
        body.to_owned()
    } else {
        format!("<mrow>{body}</mrow>")
    };

    let mathml = format!(
        "<math display=\"{}\" xmlns=\"http://www.w3.org/1998/Math/MathML\"><semantics>{body}<annotation encoding=\"application/x-tex\">{}</annotation></semantics></math>",
        display,
        escape_xml_text(source),
    );
    parse_math_xml(&mathml)
        .map_err(|error| format!("invalid MathML generated from TeX: {error}"))?;
    Ok(mathml)
}

/// Render the deliberately small, offline TeX subset used by HTML's plain math method.
///
/// The renderer supports identifiers, numbers, common binary operators, grouping,
/// and single-level sub/superscripts. Everything else is returned to the caller
/// for Pandoc-compatible literal fallback and a diagnostic.
pub fn tex_to_plain_html(source: &str) -> Result<String, String> {
    if source.len() > MAX_MATH_XML_BYTES {
        return Err("TeX source exceeds the math conversion size limit".to_owned());
    }
    let mut parser = PlainHtmlParser {
        chars: source.chars().collect(),
        pos: 0,
        depth: 0,
        script_depth: 0,
    };
    let rendered = parser.expression(false)?;
    if parser.pos != parser.chars.len() {
        return Err("unexpected closing delimiter in TeX".to_owned());
    }
    Ok(rendered)
}

struct PlainHtmlParser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
    script_depth: usize,
}

impl PlainHtmlParser {
    fn expression(&mut self, grouped: bool) -> Result<String, String> {
        if self.depth >= 128 {
            return Err("TeX expression exceeds the nesting limit".to_owned());
        }
        self.depth += 1;
        let mut output = String::new();
        while let Some(&character) = self.chars.get(self.pos) {
            if character == '}' {
                if grouped {
                    break;
                }
                return Err("unexpected closing delimiter in TeX".to_owned());
            }
            if character.is_whitespace() {
                self.pos += 1;
                continue;
            }
            if matches!(character, '+' | '-' | '=' | '<' | '>' | '\u{2212}') {
                if !output.is_empty() {
                    output.push('\u{2005}');
                }
                output.push_str(&escape_math_text(&character.to_string()));
                output.push('\u{2005}');
                self.pos += 1;
                continue;
            }
            let mut atom = self.atom()?;
            let mut has_subscript = false;
            let mut has_superscript = false;
            while matches!(self.chars.get(self.pos), Some('^' | '_')) {
                if self.script_depth > 0 {
                    return Err("nested TeX scripts are unsupported in plain math".to_owned());
                }
                let operator = self.chars[self.pos];
                self.pos += 1;
                let seen = if operator == '^' {
                    &mut has_superscript
                } else {
                    &mut has_subscript
                };
                if *seen {
                    return Err("repeated TeX script operator in plain math".to_owned());
                }
                *seen = true;
                self.script_depth += 1;
                let script = self.script_argument();
                self.script_depth -= 1;
                let script = script?;
                let tag = if operator == '^' { "sup" } else { "sub" };
                atom = format!("{atom}<{tag}>{script}</{tag}>");
            }
            output.push_str(&atom);
        }
        if grouped && self.chars.get(self.pos) != Some(&'}') {
            return Err("unclosed group in TeX".to_owned());
        }
        self.depth -= 1;
        Ok(output)
    }

    fn atom(&mut self) -> Result<String, String> {
        let character = *self
            .chars
            .get(self.pos)
            .ok_or_else(|| "missing TeX atom".to_owned())?;
        if character == '{' {
            self.pos += 1;
            let value = self.expression(true)?;
            self.pos += 1;
            return Ok(value);
        }
        if character == '\\' {
            self.pos += 1;
            let command_start = self.pos;
            while self
                .chars
                .get(self.pos)
                .is_some_and(|character| character.is_ascii_alphabetic())
            {
                self.pos += 1;
            }
            if command_start == self.pos {
                return Err("unsupported TeX command in plain math".to_owned());
            }
            let command = self.chars[command_start..self.pos]
                .iter()
                .collect::<String>();
            let greek = match command.as_str() {
                "alpha" => 'α',
                "beta" => 'β',
                "gamma" => 'γ',
                "delta" => 'δ',
                "epsilon" => 'ϵ',
                "varepsilon" => 'ε',
                "zeta" => 'ζ',
                "eta" => 'η',
                "theta" => 'θ',
                "vartheta" => 'ϑ',
                "iota" => 'ι',
                "kappa" => 'κ',
                "lambda" => 'λ',
                "mu" => 'μ',
                "nu" => 'ν',
                "xi" => 'ξ',
                "omicron" => 'ο',
                "pi" => 'π',
                "varpi" => 'ϖ',
                "rho" => 'ρ',
                "varrho" => '𝜚',
                "sigma" => 'σ',
                "varsigma" => '𝜍',
                "tau" => 'τ',
                "upsilon" => 'υ',
                "phi" => 'ϕ',
                "varphi" => 'φ',
                "chi" => 'χ',
                "psi" => 'ψ',
                "omega" => 'ω',
                "Gamma" => 'Γ',
                "Delta" => 'Δ',
                "Theta" => 'Θ',
                "Lambda" => 'Λ',
                "Xi" => 'Ξ',
                "Pi" => 'Π',
                "Sigma" => 'Σ',
                "Upsilon" => 'Υ',
                "Phi" => 'Φ',
                "Psi" => 'Ψ',
                "Omega" => 'Ω',
                _ => {
                    return Err(format!(
                        "unsupported TeX command \\\\{command} in plain math"
                    ));
                }
            };
            let text = escape_math_text(&greek.to_string());
            return Ok(format!("<em>{text}</em>"));
        }
        if !character.is_ascii_alphanumeric() {
            return Err(format!("unsupported TeX character {character:?}"));
        }
        self.pos += 1;
        let text = escape_math_text(&character.to_string());
        if character.is_ascii_alphabetic() {
            Ok(format!("<em>{text}</em>"))
        } else {
            Ok(text)
        }
    }

    fn script_argument(&mut self) -> Result<String, String> {
        let next = *self
            .chars
            .get(self.pos)
            .ok_or_else(|| "missing TeX script argument".to_owned())?;
        if next == '{' {
            self.pos += 1;
            let value = self.expression(true)?;
            self.pos += 1;
            Ok(value)
        } else {
            self.atom()
        }
    }
}

fn escape_math_text(source: &str) -> String {
    let mut escaped = String::new();
    for character in source.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

/// Render the supported MathML subset as an Office Math Markup Language tree.
pub fn tex_to_omml(source: &str, kind: MathType) -> Result<String, String> {
    let mathml = tex_to_mathml(source, kind)?;
    let root = parse_math_xml(&mathml)?;
    if root.name != "math" {
        return Err("MathML parser did not produce a math root".to_owned());
    }
    let body = root
        .children
        .iter()
        .map(mathml_node_to_omml)
        .collect::<Result<String, _>>()?;
    Ok(format!(
        "<m:oMath xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\">{body}</m:oMath>"
    ))
}

fn mathml_node_to_omml(node: &XmlNode) -> Result<String, String> {
    let content = || {
        node.children
            .iter()
            .map(mathml_node_to_omml)
            .collect::<Result<String, _>>()
    };
    match node.name.as_str() {
        "math" | "semantics" | "mstyle" => content(),
        "mrow"
            if node.children.len() == 3
                && node
                    .children
                    .first()
                    .is_some_and(|child| child.name == "mo")
                && node.children.last().is_some_and(|child| child.name == "mo")
                && node
                    .children
                    .first()
                    .and_then(|child| child.attr("stretchy"))
                    == Some("true") =>
        {
            let begin = escape_xml_text(&node.children[0].inner_text());
            let end = escape_xml_text(&node.children[2].inner_text());
            let body = mathml_node_to_omml(&node.children[1])?;
            Ok(format!(
                "<m:d><m:dPr><m:begChr m:val=\"{begin}\"/><m:endChr m:val=\"{end}\"/></m:dPr><m:e>{body}</m:e></m:d>"
            ))
        }
        "mrow" => content(),
        "annotation" => Ok(String::new()),
        "mi" | "mn" | "mo" | "mtext" => Ok(format!(
            "<m:r><m:t>{}</m:t></m:r>",
            escape_xml_text(&node.inner_text())
        )),
        "mfrac" => {
            let numerator = node.children.first().ok_or("fraction numerator missing")?;
            let denominator = node.children.get(1).ok_or("fraction denominator missing")?;
            Ok(format!(
                "<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>",
                mathml_node_to_omml(numerator)?,
                mathml_node_to_omml(denominator)?
            ))
        }
        "msup" | "msub" => {
            let base = mathml_node_to_omml(node.children.first().ok_or("script base missing")?)?;
            let script =
                mathml_node_to_omml(node.children.get(1).ok_or("script argument missing")?)?;
            let (tag, slot) = if node.name == "msup" {
                ("sSup", "sup")
            } else {
                ("sSub", "sub")
            };
            Ok(format!(
                "<m:{tag}><m:{tag}Pr/><m:e>{base}</m:e><m:{slot}>{script}</m:{slot}></m:{tag}>"
            ))
        }
        "msubsup" => Ok(format!(
            "<m:sSubSup><m:sSubSupPr/><m:e>{}</m:e><m:sub>{}</m:sub><m:sup>{}</m:sup></m:sSubSup>",
            mathml_node_to_omml(node.children.first().ok_or("script base missing")?)?,
            mathml_node_to_omml(node.children.get(1).ok_or("subscript missing")?)?,
            mathml_node_to_omml(node.children.get(2).ok_or("superscript missing")?)?
        )),
        "msqrt" | "mroot" => {
            let (degree, radicand) = if node.name == "mroot" {
                (
                    mathml_node_to_omml(node.children.get(1).ok_or("root degree missing")?)?,
                    mathml_node_to_omml(node.children.first().ok_or("radicand missing")?)?,
                )
            } else {
                (String::new(), content()?)
            };
            let hide_degree = if degree.is_empty() {
                "<m:degHide m:val=\"1\"/>"
            } else {
                ""
            };
            Ok(format!(
                "<m:rad><m:radPr>{hide_degree}</m:radPr><m:deg>{degree}</m:deg><m:e>{radicand}</m:e></m:rad>"
            ))
        }
        "mtable" => {
            let mut rows = String::new();
            for row in &node.children {
                if row.name != "mtr" {
                    return Err("unexpected child in MathML table".to_owned());
                }
                let mut cells = String::new();
                for cell in &row.children {
                    if cell.name != "mtd" {
                        return Err("unexpected child in MathML table row".to_owned());
                    }
                    let cell_contents = cell
                        .children
                        .iter()
                        .map(mathml_node_to_omml)
                        .collect::<Result<String, _>>()?;
                    cells.push_str(&format!("<m:e>{cell_contents}</m:e>"));
                }
                rows.push_str(&format!("<m:mr>{cells}</m:mr>"));
            }
            Ok(format!("<m:m><m:mPr/>{rows}</m:m>"))
        }
        "mfenced" => {
            let begin = escape_xml_text(node.attr("open").unwrap_or("("));
            let end = escape_xml_text(node.attr("close").unwrap_or(")"));
            Ok(format!(
                "<m:d><m:dPr><m:begChr m:val=\"{begin}\"/><m:endChr m:val=\"{end}\"/></m:dPr><m:e>{}</m:e></m:d>",
                content()?
            ))
        }
        other => Err(format!("unsupported MathML construct for OMML: <{other}>")),
    }
}

/// Recover TeX from an OMML fragment for document-reader adapters.
pub fn omml_to_tex(source: &str) -> Result<String, String> {
    let root = parse_math_xml(source)?;
    if root.name != "omath" {
        return Err("OMML fragment has no m:oMath root".to_owned());
    }
    omml_node_to_tex(&root)
}

fn omml_node_to_tex(node: &XmlNode) -> Result<String, String> {
    let content = || {
        node.children
            .iter()
            .map(omml_node_to_tex)
            .collect::<Result<String, _>>()
    };
    match node.name.as_str() {
        "omath" | "e" | "r" | "num" | "den" | "sup" | "sub" => content(),
        "t" => Ok(node.inner_text()),
        "pr" | "fsupr" | "fpr" | "ssubpr" | "ssuppr" | "ssubsuppr" | "radpr" | "dpr" | "mmpr"
        | "mrpr" => Ok(String::new()),
        "f" => {
            let numerator = node.children.iter().find(|child| child.name == "num");
            let denominator = node.children.iter().find(|child| child.name == "den");
            Ok(format!(
                "\\frac{{{}}}{{{}}}",
                omml_node_to_tex(numerator.ok_or("OMML fraction numerator missing")?)?,
                omml_node_to_tex(denominator.ok_or("OMML fraction denominator missing")?)?
            ))
        }
        "ssup" | "ssub" => {
            let base = node.children.iter().find(|child| child.name == "e");
            let script_name = if node.name == "ssup" { "sup" } else { "sub" };
            let script = node.children.iter().find(|child| child.name == script_name);
            let operator = if node.name == "ssup" { '^' } else { '_' };
            Ok(format!(
                "{{{}}}{operator}{{{}}}",
                omml_node_to_tex(base.ok_or("OMML script base missing")?)?,
                omml_node_to_tex(script.ok_or("OMML script argument missing")?)?
            ))
        }
        "ssubsup" => Ok(format!(
            "{{{}}}_{{{}}}^{{{}}}",
            omml_node_to_tex(
                node.children
                    .iter()
                    .find(|child| child.name == "e")
                    .ok_or("OMML script base missing")?
            )?,
            omml_node_to_tex(
                node.children
                    .iter()
                    .find(|child| child.name == "sub")
                    .ok_or("OMML subscript missing")?
            )?,
            omml_node_to_tex(
                node.children
                    .iter()
                    .find(|child| child.name == "sup")
                    .ok_or("OMML superscript missing")?
            )?
        )),
        "rad" => {
            let mut degree = None;
            let mut radicand = None;
            let mut hidden_degree = false;
            for child in &node.children {
                match child.name.as_str() {
                    "radpr" => {
                        hidden_degree = child.children.iter().any(|property| {
                            property.name == "deghide" && property.attr("val") == Some("1")
                        })
                    }
                    "deg" => degree = Some(omml_node_to_tex(child)?),
                    "e" => radicand = Some(omml_node_to_tex(child)?),
                    _ => {}
                }
            }
            let radicand = radicand.ok_or("OMML radicand missing")?;
            if hidden_degree || degree.as_deref().unwrap_or_default().is_empty() {
                Ok(format!("\\sqrt{{{radicand}}}"))
            } else {
                Ok(format!("\\sqrt[{}]{{{radicand}}}", degree.unwrap()))
            }
        }
        "m" => {
            let rows = node
                .children
                .iter()
                .filter(|child| child.name == "mr")
                .map(|row| {
                    row.children
                        .iter()
                        .filter(|cell| cell.name == "e")
                        .map(omml_node_to_tex)
                        .collect::<Result<Vec<_>, _>>()
                        .map(|cells| cells.join("&"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(format!(
                "\\begin{{matrix}}{}\\end{{matrix}}",
                rows.join(r"\\")
            ))
        }
        "d" => {
            let properties = node.children.iter().find(|child| child.name == "dpr");
            let begin = properties
                .and_then(|properties| {
                    properties
                        .children
                        .iter()
                        .find(|child| child.name == "begchr")
                })
                .and_then(|property| property.attr("val"))
                .unwrap_or("(");
            let end = properties
                .and_then(|properties| {
                    properties
                        .children
                        .iter()
                        .find(|child| child.name == "endchr")
                })
                .and_then(|property| property.attr("val"))
                .unwrap_or(")");
            let body = node.children.iter().find(|child| child.name == "e");
            Ok(format!(
                "\\left{begin}{}\\right{end}",
                omml_node_to_tex(body.ok_or("OMML delimiter expression missing")?)?
            ))
        }
        other => Err(format!("unsupported OMML construct: <{other}>")),
    }
}

fn escape_xml_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::{omml_to_tex, tex_to_mathml, tex_to_omml, tex_to_plain_html};
    use folio_core::model::MathType;

    #[test]
    fn unsupported_or_unsafe_tex_is_rejected_for_visible_fallback() {
        assert!(tex_to_mathml(r"\unknowncommand{x}", MathType::InlineMath).is_err());
        assert!(tex_to_mathml(r"\text{<script>alert(1)</script>}", MathType::InlineMath).is_err());
    }

    #[test]
    fn omml_preserves_fraction_and_superscript_structure_and_round_trips() {
        let omml = tex_to_omml(r"\frac{a}{b}+x^2+\alpha", MathType::InlineMath).unwrap();
        assert!(omml.starts_with(
            "<m:oMath xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\">"
        ));
        assert!(omml.contains("<m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f>"));
        assert!(omml.contains("<m:sSup>"));
        assert_eq!(omml_to_tex(&omml).unwrap(), r"\frac{a}{b}+{x}^{2}+α");
    }

    #[test]
    fn omml_preserves_matrix_rows_and_cells_and_round_trips() {
        let omml =
            tex_to_omml(r"\begin{matrix}a&b\\c&d\end{matrix}", MathType::DisplayMath).unwrap();
        assert!(omml.contains("<m:m><m:mPr/><m:mr>"));
        assert!(
            omml.contains("<m:e><m:r><m:t>a</m:t></m:r></m:e><m:e><m:r><m:t>b</m:t></m:r></m:e>")
        );
        assert!(
            omml.contains("<m:e><m:r><m:t>c</m:t></m:r></m:e><m:e><m:r><m:t>d</m:t></m:r></m:e>")
        );
        assert_eq!(
            omml_to_tex(&omml).unwrap(),
            r"\begin{matrix}a&b\\c&d\end{matrix}"
        );
    }

    #[test]
    fn fenced_matrix_delimiters_survive_the_omml_round_trip() {
        let omml = tex_to_omml(
            r"\begin{pmatrix}a&b\\c&d\end{pmatrix}",
            MathType::DisplayMath,
        )
        .unwrap();
        assert!(
            omml.contains("<m:d><m:dPr><m:begChr m:val=\"(\"/><m:endChr m:val=\")\"/></m:dPr>")
        );
        assert_eq!(
            omml_to_tex(&omml).unwrap(),
            r"\left(\begin{matrix}a&b\\c&d\end{matrix}\right)"
        );
    }

    #[test]
    fn mathml_contains_rendered_expression_and_escaped_tex_annotation() {
        let mathml = tex_to_mathml(r"x < y + \alpha", MathType::InlineMath).unwrap();
        assert!(mathml.contains("display=\"inline\""));
        assert!(mathml.contains("<semantics><mrow>"));
        assert!(mathml.contains("<mo>&lt;</mo>"));
        assert!(mathml.contains("encoding=\"application/x-tex\">x &lt; y + \\alpha</annotation>"));
    }

    #[test]
    fn plain_html_supports_semantic_scripts_and_fixed_greek_commands() {
        assert_eq!(tex_to_plain_html("x^2").unwrap(), "<em>x</em><sup>2</sup>");
        assert_eq!(
            tex_to_plain_html("x_1 + y").unwrap(),
            "<em>x</em><sub>1</sub>\u{2005}+\u{2005}<em>y</em>"
        );
        assert_eq!(
            tex_to_plain_html(r"\alpha + \beta + \gamma + \pi + \Omega").unwrap(),
            "<em>α</em>\u{2005}+\u{2005}<em>β</em>\u{2005}+\u{2005}<em>γ</em>\u{2005}+\u{2005}<em>π</em>\u{2005}+\u{2005}<em>Ω</em>"
        );
        assert_eq!(
            tex_to_plain_html(r"\varrho + \varsigma").unwrap(),
            "<em>𝜚</em>\u{2005}+\u{2005}<em>𝜍</em>"
        );
        assert!(tex_to_plain_html(r"\unknowncommand{x}").is_err());
        assert!(tex_to_plain_html("x^a^b").is_err());
        assert!(tex_to_plain_html("x^{y^2}").is_err());
    }
}
