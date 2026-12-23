#!/usr/bin/env python3
"""Build the package fixtures (docx, odt, epub, pptx, xlsx) and fodt.

Every part is written out below. Members are stored uncompressed with a fixed
timestamp, so the same source always gives the same bytes.

    python3 tests/compat/matrix/build_packages.py           # rewrite the files
    python3 tests/compat/matrix/build_packages.py --check   # compare only
"""

import base64
import io
import sys
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
PNG = (HERE / "limpet.png").read_bytes()
XML = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PACKAGE = "http://schemas.openxmlformats.org/package/2006"
PYTHON_LINES = ["def density(count, area):", "    return count / area"]


def package(members):
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_STORED) as archive:
        for name, payload in members:
            info = zipfile.ZipInfo(name, (2024, 5, 11, 0, 0, 0))
            info.create_system = 3
            info.external_attr = 0o644 << 16
            if isinstance(payload, str):
                payload = payload.encode("utf-8")
            archive.writestr(info, payload)
    return buffer.getvalue()


def relationships(entries):
    rows = "".join(
        f'<Relationship Id="{ident}" Type="{kind}" Target="{target}"'
        + (' TargetMode="External"' if target.startswith("https:") else "")
        + "/>"
        for ident, kind, target in entries
    )
    return f'{XML}<Relationships xmlns="{PACKAGE}/relationships">{rows}</Relationships>'


def content_types(overrides):
    rows = "".join(
        f'<Override PartName="{part}" ContentType="application/{kind}+xml"/>'
        for part, kind in overrides
    )
    return (
        f'{XML}<Types xmlns="{PACKAGE}/content-types">'
        f'<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Default Extension="png" ContentType="image/png"/>'
        f"{rows}</Types>"
    )


CORE = (
    f'{XML}<cp:coreProperties xmlns:cp="{PACKAGE}/metadata/core-properties"'
    ' xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/"'
    ' xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">'
    "<dc:title>Tidepool survey handbook</dc:title><dc:creator>Mara Quill</dc:creator>"
    '<dcterms:created xsi:type="dcterms:W3CDTF">2024-05-11T00:00:00Z</dcterms:created>'
    "</cp:coreProperties>"
)


def root_relationships(document):
    return relationships(
        [
            ("rId1", f"{OFFICE}/officeDocument", document),
            ("rId2", f"{PACKAGE}/relationships/metadata/core-properties", "docProps/core.xml"),
        ]
    )


# --- docx ---------------------------------------------------------------


def docx():
    word = "vnd.openxmlformats-officedocument.wordprocessingml"
    namespaces = (
        'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'
        f' xmlns:r="{OFFICE}"'
        ' xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"'
        ' xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"'
        ' xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"'
        ' xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"'
    )

    def run(text, properties=""):
        properties = f"<w:rPr>{properties}</w:rPr>" if properties else ""
        return f'<w:r>{properties}<w:t xml:space="preserve">{text}</w:t></w:r>'

    def para(content, style="", extra=""):
        style = f'<w:pStyle w:val="{style}"/>' if style else ""
        properties = f"<w:pPr>{style}{extra}</w:pPr>" if style or extra else ""
        return f"<w:p>{properties}{content}</w:p>"

    def item(text, number, level):
        numbering = f'<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{number}"/></w:numPr>'
        return para(run(text), extra=numbering)

    def row(cells, header=False):
        header = "<w:trPr><w:tblHeader/></w:trPr>" if header else ""
        return f"<w:tr>{header}" + "".join(f"<w:tc>{para(cell)}</w:tc>" for cell in cells) + "</w:tr>"

    picture = (
        '<w:r><w:drawing><wp:inline><wp:extent cx="1143000" cy="762000"/>'
        '<wp:docPr id="1" name="Limpet" title="Limpet" descr="A limpet on wet rock"/>'
        '<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">'
        '<pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="limpet.png"/><pic:cNvPicPr/></pic:nvPicPr>'
        '<pic:blipFill><a:blip r:embed="rId5"/></pic:blipFill><pic:spPr/></pic:pic>'
        "</a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
    )
    math_text = "<m:r><m:t>{}</m:t></m:r>".format
    fraction = (
        f"<m:oMath>{math_text('d=')}<m:f><m:num>{math_text('n')}</m:num>"
        f"<m:den>{math_text('a')}</m:den></m:f></m:oMath>"
    )
    body = "".join(
        [
            para(run("Tidepool survey handbook"), "Title"),
            para(run("Mara Quill"), "Author"),
            para(
                '<w:bookmarkStart w:id="1" w:name="survey-day"/>'
                + run("Survey day")
                + '<w:bookmarkEnd w:id="1"/>',
                "Heading1",
            ),
            para(
                run("Low water exposes ")
                + run("three", "<w:i/>")
                + run(" pools, ")
                + run("two", "<w:b/>")
                + run(" ledges and one ")
                + run("sandbar", "<w:strike/>")
                + run(" ")
                + run("gully", '<w:u w:val="single"/>')
                + run("; see ")
                + f'<w:hyperlink r:id="rId4">{run("the club site")}</w:hyperlink>'
                + run(" or ")
                + f'<w:hyperlink w:anchor="survey-day">{run("the top")}</w:hyperlink>'
                + run(". Write H")
                + run("2", '<w:vertAlign w:val="subscript"/>')
                + run("O and m")
                + run("2", '<w:vertAlign w:val="superscript"/>')
                + run(" by hand; type ")
                + run("count --all", '<w:rStyle w:val="VerbatimChar"/>')
                + run(" at the desk.")
                + '<w:r><w:footnoteReference w:id="2"/></w:r>'
            ),
            para(run("Before you leave"), "Heading2"),
            item("Check the tide table", 1, 0),
            item("low water at 06:40", 1, 1),
            item("carry a lamp", 1, 2),
            item("Pack the quadrat", 1, 0),
            para(run("Then:")),
            item("Walk to the marker post", 2, 0),
            item("Lay the quadrat", 2, 0),
            item("Photograph it", 2, 1),
            para(run("Results"), "Heading2"),
            '<w:tbl><w:tblPr><w:tblLook w:firstRow="1" w:val="0020"/></w:tblPr>'
            '<w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>',
            row([run("Pool"), run("Limpets"), run("Notes")], header=True),
            row([run("North"), run("14"), run("shaded")]),
            row([run("South"), run("9"), run("exposed", "<w:i/>")]),
            "</w:tbl>",
            para(picture),
            para(run("Leave every stone as you found it."), "BlockText"),
            para("<w:r><w:br/></w:r>".join(run(line) for line in PYTHON_LINES), "SourceCode"),
            para(run("The density is ") + fraction + run(".")),
            para(run("Fish &amp; chips") + "<w:r><w:br/></w:r>" + run("at the caf\u00e9.")),
        ]
    )

    def style(kind, ident, name, based=""):
        based = f'<w:basedOn w:val="{based}"/>' if based else ""
        return f'<w:style w:type="{kind}" w:styleId="{ident}"><w:name w:val="{name}"/>{based}</w:style>'

    styles = "".join(
        [
            style("paragraph", "Normal", "Normal"),
            style("paragraph", "Title", "Title", "Normal"),
            style("paragraph", "Author", "Author", "Normal"),
            style("paragraph", "Heading1", "heading 1", "Normal"),
            style("paragraph", "Heading2", "heading 2", "Normal"),
            style("paragraph", "BlockText", "Block Text", "Normal"),
            style("paragraph", "SourceCode", "Source Code", "Normal"),
            style("paragraph", "FootnoteText", "footnote text", "Normal"),
            style("character", "VerbatimChar", "Verbatim Char"),
        ]
    )

    def levels(formats):
        return "".join(
            f'<w:lvl w:ilvl="{level}"><w:start w:val="1"/><w:numFmt w:val="{form}"/><w:lvlText w:val="{text}"/></w:lvl>'
            for level, (form, text) in enumerate(formats)
        )

    numbering = (
        f'<w:abstractNum w:abstractNumId="1">{levels([("bullet", "\u2022")] * 3)}</w:abstractNum>'
        f'<w:abstractNum w:abstractNumId="2">{levels([("decimal", "%1."), ("lowerLetter", "%2)")])}</w:abstractNum>'
        '<w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>'
        '<w:num w:numId="2"><w:abstractNumId w:val="2"/></w:num>'
    )
    note = para(
        "<w:r><w:footnoteRef/></w:r>" + run(" The kit lives in the ") + run("blue", "<w:i/>") + run(" shed."),
        "FootnoteText",
    )
    part = lambda tag, content: f"{XML}<w:{tag} {namespaces}>{content}</w:{tag}>"
    return package(
        [
            (
                "[Content_Types].xml",
                content_types(
                    [
                        ("/word/document.xml", f"{word}.document.main"),
                        ("/word/styles.xml", f"{word}.styles"),
                        ("/word/numbering.xml", f"{word}.numbering"),
                        ("/word/footnotes.xml", f"{word}.footnotes"),
                        ("/docProps/core.xml", "vnd.openxmlformats-package.core-properties"),
                    ]
                ),
            ),
            ("_rels/.rels", root_relationships("word/document.xml")),
            ("docProps/core.xml", CORE),
            ("word/document.xml", part("document", f"<w:body>{body}<w:sectPr/></w:body>")),
            (
                "word/_rels/document.xml.rels",
                relationships(
                    [
                        ("rId1", f"{OFFICE}/styles", "styles.xml"),
                        ("rId2", f"{OFFICE}/numbering", "numbering.xml"),
                        ("rId3", f"{OFFICE}/footnotes", "footnotes.xml"),
                        ("rId4", f"{OFFICE}/hyperlink", "https://example.org/tides"),
                        ("rId5", f"{OFFICE}/image", "media/limpet.png"),
                    ]
                ),
            ),
            ("word/styles.xml", part("styles", styles)),
            ("word/numbering.xml", part("numbering", numbering)),
            ("word/footnotes.xml", part("footnotes", f'<w:footnote w:id="2">{note}</w:footnote>')),
            ("word/media/limpet.png", PNG),
        ]
    )


# --- odt and fodt -------------------------------------------------------

ODF_NAMESPACES = " ".join(
    f'xmlns:{prefix}="urn:oasis:names:tc:opendocument:xmlns:{name}:1.0"'
    for prefix, name in [
        ("office", "office"),
        ("text", "text"),
        ("style", "style"),
        ("table", "table"),
        ("draw", "drawing"),
        ("fo", "xsl-fo-compatible"),
        ("svg", "svg-compatible"),
        ("meta", "meta"),
        ("manifest", "manifest"),
    ]
) + ' xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:dc="http://purl.org/dc/elements/1.1/"'

ODF_META = (
    "<office:meta><dc:title>Tidepool survey handbook</dc:title>"
    "<dc:creator>Mara Quill</dc:creator><dc:date>2024-05-11T00:00:00</dc:date></office:meta>"
)


def odf_styles():
    text = lambda name, properties: (
        f'<style:style style:name="{name}" style:family="text"><style:text-properties {properties}/></style:style>'
    )
    levels = lambda tag, attributes: "".join(
        f'<text:list-level-style-{tag} text:level="{level}" {attributes}/>' for level in (1, 2, 3)
    )
    return "".join(
        [
            "<office:automatic-styles>",
            text("Italic", 'fo:font-style="italic"'),
            text("Bold", 'fo:font-weight="bold"'),
            text("Struck", 'style:text-line-through-style="solid"'),
            text("Low", 'style:text-position="sub 58%"'),
            text("High", 'style:text-position="super 58%"'),
            text("Mono", 'style:font-name="Courier New" fo:font-family="Courier New"'),
            '<style:style style:name="Quoted" style:family="paragraph">'
            '<style:paragraph-properties fo:margin-left="0.5in" fo:margin-right="0.5in"/></style:style>',
            f'<text:list-style style:name="Dots">{levels("bullet", "text:bullet-char=\"\u2022\"")}</text:list-style>',
            '<text:list-style style:name="Numbers">'
            f'{levels("number", "style:num-format=\"1\" style:num-suffix=\".\"")}</text:list-style>',
            "</office:automatic-styles>",
        ]
    )


def odf_body(image):
    span = lambda style, text: f'<text:span text:style-name="{style}">{text}</text:span>'
    para = lambda content, style="Text_20_body": f'<text:p text:style-name="{style}">{content}</text:p>'
    item = lambda *content: f"<text:list-item>{''.join(content)}</text:list-item>"
    listing = lambda style, *items: f'<text:list text:style-name="{style}">{"".join(items)}</text:list>'
    row = lambda *cells: (
        "<table:table-row>"
        + "".join(f'<table:table-cell office:value-type="string">{para(cell)}</table:table-cell>' for cell in cells)
        + "</table:table-row>"
    )
    return "".join(
        [
            "<office:body><office:text>",
            '<text:h text:outline-level="1"><text:bookmark-start text:name="survey-day"/>Survey day'
            '<text:bookmark-end text:name="survey-day"/></text:h>',
            para(
                f"Low water exposes {span('Italic', 'three')} pools, {span('Bold', 'two')} ledges and one "
                f"{span('Struck', 'sandbar')} gully; see "
                '<text:a xlink:type="simple" xlink:href="https://example.org/tides">the club site</text:a> or '
                '<text:a xlink:type="simple" xlink:href="#survey-day">the top</text:a>. '
                f"Write H{span('Low', '2')}O and m{span('High', '2')} by hand; type {span('Mono', 'count')} at the desk."
                '<text:note text:id="kit" text:note-class="footnote"><text:note-citation>1</text:note-citation>'
                f"<text:note-body>{para('The kit lives in the ' + span('Italic', 'blue') + ' shed.')}</text:note-body></text:note>"
            ),
            '<text:h text:outline-level="2">Before you leave</text:h>',
            listing(
                "Dots",
                item(
                    para("Check the tide table"),
                    listing("Dots", item(para("low water at 06:40"), listing("Dots", item(para("carry a lamp"))))),
                ),
                item(para("Pack the quadrat")),
            ),
            listing(
                "Numbers",
                item(para("Walk to the marker post")),
                item(para("Lay the quadrat"), listing("Numbers", item(para("Photograph it")), item(para("Count the limpets")))),
            ),
            '<text:h text:outline-level="2">Results</text:h>',
            '<table:table table:name="May"><table:table-column table:number-columns-repeated="3"/>',
            f"<table:table-header-rows>{row('Pool', 'Limpets', 'Notes')}</table:table-header-rows>",
            row("North", "14", "shaded"),
            row("South", "9", span("Italic", "exposed")),
            "</table:table>",
            para(
                '<draw:frame draw:name="Limpet" svg:width="1.25in" svg:height="0.83in">'
                f"{image}<svg:title>Limpet</svg:title><svg:desc>A limpet on wet rock</svg:desc></draw:frame>"
            ),
            para("Leave every stone as you found it.", "Quoted"),
            para("Fish &amp; chips<text:line-break/>at the caf\u00e9<text:s text:c=\"2\"/>afterwards."),
            "</office:text></office:body>",
        ]
    )


def odt():
    image = '<draw:image xlink:href="Pictures/limpet.png" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/>'
    part = lambda tag, content: (
        f'<?xml version="1.0" encoding="UTF-8"?>\n<office:{tag} {ODF_NAMESPACES} office:version="1.2">{content}</office:{tag}>'
    )
    entry = lambda path, kind: f'<manifest:file-entry manifest:full-path="{path}" manifest:media-type="{kind}"/>'
    text_type = "application/vnd.oasis.opendocument.text"
    manifest = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2">'
        + entry("/", text_type)
        + entry("content.xml", "text/xml")
        + entry("styles.xml", "text/xml")
        + entry("meta.xml", "text/xml")
        + entry("Pictures/limpet.png", "image/png")
        + "</manifest:manifest>"
    )
    named = '<style:style style:name="Text_20_body" style:display-name="Text body" style:family="paragraph"/>'
    return package(
        [
            ("mimetype", text_type),
            ("content.xml", part("document-content", odf_styles() + odf_body(image))),
            ("styles.xml", part("document-styles", f"<office:styles>{named}</office:styles>")),
            ("meta.xml", part("document-meta", ODF_META)),
            ("Pictures/limpet.png", PNG),
            ("META-INF/manifest.xml", manifest),
        ]
    )


def fodt():
    encoded = base64.b64encode(PNG).decode()
    image = f"<draw:image><office:binary-data>{encoded}</office:binary-data></draw:image>"
    document = (
        f'<?xml version="1.0" encoding="UTF-8"?>\n<office:document {ODF_NAMESPACES} office:version="1.2"'
        f' office:mimetype="application/vnd.oasis.opendocument.text">{ODF_META}{odf_styles()}{odf_body(image)}'
        "</office:document>\n"
    )
    # One element per line in the block structure keeps review diffs readable.
    for tag in ("<office:body>", "<text:h ", "<table:table ", "<style:style ", "<text:list-style "):
        document = document.replace(tag, "\n" + tag)
    return document.encode("utf-8")


# --- epub ---------------------------------------------------------------


def epub():
    page = lambda title, body: (
        '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE html>\n'
        '<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="en">'
        f"<head><title>{title}</title></head><body>{body}</body></html>\n"
    )
    day = page(
        "Survey day",
        """
<section id="survey-day"><h1>Survey day</h1>
<p>Low water exposes <em>three</em> pools, <strong>two</strong> ledges and one <del>sandbar</del> gully; see
<a href="https://example.org/tides">the club site</a> or <a href="results.xhtml#results">the results</a>.
Write H<sub>2</sub>O and m<sup>2</sup> by hand; type <code>count --all</code> at the desk.<a epub:type="noteref" href="#kit">1</a></p>
<h2>Before you leave</h2>
<ul><li>Check the tide table<ul><li>low water at 06:40</li></ul></li><li>Pack the quadrat</li></ul>
<ol><li>Walk to the marker post</li><li>Lay the quadrat<ol><li>Photograph it</li></ol></li></ol>
<dl><dt>Quadrat</dt><dd>A square frame, 0.5 m a side.</dd></dl>
<aside epub:type="footnote" id="kit"><p>The kit lives in the <em>blue</em> shed.</p></aside>
</section>
""",
    )
    results = page(
        "Results",
        f"""
<section id="results"><h1>Results</h1>
<table><caption>Counts for May</caption><thead><tr><th>Pool</th><th>Limpets</th></tr></thead>
<tbody><tr><td>North</td><td>14</td></tr><tr><td>South</td><td><em>9</em></td></tr></tbody></table>
<figure><img src="../images/limpet.png" alt="A limpet on wet rock"/><figcaption>A limpet</figcaption></figure>
<blockquote><p>Leave every stone as you found it.</p></blockquote>
<pre><code>{chr(10).join(PYTHON_LINES)}</code></pre>
<hr/>
<p>Fish &amp; chips at the caf\u00e9.</p></section>
""",
    )
    nav = page(
        "Contents",
        '<nav epub:type="toc"><ol><li><a href="text/day.xhtml">Survey day</a></li>'
        '<li><a href="text/results.xhtml">Results</a></li></ol></nav>',
    )
    opf = """<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/" version="3.0" unique-identifier="id">
<metadata><dc:identifier id="id">urn:folioforge:matrix:tidepool</dc:identifier><dc:title>Tidepool survey handbook</dc:title>
<dc:creator>Mara Quill</dc:creator><dc:language>en</dc:language><dc:date>2024-05-11</dc:date>
<meta property="dcterms:modified">2024-05-11T00:00:00Z</meta></metadata>
<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="day" href="text/day.xhtml" media-type="application/xhtml+xml"/>
<item id="results" href="text/results.xhtml" media-type="application/xhtml+xml"/>
<item id="limpet" href="images/limpet.png" media-type="image/png"/></manifest>
<spine><itemref idref="day"/><itemref idref="results"/></spine></package>
"""
    container = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles>'
        '<rootfile full-path="OPS/package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>\n'
    )
    return package(
        [
            ("mimetype", "application/epub+zip"),
            ("META-INF/container.xml", container),
            ("OPS/package.opf", opf),
            ("OPS/nav.xhtml", nav),
            ("OPS/text/day.xhtml", day),
            ("OPS/text/results.xhtml", results),
            ("OPS/images/limpet.png", PNG),
        ]
    )


# --- pptx ---------------------------------------------------------------


def pptx():
    slides = "vnd.openxmlformats-officedocument.presentationml"
    namespaces = (
        'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"'
        ' xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"'
        f' xmlns:r="{OFFICE}"'
    )
    run = lambda text, attributes="", inner="": f"<a:r><a:rPr {attributes}>{inner}</a:rPr><a:t>{text}</a:t></a:r>"
    para = lambda content, properties="": f"<a:p>{properties}{content}</a:p>"
    bullet = lambda text, level=0: para(run(text), f'<a:pPr lvl="{level}"><a:buChar char="\u2022"/></a:pPr>')
    number = lambda text: para(run(text), '<a:pPr lvl="0"><a:buAutoNum type="arabicPeriod"/></a:pPr>')

    def shape(ident, placeholder, paragraphs):
        return (
            f'<p:sp><p:nvSpPr><p:cNvPr id="{ident}" name="Shape {ident}"/><p:cNvSpPr/>'
            f"<p:nvPr><p:ph {placeholder}/></p:nvPr></p:nvSpPr><p:spPr/>"
            f"<p:txBody><a:bodyPr/><a:lstStyle/>{''.join(paragraphs)}</p:txBody></p:sp>"
        )

    def sheet(tag, shapes):
        return (
            f"{XML}<p:{tag} {namespaces}><p:cSld><p:spTree>"
            '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
            f"{''.join(shapes)}</p:spTree></p:cSld></p:{tag}>"
        )

    cell = lambda text: f"<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>{para(run(text))}</a:txBody><a:tcPr/></a:tc>"
    row = lambda *cells: f'<a:tr h="370000">{"".join(map(cell, cells))}</a:tr>'
    table = (
        '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="3" name="May"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
        '<p:xfrm><a:off x="0" y="0"/><a:ext cx="4000000" cy="1110000"/></p:xfrm>'
        '<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table">'
        '<a:tbl><a:tblPr firstRow="1"/><a:tblGrid><a:gridCol w="2000000"/><a:gridCol w="2000000"/></a:tblGrid>'
        f"{row('Pool', 'Limpets')}{row('North', '14')}{row('South', '9')}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"
    )
    picture = (
        '<p:pic><p:nvPicPr><p:cNvPr id="4" name="Limpet" descr="A limpet on wet rock"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>'
        '<p:blipFill><a:blip r:embed="rId2"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>'
        '<p:spPr><a:xfrm><a:off x="0" y="2000000"/><a:ext cx="1143000" cy="762000"/></a:xfrm></p:spPr></p:pic>'
    )
    title = lambda text: shape(2, 'type="title"', [para(run(text))])
    first = sheet(
        "sld",
        [
            title("Survey day"),
            shape(
                3,
                'idx="1"',
                [
                    para(
                        run("Low water exposes ")
                        + run("three", 'i="1"')
                        + run(" pools and ")
                        + run("two", 'b="1"')
                        + run(" ledges; see ")
                        + run("the club site", "", '<a:hlinkClick r:id="rId2"/>')
                        + run("."),
                        "<a:pPr><a:buNone/></a:pPr>",
                    ),
                    bullet("Check the tide table"),
                    bullet("low water at 06:40", 1),
                    bullet("Pack the quadrat"),
                    number("Walk to the marker post"),
                    number("Lay the quadrat"),
                ],
            ),
        ],
    )
    second = sheet("sld", [title("Results"), table, picture])
    notes = sheet("notes", [shape(2, 'type="body" idx="1"', [para(run("The kit lives in the blue shed."))])])
    empty = lambda tag, extra="": sheet(tag, []).replace(f"</p:{tag}>", f"{extra}</p:{tag}>")
    presentation = (
        f'{XML}<p:presentation {namespaces}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId3"/></p:sldMasterIdLst>'
        '<p:sldIdLst><p:sldId id="256" r:id="rId1"/><p:sldId id="257" r:id="rId2"/></p:sldIdLst>'
        '<p:sldSz cx="9144000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>'
    )
    layout = ("rId1", f"{OFFICE}/slideLayout", "../slideLayouts/slideLayout1.xml")
    return package(
        [
            (
                "[Content_Types].xml",
                content_types(
                    [
                        ("/ppt/presentation.xml", f"{slides}.presentation.main"),
                        ("/ppt/slides/slide1.xml", f"{slides}.slide"),
                        ("/ppt/slides/slide2.xml", f"{slides}.slide"),
                        ("/ppt/notesSlides/notesSlide1.xml", f"{slides}.notesSlide"),
                        ("/ppt/slideMasters/slideMaster1.xml", f"{slides}.slideMaster"),
                        ("/ppt/slideLayouts/slideLayout1.xml", f"{slides}.slideLayout"),
                        ("/docProps/core.xml", "vnd.openxmlformats-package.core-properties"),
                    ]
                ),
            ),
            ("_rels/.rels", root_relationships("ppt/presentation.xml")),
            ("docProps/core.xml", CORE),
            ("ppt/presentation.xml", presentation),
            (
                "ppt/_rels/presentation.xml.rels",
                relationships(
                    [
                        ("rId1", f"{OFFICE}/slide", "slides/slide1.xml"),
                        ("rId2", f"{OFFICE}/slide", "slides/slide2.xml"),
                        ("rId3", f"{OFFICE}/slideMaster", "slideMasters/slideMaster1.xml"),
                    ]
                ),
            ),
            ("ppt/slides/slide1.xml", first),
            (
                "ppt/slides/_rels/slide1.xml.rels",
                relationships(
                    [
                        layout,
                        ("rId2", f"{OFFICE}/hyperlink", "https://example.org/tides"),
                        ("rId3", f"{OFFICE}/notesSlide", "../notesSlides/notesSlide1.xml"),
                    ]
                ),
            ),
            ("ppt/slides/slide2.xml", second),
            (
                "ppt/slides/_rels/slide2.xml.rels",
                relationships([layout, ("rId2", f"{OFFICE}/image", "../media/limpet.png")]),
            ),
            ("ppt/notesSlides/notesSlide1.xml", notes),
            (
                "ppt/notesSlides/_rels/notesSlide1.xml.rels",
                relationships([("rId1", f"{OFFICE}/slide", "../slides/slide1.xml")]),
            ),
            ("ppt/slideMasters/slideMaster1.xml", empty("sldMaster")),
            (
                "ppt/slideMasters/_rels/slideMaster1.xml.rels",
                relationships([layout]),
            ),
            ("ppt/slideLayouts/slideLayout1.xml", empty("sldLayout")),
            (
                "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
                relationships([("rId1", f"{OFFICE}/slideMaster", "../slideMasters/slideMaster1.xml")]),
            ),
            ("ppt/media/limpet.png", PNG),
        ]
    )


# --- xlsx ---------------------------------------------------------------


def xlsx():
    sheets = "vnd.openxmlformats-officedocument.spreadsheetml"
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    strings = [
        "<t>Pool</t>",
        "<t>Limpets</t>",
        "<t>Visited</t>",
        "<t>Notes</t>",
        "<t>North</t>",
        "<t>South</t>",
        "<t>shaded</t>",
        '<r><t xml:space="preserve">very </t></r><r><rPr><b/></rPr><t>exposed</t></r>',
    ]
    shared = f'{XML}<sst xmlns="{main}" count="8" uniqueCount="8">' + "".join(f"<si>{s}</si>" for s in strings) + "</sst>"
    text = lambda ref, index: f'<c r="{ref}" t="s"><v>{index}</v></c>'
    number = lambda ref, value, style=0: f'<c r="{ref}" s="{style}"><v>{value}</v></c>'
    # 45423 is 2024-05-11 in the 1900 date system.
    counts = (
        f'<row r="1">{"".join(text(f"{column}1", index) for index, column in enumerate("ABCD"))}</row>'
        f'<row r="2">{text("A2", 4)}{number("B2", 14)}{number("C2", 45423, 1)}{text("D2", 6)}</row>'
        f'<row r="3">{text("A3", 5)}{number("B3", 9)}{number("C3", 45424, 1)}{text("D3", 7)}</row>'
        '<row r="4"><c r="A4" t="inlineStr"><is><t>Total</t></is></c><c r="B4"><f>SUM(B2:B3)</f><v>23</v></c>'
        '<c r="C4" t="b"><v>1</v></c></row>'
    )
    areas = (
        '<row r="1"><c r="A1" t="inlineStr"><is><t>Pool</t></is></c><c r="B1" t="inlineStr"><is><t>Area (m\u00b2)</t></is></c></row>'
        f'<row r="2"><c r="A2" t="inlineStr"><is><t>North &amp; South</t></is></c>{number("B2", 0.25)}</row>'
    )
    sheet = lambda rows: f'{XML}<worksheet xmlns="{main}"><sheetData>{rows}</sheetData></worksheet>'
    styles = (
        f'{XML}<styleSheet xmlns="{main}"><fonts count="1"><font/></fonts><fills count="1"><fill/></fills>'
        '<borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs>'
        '<cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/></cellXfs></styleSheet>'
    )
    workbook = (
        f'{XML}<workbook xmlns="{main}" xmlns:r="{OFFICE}"><sheets><sheet name="Counts" sheetId="1" r:id="rId1"/>'
        '<sheet name="Areas" sheetId="2" r:id="rId2"/></sheets></workbook>'
    )
    return package(
        [
            (
                "[Content_Types].xml",
                content_types(
                    [
                        ("/xl/workbook.xml", f"{sheets}.sheet.main"),
                        ("/xl/worksheets/sheet1.xml", f"{sheets}.worksheet"),
                        ("/xl/worksheets/sheet2.xml", f"{sheets}.worksheet"),
                        ("/xl/styles.xml", f"{sheets}.styles"),
                        ("/xl/sharedStrings.xml", f"{sheets}.sharedStrings"),
                        ("/docProps/core.xml", "vnd.openxmlformats-package.core-properties"),
                    ]
                ),
            ),
            ("_rels/.rels", root_relationships("xl/workbook.xml")),
            ("docProps/core.xml", CORE),
            ("xl/workbook.xml", workbook),
            (
                "xl/_rels/workbook.xml.rels",
                relationships(
                    [
                        ("rId1", f"{OFFICE}/worksheet", "worksheets/sheet1.xml"),
                        ("rId2", f"{OFFICE}/worksheet", "worksheets/sheet2.xml"),
                        ("rId3", f"{OFFICE}/styles", "styles.xml"),
                        ("rId4", f"{OFFICE}/sharedStrings", "sharedStrings.xml"),
                    ]
                ),
            ),
            ("xl/worksheets/sheet1.xml", sheet(counts)),
            ("xl/worksheets/sheet2.xml", sheet(areas)),
            ("xl/styles.xml", styles),
            ("xl/sharedStrings.xml", shared),
        ]
    )


def main():
    check = sys.argv[1:] == ["--check"]
    if sys.argv[1:] and not check:
        sys.exit(__doc__)
    stale = []
    for build in (docx, odt, fodt, epub, pptx, xlsx):
        path = HERE / f"{build.__name__}.{build.__name__}"
        content = build()
        if not check:
            path.write_bytes(content)
        elif not path.is_file() or path.read_bytes() != content:
            stale.append(path.name)
    if stale:
        sys.exit("out of date: " + ", ".join(stale))


if __name__ == "__main__":
    main()
