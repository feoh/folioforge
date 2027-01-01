//! The parts of an OpenDocument text package, and their flat XML form.
use super::{
    content::{ContentWriter, Objects, Picture, escape},
    fail, highlight_styles, metadata, standalone,
};
use crate::{
    highlight::looks::Palette,
    image_size::{ImageSize, Length, pdf::Budget, round_number, show_number, unknown_size_reason},
    language::Language,
    package::{Package, PackageLimits, ReferenceError},
    registry::{FormatError, FormatOptions, SyntaxHighlighting},
    texmath,
    writer::WrapMode,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use folio_core::{
    media_types,
    model::*,
    resource::{ConversionContext, ResolvedResource},
};
use quick_xml::{Reader as XmlReader, XmlVersion, events::BytesStart, events::Event};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt::Write as _,
    io::Cursor,
};

pub(crate) const MIMETYPE: &str = "application/vnd.oasis.opendocument.text";
const DEFAULT_STYLES: &str = include_str!("../../reference/odt-styles.xml");
const DEFAULT_RDF: &str = include_str!("../../reference/odt-manifest.rdf");
/// All parts of the default reference document.
pub(crate) const REFERENCE_PARTS: [(&str, &str); 6] = [
    ("mimetype", MIMETYPE),
    (
        "META-INF/manifest.xml",
        include_str!("../../reference/odt-package-manifest.xml"),
    ),
    (
        "content.xml",
        include_str!("../../reference/odt-content.xml"),
    ),
    ("manifest.rdf", DEFAULT_RDF),
    ("meta.xml", include_str!("../../reference/odt-meta.xml")),
    ("styles.xml", DEFAULT_STYLES),
];
const MAX_XML_DEPTH: usize = 512;

/// Text width assumed when the reference document does not lay out a page.
const DEFAULT_TEXT_WIDTH: f64 = 6.5;

struct Entry {
    path: String,
    media_type: String,
    bytes: Vec<u8>,
}

/// Images and formulas for a package, or embedded in flat XML.
struct PackagedObjects<'a> {
    document: &'a Document,
    context: &'a mut ConversionContext,
    embed: bool,
    /// Refer to images instead of including them.
    link: bool,
    dpi: u32,
    /// Width between the page margins, in inches.
    text_width: f64,
    /// The sizes of the images that were measured, by address.
    natural_sizes: HashMap<String, Option<ImageSize>>,
    pdf_budget: Budget,
    entries: Vec<Entry>,
    formulas: Vec<String>,
    warnings: Vec<(DiagnosticCode, String, Option<String>)>,
}

impl PackagedObjects<'_> {
    /// The bytes behind an image, or why the image is unavailable.
    fn load(&mut self, url: &str) -> Result<Result<MediaAsset, String>, FormatError> {
        let stored = self
            .document
            .media_references
            .iter()
            .find(|reference| reference.logical_path == url)
            .and_then(|reference| self.document.media.get(&reference.digest));
        if let Some(asset) = stored {
            return Ok(Ok(asset.clone()));
        }
        match self.context.resolve(url) {
            Ok(ResolvedResource::Embedded { asset, .. }) => Ok(Ok(asset)),
            Ok(ResolvedResource::Remote(_)) => Ok(Err("remote resources are not fetched".into())),
            Err(error) if error.code.is_limit() => Err(fail(error.to_string())),
            Err(error) => Ok(Err(error.to_string())),
        }
    }
}

fn has_scheme(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

fn frame_size(attr: &Attr, natural: Option<ImageSize>, text_width: f64) -> (String, bool) {
    let (width, height) = natural.map_or((100.0, 100.0), ImageSize::points);
    let ratio = width / height;
    let requested = (
        Length::from_attribute(attr, "width"),
        Length::from_attribute(attr, "height"),
    );
    let points = |relative: String| {
        format!(
            "{relative} svg:width=\"{}pt\" svg:height=\"{}pt\"",
            show_number(width),
            show_number(height)
        )
    };
    let size = |width: String, height: String| {
        format!(" svg:width=\"{width}in\" svg:height=\"{height}in\"")
    };
    let attributes = match requested {
        (None, None) => points(String::new()),
        (Some(Length::Percent(percent)), None) => points(format!(
            " style:rel-width=\"{}%\" style:rel-height=\"scale\"",
            show_number(percent)
        )),
        (None, Some(Length::Percent(percent))) => points(format!(
            " style:rel-width=\"scale\" style:rel-height=\"{}%\"",
            show_number(percent)
        )),
        (Some(Length::Percent(percent)), Some(_)) => {
            let width = percent / 100.0 * text_width;
            size(round_number(width), round_number(width / ratio))
        }
        (Some(Length::Inches(width)), Some(Length::Percent(_))) => {
            size(round_number(width), round_number(width / ratio))
        }
        (Some(Length::Inches(width)), Some(Length::Inches(height))) => {
            size(round_number(width), round_number(height))
        }
        (Some(Length::Inches(width)), None) => {
            size(round_number(width), show_number(width / ratio))
        }
        (None, Some(Length::Inches(height))) => {
            size(show_number(height * ratio), round_number(height))
        }
    };
    (attributes, natural.is_some())
}

/// The end of a picture's file name: the usual one for its type, or else the
/// one that the source has.
fn extension(url: &str, media_type: Option<&str>) -> String {
    if let Some(extension) = media_type.and_then(media_types::extension) {
        return format!(".{extension}");
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, extension))
            if !is_data(url)
                && !stem.is_empty()
                && !extension.is_empty()
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) =>
        {
            format!(".{extension}")
        }
        _ => String::new(),
    }
}

fn is_data(url: &str) -> bool {
    url.get(..5)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
}

const FORMULA_SETTINGS: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>
<office:document-settings xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:config=\"urn:oasis:names:tc:opendocument:xmlns:config:1.0\" xmlns:ooo=\"http://openoffice.org/2004/office\" office:version=\"1.3\">
  <office:settings><config:config-item-set config:name=\"ooo:configuration-settings\"><config:config-item config:name=\"IsTextMode\" config:type=\"boolean\">IS_INLINE</config:config-item></config:config-item-set></office:settings>
</office:document-settings>";

impl Objects for PackagedObjects<'_> {
    fn picture(&mut self, attr: &Attr, target: &Target) -> Result<Picture, FormatError> {
        let asset = match self.load(&target.url)? {
            Ok(asset) => asset,
            Err(reason) => {
                self.warn(
                    DiagnosticCode::ResourceNotFound,
                    format!(
                        "could not fetch resource {}: {reason}",
                        if target.url.len() > 200 {
                            "data"
                        } else {
                            &target.url
                        }
                    ),
                    None,
                );
                return Ok(Picture::Description);
            }
        };
        let natural = match self.natural_sizes.get(&target.url) {
            Some(size) => *size,
            None => {
                let size = ImageSize::read_at(&asset.bytes, self.dpi).or_else(|| {
                    crate::rtf::writer::mislabelled_size(&asset.bytes, &mut self.pdf_budget)
                });
                self.pdf_budget
                    .warn_if_doubtful(size.is_some(), &target.url, self.context);
                self.natural_sizes.insert(target.url.clone(), size);
                size
            }
        };
        let (attributes, sized) = frame_size(attr, natural, self.text_width);
        if !sized {
            self.warn(
                DiagnosticCode::ResourceNotFound,
                format!(
                    "could not determine image size for {}: {}",
                    if target.url.len() > 200 {
                        "data"
                    } else {
                        &target.url
                    },
                    unknown_size_reason(&asset.bytes)
                ),
                None,
            );
        }
        let media_type = Some(target.url.as_str())
            .filter(|url| !is_data(url))
            .and_then(media_types::of_path)
            .or_else(|| asset.media_type.clone());
        let extension = extension(&target.url, media_type.as_deref());
        // The name of the file decides, as `data:` addresses can use other names
        // for a type.
        let media_type = media_types::of_path(&format!("0{extension}"))
            .or(media_type.filter(|_| !is_data(&target.url)));
        let content = if self.link {
            // Paths in a package start at the package itself.
            let is_relative = !target.url.starts_with('/') && !has_scheme(&target.url);
            let parent = if is_relative && !self.embed {
                "../"
            } else {
                ""
            };
            super::content::linked_image(&format!("{parent}{}", target.url))
        } else if self.embed {
            let mime_type = media_type.map_or_else(String::new, |media_type| {
                format!(" draw:mime-type=\"{}\"", escape(&media_type))
            });
            let content = binary_data(&asset.bytes);
            format!("<draw:image{mime_type}>{content}</draw:image>")
        } else {
            let path = format!("Pictures/{}{extension}", self.entries.len());
            let content = super::content::linked_image(&path);
            self.entries.push(Entry {
                path,
                media_type: media_type.unwrap_or_default(),
                bytes: asset.bytes.to_vec(),
            });
            content
        };
        Ok(Picture::Frame {
            attributes,
            content,
        })
    }

    fn formula(&mut self, kind: MathType, tex: &str) -> Result<Option<String>, FormatError> {
        let Ok(math) = texmath::tex_to_formula_object(tex, kind) else {
            return Ok(None);
        };
        let (style, anchor) = match kind {
            MathType::DisplayMath => ("fr2", "paragraph"),
            MathType::InlineMath => ("fr1", "as-char"),
        };
        let object = if self.embed {
            format!("<draw:object>{math}</draw:object>")
        } else {
            let directory = format!("Formula-{}/", self.entries.len());
            let is_inline = kind == MathType::InlineMath;
            for (name, bytes) in [
                ("content.xml", format!("<?xml version='1.0' ?>\n{math}\n")),
                (
                    "settings.xml",
                    FORMULA_SETTINGS.replace("IS_INLINE", if is_inline { "true" } else { "false" }),
                ),
            ] {
                self.entries.push(Entry {
                    path: format!("{directory}{name}"),
                    media_type: "application/xml".into(),
                    bytes: bytes.into_bytes(),
                });
            }
            self.formulas.push(directory.clone());
            format!(
                "<draw:object xlink:href=\"{directory}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" />"
            )
        };
        Ok(Some(format!(
            "<draw:frame draw:style-name=\"{style}\" text:anchor-type=\"{anchor}\">{object}</draw:frame>"
        )))
    }

    fn separates_display_math(&self) -> bool {
        true
    }

    /// Editors only accept names that begin with a letter.
    fn identifier(&self, identifier: &str) -> String {
        if identifier.is_empty() || identifier.starts_with(char::is_alphabetic) {
            identifier.to_owned()
        } else {
            format!("id_{identifier}")
        }
    }

    /// Addresses inside a package are relative to the package itself, so ones
    /// relative to its directory need to leave it first.
    fn link_target(&self, url: &str) -> String {
        if url.starts_with(':') {
            return url.to_owned();
        }
        if let Some(fragment) = url.strip_prefix('#') {
            return format!("#{}", self.identifier(fragment));
        }
        let is_uri = url
            .chars()
            .all(|character| character.is_ascii_graphic() && !"\"<>[]\\^`{|}".contains(character))
            && url.split('%').skip(1).all(|escape| {
                escape.len() >= 2
                    && escape
                        .bytes()
                        .take(2)
                        .all(|digit| digit.is_ascii_hexdigit())
            });
        if self.embed || !is_uri || has_scheme(url) {
            return url.to_owned();
        }
        let path_start = url.strip_prefix("//").map_or(0, |rest| {
            2 + rest.find(['/', '?', '#']).unwrap_or(rest.len())
        });
        if url[path_start..].is_empty() || url[path_start..].starts_with(['?', '#']) {
            return url.to_owned();
        }
        format!("{}../{}", &url[..path_start], &url[path_start..])
    }

    fn warn(&mut self, code: DiagnosticCode, message: String, cause: Option<String>) {
        self.warnings.push((code, message, cause));
    }
}

/// An image as flat XML holds it, in lines of 76 characters.
fn binary_data(bytes: &[u8]) -> String {
    let encoded = STANDARD.encode(bytes);
    let mut lines = String::with_capacity(encoded.len() + encoded.len() / 76);
    for (index, character) in encoded.chars().enumerate() {
        if index > 0 && index % 76 == 0 {
            lines.push('\n');
        }
        lines.push(character);
    }
    format!("<office:binary-data>{lines}</office:binary-data>")
}

/// Put the pictures of a package in place of the links to them, as in headers.
fn embed_pictures(xml: &str, members: &BTreeMap<String, Vec<u8>>) -> Result<String, FormatError> {
    let malformed = |error: quick_xml::Error| fail(format!("malformed styles: {error}"));
    let mut reader = XmlReader::from_str(xml);
    let mut output = String::with_capacity(xml.len());
    let mut waiting: Option<String> = None;
    let mut embedded = 0_u64;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(malformed)?;
        let source = &xml[before..reader.buffer_position() as usize];
        match &event {
            Event::Start(start) | Event::Empty(start) if start.name().as_ref() == b"draw:image" => {
                let attributes = start
                    .attributes()
                    .map(|attribute| {
                        let attribute = attribute.map_err(|error| fail(error.to_string()))?;
                        let value = attribute
                            .decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder())
                            .map_err(malformed)?;
                        let name = String::from_utf8_lossy(attribute.key.as_ref()).into_owned();
                        Ok((name, value.into_owned()))
                    })
                    .collect::<Result<Vec<_>, FormatError>>()?;
                let picture = attributes
                    .iter()
                    .find(|(name, _)| name == "xlink:href")
                    .and_then(|(_, path)| {
                        members.get_key_value(path.strip_prefix("./").unwrap_or(path))
                    });
                let Some((path, bytes)) = picture else {
                    output.push_str(source);
                    continue;
                };
                output.push_str("<draw:image");
                if let Some(media_type) = media_types::of_path(path) {
                    let _ = write!(output, " draw:mime-type=\"{media_type}\"");
                }
                for (name, value) in &attributes {
                    if !name.starts_with("xlink:") && name != "draw:mime-type" {
                        let _ = write!(output, " {name}=\"{}\"", escape_attribute(value));
                    }
                }
                output.push('>');
                // One picture can be shown any number of times.
                embedded += bytes.len() as u64;
                if embedded > PackageLimits::default().max_total_bytes {
                    return Err(fail(
                        "reference document: its pictures exceed the package limit",
                    ));
                }
                let data = binary_data(bytes);
                if matches!(event, Event::Empty(_)) {
                    output.push_str(&data);
                    output.push_str("</draw:image>");
                } else {
                    waiting = Some(data);
                }
            }
            Event::End(end) if end.name().as_ref() == b"draw:image" => {
                output.push_str(&waiting.take().unwrap_or_default());
                output.push_str(source);
            }
            Event::Eof => return Ok(output),
            _ => output.push_str(source),
        }
    }
}

/// Members of a reference document that carry over into the result.
struct Reference {
    /// Paths in archive order, including `styles.xml`.
    order: Vec<String>,
    members: BTreeMap<String, Vec<u8>>,
    styles: Vec<u8>,
}

impl Reference {
    fn bundled() -> Self {
        Self {
            order: ["manifest.rdf", "styles.xml", "meta.xml"]
                .map(str::to_owned)
                .to_vec(),
            members: BTreeMap::from([("manifest.rdf".to_owned(), DEFAULT_RDF.as_bytes().to_vec())]),
            styles: DEFAULT_STYLES.as_bytes().to_vec(),
        }
    }

    /// The members of a package and its styles, if it has some. What other
    /// packages hold, such as DOCX, does not come along.
    fn open(bytes: &[u8], limits: PackageLimits) -> Result<Option<Self>, FormatError> {
        let invalid = |error: String| fail(format!("invalid ODT reference document: {error}"));
        let mut package = Package::open(Cursor::new(bytes), limits)
            .map_err(|error| ReferenceError::of_package(&error).in_format("opendocument"))?;
        if !package.contains("styles.xml") {
            return Ok(None);
        }
        let order: Vec<String> = package
            .archive_order()
            .filter(|name| !matches!(*name, "mimetype" | "content.xml" | "META-INF/manifest.xml"))
            .map(str::to_owned)
            .collect();
        let styles = package
            .read("styles.xml")
            .map_err(|error| invalid(format!("styles.xml: {error}")))?;
        let mut members = BTreeMap::new();
        for name in &order {
            if !matches!(name.as_str(), "styles.xml" | "meta.xml") {
                let bytes = package
                    .read(name)
                    .map_err(|error| invalid(error.to_string()))?;
                members.insert(name.clone(), bytes);
            }
        }
        Ok(Some(Self {
            order,
            members,
            styles,
        }))
    }
}

/// Everything a text document consists of, ready to be packed or flattened.
pub(crate) struct Parts {
    content: String,
    styles: String,
    meta: String,
    entries: Vec<Entry>,
    formulas: Vec<String>,
    reference: Reference,
}

pub(crate) fn build(
    mut document: Document,
    options: &FormatOptions,
    context: &mut ConversionContext,
    embed: bool,
) -> Result<Parts, FormatError> {
    let reference = match &options.reference_doc {
        Some(bytes) => {
            context
                .check_input_size(bytes.len())
                .map_err(|error| fail(error.message))?;
            let limits = PackageLimits::for_archive(context, bytes.len());
            match Reference::open(bytes, limits)? {
                Some(reference) => reference,
                None if embed => {
                    let reason = "reference document has no styles.xml";
                    return Err(ReferenceError::missing(reason).in_format("opendocument"));
                }
                // Pandoc writes a package without styles then, whose text names
                // styles that are not there, and copies all other members into
                // it, also the text of a DOCX file.
                None => {
                    context.warn(
                        DiagnosticCode::ResourceNotFound,
                        "the reference document has no styles.xml; the default styles are used",
                        None,
                    );
                    Reference::bundled()
                }
            }
        }
        None => Reference::bundled(),
    };
    // The text is not needed once it is written.
    let blocks = std::mem::take(&mut document.blocks);
    let document = &document;
    let language = metadata::language(document, options);
    let styles = StyleSheet::parse(&reference.styles, language.as_ref()).map_err(|error| {
        ReferenceError::of_xml("styles.xml", &error.message).in_format("opendocument")
    })?;
    let mut options = options.clone();
    options.wrap = WrapMode::None;
    let mut objects = PackagedObjects {
        document,
        context,
        embed,
        link: options.markup.link_images,
        dpi: options.markup.dpi,
        text_width: styles.text_width().unwrap_or(DEFAULT_TEXT_WIDTH),
        natural_sizes: HashMap::new(),
        pdf_budget: Budget::default(),
        entries: Vec::new(),
        formulas: Vec::new(),
        warnings: Vec::new(),
    };
    let metadata = metadata_with_formulas(&document.metadata, &mut objects)?;
    let mut writer = ContentWriter::new(&options, &mut objects);
    standalone::set_locale(&mut writer, document, &options);
    writer.find_link_targets(&blocks);
    let content = standalone::content_document(&mut writer, blocks, &metadata, &options)?;
    let PackagedObjects {
        entries,
        formulas,
        warnings,
        context,
        ..
    } = objects;
    for (code, warning, cause) in warnings {
        context.warn(code, warning, cause);
    }
    let token_styles = match &options.syntax_highlighting {
        SyntaxHighlighting::None | SyntaxHighlighting::Idiomatic => String::new(),
        highlighting => highlight_styles::token_styles(&Palette::of(highlighting)),
    };
    Ok(Parts {
        content,
        styles: styles
            .with_token_styles(&token_styles)
            .with_list_styles()
            .serialize(),
        meta: metadata::document_meta(document, language.as_ref()),
        entries,
        formulas,
        reference,
    })
}

/// Metadata whose math is already a formula object. Every field is converted,
/// shown or not, because the objects are numbered in this order.
fn metadata_with_formulas(
    metadata: &BTreeMap<String, MetaValue>,
    objects: &mut PackagedObjects<'_>,
) -> Result<BTreeMap<String, MetaValue>, FormatError> {
    fn convert_inlines(
        inlines: &mut [Inline],
        objects: &mut PackagedObjects<'_>,
    ) -> Result<(), FormatError> {
        for inline in inlines {
            if let Inline::Math(kind, tex) = inline {
                if let Some(formula) = objects.formula(*kind, tex)? {
                    *inline = Inline::RawInline("opendocument".into(), formula);
                }
            } else if let Some(children) = crate::layout::blocks::children_mut(inline) {
                convert_inlines(children, objects)?;
            }
        }
        Ok(())
    }
    fn convert(
        value: &mut MetaValue,
        objects: &mut PackagedObjects<'_>,
    ) -> Result<(), FormatError> {
        match value {
            MetaValue::Inlines(content) => convert_inlines(content, objects)?,
            MetaValue::Blocks(blocks) => {
                for block in blocks {
                    if let Block::Para(content) | Block::Plain(content) = block {
                        convert_inlines(content, objects)?;
                    }
                }
            }
            MetaValue::List(values) => {
                for item in values {
                    convert(item, objects)?;
                }
            }
            MetaValue::Map(values) => {
                for item in values.values_mut() {
                    convert(item, objects)?;
                }
            }
            MetaValue::Bool(_) | MetaValue::String(_) => {}
        }
        Ok(())
    }
    let mut metadata = metadata.clone();
    for field in metadata.values_mut() {
        convert(field, objects)?;
    }
    Ok(metadata)
}

fn guess_type(path: &str) -> String {
    if path == "layout-cache" {
        return "application/binary".to_owned();
    }
    media_types::of_path(path).unwrap_or_else(|| "application/octet-stream".to_owned())
}

impl Parts {
    /// Package members by path, without the leading `mimetype`.
    pub(crate) fn into_members(self) -> BTreeMap<String, Vec<u8>> {
        let mut manifest = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">\n  <manifest:file-entry manifest:media-type=\"{MIMETYPE}\" manifest:full-path=\"/\" manifest:version=\"1.3\" />\n"
        );
        let mut declare = |media_type: &str, path: &str| {
            let _ = writeln!(
                manifest,
                "  <manifest:file-entry manifest:media-type=\"{}\" manifest:full-path=\"{}\" />",
                escape(media_type),
                escape(path)
            );
        };
        declare("application/xml", "content.xml");
        for entry in self.entries.iter().rev() {
            declare(&entry.media_type, &entry.path);
        }
        for path in &self.reference.order {
            // Editors look for undeclared members, but not in `META-INF`.
            let is_replaced = self.entries.iter().any(|entry| entry.path == *path);
            if !is_replaced && !path.starts_with("META-INF/") {
                declare(&guess_type(path), path);
            }
        }
        for directory in self.formulas.iter().rev() {
            // Pandoc declares a formula directory once for each of its parts.
            for _ in 0..2 {
                declare("application/vnd.oasis.opendocument.formula", directory);
            }
        }
        manifest.push_str("</manifest:manifest>");
        let mut members = self.reference.members;
        members.insert("content.xml".into(), self.content.into_bytes());
        members.insert("styles.xml".into(), self.styles.into_bytes());
        members.insert("meta.xml".into(), self.meta.into_bytes());
        members.insert("META-INF/manifest.xml".into(), manifest.into_bytes());
        members.extend(
            self.entries
                .into_iter()
                .map(|entry| (entry.path, entry.bytes)),
        );
        members
    }

    /// One XML document holding all parts.
    pub(crate) fn flatten(self) -> Result<String, FormatError> {
        // The flat form is without carriage returns.
        let without_returns = |part: String| part.replace('\r', "");
        // Only a template of the user can break this part. Pandoc exits 44 then.
        let content = without_returns(self.content);
        let content = StyleSheet::parse(content.as_bytes(), None).map_err(|error| FormatError {
            engine_status: Some(44),
            ..fail(format!("invalid XML in 'content.xml': {}", error.message))
        })?;
        let styles = embed_pictures(&self.styles, &self.reference.members)?;
        let styles = StyleSheet::parse(styles.as_bytes(), None)?;
        let meta = StyleSheet::parse(without_returns(self.meta).as_bytes(), None)?;
        let settings = match self.reference.members.get("settings.xml") {
            Some(bytes) => Some(StyleSheet::parse(bytes, None).map_err(|error| {
                fail(format!(
                    "reference document: settings.xml: {}",
                    error.message
                ))
            })?),
            None => None,
        };
        let mut namespaces = BTreeMap::new();
        for part in [&content, &styles, &meta].into_iter().chain(&settings) {
            for (name, value) in &part.attributes {
                if name.starts_with("xmlns") {
                    namespaces.insert(name.clone(), value.clone());
                }
            }
        }
        let mut out = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document office:mimetype=\"{MIMETYPE}\" office:version=\"1.3\""
        );
        for (name, value) in &namespaces {
            let _ = write!(out, " {name}=\"{}\"", escape_attribute(value));
        }
        out.push('>');
        if let Some(meta) = meta.section("office:meta") {
            meta.write(&mut out);
        }
        if let Some(settings) = settings
            .as_ref()
            .and_then(|settings| settings.section("office:settings"))
        {
            settings.write(&mut out);
        }
        for (name, first, second) in [
            ("office:font-face-decls", &content, &styles),
            ("office:styles", &styles, &content),
            ("office:automatic-styles", &content, &styles),
        ] {
            let mut merged = first.section(name).cloned();
            match (&mut merged, second.section(name)) {
                (Some(section), Some(other)) => section.append_missing(other),
                (None, Some(other)) => merged = Some(other.clone()),
                _ => {}
            }
            if let Some(section) = merged {
                section.write(&mut out);
            }
        }
        for (part, name) in [(&styles, "office:master-styles"), (&content, "office:body")] {
            if let Some(section) = part.section(name) {
                section.write(&mut out);
            }
        }
        out.push_str("</office:document>");
        Ok(out)
    }
}

/// A child element of a section with the text around it.
#[derive(Clone)]
enum Piece {
    Text(String),
    Element { name: Option<String>, xml: String },
}

#[derive(Clone)]
struct Section {
    tag: String,
    attributes: String,
    pieces: Vec<Piece>,
}

impl Section {
    fn write(&self, out: &mut String) {
        let _ = write!(out, "<{}{}", self.tag, self.attributes);
        if self.pieces.is_empty() {
            out.push_str(" />");
            return;
        }
        out.push('>');
        for piece in &self.pieces {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Element { xml, .. } => out.push_str(xml),
            }
        }
        let _ = write!(out, "</{}>", self.tag);
    }

    /// Add the elements of another section whose names are not taken.
    fn append_missing(&mut self, other: &Self) {
        let names: BTreeSet<String> = self
            .pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Element { name, .. } => name.clone(),
                Piece::Text(_) => None,
            })
            .collect();
        self.pieces.extend(
            other
                .pieces
                .iter()
                .filter(|piece| match piece {
                    Piece::Element { name, .. } => {
                        name.as_ref().is_none_or(|name| !names.contains(name))
                    }
                    Piece::Text(_) => false,
                })
                .cloned(),
        );
    }
}

/// An OpenDocument XML part split into the children of its root element.
struct StyleSheet {
    tag: String,
    attributes: Vec<(String, String)>,
    children: Vec<Result<Section, String>>,
}

fn escape_attribute(value: &str) -> String {
    escape(value).replace('\'', "&#39;")
}

fn read_attributes(
    start: &BytesStart<'_>,
    reader: &XmlReader<&[u8]>,
) -> Result<Vec<(String, String)>, FormatError> {
    start
        .attributes()
        .map(|attribute| {
            let attribute = attribute.map_err(|error| fail(error.to_string()))?;
            let value = attribute
                .decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder())
                .map_err(|error| fail(error.to_string()))?;
            Ok((
                String::from_utf8_lossy(attribute.key.as_ref()).into_owned(),
                value.into_owned(),
            ))
        })
        .collect()
}

impl StyleSheet {
    /// Split a part, declaring `language` wherever the part sets one.
    fn parse(xml: &[u8], language: Option<&Language>) -> Result<Self, FormatError> {
        let malformed = |error: String| fail(format!("malformed OpenDocument part: {error}"));
        let mut reader = XmlReader::from_reader(xml);
        reader.config_mut().trim_text(false);
        let mut sheet = Self {
            tag: String::new(),
            attributes: Vec::new(),
            children: Vec::new(),
        };
        let mut depth = 0usize;
        loop {
            let event = reader
                .read_event()
                .map_err(|error| malformed(error.to_string()))?;
            let (mut xml, opens, name) = match &event {
                Event::Start(start) | Event::Empty(start) => {
                    let mut attributes = read_attributes(start, &reader)?;
                    let tag = String::from_utf8_lossy(start.name().as_ref()).into_owned();
                    let opens = matches!(event, Event::Start(_));
                    if depth == 0 {
                        if !sheet.tag.is_empty() {
                            return Err(malformed("unexpected root element".into()));
                        }
                        sheet.tag = tag;
                        sheet.attributes = attributes;
                        depth = usize::from(opens);
                        continue;
                    }
                    if let Some(Language { code, country, .. }) = language {
                        for (name, value) in &mut attributes {
                            match name.as_str() {
                                "fo:language" => value.clone_from(code),
                                "fo:country" => {
                                    *value = country.clone().unwrap_or_default();
                                }
                                _ => {}
                            }
                        }
                    }
                    let name = attributes
                        .iter()
                        .find(|(name, _)| name == "style:name")
                        .map(|(_, value)| value.clone());
                    let mut written = String::new();
                    for (name, value) in &attributes {
                        let _ = write!(written, " {name}=\"{}\"", escape_attribute(value));
                    }
                    if depth == 1 {
                        sheet.children.push(Ok(Section {
                            tag,
                            attributes: written,
                            pieces: Vec::new(),
                        }));
                        depth += usize::from(opens);
                        continue;
                    }
                    let close = if opens { ">" } else { " />" };
                    (format!("<{tag}{written}{close}"), opens, name)
                }
                Event::End(end) => {
                    depth = depth
                        .checked_sub(1)
                        .ok_or_else(|| malformed("unexpected closing tag".into()))?;
                    if depth < 2 {
                        continue;
                    }
                    (
                        format!("</{}>", String::from_utf8_lossy(end.name().as_ref())),
                        false,
                        None,
                    )
                }
                Event::Text(text) => (
                    text.decode()
                        .map_err(|error| malformed(error.to_string()))?
                        .replace('\'', "&#39;"),
                    false,
                    None,
                ),
                Event::CData(text) => (
                    escape(
                        &text
                            .decode()
                            .map_err(|error| malformed(error.to_string()))?,
                    ),
                    false,
                    None,
                ),
                Event::GeneralRef(reference) => {
                    let name = reference
                        .decode()
                        .map_err(|error| malformed(error.to_string()))?;
                    let is_known = reference
                        .resolve_char_ref()
                        .map_err(|error| malformed(error.to_string()))?
                        .is_some()
                        || quick_xml::escape::resolve_predefined_entity(&name).is_some();
                    if !is_known {
                        return Err(malformed(format!("unknown XML entity &{name};")));
                    }
                    (format!("&{name};"), false, None)
                }
                Event::DocType(_) => return Err(malformed("DOCTYPE is not allowed".into())),
                Event::Eof => break,
                Event::Comment(_) | Event::PI(_) | Event::Decl(_) => continue,
            };
            let is_element = matches!(event, Event::Start(_) | Event::Empty(_));
            match (depth, sheet.children.last_mut()) {
                (0, _) if matches!(event, Event::End(_)) || xml.trim().is_empty() => {}
                (0, _) => return Err(malformed("text outside the root element".into())),
                (1, Some(Err(text))) => text.push_str(&xml),
                (1, _) => sheet.children.push(Err(xml)),
                (2, Some(Ok(section))) if is_element => {
                    section.pieces.push(Piece::Element { name, xml });
                }
                (2.., Some(Ok(section))) if matches!(event, Event::End(_)) => {
                    if let Some(Piece::Element { xml: open, .. }) = section.pieces.last_mut() {
                        // An element left without content closes itself.
                        let tag = open.rfind('<').map_or("", |start| &open[start..]);
                        if !tag.starts_with("</")
                            && !tag.ends_with("/>")
                            && tag.find('>') == Some(tag.len().saturating_sub(1))
                        {
                            open.truncate(open.len() - 1);
                            open.push_str(" />");
                            xml.clear();
                        }
                        open.push_str(&xml);
                    }
                }
                (2, Some(Ok(section))) => match section.pieces.last_mut() {
                    Some(Piece::Text(text)) => text.push_str(&xml),
                    _ => section.pieces.push(Piece::Text(xml)),
                },
                (_, Some(Ok(section))) => {
                    if let Some(Piece::Element { xml: open, .. }) = section.pieces.last_mut() {
                        open.push_str(&xml);
                    }
                }
                _ => return Err(malformed("misplaced content".into())),
            }
            if opens {
                depth += 1;
                if depth > MAX_XML_DEPTH {
                    return Err(malformed("nesting exceeds the limit".into()));
                }
            }
        }
        if depth != 0 || sheet.tag.is_empty() {
            return Err(malformed("unclosed element".into()));
        }
        Ok(sheet)
    }

    /// Width between the margins of the first page layout, in inches.
    fn text_width(&self) -> Option<f64> {
        let layouts = self.section("office:automatic-styles")?;
        let xml = layouts.pieces.iter().find_map(|piece| match piece {
            Piece::Element { xml, .. } if xml.contains("<style:page-layout-properties") => {
                Some(xml.as_str())
            }
            _ => None,
        })?;
        let start = xml.find("<style:page-layout-properties")?;
        let tag = &xml[start..start + xml[start..].find('>')?];
        let inches = |name: &str| {
            let (_, value) = tag.split_once(&format!(" {name}=\""))?;
            Length::parse(value.split('"').next()?)?.inches()
        };
        Some(inches("fo:page-width")? - inches("fo:margin-left")? - inches("fo:margin-right")?)
    }

    fn section(&self, tag: &str) -> Option<&Section> {
        self.children
            .iter()
            .flatten()
            .find(|section| section.tag == tag)
    }

    fn with_token_styles(mut self, styles: &str) -> Self {
        let section = self
            .children
            .iter_mut()
            .flatten()
            .find(|section| section.tag == "office:styles");
        if let Some(section) = section
            && !styles.is_empty()
        {
            section.pieces.push(Piece::Element {
                name: None,
                xml: styles.to_owned(),
            });
        }
        self
    }

    /// Define the list paragraph styles that older reference documents lack.
    fn with_list_styles(mut self) -> Self {
        let Some(section) = self
            .children
            .iter_mut()
            .flatten()
            .find(|section| section.tag == "office:styles")
        else {
            return self;
        };
        let has = |section: &Section, wanted: &str| {
            section.pieces.iter().any(
                |piece| matches!(piece, Piece::Element { name: Some(name), .. } if name == wanted),
            )
        };
        for (name, label, tight) in [
            ("List_20_Bullet", "List Bullet", false),
            ("List_20_Bullet_20_Tight", "List Bullet Tight", true),
            ("List_20_Number", "List Number", false),
            ("List_20_Number_20_Tight", "List Number Tight", true),
        ] {
            if has(section, name) {
                continue;
            }
            let end = if tight {
                "><style:paragraph-properties fo:margin-top=\"0in\" fo:margin-bottom=\"0in\" style:contextual-spacing=\"false\" /></style:style>"
            } else {
                " />"
            };
            section.pieces.push(Piece::Element {
                name: Some(name.to_owned()),
                xml: format!(
                    "<style:style style:name=\"{name}\" style:display-name=\"{label}\" style:family=\"paragraph\" style:parent-style-name=\"List\" style:class=\"list\"{end}"
                ),
            });
        }
        self
    }

    fn serialize(&self) -> String {
        let mut out = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><{}", self.tag);
        for (name, value) in &self.attributes {
            let _ = write!(out, " {name}=\"{}\"", escape_attribute(value));
        }
        out.push('>');
        for child in &self.children {
            match child {
                Ok(section) => section.write(&mut out),
                Err(text) => out.push_str(text),
            }
        }
        let _ = write!(out, "</{}>", self.tag);
        out
    }
}
