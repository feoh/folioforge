//! Directives (`.. name:: argument`, options, body) and substitution
//! definitions built from them.
use super::blocks::strip_trailing_newlines;
use super::inlines::{self, escape_uri, text};
use super::{Parser, is_space};
use folio_core::model::{Attr, Block, Caption, Inline, MathType, Target};

/// A parsed directive before interpretation.
pub(super) struct Directive {
    label: String,
    top: String,
    pub(super) fields: Vec<(String, String)>,
    pub(super) body: String,
}

impl Directive {
    pub(super) fn argument(&self) -> &str {
        trim(&self.top)
    }

    pub(super) fn field(&self, name: &str) -> Option<String> {
        self.fields
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| trim(value).to_owned())
    }

    pub(super) fn name(&self) -> String {
        self.field("name").unwrap_or_default()
    }

    pub(super) fn classes(&self) -> Vec<String> {
        words(&self.field("class").unwrap_or_default())
    }

    fn key_values(&self) -> Vec<(String, String)> {
        self.fields
            .iter()
            .filter(|(key, _)| key != "name" && key != "class")
            .map(|(key, value)| (key.clone(), trim(value).to_owned()))
            .collect()
    }

    /// The body with the two trailing newlines Pandoc appends.
    fn body_text(&self) -> String {
        format!("{}\n\n", self.body)
    }

    /// Pandoc's `imgAttr`.
    fn image_attr(&self, class_field: &str) -> Attr {
        let mut align = self.field(class_field).unwrap_or_default();
        if let Some(value) = self.field("align") {
            align.push_str("align-");
            align.push_str(&value);
        }
        let mut classes = self.classes();
        classes.extend(words(&align));
        let scale = self
            .field("scale")
            .and_then(|value| match value.strip_suffix('%') {
                Some(number) => read_double(number).map(|n| n / 100.0),
                None => read_double(&value),
            });
        let mut key_values = Vec::new();
        for key in ["width", "height"] {
            let dimension = self
                .field(key)
                .and_then(|value| Dimension::parse(&value.replace(is_space, "")));
            if let Some(dimension) = dimension {
                let dimension = match scale {
                    Some(factor) => dimension.scale(factor),
                    None => dimension,
                };
                key_values.push((key.to_owned(), dimension.show()));
            }
        }
        Attr {
            identifier: self.name(),
            classes,
            key_values,
        }
    }
}

fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

fn words(text: &str) -> Vec<String> {
    text.split(is_space)
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Haskell's `read` for a `Double` written as digits with an optional
/// fractional part.
fn read_double(text: &str) -> Option<f64> {
    let text = trim(text);
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let valid = !whole.is_empty()
        && whole.chars().all(|ch| ch.is_ascii_digit())
        && (!text.contains('.')
            || (!fraction.is_empty() && fraction.chars().all(|ch| ch.is_ascii_digit())));
    if valid { text.parse().ok() } else { None }
}

/// Pandoc's `Dimension` for image sizes.
enum Dimension {
    Pixel(i64),
    Centimeter(f64),
    Millimeter(f64),
    Inch(f64),
    Percent(f64),
    Em(f64),
}

impl Dimension {
    /// Pandoc's `lengthToDim`.
    fn parse(text: &str) -> Option<Self> {
        let split = text
            .find(|ch: char| !(ch.is_ascii_digit() || ch == '.'))
            .unwrap_or(text.len());
        let number = read_double(&text[..split])?;
        Some(match &text[split..] {
            "cm" => Self::Centimeter(number),
            "mm" => Self::Millimeter(number),
            "in" | "inch" => Self::Inch(number),
            "%" => Self::Percent(number),
            "px" | "" => Self::Pixel(number.floor() as i64),
            "pt" => Self::Inch(number / 72.0),
            "pc" => Self::Inch(number / 6.0),
            "em" => Self::Em(number),
            _ => return None,
        })
    }

    fn scale(self, factor: f64) -> Self {
        match self {
            Self::Pixel(value) => Self::Pixel(round_half_even(factor * value as f64)),
            Self::Centimeter(value) => Self::Centimeter(factor * value),
            Self::Millimeter(value) => Self::Millimeter(factor * value),
            Self::Inch(value) => Self::Inch(factor * value),
            Self::Percent(value) => Self::Percent(factor * value),
            Self::Em(value) => Self::Em(factor * value),
        }
    }

    fn show(&self) -> String {
        match self {
            Self::Pixel(value) => format!("{value}px"),
            Self::Centimeter(value) => format!("{}cm", show_fl(*value)),
            Self::Millimeter(value) => format!("{}mm", show_fl(*value)),
            Self::Inch(value) => format!("{}in", show_fl(*value)),
            Self::Percent(value) => format!("{}%", show_double(*value)),
            Self::Em(value) => format!("{}em", show_fl(*value)),
        }
    }
}

fn round_half_even(value: f64) -> i64 {
    let rounded = value.round();
    if (value - value.trunc()).abs() == 0.5 && rounded as i64 % 2 != 0 {
        (rounded - value.signum()) as i64
    } else {
        rounded as i64
    }
}

/// Pandoc's `showFl`: five decimals with trailing zeros removed.
fn show_fl(value: f64) -> String {
    let text = format!("{value:.5}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Haskell's `show` for a `Double` in the ordinary range.
fn show_double(value: f64) -> String {
    if value != 0.0 && (value.abs() < 0.1 || value.abs() >= 1e7) {
        let text = format!("{value:e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let mantissa = if mantissa.contains('.') {
            mantissa.to_owned()
        } else {
            format!("{mantissa}.0")
        };
        return format!("{mantissa}e{exponent}");
    }
    let text = format!("{value}");
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

const ADMONITIONS: &[&str] = &[
    "attention",
    "caution",
    "danger",
    "error",
    "hint",
    "important",
    "note",
    "tip",
    "warning",
];

impl Parser<'_, '_> {
    /// `.. name:: ...` as a block.
    pub(super) fn directive(&mut self) -> Option<Vec<Block>> {
        if !self.eat_str("..") {
            return None;
        }
        let directive = self.directive_parts()?;
        match directive.label.as_str() {
            "include" => self.include(&directive),
            "toctree" => Some(self.toctree(&directive)),
            "class" => self.class(&directive),
            _ => Some(self.interpret(directive)),
        }
    }

    /// `.. |name| directive:: ...`: registered, producing no blocks.
    pub(super) fn substitution_definition(&mut self) -> Option<Vec<Block>> {
        if !self.eat_str("..") || self.skip_spaces() == 0 || self.peek() != Some('|') {
            return None;
        }
        let start = self.pos;
        self.pos += 1;
        if self.peek().is_none_or(is_space) {
            return None;
        }
        let mut alt = inlines::Builder::default();
        let mut first = true;
        loop {
            if !first && self.eat('|') {
                break;
            }
            first = false;
            alt.extend(self.inline()?);
        }
        self.last_str_end = None;
        let raw: String = self.c[start + 1..self.pos - 1].iter().collect();
        let alt = alt.trimmed();
        let directive = self.directive_parts()?;
        // Pages of a `toctree` are documents, which cannot stand in a line.
        let mut blocks = match directive.label.as_str() {
            "include" => self.include(&directive)?,
            "class" => self.class(&directive)?,
            _ => self.interpret(directive),
        };
        if let [Block::Para(inlines)] = blocks.as_mut_slice()
            && let Some(image_alt) = only_image_alt(inlines)
            && is_default_alt(image_alt)
        {
            *image_alt = alt;
        }
        self.st.substitutions.insert(super::to_key(&raw), blocks);
        Some(Vec::new())
    }

    /// Pandoc's `directive'`: label, argument lines, options and body.
    fn directive_parts(&mut self) -> Option<Directive> {
        if self.skip_spaces() == 0 {
            return None;
        }
        let label_start = self.pos;
        loop {
            if self.starts_with("::") && self.pos > label_start {
                break;
            }
            match self.peek() {
                Some(ch) if ch.is_alphabetic() || ch == '-' => self.pos += 1,
                _ => return None,
            }
        }
        let label: String = self.c[label_start..self.pos].iter().collect();
        self.pos += 2;
        self.skip_spaces();
        let mut top = self.any_line().unwrap_or_default();
        loop {
            let indent = self.count_spaces(self.pos);
            if indent == 0 || self.blank_line_at(self.pos) || self.is_field_line() {
                break;
            }
            self.pos += indent;
            top.push('\n');
            top.push_str(&self.any_line().unwrap_or_default());
        }
        let mut fields = Vec::new();
        while let Some(field) = self.raw_field_item(1) {
            fields.push(field);
        }
        let label = label.to_lowercase();
        // Such a directive ends here, and what follows is a block quote.
        let has_file = label == "raw" && fields.iter().any(|(name, _)| name == "file");
        let save = self.pos;
        let body = if !has_file && self.blank_lines().is_some() {
            match self.indented_block() {
                Some(body) => body,
                None => {
                    self.pos = save;
                    String::new()
                }
            }
        } else {
            String::new()
        };
        self.blank_lines();
        Some(Directive {
            label,
            top,
            fields,
            body,
        })
    }

    fn is_field_line(&mut self) -> bool {
        let save = self.pos;
        let found = self.raw_field_item(1).is_some();
        self.pos = save;
        found
    }

    /// `.. role:: name(base)`. Only code keeps the classes of a base role.
    fn define_role(&mut self, declaration: &str, directive: &Directive) {
        let (name, parent) = declaration.split_once('(').unwrap_or((declaration, ""));
        let name = name.split_whitespace().next().unwrap_or_default();
        if name.is_empty() {
            return;
        }
        let parent = parent.split(')').next().unwrap_or_default().trim();
        let parent = if parent.is_empty() { "span" } else { parent };
        let mut role = self
            .st
            .roles
            .get(parent)
            .cloned()
            .unwrap_or_else(|| super::Role {
                base: parent.to_owned(),
                format: String::new(),
                classes: Vec::new(),
            });
        if let Some(format) = directive.field("format") {
            role.format = format;
        }
        let classes = directive.field("class").unwrap_or_else(|| name.to_owned());
        role.classes
            .extend(classes.split_whitespace().map(str::to_owned));
        if role.base == "code"
            && let Some(language) = directive.field("language")
        {
            role.classes.push(language);
        }
        for (field, _) in &directive.fields {
            let parent = match field.as_str() {
                "language" if role.base == "code" => continue,
                "format" if role.base == "raw" => continue,
                "language" => " [because parent of role is not :code:]",
                "format" => " [because parent of role is not :raw:]",
                // Also `class`, though it counts.
                _ => "",
            };
            self.skip(format!(":{field}:{parent}"));
        }
        for name in ["language", "format"] {
            let fields = directive.fields.iter().filter(|(field, _)| field == name);
            if fields.count() > 1 {
                self.skip(format!(":{name}: [after first in definition of role]"));
            }
        }
        self.st.roles.insert(name.to_owned(), role);
    }

    /// `.. class::`, for its body or the next block. Pandoc sees a comment if
    /// there is neither.
    fn class(&mut self, directive: &Directive) -> Option<Vec<Block>> {
        let attr = Attr {
            identifier: directive.name(),
            classes: words(&directive.top),
            key_values: directive
                .fields
                .iter()
                .map(|(key, value)| (key.clone(), value.trim_end_matches(is_space).to_owned()))
                .collect(),
        };
        if !directive.body.is_empty() {
            let children = self.parse_blocks_text(&directive.body_text(), false);
            return Some(vec![Block::Div(attr, children)]);
        }
        let mut children = self.block()?;
        // Pandoc joins a name to the identifier of the heading, which breaks the
        // links to both.
        if attr.identifier.is_empty()
            && let [Block::Header(_, own, _)] = children.as_mut_slice()
        {
            own.classes.extend(attr.classes);
            own.key_values.extend(attr.key_values);
            return Some(children);
        }
        Some(vec![Block::Div(attr, children)])
    }

    fn interpret(&mut self, directive: Directive) -> Vec<Block> {
        let label = directive.label.as_str();
        let name = directive.name();
        let classes = directive.classes();
        let key_values = directive.key_values();
        let body = directive.body_text();
        let top = trim(&directive.top).to_owned();
        match label {
            "role" => {
                self.define_role(&top, &directive);
                Vec::new()
            }
            "default-role" => {
                self.st.default_role = if top.is_empty() {
                    "title-reference".to_owned()
                } else {
                    top
                };
                Vec::new()
            }
            "raw" => {
                let text = self.raw_text(&directive);
                vec![Block::RawBlock(top, strip_trailing_newlines(&text))]
            }
            "container" => {
                let mut all = vec!["container".to_owned()];
                all.extend(words(&top));
                all.extend(classes);
                let contents = self.parse_blocks_text(&body, false);
                vec![Block::Div(
                    Attr {
                        identifier: name,
                        classes: all,
                        key_values: Vec::new(),
                    },
                    contents,
                )]
            }
            "replace" => vec![Block::Para(self.parse_inline_text(&top))],
            "unicode" => vec![Block::Para(text(
                &words(&top)
                    .iter()
                    .take_while(|word| *word != "..")
                    .map(|word| unicode_code(word))
                    .collect::<Vec<_>>()
                    .join(" "),
            ))],
            "date" => {
                let format = if top.is_empty() { "%Y-%m-%d" } else { &top };
                vec![Block::Para(text(&super::date::now(format)))]
            }
            "compound" => self.parse_blocks_text(&body, false),
            "epigraph" | "highlights" | "pull-quote" => {
                vec![Block::BlockQuote(self.parse_blocks_text(&body, false))]
            }
            "rubric" => vec![Block::Para(vec![Inline::Strong(
                self.parse_inline_text(&top),
            )])],
            "line-block" => {
                let lines = strip_trailing_newlines(&directive.body)
                    .split('\n')
                    .map(|line| self.parse_inline_text(line))
                    .collect();
                vec![Block::LineBlock(lines)]
            }
            "topic" | "sidebar" => {
                let mut title = top.clone();
                if label == "sidebar"
                    && let Some(subtitle) = directive.field("subtitle")
                    && !subtitle.is_empty()
                {
                    title.push_str(":  ");
                    title.push_str(&subtitle);
                }
                let mut contents = vec![Block::Para(vec![Inline::Strong(
                    self.parse_inline_text(&title),
                )])];
                contents.extend(self.parse_blocks_text(&body, false));
                let mut all = vec![label.to_owned()];
                all.extend(classes);
                vec![Block::Div(
                    Attr {
                        identifier: name,
                        classes: all,
                        key_values,
                    },
                    contents,
                )]
            }
            "code" | "code-block" | "sourcecode" => {
                let mut all = words(&top);
                let mut values = Vec::new();
                if let Some(start) = directive.field("number-lines") {
                    all.push("numberLines".to_owned());
                    if !start.is_empty() {
                        values.push(("startFrom".to_owned(), start));
                    }
                }
                all.extend(classes);
                values.extend(
                    key_values
                        .into_iter()
                        .filter(|(key, _)| key != "number-lines"),
                );
                vec![Block::CodeBlock(
                    Attr {
                        identifier: name,
                        classes: all,
                        key_values: values,
                    },
                    strip_trailing_newlines(&directive.body),
                )]
            }
            "math" => {
                let source = format!("{}\n\n{}", directive.top, directive.body);
                let mut chunks = Vec::new();
                let mut current: Vec<&str> = Vec::new();
                for line in source.split('\n') {
                    if trim(line).is_empty() {
                        if !current.is_empty() {
                            chunks.push(current.join("\n"));
                            current.clear();
                        }
                    } else {
                        current.push(line);
                    }
                }
                if !current.is_empty() {
                    chunks.push(current.join("\n"));
                }
                let formulas = chunks
                    .into_iter()
                    .map(|chunk| Inline::Math(MathType::DisplayMath, trim(&chunk).to_owned()))
                    .collect();
                let attr = Attr {
                    identifier: name,
                    classes,
                    key_values,
                };
                vec![Block::Para(if attr == Attr::empty() {
                    formulas
                } else {
                    vec![Inline::Span(attr, formulas)]
                })]
            }
            "image" => {
                let source = escape_uri(&top);
                let alt = vec![Inline::Str(
                    directive.field("alt").unwrap_or_else(|| "image".to_owned()),
                )];
                let image = Inline::Image(
                    directive.image_attr("class"),
                    alt,
                    Target {
                        url: source,
                        title: String::new(),
                    },
                );
                let inline = match directive.field("target") {
                    Some(target) => inlines::link(vec![image], escape_uri(&target)),
                    None => image,
                };
                vec![Block::Para(vec![inline])]
            }
            "figure" => {
                let line = self.lines.lines_before(&self.c, self.pos);
                let name = self.st.sources.name.of_chunk(line);
                let (caption, legend) = self.nested(|parser| {
                    let outer = std::mem::replace(&mut parser.st.sources.name, name);
                    let mut inner = Parser::new(&body, parser.st, false);
                    let mut caption = inlines::Builder::default();
                    while let Some(piece) = inner.inline() {
                        caption.extend(piece);
                    }
                    inner.blank_lines();
                    let mut legend = Vec::new();
                    while let Some(blocks) = inner.block() {
                        legend.extend(blocks);
                    }
                    parser.st.sources.name = outer;
                    (caption.trimmed(), legend)
                });
                let mut long = Vec::new();
                if !caption.is_empty() {
                    long.push(Block::Plain(caption.clone()));
                }
                long.extend(legend);
                let alt = match directive.field("alt") {
                    Some(alt) => {
                        let mut label = Vec::new();
                        for word in words(&alt) {
                            if !label.is_empty() {
                                label.push(Inline::Space);
                            }
                            label.push(Inline::Str(word));
                        }
                        label
                    }
                    None => caption,
                };
                let image = Inline::Image(
                    directive.image_attr("class"),
                    alt,
                    Target {
                        url: escape_uri(&top),
                        title: String::new(),
                    },
                );
                vec![Block::Figure(
                    Attr {
                        classes: words(&directive.field("figclass").unwrap_or_default()),
                        ..Attr::empty()
                    },
                    Caption { short: None, long },
                    vec![Block::Plain(vec![image])],
                )]
            }
            "table" => {
                let title = self.nested(|parser| {
                    let mut inner = Parser::new(&top, parser.st, false);
                    let mut title = inlines::Builder::default();
                    while let Some(piece) = inner.inline() {
                        title.extend(piece);
                    }
                    title.trimmed()
                });
                let mut contents = self.parse_blocks_text(&body, false);
                let [Block::Table(table)] = contents.as_mut_slice() else {
                    self.skip(body);
                    return Vec::new();
                };
                if !title.is_empty() {
                    table.caption.long = vec![Block::Plain(title)];
                }
                let shares: Vec<f64> = words(&directive.field("widths").unwrap_or_default())
                    .iter()
                    .filter_map(|width| width.parse().ok())
                    .collect();
                if shares.len() == table.columns.len() {
                    // Columns without a width of their own have a space between them.
                    let is_simple = table.columns.iter().all(|column| column.width.is_none());
                    let gaps = if is_simple { shares.len() } else { 0 };
                    let line = self.st.columns.saturating_sub(gaps).max(1) as f64;
                    for (column, share) in table.columns.iter_mut().zip(shares) {
                        column.width = Some(share / line);
                    }
                }
                contents
            }
            "list-table" => {
                let title = self.parse_inline_text(&directive.top);
                let rows = self.parse_blocks_text(&body, false);
                let table = super::tables::list_table(
                    title,
                    rows,
                    &directive.field("widths").unwrap_or_default(),
                    directive
                        .field("header-rows")
                        .and_then(|rows| rows.parse().ok())
                        .unwrap_or(0),
                );
                match table {
                    Ok(table) => vec![table],
                    Err(message) => {
                        self.st.sources.fail::<()>(message);
                        Vec::new()
                    }
                }
            }
            "csv-table" => match self.csv_table(&directive) {
                Ok(table) => vec![table],
                Err(message) => {
                    self.st.sources.fail::<()>(format!("csv-table: {message}"));
                    Vec::new()
                }
            },
            _ if ADMONITIONS.contains(&label) || label == "admonition" => {
                let mut contents = Vec::new();
                if label != "admonition" {
                    let mut chars = label.chars();
                    let title: String = chars
                        .next()
                        .map(|first| first.to_uppercase().chain(chars).collect())
                        .unwrap_or_default();
                    contents.push(Block::Div(
                        Attr {
                            classes: vec!["title".to_owned()],
                            ..Attr::empty()
                        },
                        vec![Block::Para(vec![Inline::Str(title)])],
                    ));
                }
                contents
                    .extend(self.parse_blocks_text(&format!("{}\n\n{body}", directive.top), false));
                let mut all = vec![label.to_owned()];
                all.extend(classes);
                vec![Block::Div(
                    Attr {
                        identifier: name,
                        classes: all,
                        key_values,
                    },
                    contents,
                )]
            }
            _ => {
                // Pandoc knows these, though it does nothing special with them.
                if !matches!(label, "aafig" | "bibliography" | "highlight") {
                    self.skip(format!(".. {label}"));
                }
                let contents =
                    self.parse_blocks_text(&format!("{}\n\n{body}", directive.top), false);
                let mut all = vec![label.to_owned()];
                all.extend(classes);
                vec![Block::Div(
                    Attr {
                        identifier: name,
                        classes: all,
                        key_values,
                    },
                    contents,
                )]
            }
        }
    }
}

/// The text of an image that has these inlines for itself, linked or not.
fn only_image_alt(inlines: &mut [Inline]) -> Option<&mut Vec<Inline>> {
    match inlines {
        [Inline::Image(_, alt, _)] => Some(alt),
        [Inline::Link(_, children, _)] => match children.as_mut_slice() {
            [Inline::Image(_, alt, _)] => Some(alt),
            _ => None,
        },
        _ => None,
    }
}

fn is_default_alt(alt: &[Inline]) -> bool {
    matches!(alt, [Inline::Str(text)] if text == "image")
}

/// A `unicode` directive code: `0xA9`, `x2014`, `U+2122`, `™`,
/// `&#x2014;`, or literal text.
fn unicode_code(word: &str) -> String {
    let hex = ["0x", "\\x", "x", "U+", "u", "\\u", "&#x"]
        .iter()
        .find_map(|prefix| word.strip_prefix(prefix))
        .map(|rest| rest.strip_suffix(';').unwrap_or(rest));
    if let Some(hex) = hex
        && !hex.is_empty()
        && hex.chars().all(|ch| ch.is_ascii_hexdigit())
        && let Some(ch) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
    {
        return ch.to_string();
    }
    word.to_owned()
}
