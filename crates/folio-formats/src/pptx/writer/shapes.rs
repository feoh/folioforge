//! Shapes on one slide.
use super::{
    Output, SlideRelationships,
    presentation::{
        Grid, Layout, Marker, Paragraph, ParagraphFormat, Picture, Piece, RunFormat, Shape,
    },
    reference::{EMU, Frame, SlideLayout},
    timing::AnimatedShape,
};
use crate::{
    docx::{writer::pictures, xml::escape},
    image_size::pdf::Budget,
};
use folio_core::model::{
    Alignment, ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType,
};

/// Height of a caption box in points.
const CAPTION_HEIGHT: i64 = 40;
/// Space between shapes that share the content area, in points.
const GAP: f64 = 10.0;
const TITLE: &[&str] = &["title"];
const CENTERED_TITLE: &[&str] = &["ctrTitle"];
const CONTENT: &[&str] = &["obj"];
const TEXT: &[&str] = &["body"];

/// Width over height in pixels. An image is as large as its place on the slide
/// allows, so its density does not count.
pub(super) fn aspect_ratio(bytes: &[u8], budget: &mut Budget) -> f64 {
    pictures::pixel_aspect_ratio(bytes).unwrap_or_else(|| {
        let (width, height) = pictures::natural_size(bytes, 96, budget)
            .filter(|(width, height)| *width > 0.0 && *height > 0.0)
            .unwrap_or(pictures::UNKNOWN_SIZE);
        width / height
    })
}

fn emu(points: i64) -> i64 {
    points * EMU
}

fn transform(tag: &str, frame: Frame) -> String {
    format!(
        "<{tag}><a:off x=\"{}\" y=\"{}\" /><a:ext cx=\"{}\" cy=\"{}\" /></{tag}>",
        emu(frame.x),
        emu(frame.y),
        emu(frame.width),
        emu(frame.height)
    )
}

fn text_body(paragraphs: &str) -> String {
    format!("<p:txBody><a:bodyPr /><a:lstStyle />{paragraphs}</p:txBody>")
}

const FORMULA: &str = "<a14:m>";
const ALTERNATIVE_START: &str = "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice xmlns:a14=\"http://schemas.microsoft.com/office/drawing/2010/main\" Requires=\"a14\">";
const ALTERNATIVE_END: &str = "</mc:Choice></mc:AlternateContent>";

/// Formulas need a namespace that PowerPoint 2007 does not know.
pub(super) fn with_alternative(shape: String) -> String {
    if !shape.contains(FORMULA) {
        return shape;
    }
    format!("{ALTERNATIVE_START}{shape}{ALTERNATIVE_END}")
}

fn number_marker(attributes: &ListAttributes) -> String {
    let number = match attributes.style {
        ListNumberStyle::LowerAlpha => "alphaLc",
        ListNumberStyle::UpperAlpha => "alphaUc",
        ListNumberStyle::LowerRoman => "romanLc",
        ListNumberStyle::UpperRoman => "romanUc",
        _ => "arabic",
    };
    let delimiter = match attributes.delimiter {
        ListNumberDelimiter::OneParen => "ParenR",
        ListNumberDelimiter::TwoParens => "ParenBoth",
        _ => "Period",
    };
    let start = if attributes.start == 1 {
        String::new()
    } else {
        format!("startAt=\"{}\" ", attributes.start)
    };
    format!("<a:buAutoNum {start}type=\"{number}{delimiter}\" />")
}

/// Where a list of shapes goes: which placeholder, and the area it takes.
struct Slot {
    kinds: &'static [&'static str],
    index: usize,
    /// Whether shapes around a table divide the area among them.
    is_shared: bool,
}

pub(super) struct SlideShapes<'a, 'b> {
    output: &'a mut Output<'b>,
    layout: &'a SlideLayout,
    relationships: &'a mut SlideRelationships,
    content: String,
    animated: Vec<AnimatedShape>,
    /// Identifiers of the shapes written for the current part of the layout.
    shape_ids: Vec<String>,
}

impl<'a, 'b> SlideShapes<'a, 'b> {
    pub(super) fn new(
        output: &'a mut Output<'b>,
        layout: &'a SlideLayout,
        relationships: &'a mut SlideRelationships,
    ) -> Self {
        Self {
            output,
            layout,
            relationships,
            content: String::new(),
            animated: Vec::new(),
            shape_ids: Vec::new(),
        }
    }

    pub(super) fn finish(self) -> (String, Vec<AnimatedShape>) {
        (self.content, self.animated)
    }

    pub(super) fn layout(&mut self, layout: &Layout) -> Result<(), String> {
        match layout {
            Layout::Metadata {
                title,
                subtitle,
                authors,
                date,
            } => {
                self.heading(CENTERED_TITLE, title);
                let mut lines = Vec::new();
                for (index, author) in authors.iter().enumerate() {
                    if index > 0 {
                        lines.push(Piece::Break);
                    }
                    lines.extend_from_slice(author);
                }
                let mut text = subtitle.clone();
                if !subtitle.is_empty() && !lines.is_empty() {
                    text.extend([Piece::Break, Piece::Break]);
                }
                text.append(&mut lines);
                self.heading(&["subTitle"], &text);
                self.heading(&["dt"], date);
            }
            Layout::Section(heading) => self.heading(TITLE, heading),
            Layout::Content(heading, shapes) => {
                self.heading(TITLE, heading);
                self.shapes(
                    shapes,
                    &Slot {
                        kinds: CONTENT,
                        index: 0,
                        is_shared: true,
                    },
                )?;
            }
            Layout::TwoColumn(heading, columns) => {
                self.heading(TITLE, heading);
                for (index, shapes) in columns.iter().enumerate() {
                    self.shapes(
                        shapes,
                        &Slot {
                            kinds: CONTENT,
                            index,
                            is_shared: false,
                        },
                    )?;
                }
            }
            Layout::Comparison(heading, columns) => {
                self.heading(TITLE, heading);
                for (index, [text, content]) in columns.iter().enumerate() {
                    self.shapes(
                        text,
                        &Slot {
                            kinds: TEXT,
                            index,
                            is_shared: false,
                        },
                    )?;
                    self.shapes(
                        content,
                        &Slot {
                            kinds: CONTENT,
                            index,
                            is_shared: false,
                        },
                    )?;
                }
            }
            Layout::Captioned(heading, [text, content]) => {
                self.heading(TITLE, heading);
                self.shapes(
                    text,
                    &Slot {
                        kinds: TEXT,
                        index: 0,
                        is_shared: false,
                    },
                )?;
                self.shapes(
                    content,
                    &Slot {
                        kinds: CONTENT,
                        index: 0,
                        is_shared: false,
                    },
                )?;
            }
            Layout::Blank => {}
        }
        Ok(())
    }

    fn heading(&mut self, kinds: &[&str], pieces: &[Piece]) {
        if pieces.is_empty() {
            return;
        }
        let paragraph = self.paragraph(&Paragraph {
            format: ParagraphFormat::default(),
            pieces: pieces.to_vec(),
        });
        if let Some(placeholder) = self.layout.placeholder(kinds, 0) {
            let shape = placeholder.filled(&text_body(&paragraph), None);
            self.content.push_str(&with_alternative(shape));
        }
    }

    fn shapes(&mut self, shapes: &[Shape], slot: &Slot) -> Result<(), String> {
        let area = self.layout.frame(slot.kinds, slot.index);
        let has_table = shapes.iter().any(|shape| matches!(shape, Shape::Table(_)));
        let has_text = shapes.iter().any(|shape| matches!(shape, Shape::Text(_)));
        if !(slot.is_shared && has_table && has_text) {
            for shape in shapes {
                self.shape(shape, slot, area, false)?;
            }
            self.animate(shapes.iter());
            return Ok(());
        }
        // Shapes around a table share the area by how much they hold.
        let weights: Vec<f64> = shapes
            .iter()
            .map(|shape| match shape {
                Shape::Text(paragraphs) => paragraphs.len() as f64,
                Shape::Table(grid) => ((grid.rows.len() + 1) as f64 / 2.0).max(1.0),
                Shape::Picture(_) => 2.0,
                Shape::Raw(_) => 1.0,
            })
            .collect();
        let total: f64 = weights.iter().sum();
        let mut y = area.y;
        for (shape, weight) in shapes.iter().zip(weights) {
            let height = (area.height as f64 * weight / total - GAP).round_ties_even() as i64;
            let frame = Frame { y, height, ..area };
            // Pandoc finds no room for pictures and raw shapes here.
            if matches!(shape, Shape::Text(_) | Shape::Table(_)) {
                self.shape(shape, slot, frame, true)?;
            }
            y += height + GAP as i64;
        }
        self.animate(shapes.iter());
        Ok(())
    }

    fn shape(
        &mut self,
        shape: &Shape,
        slot: &Slot,
        frame: Frame,
        placed: bool,
    ) -> Result<(), String> {
        match shape {
            Shape::Text(paragraphs) => {
                self.text(paragraphs, slot, placed.then_some(frame));
                Ok(())
            }
            Shape::Picture(picture) => self.picture(picture, slot, frame),
            Shape::Table(grid) => {
                self.table(grid, frame);
                Ok(())
            }
            Shape::Raw(markup) => {
                self.content.push_str(markup);
                Ok(())
            }
        }
    }

    fn text(&mut self, paragraphs: &[Paragraph], slot: &Slot, frame: Option<Frame>) {
        let body: String = paragraphs
            .iter()
            .map(|paragraph| self.paragraph(paragraph))
            .collect();
        let properties = match frame {
            Some(frame) => format!("<p:spPr>{}</p:spPr>", transform("a:xfrm", frame)),
            None => "<p:spPr />".to_owned(),
        };
        let Some(placeholder) = self.layout.placeholder(slot.kinds, slot.index) else {
            return;
        };
        let shape = placeholder.filled(&text_body(&body), Some(&properties));
        self.content.push_str(&with_alternative(shape));
        self.shape_ids.push(placeholder.shape_id.clone());
    }

    /// Animate the incremental paragraphs of these shapes. Like Pandoc, take
    /// the identifier at the same place in the output, which is another
    /// shape's where a caption or raw markup comes before.
    fn animate<'s>(&mut self, shapes: impl Iterator<Item = &'s Shape>) {
        for (shape, shape_id) in shapes.zip(std::mem::take(&mut self.shape_ids)) {
            let Shape::Text(paragraphs) = shape else {
                continue;
            };
            let paragraphs: Vec<_> = paragraphs
                .iter()
                .enumerate()
                .filter(|(_, paragraph)| paragraph.format.incremental)
                .map(|(index, _)| index)
                .collect();
            if !paragraphs.is_empty() {
                self.animated.push(AnimatedShape {
                    shape_id,
                    paragraphs,
                });
            }
        }
    }

    pub(super) fn paragraph(&mut self, paragraph: &Paragraph) -> String {
        let format = &paragraph.format;
        let mut attributes = format!(" lvl=\"{}\"", format.level);
        let margin = |level: usize| self.output.reference.margin(level);
        // Lists take their margins from the levels of the slide master.
        let levels = margin(format.level).zip(margin(format.level + 1));
        let (indent, left) = match (&format.marker, format.indent, format.margin) {
            (Some(Marker::Number(_)), None, None) => levels
                .map(|(own, next)| (Some(own - next), Some(next)))
                .unwrap_or_default(),
            (None, None, None) => levels
                .map(|(own, _)| (Some(0), Some(own)))
                .unwrap_or_default(),
            (_, indent, left) => (indent.map(emu), left.map(emu)),
        };
        if let Some(indent) = indent {
            attributes.push_str(&format!(" indent=\"{indent}\""));
        }
        if let Some(left) = left {
            attributes.push_str(&format!(" marL=\"{left}\""));
        }
        match format.alignment {
            Some(Alignment::Left) => attributes.push_str(" algn=\"l\""),
            Some(Alignment::Right) => attributes.push_str(" algn=\"r\""),
            Some(Alignment::Center) => attributes.push_str(" algn=\"ctr\""),
            Some(Alignment::Default) | None => {}
        }
        let mut properties = String::new();
        if let Some(space) = format.space_before {
            properties.push_str(&format!(
                "<a:spcBef><a:spcPts val=\"{}\" /></a:spcBef>",
                space * 100
            ));
        }
        match &format.marker {
            Some(Marker::Bullet) => {}
            Some(Marker::Number(attributes)) => properties.push_str(&number_marker(attributes)),
            None => properties.push_str("<a:buNone />"),
        }
        let content: String = paragraph
            .pieces
            .iter()
            .map(|piece| self.piece(piece))
            .collect();
        format!("<a:p><a:pPr{attributes}>{properties}</a:pPr>{content}</a:p>")
    }

    fn piece(&mut self, piece: &Piece) -> String {
        match piece {
            Piece::Run(format, text) => self.run(format, text),
            Piece::Break => "<a:br />".to_owned(),
            Piece::Raw(markup) => markup.clone(),
            Piece::Math(kind, source) => match crate::texmath::tex_to_omml(source, *kind) {
                Ok(math) => {
                    let namespace =
                        "xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\"";
                    let (tag, rest) = math.split_at(math.find('>').unwrap_or(0));
                    format!("<a14:m>{tag} {namespace}{rest}</a14:m>")
                }
                Err(reason) => {
                    crate::math::warn_unconverted(self.output.context, source, reason);
                    let mark = match kind {
                        MathType::InlineMath => "$",
                        MathType::DisplayMath => "$$",
                    };
                    self.run(&RunFormat::default(), &format!("{mark}{source}{mark}"))
                }
            },
        }
    }

    fn run(&mut self, format: &RunFormat, text: &str) -> String {
        let mut attributes = String::new();
        if let Some(size) = format.size {
            attributes.push_str(&format!(" sz=\"{}\"", size * 100));
        }
        for (set, attribute) in [
            (format.bold, " b=\"1\""),
            (format.italic, " i=\"1\""),
            (format.underline, " u=\"sng\""),
            (format.strike, " strike=\"sngStrike\""),
            (format.small_caps, " cap=\"small\""),
        ] {
            if set {
                attributes.push_str(attribute);
            }
        }
        if let Some(baseline) = format.baseline {
            attributes.push_str(&format!(" baseline=\"{baseline}\""));
        }
        let mut properties = String::new();
        if let Some(link) = &format.link
            && let Some(markup) = self.output.link(link, self.relationships)
        {
            properties.push_str(&markup);
        }
        if let Some(color) = &format.color {
            properties.push_str(&format!(
                "<a:solidFill><a:srgbClr val=\"{}\" /></a:solidFill>",
                color.to_ascii_uppercase()
            ));
        }
        if format.code {
            properties.push_str("<a:latin typeface=\"Courier\" />");
        }
        format!(
            "<a:r><a:rPr{attributes}>{properties}</a:rPr><a:t>{}</a:t></a:r>",
            escape(text)
        )
    }

    fn picture(&mut self, picture: &Picture, slot: &Slot, area: Frame) -> Result<(), String> {
        let has_caption = !picture.description.is_empty();
        let Some(index) = self.output.image(&picture.source)? else {
            if has_caption {
                let description = Paragraph {
                    format: ParagraphFormat::default(),
                    pieces: picture.description.clone(),
                };
                self.text(&[description], slot, None);
            }
            return Ok(());
        };
        let media = &self.output.media[index];
        let id = self.relationships.add_image(&media.file);
        let available = Frame {
            height: area.height - if has_caption { CAPTION_HEIGHT } else { 0 },
            ..area
        };
        let (box_width, box_height) = (available.width as f64, available.height as f64);
        let ratio = media.aspect_ratio;
        let (width, height) = if ratio > box_width / box_height {
            (box_width, box_width / ratio)
        } else {
            (box_height * ratio, box_height)
        };
        let round = |points: f64| points.round_ties_even() as i64;
        let frame = Frame {
            x: round(area.x as f64 + (box_width - width) / 2.0),
            y: round(area.y as f64 + (box_height - height) / 2.0),
            width: round(width),
            height: round(height),
        };
        let link = match &picture.link {
            Some(link) => self
                .output
                .link(link, self.relationships)
                .unwrap_or_default(),
            None => String::new(),
        };
        let description = if picture.title.is_empty() {
            picture.source.clone()
        } else {
            format!("{}\n\n{}", picture.title, picture.source)
        };
        self.content.push_str(&format!(
            "<p:pic><p:nvPicPr><p:cNvPr descr=\"{}\" id=\"0\" name=\"Picture 1\">{link}</p:cNvPr><p:cNvPicPr><a:picLocks noGrp=\"1\" noChangeAspect=\"1\" /></p:cNvPicPr><p:nvPr /></p:nvPicPr><p:blipFill><a:blip r:embed=\"rId{id}\" /><a:stretch><a:fillRect /></a:stretch></p:blipFill><p:spPr bwMode=\"auto\">{}<a:prstGeom prst=\"rect\"><a:avLst /></a:prstGeom><a:noFill /><a:ln w=\"9525\"><a:noFill /><a:headEnd /><a:tailEnd /></a:ln></p:spPr></p:pic>",
            escape(&description),
            transform("a:xfrm", frame)
        ));
        self.shape_ids.push("0".to_owned());
        if has_caption {
            self.caption(&picture.description, area);
        }
        Ok(())
    }

    /// A box at the foot of an area.
    fn caption(&mut self, pieces: &[Piece], area: Frame) {
        let paragraph = self.paragraph(&Paragraph {
            format: ParagraphFormat {
                alignment: Some(Alignment::Center),
                ..ParagraphFormat::default()
            },
            pieces: pieces.to_vec(),
        });
        let frame = Frame {
            y: area.y + area.height - CAPTION_HEIGHT,
            height: CAPTION_HEIGHT,
            ..area
        };
        let shape = format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"1\" name=\"TextBox 3\" /><p:cNvSpPr txBox=\"1\" /><p:nvPr><p:ph idx=\"1\" /></p:nvPr></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst /></a:prstGeom><a:noFill /></p:spPr>{}</p:sp>",
            transform("a:xfrm", frame),
            text_body(&paragraph)
        );
        self.content.push_str(&with_alternative(shape));
        self.shape_ids.push("1".to_owned());
    }

    fn table(&mut self, grid: &Grid, area: Frame) {
        let style = self.output.reference.table_style.as_deref();
        let style = style.map_or_else(String::new, |style| {
            format!("<a:tableStyleId>{}</a:tableStyleId>", escape(style))
        });
        let has_caption = !grid.caption.is_empty();
        let frame = Frame {
            height: area.height - if has_caption { CAPTION_HEIGHT } else { 0 },
            ..area
        };
        let widths: Vec<i64> = if grid.widths.is_empty() {
            let columns = i64::try_from(grid.columns).unwrap_or(1).max(1);
            vec![area.width / columns; grid.columns]
        } else {
            let total: f64 = grid.widths.iter().sum();
            grid.widths
                .iter()
                .map(|width| (width / total * area.width as f64).round_ties_even() as i64)
                .collect()
        };
        let widths = if grid.widths.is_empty() && grid.head.is_none() && grid.rows.is_empty() {
            Vec::new()
        } else {
            widths
        };
        let columns: String = widths
            .iter()
            .map(|width| format!("<a:gridCol w=\"{}\" />", emu(*width)))
            .collect();
        let has_head = grid.head.is_some() && grid.columns > 0;
        let shown_head = grid
            .head
            .as_ref()
            .filter(|row| row.iter().any(|cell| !cell.is_empty()));
        self.content.push_str(&format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"6\" name=\"Content Placeholder 5\" /><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\" /></p:cNvGraphicFramePr><p:nvPr><p:ph idx=\"1\" /></p:nvPr></p:nvGraphicFramePr>{}<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"{}\" bandRow=\"1\">{style}</a:tblPr><a:tblGrid>{columns}</a:tblGrid>",
            transform("p:xfrm", frame),
            u8::from(has_head)
        ));
        for (index, row) in shown_head.into_iter().chain(&grid.rows).enumerate() {
            self.content.push_str("<a:tr h=\"0\">");
            for cell in row {
                let content: String = cell
                    .iter()
                    .map(|paragraph| self.paragraph(paragraph))
                    .collect();
                let content = if content.is_empty() {
                    "<a:p><a:endParaRPr /></a:p>".to_owned()
                } else {
                    content
                };
                let border = if shown_head.is_some() && index == 0 {
                    "<a:tcPr />"
                } else {
                    ""
                };
                self.content.push_str(&format!(
                    "<a:tc><a:txBody><a:bodyPr /><a:lstStyle />{content}</a:txBody>{border}</a:tc>"
                ));
            }
            self.content.push_str("</a:tr>");
        }
        self.content
            .push_str("</a:tbl></a:graphicData></a:graphic></p:graphicFrame>");
        self.shape_ids.push("6".to_owned());
        if has_caption {
            self.caption(&grid.caption, area);
        }
    }
}
