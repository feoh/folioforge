//! Style sheets.
use super::{Lexer, TokenKind, Words, is_word_character, word_kind};

const PROPERTIES: Words = &[(
    TokenKind::Keyword,
    &[
        "align-content",
        "align-items",
        "align-self",
        "all",
        "animation",
        "animation-delay",
        "animation-direction",
        "animation-duration",
        "animation-fill-mode",
        "animation-iteration-count",
        "animation-name",
        "animation-play-state",
        "animation-timing-function",
        "appearance",
        "aspect-ratio",
        "backdrop-filter",
        "backface-visibility",
        "background",
        "background-attachment",
        "background-blend-mode",
        "background-clip",
        "background-color",
        "background-image",
        "background-origin",
        "background-position",
        "background-repeat",
        "background-size",
        "block-size",
        "border",
        "border-block",
        "border-bottom",
        "border-bottom-color",
        "border-bottom-left-radius",
        "border-bottom-right-radius",
        "border-bottom-style",
        "border-bottom-width",
        "border-collapse",
        "border-color",
        "border-image",
        "border-inline",
        "border-left",
        "border-left-color",
        "border-left-style",
        "border-left-width",
        "border-radius",
        "border-right",
        "border-right-color",
        "border-right-style",
        "border-right-width",
        "border-spacing",
        "border-style",
        "border-top",
        "border-top-color",
        "border-top-left-radius",
        "border-top-right-radius",
        "border-top-style",
        "border-top-width",
        "border-width",
        "bottom",
        "box-decoration-break",
        "box-shadow",
        "box-sizing",
        "break-after",
        "break-before",
        "break-inside",
        "caption-side",
        "caret-color",
        "clear",
        "clip-path",
        "color",
        "color-scheme",
        "column-count",
        "column-fill",
        "column-gap",
        "column-rule",
        "column-span",
        "column-width",
        "columns",
        "contain",
        "container",
        "content",
        "counter-increment",
        "counter-reset",
        "cursor",
        "direction",
        "display",
        "empty-cells",
        "fill",
        "filter",
        "flex",
        "flex-basis",
        "flex-direction",
        "flex-flow",
        "flex-grow",
        "flex-shrink",
        "flex-wrap",
        "float",
        "font",
        "font-display",
        "font-family",
        "font-feature-settings",
        "font-kerning",
        "font-optical-sizing",
        "font-size",
        "font-size-adjust",
        "font-stretch",
        "font-style",
        "font-synthesis",
        "font-variant",
        "font-variant-numeric",
        "font-variation-settings",
        "font-weight",
        "gap",
        "grid",
        "grid-area",
        "grid-auto-columns",
        "grid-auto-flow",
        "grid-auto-rows",
        "grid-column",
        "grid-column-end",
        "grid-column-start",
        "grid-row",
        "grid-row-end",
        "grid-row-start",
        "grid-template",
        "grid-template-areas",
        "grid-template-columns",
        "grid-template-rows",
        "height",
        "hyphens",
        "image-rendering",
        "inline-size",
        "inset",
        "isolation",
        "justify-content",
        "justify-items",
        "justify-self",
        "left",
        "letter-spacing",
        "line-break",
        "line-height",
        "list-style",
        "list-style-image",
        "list-style-position",
        "list-style-type",
        "margin",
        "margin-block",
        "margin-bottom",
        "margin-inline",
        "margin-left",
        "margin-right",
        "margin-top",
        "mask",
        "mask-image",
        "max-height",
        "max-width",
        "min-height",
        "min-width",
        "mix-blend-mode",
        "object-fit",
        "object-position",
        "offset",
        "opacity",
        "order",
        "orphans",
        "outline",
        "outline-color",
        "outline-offset",
        "outline-style",
        "outline-width",
        "overflow",
        "overflow-anchor",
        "overflow-wrap",
        "overflow-x",
        "overflow-y",
        "padding",
        "padding-block",
        "padding-bottom",
        "padding-inline",
        "padding-left",
        "padding-right",
        "padding-top",
        "page",
        "page-break-after",
        "page-break-before",
        "page-break-inside",
        "perspective",
        "place-content",
        "place-items",
        "place-self",
        "pointer-events",
        "position",
        "quotes",
        "resize",
        "right",
        "rotate",
        "row-gap",
        "scale",
        "scroll-behavior",
        "scroll-margin",
        "scroll-snap-align",
        "scroll-snap-type",
        "scrollbar-width",
        "shape-outside",
        "size",
        "src",
        "stroke",
        "tab-size",
        "table-layout",
        "text-align",
        "text-align-last",
        "text-decoration",
        "text-decoration-color",
        "text-decoration-line",
        "text-decoration-style",
        "text-decoration-thickness",
        "text-emphasis",
        "text-indent",
        "text-justify",
        "text-orientation",
        "text-overflow",
        "text-rendering",
        "text-shadow",
        "text-transform",
        "text-underline-offset",
        "top",
        "touch-action",
        "transform",
        "transform-origin",
        "transform-style",
        "transition",
        "transition-delay",
        "transition-duration",
        "transition-property",
        "transition-timing-function",
        "translate",
        "unicode-bidi",
        "unicode-range",
        "user-select",
        "vertical-align",
        "visibility",
        "white-space",
        "widows",
        "width",
        "will-change",
        "word-break",
        "word-spacing",
        "writing-mode",
        "z-index",
    ],
)];
const VALUES: Words = &[
    (
        TokenKind::BuiltIn,
        &["auto", "inherit", "initial", "revert", "unset"],
    ),
    (
        TokenKind::Constant,
        &[
            "aliceblue",
            "antiquewhite",
            "aqua",
            "aquamarine",
            "azure",
            "beige",
            "bisque",
            "black",
            "blanchedalmond",
            "blue",
            "blueviolet",
            "brown",
            "burlywood",
            "cadetblue",
            "chartreuse",
            "chocolate",
            "coral",
            "cornflowerblue",
            "cornsilk",
            "crimson",
            "cyan",
            "darkblue",
            "darkcyan",
            "darkgoldenrod",
            "darkgray",
            "darkgreen",
            "darkgrey",
            "darkkhaki",
            "darkmagenta",
            "darkolivegreen",
            "darkorange",
            "darkorchid",
            "darkred",
            "darksalmon",
            "darkseagreen",
            "darkslateblue",
            "darkslategray",
            "darkslategrey",
            "darkturquoise",
            "darkviolet",
            "deeppink",
            "deepskyblue",
            "dimgray",
            "dimgrey",
            "dodgerblue",
            "firebrick",
            "floralwhite",
            "forestgreen",
            "fuchsia",
            "gainsboro",
            "ghostwhite",
            "gold",
            "goldenrod",
            "gray",
            "green",
            "greenyellow",
            "grey",
            "honeydew",
            "hotpink",
            "indianred",
            "indigo",
            "ivory",
            "khaki",
            "lavender",
            "lavenderblush",
            "lawngreen",
            "lemonchiffon",
            "lightblue",
            "lightcoral",
            "lightcyan",
            "lightgoldenrodyellow",
            "lightgray",
            "lightgreen",
            "lightgrey",
            "lightpink",
            "lightsalmon",
            "lightseagreen",
            "lightskyblue",
            "lightslategray",
            "lightslategrey",
            "lightsteelblue",
            "lightyellow",
            "lime",
            "limegreen",
            "linen",
            "magenta",
            "maroon",
            "mediumaquamarine",
            "mediumblue",
            "mediumorchid",
            "mediumpurple",
            "mediumseagreen",
            "mediumslateblue",
            "mediumspringgreen",
            "mediumturquoise",
            "mediumvioletred",
            "midnightblue",
            "mintcream",
            "mistyrose",
            "moccasin",
            "navajowhite",
            "navy",
            "oldlace",
            "olive",
            "olivedrab",
            "orange",
            "orangered",
            "orchid",
            "palegoldenrod",
            "palegreen",
            "paleturquoise",
            "palevioletred",
            "papayawhip",
            "peachpuff",
            "peru",
            "pink",
            "plum",
            "powderblue",
            "purple",
            "rebeccapurple",
            "red",
            "rosybrown",
            "royalblue",
            "saddlebrown",
            "salmon",
            "sandybrown",
            "seagreen",
            "seashell",
            "sienna",
            "silver",
            "skyblue",
            "slateblue",
            "slategray",
            "slategrey",
            "snow",
            "springgreen",
            "steelblue",
            "tan",
            "teal",
            "thistle",
            "tomato",
            "turquoise",
            "violet",
            "wheat",
            "white",
            "whitesmoke",
            "yellow",
            "yellowgreen",
        ],
    ),
];
const VALUE_KEYWORDS: &[&str] = &[
    "absolute",
    "alias",
    "all",
    "all-scroll",
    "alternate",
    "alternate-reverse",
    "always",
    "armenian",
    "auto-fill",
    "auto-fit",
    "avoid",
    "backwards",
    "baseline",
    "bidi-override",
    "block",
    "bold",
    "bolder",
    "border-box",
    "both",
    "bottom",
    "break-all",
    "break-spaces",
    "break-word",
    "bullets",
    "capitalize",
    "cell",
    "center",
    "circle",
    "clip",
    "clone",
    "close-quote",
    "col-resize",
    "collapse",
    "column",
    "column-reverse",
    "condensed",
    "contain",
    "content-box",
    "contents",
    "context-menu",
    "copy",
    "cover",
    "crosshair",
    "currentColor",
    "currentcolor",
    "cursive",
    "dark",
    "dashed",
    "decimal",
    "decimal-leading-zero",
    "default",
    "dense",
    "disc",
    "disclosure-closed",
    "discretionary-ligatures",
    "dotted",
    "double",
    "e-resize",
    "ease",
    "ease-in",
    "ease-in-out",
    "ease-out",
    "ellipsis",
    "embed",
    "end",
    "ew-resize",
    "expanded",
    "extra-condensed",
    "extra-expanded",
    "fallback",
    "fantasy",
    "fill",
    "fill-box",
    "fixed",
    "flat",
    "flex",
    "flex-end",
    "flex-start",
    "forwards",
    "full-width",
    "georgian",
    "grab",
    "grabbing",
    "grid",
    "groove",
    "hidden",
    "hide",
    "horizontal",
    "horizontal-tb",
    "infinite",
    "inline",
    "inline-block",
    "inline-flex",
    "inline-grid",
    "inline-table",
    "inset",
    "inside",
    "inter-word",
    "invert",
    "isolate",
    "italic",
    "justify",
    "keep-all",
    "landscape",
    "large",
    "larger",
    "last",
    "layout",
    "left",
    "lighter",
    "line-through",
    "linear",
    "local",
    "loose",
    "lower-alpha",
    "lower-greek",
    "lower-latin",
    "lower-roman",
    "lowercase",
    "ltr",
    "luminance",
    "manipulation",
    "max-content",
    "medium",
    "min-content",
    "mixed",
    "monospace",
    "move",
    "multiply",
    "n-resize",
    "ne-resize",
    "no-drop",
    "no-repeat",
    "none",
    "normal",
    "not-allowed",
    "nowrap",
    "ns-resize",
    "nw-resize",
    "oblique",
    "only",
    "open-quote",
    "optimizeLegibility",
    "optimizeSpeed",
    "optional",
    "outset",
    "outside",
    "over",
    "overlay",
    "overline",
    "paint",
    "painted",
    "pan-x",
    "pan-y",
    "paused",
    "pixelated",
    "plaintext",
    "pointer",
    "portrait",
    "pre",
    "pre-line",
    "pre-wrap",
    "preserve-3d",
    "progress",
    "proximity",
    "relative",
    "repeat",
    "repeat-x",
    "repeat-y",
    "reverse",
    "ridge",
    "right",
    "round",
    "row",
    "row-resize",
    "row-reverse",
    "rtl",
    "ruby",
    "running",
    "s-resize",
    "safe",
    "sans-serif",
    "scale-down",
    "screen",
    "scroll",
    "se-resize",
    "self-end",
    "self-start",
    "separate",
    "serif",
    "show",
    "sideways",
    "size",
    "slice",
    "small",
    "small-caps",
    "smaller",
    "smooth",
    "solid",
    "space",
    "space-around",
    "space-between",
    "space-evenly",
    "square",
    "stable",
    "start",
    "static",
    "step-end",
    "step-start",
    "sticky",
    "stretch",
    "strict",
    "stroke",
    "style",
    "sub",
    "super",
    "sw-resize",
    "swap",
    "system-ui",
    "table",
    "table-caption",
    "table-cell",
    "table-column",
    "table-footer-group",
    "table-header-group",
    "table-row",
    "table-row-group",
    "text",
    "text-bottom",
    "text-top",
    "thick",
    "thin",
    "top",
    "transparent",
    "ui-monospace",
    "ultra-condensed",
    "under",
    "underline",
    "unicase",
    "unsafe",
    "upper-alpha",
    "upper-latin",
    "upper-roman",
    "uppercase",
    "upright",
    "vertical",
    "vertical-lr",
    "vertical-rl",
    "vertical-text",
    "view-box",
    "visible",
    "w-resize",
    "wait",
    "weight",
    "wrap",
    "wrap-reverse",
    "x-large",
    "x-small",
    "xx-large",
    "xx-small",
    "zoom-in",
    "zoom-out",
];

#[derive(Clone, Copy, PartialEq)]
enum Block {
    /// A block of rules, such as the one of `@media`.
    Rules,
    Declarations,
}

fn is_name(character: char) -> bool {
    is_word_character(character) || character == '-'
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    let mut blocks: Vec<Block> = Vec::new();
    let mut opens = Block::Declarations;
    while let Some(character) = lexer.peek() {
        if space_or_comment(lexer) {
            continue;
        }
        match character {
            '{' => {
                blocks.push(std::mem::replace(&mut opens, Block::Declarations));
                lexer.take(TokenKind::Normal, 1);
            }
            '}' => {
                blocks.pop();
                opens = Block::Declarations;
                lexer.take(TokenKind::Normal, 1);
            }
            ';' => lexer.take(TokenKind::Operator, 1),
            '@' => {
                let length = 1 + lexer.rest()[1..]
                    .find(|character| !is_name(character))
                    .unwrap_or(lexer.rest().len() - 1);
                let name = &lexer.rest()[1..length];
                lexer.take(TokenKind::Import, length);
                if matches!(
                    name,
                    "media"
                        | "supports"
                        | "keyframes"
                        | "-webkit-keyframes"
                        | "container"
                        | "layer"
                        | "document"
                        | "scope"
                ) {
                    opens = Block::Rules;
                }
                prelude(lexer, name);
            }
            _ if blocks.last() == Some(&Block::Declarations) && starts_declaration(lexer) => {
                declaration(lexer);
            }
            _ => selector(lexer),
        }
    }
}

fn space_or_comment(lexer: &mut Lexer<'_>) -> bool {
    if lexer.starts_with("/*") {
        lexer.comment(lexer.length_through(2, "*/"));
        return true;
    }
    let spaces = lexer.span(char::is_whitespace);
    lexer.take(TokenKind::Normal, spaces);
    spaces > 0
}

/// The part of an at-rule before its block or semicolon.
fn prelude(lexer: &mut Lexer<'_>, name: &str) {
    let mut depth = 0usize;
    while let Some(character) = lexer.peek() {
        if space_or_comment(lexer) {
            continue;
        }
        match character {
            '{' | '}' | ';' => return,
            '"' | '\'' => string(lexer),
            '(' => {
                depth += 1;
                lexer.take(TokenKind::Function, 1);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                lexer.take(TokenKind::Function, 1);
            }
            ':' if depth > 0 => {
                lexer.take(TokenKind::Character, 1);
                value(lexer, true);
            }
            ':' => pseudo(lexer),
            _ if is_name(character) => {
                let length = lexer.span(is_name);
                let word = &lexer.rest()[..length];
                if lexer.starts_with("url(") {
                    function(lexer, length);
                    continue;
                }
                let kind = match word {
                    "and" | "not" | "or" | "only" => TokenKind::Keyword,
                    "screen" | "print" | "speech" | "all" => TokenKind::Annotation,
                    _ if depth > 0 => {
                        let is_feature = ["min-", "max-"]
                            .iter()
                            .any(|prefix| word.starts_with(prefix))
                            || word_kind(PROPERTIES, word).is_some()
                            || matches!(
                                word,
                                "prefers-color-scheme"
                                    | "prefers-reduced-motion"
                                    | "hover"
                                    | "pointer"
                                    | "resolution"
                            );
                        if is_feature {
                            TokenKind::Keyword
                        } else {
                            TokenKind::Number
                        }
                    }
                    _ => TokenKind::Normal,
                };
                lexer.take(kind, length);
            }
            ',' if name != "media" => lexer.take(TokenKind::Operator, 1),
            _ => lexer.take_char(TokenKind::Normal),
        }
    }
}

/// Whether the text up to the next brace or semicolon is a declaration rather
/// than the selector of a nested rule.
fn starts_declaration(lexer: &Lexer<'_>) -> bool {
    let rest = lexer.rest();
    let name = lexer.span(is_name);
    if name == 0 || !rest[name..].trim_start().starts_with(':') {
        return false;
    }
    rest.starts_with("--")
        || rest[name..]
            .find(['{', '}', ';'])
            .is_none_or(|index| !rest[name + index..].starts_with('{'))
}

fn declaration(lexer: &mut Lexer<'_>) {
    let length = lexer.span(is_name);
    let name = &lexer.rest()[..length];
    let kind = if name.starts_with("--") {
        TokenKind::Variable
    } else if name.starts_with('-') {
        TokenKind::Keyword
    } else {
        word_kind(PROPERTIES, &name.to_ascii_lowercase()).unwrap_or(TokenKind::Normal)
    };
    lexer.take(kind, length);
    lexer.take_span(TokenKind::Normal, char::is_whitespace);
    lexer.take(TokenKind::Character, 1);
    value(lexer, false);
}

/// A value, as far as a semicolon or a closing brace. In parentheses it ends at
/// the closing one.
fn value(lexer: &mut Lexer<'_>, in_parentheses: bool) {
    let mut open: Vec<TokenKind> = Vec::new();
    while let Some(character) = lexer.peek() {
        if space_or_comment(lexer) {
            continue;
        }
        match character {
            ';' | '}' | '{' => return,
            ')' if open.is_empty() && in_parentheses => return,
            ')' => {
                let kind = open.pop().unwrap_or(TokenKind::Normal);
                lexer.take(kind, 1);
            }
            '(' => {
                let kind = if lexer.previous().is_some_and(is_name) {
                    TokenKind::Function
                } else {
                    TokenKind::Normal
                };
                open.push(kind);
                lexer.take(kind, 1);
            }
            '"' | '\'' => string(lexer),
            '!' => {
                let word = lexer.rest()[1..]
                    .find(|character| !is_name(character))
                    .unwrap_or(lexer.rest().len() - 1);
                lexer.take(TokenKind::Attribute, 1 + word);
            }
            '#' => {
                let length = 1 + lexer.rest()[1..]
                    .find(|character: char| !character.is_ascii_hexdigit())
                    .unwrap_or(lexer.rest().len() - 1);
                lexer.take(TokenKind::Constant, length);
            }
            _ if number(lexer) => {}
            '-' if lexer.peek_at(1).is_none_or(|next| !is_name(next)) => {
                lexer.take(TokenKind::Operator, 1);
            }
            _ if is_name(character) => {
                let length = lexer.span(is_name);
                let word = &lexer.rest()[..length];
                if lexer.rest()[length..].starts_with('(') {
                    if is_known_function(word) {
                        open.push(TokenKind::Function);
                        function(lexer, length);
                        if word == "url" {
                            open.pop();
                        }
                    } else {
                        lexer.take(TokenKind::Normal, length);
                    }
                } else if word.starts_with("--") {
                    lexer.take(TokenKind::Variable, length);
                } else if let Some(kind) = word_kind(VALUES, &word.to_ascii_lowercase()) {
                    lexer.take(kind, length);
                } else if VALUE_KEYWORDS.binary_search(&word).is_ok() {
                    lexer.take(TokenKind::Number, length);
                } else {
                    // Unknown words run together, with the spaces between them.
                    let run = lexer
                        .span(|character| is_name(character) || matches!(character, ' ' | '+'));
                    // A number in the run ends it before the number's unit.
                    let run = lexer.rest()[..run]
                        .match_indices(' ')
                        .map(|(index, _)| index + 1)
                        .find(|index| {
                            lexer.rest()[*index..].starts_with(|next: char| next.is_ascii_digit())
                        })
                        .map_or(run, |index| {
                            let digits = lexer.rest()[index..]
                                .bytes()
                                .take_while(u8::is_ascii_digit)
                                .count();
                            index + digits
                        });
                    let text = &lexer.rest()[..run];
                    let ends_early = lexer.rest()[run..].starts_with('(');
                    let run = if ends_early {
                        text.rfind(' ').map_or(run, |index| index + 1)
                    } else {
                        run
                    };
                    let ends_in_number =
                        lexer.rest()[..run].ends_with(|last: char| last.is_ascii_digit());
                    lexer.take(TokenKind::Number, run);
                    if ends_in_number {
                        lexer.take_span(TokenKind::Type, |character| {
                            character.is_ascii_alphabetic() || character == '%'
                        });
                    }
                }
            }
            '%' => lexer.take(TokenKind::Type, 1),
            ',' | '+' | '*' => lexer.take(TokenKind::Operator, 1),
            _ => lexer.take_char(TokenKind::Normal),
        }
    }
}

fn is_known_function(name: &str) -> bool {
    matches!(
        name,
        "attr"
            | "blur"
            | "brightness"
            | "calc"
            | "clamp"
            | "conic-gradient"
            | "contrast"
            | "counter"
            | "counters"
            | "cubic-bezier"
            | "drop-shadow"
            | "ellipse"
            | "fit-content"
            | "format"
            | "grayscale"
            | "hsl"
            | "hsla"
            | "hue-rotate"
            | "image"
            | "inset"
            | "invert"
            | "lab"
            | "lch"
            | "linear-gradient"
            | "local"
            | "matrix"
            | "matrix3d"
            | "max"
            | "min"
            | "minmax"
            | "opacity"
            | "perspective"
            | "polygon"
            | "radial-gradient"
            | "repeat"
            | "repeating-linear-gradient"
            | "repeating-radial-gradient"
            | "rgb"
            | "rgba"
            | "rotate"
            | "rotateX"
            | "rotateY"
            | "rotateZ"
            | "saturate"
            | "scale"
            | "scaleX"
            | "scaleY"
            | "sepia"
            | "skew"
            | "skewX"
            | "skewY"
            | "steps"
            | "translate"
            | "translate3d"
            | "translateX"
            | "translateY"
            | "translateZ"
            | "url"
            | "var"
    )
}

/// A function's name and opening parenthesis, and all of an unquoted `url()`.
fn function(lexer: &mut Lexer<'_>, name_length: usize) {
    let is_url = lexer.starts_with("url(");
    lexer.take(TokenKind::Function, name_length + 1);
    if !is_url {
        return;
    }
    lexer.take_span(TokenKind::Normal, char::is_whitespace);
    if matches!(lexer.peek(), Some('"' | '\'')) {
        string(lexer);
    } else {
        lexer.take_span(TokenKind::String, |character| {
            character != ')' && !character.is_whitespace()
        });
    }
    lexer.take_span(TokenKind::Normal, char::is_whitespace);
    let closes = lexer.starts_with(")");
    lexer.take(TokenKind::Function, usize::from(closes));
}

/// Take a number and its unit, if one starts here.
fn number(lexer: &mut Lexer<'_>) -> bool {
    let rest = lexer.rest();
    let sign = usize::from(rest.starts_with(['+', '-']));
    let digits = |start: usize| {
        rest.bytes()
            .skip(start)
            .take_while(u8::is_ascii_digit)
            .count()
    };
    let whole = digits(sign);
    let mut length = sign + whole;
    if rest[length..].starts_with('.') {
        let fraction = digits(length + 1);
        if fraction > 0 {
            length += 1 + fraction;
        }
    }
    if length == sign {
        return false;
    }
    lexer.take(TokenKind::Number, length);
    let unit = if lexer.starts_with("%") {
        1
    } else {
        lexer.span(|character| character.is_ascii_alphabetic())
    };
    lexer.take(TokenKind::Type, unit);
    true
}

fn string(lexer: &mut Lexer<'_>) {
    let quote = lexer.peek().unwrap_or('"');
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        match character {
            '\n' => return,
            _ if character == quote => return lexer.take(TokenKind::String, 1),
            '\\' => {
                let digits = lexer
                    .rest()
                    .bytes()
                    .skip(1)
                    .take(6)
                    .take_while(u8::is_ascii_hexdigit)
                    .count();
                let length = if digits > 0 {
                    digits
                } else {
                    lexer.rest()[1..].chars().next().map_or(0, char::len_utf8)
                };
                lexer.take(TokenKind::SpecialChar, 1 + length);
            }
            _ => lexer.take_char(TokenKind::String),
        }
    }
}

/// Take a pseudo-class or pseudo-element with what its parentheses hold, which
/// can be others.
fn pseudo(lexer: &mut Lexer<'_>) {
    // Whether each of those whose parentheses are open holds a formula.
    let mut open: Vec<bool> = pseudo_name(lexer).into_iter().collect();
    while let Some(is_formula) = open.last().copied()
        && let Some(character) = lexer.peek()
    {
        match character {
            ')' => {
                lexer.take(TokenKind::Information, 1);
                open.pop();
            }
            '{' | '}' | ';' => return,
            ':' => open.extend(pseudo_name(lexer)),
            '+' | '-' if is_formula => lexer.take(TokenKind::Operator, 1),
            _ if is_formula && number(lexer) => {}
            _ if character.is_whitespace() => lexer.take_char(TokenKind::Normal),
            _ if is_formula && is_name(character) => lexer.take_span(TokenKind::Number, is_name),
            _ => selector(lexer),
        }
    }
}

/// Take the name of a pseudo-class and the parenthesis after it. Returns whether
/// that holds a formula, if there is one.
fn pseudo_name(lexer: &mut Lexer<'_>) -> Option<bool> {
    lexer.take_span(TokenKind::Information, |character| character == ':');
    let is_formula = lexer.starts_with("nth-");
    lexer.take_span(TokenKind::Information, is_name);
    if !lexer.starts_with("(") {
        return None;
    }
    lexer.take(TokenKind::Information, 1);
    Some(is_formula)
}

/// Take one part of a selector.
fn selector(lexer: &mut Lexer<'_>) {
    let Some(character) = lexer.peek() else {
        return;
    };
    match character {
        '.' | '#' => {
            let length = 1 + lexer.rest()[1..]
                .find(|character| !is_name(character))
                .unwrap_or(lexer.rest().len() - 1);
            lexer.take(
                if character == '.' {
                    TokenKind::Function
                } else {
                    TokenKind::Preprocessor
                },
                length,
            );
        }
        ':' => pseudo(lexer),
        '[' => attribute(lexer),
        '>' | '+' | '~' | '*' | ',' | '&' | '|' => lexer.take(TokenKind::Operator, 1),
        '0'..='9' => {
            let nearby = lexer.nearby();
            let length = nearby
                .find(|character: char| !(character.is_ascii_digit() || character == '.'))
                .unwrap_or(nearby.len());
            let is_percentage = lexer.rest()[length..].starts_with('%');
            if is_percentage {
                lexer.take(TokenKind::Number, length + 1);
            } else {
                lexer.take_span(TokenKind::Normal, is_name);
                lexer.take_span(TokenKind::Normal, |character| character == '.');
            }
        }
        _ if is_name(character) => {
            let length = lexer.span(is_name);
            let is_step = matches!(&lexer.rest()[..length], "from" | "to");
            lexer.take(
                if is_step {
                    TokenKind::Number
                } else {
                    TokenKind::Normal
                },
                length,
            );
        }
        _ => lexer.take_char(TokenKind::Normal),
    }
}

fn attribute(lexer: &mut Lexer<'_>) {
    lexer.take(TokenKind::Extension, 1);
    let mut after_operator = false;
    while let Some(character) = lexer.peek() {
        match character {
            ']' => return lexer.take(TokenKind::Extension, 1),
            '{' | '}' => return,
            '=' | '~' | '|' | '^' | '$' | '*' => {
                after_operator = true;
                lexer.take(TokenKind::Operator, 1);
            }
            '"' | '\'' => {
                string(lexer);
                let spaces = lexer.span(char::is_whitespace);
                lexer.take(TokenKind::String, spaces);
                lexer.take_span(TokenKind::Operator, |character| {
                    character.is_ascii_alphabetic()
                });
            }
            _ if is_name(character) => lexer.take_span(
                if after_operator {
                    TokenKind::String
                } else {
                    TokenKind::SpecialString
                },
                is_name,
            ),
            _ => lexer.take_char(TokenKind::Normal),
        }
    }
}
