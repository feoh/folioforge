//! Office math markup output.
use super::{
    Array, Class, ColumnAlignment, Expr, FractionKind, Limits, MAX_DEPTH, Strike, Style, TIMES,
    mathml::escape,
};
use folio_core::model::MathType;

/// Stands in for an argument that is missing or empty.
const EMPTY: &str = "\u{200b}";

/// Whether a symbol is more than one character or a letter, as after `\mathop`.
fn is_name(symbol: &str) -> bool {
    symbol.chars().count() > 1 || symbol.contains(char::is_alphabetic)
}

pub(super) fn document(expression: &Expr, kind: MathType) -> String {
    let writer = Writer {
        display: kind == MathType::DisplayMath,
    };
    let mut output = String::new();
    if writer.display {
        output.push_str("<m:oMathPara><m:oMathParaPr><m:jc m:val=\"center\" /></m:oMathParaPr>");
    }
    output.push_str("<m:oMath>");
    writer.sequence(expression.sequence(), None, &mut output);
    output.push_str("</m:oMath>");
    if writer.display {
        output.push_str("</m:oMathPara>");
    }
    output
}

struct Writer {
    display: bool,
}

fn property(name: &str, value: &str) -> String {
    format!("<m:{name} m:val=\"{}\" />", escape_attribute(value))
}

fn escape_attribute(value: &str) -> String {
    escape(value).replace('"', "&quot;")
}

fn run(properties: &str, text: &str, output: &mut String) {
    output.push_str("<m:r>");
    if !properties.is_empty() {
        output.push_str(&format!("<m:rPr>{properties}</m:rPr>"));
    }
    output.push_str(&format!("<m:t>{}</m:t></m:r>", escape(text)));
}

/// Run properties of a style; letters are slanted where symbols are not.
fn style_properties(style: Style, is_letter: bool) -> String {
    let in_style = |name: &str, style: &str| property("scr", name) + &property("sty", style);
    let script = |name: &str| in_style(name, "p");
    match style {
        Style::Normal => property("sty", "p"),
        Style::Bold => property("sty", if is_letter { "bi" } else { "b" }),
        Style::Italic => property("sty", "i"),
        Style::BoldItalic => property("sty", "bi"),
        Style::Monospace => script("monospace"),
        Style::SansSerif => script("sans-serif"),
        Style::DoubleStruck => script("double-struck"),
        Style::Script => script("script"),
        Style::Fraktur => script("fraktur"),
        Style::BoldScript => in_style("script", "b"),
        Style::BoldFraktur => in_style("fraktur", "b"),
        Style::BoldSansSerif => in_style("sans-serif", "b"),
        Style::SansSerifItalic => in_style("sans-serif", "i"),
        Style::SansSerifBoldItalic => in_style("sans-serif", "bi"),
    }
}

/// Pandoc rounds math widths to fixed glyphs, then repeats em-spaces in wide buckets.
fn space(thousandths: i32) -> String {
    match thousandths {
        ..=0 => "\u{200b}".into(),
        1..=199 => "\u{2009}".into(),
        200..=249 => "\u{2005}".into(),
        250..=549 => "\u{2004}".into(),
        width => "\u{2001}".repeat(((width + 1799) / 1800) as usize),
    }
}

/// An operator whose operand Word keeps together with it.
fn is_large_operator(expression: &Expr) -> Option<&str> {
    match expression {
        Expr::Symbol(_, text)
            if matches!(
                text.as_str(),
                "∑" | "∏" | "∐" | "∫" | "∬" | "∭" | "∮" | "∯" | "∰"
            ) =>
        {
            Some(text)
        }
        _ => None,
    }
}

struct Operator<'a> {
    symbol: &'a str,
    limits: &'static str,
    sub: Option<&'a Expr>,
    sup: Option<&'a Expr>,
}

fn large_operator(expression: &Expr) -> Option<Operator<'_>> {
    match expression {
        Expr::Script { base, sub, sup } => Some(Operator {
            symbol: is_large_operator(base)?,
            limits: "subSup",
            sub: sub.as_deref(),
            sup: sup.as_deref(),
        }),
        Expr::Stacked {
            base, under, over, ..
        } => Some(Operator {
            symbol: is_large_operator(base)?,
            limits: "undOvr",
            sub: under.as_deref(),
            sup: over.as_deref(),
        }),
        _ => None,
    }
}

/// Greek capitals stand upright.
fn is_upright_capital(text: &str) -> bool {
    let mut letters = text.chars();
    matches!(letters.next(), Some('Α'..='Ω')) && letters.next().is_none()
}

fn is_empty(content: Option<&Expr>) -> bool {
    content.is_none_or(|content| match content {
        Expr::Identifier(text) => text.is_empty(),
        content => content.sequence().is_empty(),
    })
}

/// Sized delimiters such as `\big(` and `\big)` with what they enclose, and
/// what follows them. Deeply nested ones stay bare.
fn scaled_fences(sequence: &[Expr]) -> Option<(&str, &[Expr], &str, &[Expr])> {
    fn delimiter(expression: &Expr, class: Class) -> Option<&str> {
        match expression {
            Expr::Scaled(_, inner) => match inner.as_ref() {
                Expr::Symbol(found, text) if *found == class => Some(text),
                _ => None,
            },
            _ => None,
        }
    }
    let open = delimiter(sequence.first()?, Class::Open)?;
    let mut depth = 0_usize;
    for (index, expression) in sequence.iter().enumerate() {
        if delimiter(expression, Class::Open).is_some() {
            depth += 1;
            if depth > MAX_DEPTH {
                return None;
            }
        } else if let Some(close) = delimiter(expression, Class::Close) {
            depth -= 1;
            if depth == 0 {
                return Some((open, &sequence[1..index], close, &sequence[index + 1..]));
            }
        }
    }
    None
}

impl Writer {
    fn sequence(&self, sequence: &[Expr], style: Option<Style>, output: &mut String) {
        let mut rest = sequence;
        while !rest.is_empty() {
            rest = self.leading_item(rest, true, style, output);
        }
    }

    /// Write the first item, with its operand if it is a large operator, and
    /// return what follows. Sized delimiters that match become a fence if
    /// `pairs` says so.
    fn leading_item<'a>(
        &self,
        sequence: &'a [Expr],
        pairs: bool,
        style: Option<Style>,
        output: &mut String,
    ) -> &'a [Expr] {
        let mut rest = sequence;
        // The operand may be an operator with an operand of its own.
        let mut operators = 0;
        while let Some((first, after)) = rest.split_first()
            && let Some(operator) = large_operator(first)
        {
            let hidden = |script: Option<&Expr>| if is_empty(script) { "on" } else { "off" };
            output.push_str(&format!(
                "<m:nary><m:naryPr>{}{}{}{}</m:naryPr>",
                property("chr", operator.symbol),
                property("limLoc", operator.limits),
                property("subHide", hidden(operator.sub)),
                property("supHide", hidden(operator.sup)),
            ));
            self.slot("sub", operator.sub, style, output);
            self.slot("sup", operator.sup, style, output);
            output.push_str("<m:e>");
            operators += 1;
            rest = after;
        }
        let scaled = if pairs { scaled_fences(rest) } else { None };
        if let Some((open, content, close, after)) = scaled {
            self.fenced([open, close], content, true, style, output);
            rest = after;
        } else if let Some((first, after)) = rest.split_first() {
            if operators > 0 && !is_empty(Some(first)) {
                self.sequence(first.sequence(), style, output);
            } else {
                self.expression(first, style, output);
            }
            rest = after;
        } else if operators > 0 {
            self.empty(style, output);
        }
        output.push_str(&"</m:e></m:nary>".repeat(operators));
        rest
    }

    /// Nothing, in the style of what is around it.
    fn empty(&self, style: Option<Style>, output: &mut String) {
        let properties = style.map_or_else(String::new, |style| style_properties(style, false));
        run(&properties, EMPTY, output);
    }

    /// One argument of a structure; Word marks an empty one as missing.
    fn slot(&self, name: &str, content: Option<&Expr>, style: Option<Style>, output: &mut String) {
        output.push_str(&format!("<m:{name}>"));
        match content {
            Some(content) if !is_empty(Some(content)) => {
                self.sequence(content.sequence(), style, output);
            }
            _ => self.empty(style, output),
        }
        output.push_str(&format!("</m:{name}>"));
    }

    fn structure(
        &self,
        name: &str,
        properties: &str,
        slots: &[(&str, &Expr)],
        style: Option<Style>,
        output: &mut String,
    ) {
        output.push_str(&format!("<m:{name}>"));
        if !properties.is_empty() {
            output.push_str(&format!("<m:{name}Pr>{properties}</m:{name}Pr>"));
        }
        for (slot, content) in slots {
            self.slot(slot, Some(content), style, output);
        }
        output.push_str(&format!("</m:{name}>"));
    }

    fn scripts(
        &self,
        base: &Expr,
        sub: Option<&Expr>,
        sup: Option<&Expr>,
        style: Option<Style>,
        output: &mut String,
    ) {
        match (sub, sup) {
            (Some(sub), Some(sup)) => {
                let slots = [("e", base), ("sub", sub), ("sup", sup)];
                self.structure("sSubSup", "", &slots, style, output);
            }
            (Some(sub), None) => {
                self.structure("sSub", "", &[("e", base), ("sub", sub)], style, output);
            }
            (None, Some(sup)) => {
                self.structure("sSup", "", &[("e", base), ("sup", sup)], style, output);
            }
            (None, None) => self.sequence(base.sequence(), style, output),
        }
    }

    fn stacked(
        &self,
        base: &Expr,
        under: Option<&Expr>,
        over: Option<&Expr>,
        style: Option<Style>,
        output: &mut String,
    ) {
        if let Some(under) = under {
            output.push_str("<m:limLow><m:e>");
            self.stacked(base, None, over, style, output);
            output.push_str("</m:e>");
            self.slot("lim", Some(under), style, output);
            output.push_str("</m:limLow>");
        } else if let Some(over) = over {
            // Pandoc represents parenthesis-like overset marks as group characters.
            if let Expr::Symbol(_, mark) = over
                && matches!(mark.as_str(), "⏞" | "⎴" | "⏠" | "⏜")
            {
                self.accent(true, mark, base, style, output);
            } else {
                self.structure("limUpp", "", &[("e", base), ("lim", over)], style, output);
            }
        } else {
            self.sequence(base.sequence(), style, output);
        }
    }

    fn expression(&self, expression: &Expr, style: Option<Style>, output: &mut String) {
        let properties = |is_letter: bool| {
            style.map_or_else(String::new, |style| style_properties(style, is_letter))
        };
        let upright = || style_properties(style.unwrap_or(Style::Normal), false);
        match expression {
            Expr::Number(text) => run(&properties(false), text, output),
            Expr::Identifier(text) if text.starts_with(['′', '″', '‴', '⁗']) => {
                run(&upright(), text, output);
            }
            Expr::Identifier(text) if is_upright_capital(text) => run(&upright(), text, output),
            Expr::Identifier(text) => run(&properties(true), text, output),
            Expr::Function(text) | Expr::Symbol(_, text)
                if text == ":="
                    || text == TIMES
                    || (text.is_empty() || is_name(text))
                        && matches!(
                            expression,
                            Expr::Symbol(Class::Operator | Class::Binary | Class::Relation, _)
                        ) =>
            {
                output.push_str(&format!(
                    "<m:box><m:boxPr>{}</m:boxPr><m:e>",
                    property("opEmu", "on")
                ));
                run(&upright(), text, output);
                output.push_str("</m:e></m:box>");
            }
            // The style adds to the upright shape of a function's name.
            Expr::Function(text) if style.is_some() => {
                run(&(property("sty", "p") + &properties(false)), text, output);
            }
            Expr::Function(text) | Expr::Symbol(_, text) | Expr::Middle(text) => {
                run(&upright(), text, output);
            }
            Expr::Scaled(_, inner) => self.expression(inner, style, output),
            Expr::Space(width) => run(&properties(false), &space(*width), output),
            // An empty group beside something else keeps its place.
            Expr::Group(children) if children.is_empty() => run(&properties(false), EMPTY, output),
            Expr::Group(children) => self.sequence(children, style, output),
            Expr::Delimited(open, content, close) => {
                // Pandoc leaves sized delimiters alone directly inside others.
                self.fenced([open, close], content, false, style, output);
            }
            Expr::Script { base, sub, sup } => {
                self.scripts(base, sub.as_deref(), sup.as_deref(), style, output);
            }
            Expr::Stacked {
                limits,
                base,
                under,
                over,
            } => {
                if *limits == Limits::Movable && !self.display {
                    self.scripts(base, under.as_deref(), over.as_deref(), style, output);
                } else {
                    self.stacked(base, under.as_deref(), over.as_deref(), style, output);
                }
            }
            Expr::Accent { above, mark, base } => {
                self.accent(*above, mark, base, style, output);
            }
            Expr::Fraction(kind, top, bottom) => {
                let kind = match kind {
                    FractionKind::Normal | FractionKind::Display => "bar",
                    FractionKind::Text => "lin",
                    FractionKind::NoLine => "noBar",
                };
                let slots = [("num", top.as_ref()), ("den", bottom.as_ref())];
                self.structure("f", &property("type", kind), &slots, style, output);
            }
            Expr::Root(Some(degree), base) => {
                let slots = [("deg", degree.as_ref()), ("e", base.as_ref())];
                self.structure("rad", "", &slots, style, output);
            }
            Expr::Root(None, base) => {
                output.push_str(&format!(
                    "<m:rad><m:radPr>{}</m:radPr><m:deg />",
                    property("degHide", "on")
                ));
                self.slot("e", Some(base), style, output);
                output.push_str("</m:rad>");
            }
            Expr::Array(array) => self.array(array, style, output),
            Expr::Text(text_style, text) => {
                let properties = match text_style {
                    Style::Normal => "<m:nor />".to_owned(),
                    other => style_properties(*other, false),
                };
                run(&properties, text, output);
            }
            Expr::Styled(inner, children) => self.sequence(children, Some(*inner), output),
            Expr::Boxed(base) => self.structure("borderBox", "", &[("e", base)], style, output),
            Expr::Phantom(base) => {
                self.structure(
                    "phant",
                    &property("show", "off"),
                    &[("e", base)],
                    style,
                    output,
                );
            }
            Expr::Struck(strike, base) => {
                let mut properties = ["hideTop", "hideBot", "hideLeft", "hideRight"]
                    .map(|side| property(side, "1"))
                    .concat();
                if matches!(strike, Strike::Up | Strike::Cross) {
                    properties.push_str(&property("strikeBLTR", "1"));
                }
                if matches!(strike, Strike::Down | Strike::Cross) {
                    properties.push_str(&property("strikeTLBR", "1"));
                }
                self.structure("borderBox", &properties, &[("e", base)], style, output);
            }
        }
    }

    fn fenced(
        &self,
        [open, close]: [&str; 2],
        content: &[Expr],
        pairs: bool,
        style: Option<Style>,
        output: &mut String,
    ) {
        let separator = content.iter().find_map(|part| match part {
            Expr::Middle(text) => Some(text.as_str()),
            _ => None,
        });
        output.push_str(&format!(
            "<m:d><m:dPr>{}{}{}<m:grow /></m:dPr>",
            property("begChr", open),
            property("sepChr", separator.unwrap_or_default()),
            property("endChr", close),
        ));
        for mut part in content.split(|part| matches!(part, Expr::Middle(_))) {
            if part.is_empty() {
                output.push_str("<m:e />");
                continue;
            }
            output.push_str("<m:e>");
            while !part.is_empty() {
                part = self.leading_item(part, pairs, style, output);
            }
            output.push_str("</m:e>");
        }
        output.push_str("</m:d>");
    }

    fn accent(
        &self,
        above: bool,
        mark: &str,
        base: &Expr,
        style: Option<Style>,
        output: &mut String,
    ) {
        let content = [("e", base)];
        match (above, mark) {
            (true, "¯") => {
                self.structure("bar", &property("pos", "top"), &content, style, output);
            }
            (false, "_" | "\u{332}" | "¯") => {
                self.structure("bar", &property("pos", "bot"), &content, style, output);
            }
            (true, "⏞" | "⎴" | "⏠" | "⏜") => {
                let properties =
                    property("chr", mark) + &property("pos", "top") + &property("vertJc", "bot");
                self.structure("groupChr", &properties, &content, style, output);
            }
            (true, mark) => {
                let mark = match mark {
                    "^" | "ˆ" => "\u{302}",
                    "~" | "˜" => "\u{303}",
                    "→" => "\u{20d7}",
                    "←" => "\u{20d6}",
                    other => super::shown_mark(other),
                };
                self.structure("acc", &property("chr", mark), &content, style, output);
            }
            (false, mark) => {
                output.push_str("<m:limLow>");
                self.slot("e", Some(base), style, output);
                output.push_str("<m:lim>");
                run(&style_properties(Style::Normal, false), mark, output);
                output.push_str("</m:lim></m:limLow>");
            }
        }
    }

    fn array(&self, array: &Array, style: Option<Style>, output: &mut String) {
        if array.aligned {
            output.push_str("<m:eqArr>");
            for row in &array.rows {
                output.push_str("<m:e>");
                for (index, cell) in row.iter().enumerate() {
                    if index > 0 {
                        run("", "&", output);
                    }
                    self.sequence(cell, style, output);
                }
                output.push_str("</m:e>");
            }
            output.push_str("</m:eqArr>");
            return;
        }
        let count = array.rows.iter().map(Vec::len).max().unwrap_or(0);
        let missing = count.saturating_sub(array.columns.len());
        let columns = array
            .columns
            .iter()
            .chain(std::iter::repeat_n(&ColumnAlignment::Center, missing))
            .take(count)
            .map(|alignment| {
                let alignment = match alignment {
                    ColumnAlignment::Left => "left",
                    ColumnAlignment::Center => "center",
                    ColumnAlignment::Right => "right",
                };
                format!(
                    "<m:mc><m:mcPr>{}{}</m:mcPr></m:mc>",
                    property("count", "1"),
                    property("mcJc", alignment)
                )
            })
            .collect::<String>();
        output.push_str(&format!(
            "<m:m><m:mPr>{}{}<m:mcs>{columns}</m:mcs></m:mPr>",
            property("baseJc", "center"),
            property("plcHide", "on"),
        ));
        for row in &array.rows {
            output.push_str("<m:mr>");
            for cell in row {
                if matches!(cell.as_slice(), [] | [Expr::Group(_)] if cell.iter().all(|part| is_empty(Some(part))))
                {
                    output.push_str("<m:e />");
                    continue;
                }
                output.push_str("<m:e>");
                self.sequence(cell, style, output);
                output.push_str("</m:e>");
            }
            output.push_str("</m:mr>");
        }
        output.push_str("</m:m>");
    }
}
