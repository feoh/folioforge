//! Code blocks and inline code, with or without highlighting.

use super::attributes::{attributes, borrow_pairs, each_once, key_values, push_identifier};
use super::markup::{Attributes, Markup, escape_attribute, escape_text};
use super::render::Renderer;
use crate::highlight::{
    Token, TokenKind, find_custom_syntax, highlighter_language, start_line,
    tokenize_custom_definitions,
};
use crate::registry::SyntaxHighlighting;
use crate::slides::SlideFormat;
use crate::writer::WrapMode;
use folio_core::model::Attr;

impl Renderer<'_> {
    pub(super) fn code_block(&mut self, attr: &Attr, source: &str, out: &mut Markup) {
        let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
        if self.options.has_extension("literate_haskell", false)
            && has_class("haskell")
            && has_class("literate")
        {
            self.literate_code(attr, source, out);
        } else {
            let highlighted = self.highlight(attr, source);
            self.code_lines(attr, source, highlighted, out);
        }
    }

    /// Haskell code whose lines are marked as in a literate program.
    fn literate_code(&mut self, attr: &Attr, source: &str, out: &mut Markup) {
        // Every line is ended, and empty code has no line at all.
        let marked = source
            .split_terminator('\n')
            .map(|line| format!("> {line}\n"))
            .collect::<String>();
        let lines = source.split_terminator('\n').count();
        let highlighted = self.highlight(attr, source).map(|(_, tokens)| {
            let mut marked = Vec::new();
            let token_lines = token_lines(&tokens, source).into_iter().take(lines);
            for (index, line) in token_lines.enumerate() {
                let end = if index > 0 { "\n" } else { "" };
                marked.extend(plain_token(end));
                marked.push(Token {
                    kind: TokenKind::Other,
                    text: ">".into(),
                });
                marked.extend(plain_token(" "));
                marked.extend(line);
            }
            ("literatehaskell".to_owned(), marked)
        });
        let mut attr = attr.clone();
        if highlighted.is_some() {
            for class in attr.classes.iter_mut().filter(|class| *class == "haskell") {
                *class = "literatehaskell".into();
            }
        }
        self.code_lines(&attr, &marked, highlighted, out);
    }

    fn code_lines(
        &mut self,
        attr: &Attr,
        source: &str,
        highlighted: Option<(String, Vec<Token>)>,
        out: &mut Markup,
    ) {
        if attr.identifier.is_empty() {
            self.code_blocks += 1;
        }
        if self.slides == Some(SlideFormat::RevealJs)
            && self.options.syntax_highlighting == SyntaxHighlighting::Idiomatic
        {
            // highlight.js reads the language from the code element.
            let mut attr = attr.clone();
            if let Some(language) = attr.classes.first_mut() {
                language.insert_str(0, "language-");
            }
            out.raw("<pre>");
            let mut opening = "<code".to_owned();
            for (name, value) in attributes(&attr, self.naming()) {
                opening.push_str(&format!(" {name}=\"{}\"", escape_attribute(&value)));
            }
            // The attributes stay on one line, unlike those of other elements.
            out.verbatim(&format!(
                "{opening}>{}</code></pre>",
                escape_attribute(source)
            ));
            return;
        }
        let number_lines =
            crate::highlight::numbers_lines(&self.options.syntax_definition, &attr.classes, source);
        if !self.highlighting() || (highlighted.is_none() && !number_lines) {
            out.open("pre", &attributes(attr, self.naming()));
            out.raw("<code>");
            out.verbatim(&format!("{}</code></pre>", escape_attribute(source)));
            return;
        }
        let start = if number_lines { start_line(attr) } else { 1 };
        let (language, tokens) = match highlighted {
            Some((language, tokens)) => (Some(language), tokens),
            None => (None, plain_token(source)),
        };
        self.has_highlight |= language.is_some() || number_lines;
        let id = if attr.identifier.is_empty() {
            self.generated_identifier(format_args!("cb{}", self.code_blocks))
        } else {
            self.naming().identifier(&attr.identifier)
        };
        let mut wrapper: Attributes = vec![
            ("class".into(), "sourceCode".into()),
            ("id".into(), id.clone()),
        ];
        wrapper.extend(key_values(borrow_pairs(attr), self.naming()));
        out.open("div", &wrapper);
        let own = attr.classes.iter().map(String::as_str);
        let classes = ["sourceCode"]
            .into_iter()
            .chain(number_lines.then_some("numberSource"))
            .chain(own.filter(|class| *class != "sourceCode"))
            .collect::<Vec<_>>()
            .join(" ");
        out.open("pre", &[("class".into(), classes)]);
        let counter = if number_lines && start != 1 {
            format!(" style=\"counter-reset: source-line {};\"", start - 1)
        } else {
            String::new()
        };
        out.raw("<code class=");
        let mut lines = Markup::default();
        lines.raw(&format!(
            "\"{}\"{counter}>",
            escape_attribute(&code_class(language.as_deref()))
        ));
        for (number, line) in (start..).zip(token_lines(&tokens, source)) {
            if number > start {
                lines.newline();
            }
            let line_id = escape_attribute(&format!("{id}-{number}"));
            let accessibility = match (number_lines, self.html5) {
                (true, true) => format!(" aria-label=\"{number}\""),
                (true, false) => String::new(),
                (false, true) => " aria-hidden=\"true\" tabindex=\"-1\"".to_owned(),
                (false, false) => " tabindex=\"-1\"".to_owned(),
            };
            lines.raw(&format!(
                "<span id=\"{line_id}\"><a href=\"#{line_id}\"{accessibility}></a>"
            ));
            push_tokens(&line, &mut lines);
            lines.raw("</span>");
        }
        lines.raw("</code></pre></div>");
        out.verbatim(&lines.render(WrapMode::None, 0));
    }

    pub(super) fn code(&mut self, attr: &Attr, source: &str, out: &mut Markup) {
        let highlighted = self.highlight(attr, source);
        let is_source = highlighted.is_some()
            || self.highlighting()
                && crate::highlight::numbers_lines(
                    &self.options.syntax_definition,
                    &attr.classes,
                    source,
                );
        if is_source {
            let (language, tokens) = match highlighted {
                Some((language, tokens)) => (Some(language), tokens),
                None => (None, plain_token(source)),
            };
            let language = language.as_deref();
            self.has_highlight = true;
            let tag = code_tag(attr);
            // Unlike elsewhere, a class without a name leaves its space.
            let own = attr.classes.iter().map(String::as_str);
            let classes = ["sourceCode"]
                .into_iter()
                .chain(language)
                .chain(own.filter(|class| Some(*class) != language));
            let mut inline: Attributes = vec![("class".into(), each_once(classes).join(" "))];
            let start = start_line(attr);
            if start != 1 {
                let style = format!("counter-reset: source-line {};", start - 1);
                inline.push(("style".into(), style));
            }
            push_identifier(&mut inline, self.naming(), &attr.identifier);
            let mut others = key_values(borrow_pairs(attr), self.naming());
            // The reference writes a second style, which browsers ignore and
            // XML forbids.
            others.retain(|(name, _)| start == 1 || name != "style");
            inline.extend(others);
            if let Some(tag) = tag {
                out.open(tag, &[]);
            }
            out.open("code", &inline);
            for (index, line) in token_lines(&tokens, source).iter().enumerate() {
                if index > 0 {
                    out.newline();
                }
                push_tokens(line, out);
            }
            out.raw("</code>");
            if let Some(tag) = tag {
                out.close(tag);
            }
            return;
        }
        let mut attr = attr.clone();
        let tag = match code_tag(&attr) {
            Some(tag) => {
                let class = if tag == "samp" { "sample" } else { "variable" };
                attr.classes.retain(|name| name != class);
                tag
            }
            None => "code",
        };
        out.open(tag, &attributes(&attr, self.naming()));
        if tag == "code" {
            out.raw(&escape_text(source));
        } else {
            out.text(source);
        }
        out.close(tag);
    }

    fn highlighting(&self) -> bool {
        !matches!(
            self.options.syntax_highlighting,
            SyntaxHighlighting::None | SyntaxHighlighting::Idiomatic
        )
    }

    /// The code's language and tokens, when one of its classes names a
    /// language that can be highlighted.
    fn highlight(&mut self, attr: &Attr, source: &str) -> Option<(String, Vec<Token>)> {
        if !self.highlighting() {
            return None;
        }
        for class in &attr.classes {
            let definitions = &self.options.syntax_definition;
            if let Some(definition) = find_custom_syntax(definitions, class) {
                let tokens = tokenize_custom_definitions(definitions, class, source)
                    .ok()
                    .flatten();
                return Some((definition.short_name().to_owned(), tokens?));
            }
            let Some(language) = highlighter_language(class) else {
                continue;
            };
            let tokens = crate::highlight::tokenize(class, source).ok()?;
            return Some((
                short_language_name(language),
                tokens.unwrap_or_else(|| plain_token(source)),
            ));
        }
        None
    }
}

fn plain_token(source: &str) -> Vec<Token> {
    vec![Token {
        kind: TokenKind::Normal,
        text: source.to_owned(),
    }]
}

fn code_tag(attr: &Attr) -> Option<&'static str> {
    let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
    if has_class("sample") {
        Some("samp")
    } else if has_class("variable") {
        Some("var")
    } else {
        None
    }
}

fn code_class(language: Option<&str>) -> String {
    language.map_or_else(
        || "sourceCode".to_owned(),
        |language| format!("sourceCode {language}"),
    )
}

/// The class name for a language's full name.
fn short_language_name(language: &str) -> String {
    match language {
        "c++" => "cpp".to_owned(),
        "c#" => "cs".to_owned(),
        "django html template" => "djangotemplate".to_owned(),
        "coffeescript" => "coffee".to_owned(),
        "fortran (free format)" => "fortranfree".to_owned(),
        "gnu m4" => "m4".to_owned(),
        "gprbuild" => "gpr".to_owned(),
        "ini files" => "ini".to_owned(),
        "intel x86 (fasm)" => "fasm".to_owned(),
        "javascript react (jsx)" => "javascriptreact".to_owned(),
        "lex/flex" => "lex".to_owned(),
        "ms-dos batch" => "dosbat".to_owned(),
        "mustache/handlebars (html)" => "mustache".to_owned(),
        "nginx configuration" => "nginx".to_owned(),
        "objective caml" => "ocaml".to_owned(),
        "objective-c++" => "objectivecpp".to_owned(),
        "r script" => "r".to_owned(),
        "restructuredtext" => "rest".to_owned(),
        "rich text format" => "rtf".to_owned(),
        "ruby/rails/rhtml" => "rhtml".to_owned(),
        "scilab" => "sci".to_owned(),
        "tcl/tk" => "tcl".to_owned(),
        "actionscript 2.0" => "actionscript".to_owned(),
        "fortran (fixed format)" => "fortranfixed".to_owned(),
        "iso c++" => "isocpp".to_owned(),
        "log file (simplified)" => "logfile".to_owned(),
        "metapost/metafont" => "metafont".to_owned(),
        "objective caml ocamlyacc" => "ocamlyacc".to_owned(),
        "org mode" => "orgmode".to_owned(),
        "objective caml ocamllex" => "ocamllex".to_owned(),
        "tla+" => "tlaplus".to_owned(),
        "troff mandoc" => "mandoc".to_owned(),
        "yacc/bison" => "yacc".to_owned(),
        _ => language
            .chars()
            .filter(|character| character.is_alphanumeric())
            .collect(),
    }
}

fn push_tokens(tokens: &[Token], out: &mut Markup) {
    for token in tokens {
        let text = escape_attribute(&token.text);
        match token.kind.html_class() {
            Some(class) => out.raw(&format!("<span class=\"{class}\">{text}</span>")),
            None => out.raw(&text),
        }
    }
}

fn token_lines(tokens: &[Token], source: &str) -> Vec<Vec<Token>> {
    if source.is_empty() {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut current = Vec::new();
    for token in tokens {
        for (index, text) in token.text.split('\n').enumerate() {
            if index > 0 {
                lines.push(std::mem::take(&mut current));
            }
            if !text.is_empty() {
                current.push(Token {
                    kind: token.kind,
                    text: text.to_owned(),
                });
            }
        }
    }
    if !current.is_empty() || !source.ends_with('\n') {
        lines.push(current);
    }
    lines
}
