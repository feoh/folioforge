//! Element functions: which positional arguments each one takes. Named
//! arguments are always kept.
use super::value::{Arguments, Value, content, text_content};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Accept {
    Content,
    ContentOrNone,
    /// Content, but not a string.
    Body,
    Str,
    Source,
    Int,
    IntOrNone,
    Label,
    Destination,
    Amount,
    AmountOrNone,
    RatioOrNone,
    Angle,
    Alignment,
    Color,
    Function,
    RootIndex,
    Target,
    Any,
    /// All remaining arguments, as an array.
    Rest,
}

impl Accept {
    fn takes(self, value: &Value) -> bool {
        let none = matches!(value, Value::None);
        match self {
            Self::Content => value.is_content_like(),
            Self::ContentOrNone => none || value.is_content_like(),
            Self::Body => matches!(value, Value::Content(_) | Value::Symbol(_)),
            Self::Str => matches!(value, Value::Str(_) | Value::Content(_)),
            Self::Source => matches!(value, Value::Str(_) | Value::Array(_) | Value::Bytes(_)),
            Self::Int => matches!(value, Value::Int(_)),
            Self::IntOrNone => none || matches!(value, Value::Int(_)),
            Self::Label => matches!(value, Value::Label(_)),
            Self::Destination => {
                matches!(value, Value::Str(_) | Value::Label(_) | Value::Dict(_))
            }
            Self::Amount => matches!(
                value,
                Value::Length(_) | Value::Ratio(_) | Value::Fraction(_)
            ),
            Self::AmountOrNone => none || matches!(value, Value::Length(_) | Value::Ratio(_)),
            Self::RatioOrNone => none || matches!(value, Value::Ratio(_)),
            Self::Angle => matches!(value, Value::Angle(_)),
            Self::Alignment => none || matches!(value, Value::Alignment(..)),
            Self::Color => matches!(value, Value::Color(_)),
            Self::Function => matches!(value, Value::Function(_)),
            Self::RootIndex => {
                none || matches!(value, Value::Content(_) | Value::Int(_) | Value::Ratio(_))
            }
            Self::Target => matches!(value, Value::Label(_) | Value::Function(_)),
            Self::Any | Self::Rest => true,
        }
    }

    fn convert(self, value: Value) -> Value {
        match self {
            Self::Content | Self::ContentOrNone | Self::Body if !matches!(value, Value::None) => {
                Value::Content(value.display())
            }
            _ => value,
        }
    }
}

type Signature = (&'static str, &'static [(&'static str, Accept)]);

const BODY: &[(&str, Accept)] = &[("body", Accept::Content)];
const OPTIONAL_BODY: &[(&str, Accept)] = &[("body", Accept::ContentOrNone)];
const CHILDREN: &[(&str, Accept)] = &[("children", Accept::Rest)];
const ANNOTATED: &[(&str, Accept)] = &[
    ("body", Accept::Content),
    ("annotation", Accept::ContentOrNone),
];

/// Every element function, sorted by name.
const ELEMENTS: &[Signature] = &[
    (
        "align",
        &[("alignment", Accept::Alignment), ("body", Accept::Content)],
    ),
    ("bibliography", &[("sources", Accept::Source)]),
    ("block", BODY),
    ("box", BODY),
    ("circle", OPTIONAL_BODY),
    ("cite", &[("key", Accept::Label)]),
    ("colbreak", &[]),
    (
        "columns",
        &[("count", Accept::Int), ("body", Accept::Content)],
    ),
    ("curve", &[("components", Accept::Rest)]),
    ("curve.close", &[]),
    ("curve.cubic", &[]),
    ("curve.line", &[]),
    ("curve.move", &[]),
    ("curve.quad", &[]),
    ("divider", &[]),
    ("document", BODY),
    ("ellipse", OPTIONAL_BODY),
    ("emph", BODY),
    ("enum", CHILDREN),
    (
        "enum.item",
        &[("number", Accept::IntOrNone), ("body", Accept::Content)],
    ),
    ("figure", BODY),
    ("figure.caption", BODY),
    ("footnote", &[("body", Accept::Any)]),
    ("footnote.entry", &[("note", Accept::Content)]),
    ("grid", CHILDREN),
    ("grid.cell", BODY),
    ("grid.footer", CHILDREN),
    ("grid.header", CHILDREN),
    ("grid.hline", &[]),
    ("grid.vline", &[]),
    ("h", &[("amount", Accept::Amount)]),
    ("heading", BODY),
    ("hide", BODY),
    ("highlight", BODY),
    ("html.elem", &[("tag", Accept::Str)]),
    ("html.frame", BODY),
    ("image", &[("source", Accept::Source)]),
    ("layout", &[("func", Accept::Function)]),
    ("line", &[]),
    ("linebreak", &[]),
    (
        "link",
        &[("dest", Accept::Destination), ("body", Accept::Body)],
    ),
    ("list", CHILDREN),
    ("list.item", BODY),
    ("locate", &[("func", Accept::Function)]),
    (
        "math.accent",
        &[("base", Accept::Content), ("accent", Accept::Any)],
    ),
    ("math.attach", &[("base", Accept::Content)]),
    ("math.bb", BODY),
    (
        "math.binom",
        &[("upper", Accept::Content), ("lower", Accept::Content)],
    ),
    ("math.bold", BODY),
    ("math.cal", BODY),
    ("math.cancel", BODY),
    ("math.cases", CHILDREN),
    ("math.ceil", BODY),
    (
        "math.class",
        &[("class", Accept::Str), ("body", Accept::Content)],
    ),
    ("math.display", &[("content", Accept::Content)]),
    ("math.equation", BODY),
    ("math.floor", BODY),
    (
        "math.frac",
        &[("num", Accept::Content), ("denom", Accept::Content)],
    ),
    ("math.frak", BODY),
    ("math.inline", &[("content", Accept::Content)]),
    ("math.italic", BODY),
    ("math.limits", BODY),
    ("math.lr", &[("body", Accept::Rest)]),
    ("math.mat", &[("rows", Accept::Rest)]),
    ("math.mid", BODY),
    ("math.mono", BODY),
    ("math.norm", BODY),
    ("math.op", &[("text", Accept::Any)]),
    ("math.overbrace", ANNOTATED),
    ("math.overbracket", ANNOTATED),
    ("math.overline", BODY),
    ("math.overparen", ANNOTATED),
    ("math.overshell", ANNOTATED),
    (
        "math.root",
        &[("index", Accept::RootIndex), ("radicand", Accept::Content)],
    ),
    ("math.round", BODY),
    ("math.sans", BODY),
    ("math.script", &[("content", Accept::Content)]),
    ("math.scripts", BODY),
    ("math.serif", BODY),
    ("math.sqrt", &[("radicand", Accept::Content)]),
    ("math.sscript", &[("content", Accept::Content)]),
    ("math.stretch", BODY),
    ("math.underbrace", ANNOTATED),
    ("math.underbracket", ANNOTATED),
    ("math.underline", BODY),
    ("math.underparen", ANNOTATED),
    ("math.undershell", ANNOTATED),
    ("math.upright", BODY),
    ("math.vec", CHILDREN),
    ("math.abs", BODY),
    ("metadata", &[("value", Accept::Any)]),
    ("move", BODY),
    ("outline", &[]),
    (
        "outline.entry",
        &[("level", Accept::Int), ("element", Accept::Content)],
    ),
    ("overline", BODY),
    (
        "pad",
        &[("rest", Accept::AmountOrNone), ("body", Accept::Content)],
    ),
    ("page", BODY),
    ("pagebreak", &[]),
    ("par", BODY),
    ("parbreak", &[]),
    (
        "place",
        &[("alignment", Accept::Alignment), ("body", Accept::Content)],
    ),
    ("polygon", &[("vertices", Accept::Rest)]),
    ("query", &[("target", Accept::Target)]),
    ("quote", BODY),
    ("raw", &[("text", Accept::Str)]),
    ("rect", OPTIONAL_BODY),
    ("ref", &[("target", Accept::Label)]),
    ("repeat", BODY),
    (
        "rotate",
        &[("angle", Accept::Angle), ("body", Accept::Content)],
    ),
    (
        "scale",
        &[("factor", Accept::RatioOrNone), ("body", Accept::Content)],
    ),
    ("skew", BODY),
    ("smallcaps", BODY),
    ("smartquote", &[]),
    ("square", OPTIONAL_BODY),
    ("stack", CHILDREN),
    ("state", &[("key", Accept::Str), ("init", Accept::Any)]),
    ("strike", BODY),
    ("strong", BODY),
    ("sub", BODY),
    ("super", BODY),
    ("table", CHILDREN),
    ("table.cell", BODY),
    ("table.footer", CHILDREN),
    ("table.header", CHILDREN),
    ("table.hline", &[]),
    ("table.vline", &[]),
    ("terms", CHILDREN),
    (
        "terms.item",
        &[("term", Accept::Content), ("description", Accept::Content)],
    ),
    (
        "text",
        &[
            ("color", Accept::Color),
            ("size", Accept::Amount),
            ("body", Accept::Content),
        ],
    ),
    ("title", BODY),
    ("underline", BODY),
    ("v", &[("amount", Accept::Amount)]),
];

/// The element function with this full name.
pub(super) fn element_named(prefix: &str, name: &str) -> Option<&'static str> {
    ELEMENTS.iter().map(|(full, _)| *full).find(|full| {
        if prefix.is_empty() {
            *full == name
        } else {
            full.strip_prefix(prefix)
                .and_then(|rest| rest.strip_prefix('.'))
                == Some(name)
        }
    })
}

/// Fields of the element a call creates.
pub(super) fn fields(
    name: &'static str,
    arguments: Arguments,
    style: Option<&Arguments>,
) -> BTreeMap<std::rc::Rc<str>, Value> {
    let mut fields = BTreeMap::new();
    let signature = ELEMENTS
        .iter()
        .find(|(full, _)| *full == name)
        .map_or(&[][..], |(_, signature)| signature);
    for (field, value) in style.iter().flat_map(|style| &style.named) {
        fields.insert(field.clone(), value.clone());
    }
    let mut positional = arguments.positional;
    for (field, accept) in signature {
        if *accept == Accept::Rest {
            let items = std::mem::take(&mut positional);
            fields.insert((*field).into(), Value::array(items));
        } else if let Some(index) = positional.iter().position(|value| accept.takes(value)) {
            let value = positional.remove(index);
            fields.insert((*field).into(), accept.convert(value));
        }
    }
    for (field, value) in arguments.named {
        fields.insert(field, value);
    }
    if name == "raw"
        && let Some(Value::Content(body)) = fields.get("text")
    {
        let text = Value::Content(body.clone()).text().unwrap_or_default();
        fields.insert("text".into(), Value::str(&text));
    }
    fields
}

/// Names of the element functions in a module.
pub(super) fn names_in(prefix: &'static str) -> impl Iterator<Item = &'static str> {
    ELEMENTS
        .iter()
        .filter_map(move |(full, _)| full.strip_prefix(prefix)?.strip_prefix('.'))
}

pub(super) fn is_element(name: &str) -> bool {
    ELEMENTS.iter().any(|(full, _)| *full == name)
}

/// Text carrying the styles in scope that affect the document model.
pub(super) fn styled_text(text: &str, style: Option<&Arguments>) -> super::value::Node {
    let bold = style
        .and_then(|style| style.named("weight"))
        .filter(|weight| matches!(weight, Value::Str(weight) if &**weight == "bold"));
    match bold {
        None => super::value::Node::Text(text.into()),
        Some(weight) => super::value::Node::Element(super::value::Element::new(
            "text",
            BTreeMap::from([
                ("body".into(), Value::Content(text_content(text))),
                ("weight".into(), weight.clone()),
            ]),
        )),
    }
}

pub(super) fn single(name: &'static str) -> Value {
    Value::Content(content(vec![super::value::Node::Element(
        super::value::Element::new(name, BTreeMap::new()),
    )]))
}
