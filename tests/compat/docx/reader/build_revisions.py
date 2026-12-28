#!/usr/bin/env python3
"""Write the fixtures for tracked changes and comments.

Run with --check to compare the checked-in files with what this script makes.
"""

import io
import pathlib
import sys
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
WORD = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
PACKAGE = "http://schemas.openxmlformats.org/package/2006"
TYPE = "application/vnd.openxmlformats-officedocument.wordprocessingml"
WHO = 'w:author="Mira Shore" w:date="2024-05-06T07:08:09Z"'
INSERTED = f'<w:ins w:id="90" {WHO}/>'
DELETED = f'<w:del w:id="91" {WHO}/>'
MOVED_FROM = f'<w:moveFrom w:id="92" {WHO}/>'
MOVED_TO = f'<w:moveTo w:id="93" {WHO}/>'
ITEM = '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>'
STYLES = {
    "Heading1": "heading 1",
    "BlockText": "Block Text",
    "SourceCode": "Source Code",
    "Definition": "Definition",
}
RULE = '<w:r><w:pict><v:rect style="width:0;height:1.5pt"/></w:pict></w:r>'


def run(text, properties="", tag="t"):
    properties = f"<w:rPr>{properties}</w:rPr>" if properties else ""
    return f'<w:r>{properties}<w:{tag} xml:space="preserve">{text}</w:{tag}></w:r>'


def revision(kind, content, number=1):
    return f'<w:{kind} w:id="{number}" {WHO}>{content}</w:{kind}>'


def paragraph(content="", properties="", mark=""):
    mark = f"<w:rPr>{mark}</w:rPr>" if mark else ""
    return f"<w:p><w:pPr>{properties}{mark}</w:pPr>{content}</w:p>"


def style(name):
    return f'<w:pStyle w:val="{name}"/>'


def table(*cells):
    grid = '<w:gridCol w:w="100"/>' * len(cells)
    cells = "".join(f"<w:tc>{cell}</w:tc>" for cell in cells)
    return f"<w:tbl><w:tblPr/><w:tblGrid>{grid}</w:tblGrid><w:tr>{cells}</w:tr></w:tbl>"


def start(number):
    return f'<w:commentRangeStart w:id="{number}"/>'


def end(number):
    return (
        f'<w:commentRangeEnd w:id="{number}"/><w:r><w:commentReference w:id="{number}"/></w:r>'
    )


def comment(number, content, who=WHO):
    return f'<w:comment w:id="{number}" {who}>{content}</w:comment>'


def field(kind):
    return f'<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>'


def instruction(text='HYPERLINK "https://example.org/"'):
    return f"<w:r><w:instrText>{text}</w:instrText></w:r>"


def package(body, comments="", notes="", styles=STYLES, namespaces=""):
    root = f'xmlns:w="{WORD}" xmlns:r="{OFFICE}"{namespaces}'
    styles = "".join(
        f'<w:style w:type="paragraph" w:styleId="{key}"><w:name w:val="{name}"/></w:style>'
        for key, name in styles.items()
    )
    parts = {
        "styles": f"<w:styles {root}>{styles}</w:styles>",
        "numbering": f'<w:numbering {root}><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num></w:numbering>',
        "comments": f"<w:comments {root}>{comments}</w:comments>",
        "footnotes": f"<w:footnotes {root}>{notes}</w:footnotes>",
    }
    overrides = "".join(
        f'<Override PartName="/word/{name}.xml" ContentType="{TYPE}.{name}+xml"/>' for name in parts
    )
    links = "".join(
        f'<Relationship Id="rId{number}" Type="{OFFICE}/{name}" Target="{name}.xml"/>'
        for number, name in enumerate(parts, 1)
    )
    members = {
        "[Content_Types].xml": f'<Types xmlns="{PACKAGE}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="{TYPE}.document.main+xml"/>{overrides}</Types>',
        "_rels/.rels": f'<Relationships xmlns="{PACKAGE}/relationships"><Relationship Id="rId1" Type="{OFFICE}/officeDocument" Target="word/document.xml"/></Relationships>',
        "word/_rels/document.xml.rels": f'<Relationships xmlns="{PACKAGE}/relationships">{links}</Relationships>',
        "word/document.xml": f"<w:document {root}><w:body>{body}<w:sectPr/></w:body></w:document>",
        **{f"word/{name}.xml": content for name, content in parts.items()},
    }
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w", zipfile.ZIP_STORED) as archive:
        for name, content in members.items():
            archive.writestr(zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0)), content)
    return output.getvalue()


def paragraph_marks():
    return package(
        paragraph(run("kelp"), mark=DELETED)
        + paragraph(run("wrack"), mark=INSERTED)
        + paragraph(run("laver"))
        + paragraph(revision("moveFrom", run("dune")), mark=MOVED_FROM)
        + paragraph(run("shingle"))
        + paragraph(revision("moveTo", run("dune")), mark=MOVED_TO)
        + paragraph(run("spit"))
        + paragraph(run("first"), ITEM, DELETED)
        + paragraph(run("second"), ITEM)
        + paragraph("", ITEM, INSERTED)
        + paragraph(run("between"), mark=DELETED)
        + paragraph(run("third"), ITEM)
        + paragraph("", mark=DELETED)
        + paragraph(run("fourth"), ITEM)
        + paragraph(run("head"), style("Heading1"), DELETED)
        + paragraph(revision("ins", run("new ") + revision("del", run("gone", tag="delText"))))
        + paragraph(run("into the table"), mark=DELETED)
        + table(paragraph(run("cell"), mark=INSERTED) + paragraph(run("more")), paragraph())
        + paragraph(run("last"))
    )


def comment_text():
    rich = (
        paragraph(run("Item"), ITEM)
        + paragraph("", ITEM)
        + paragraph(run("Quoted"), style("BlockText"))
        + table(paragraph(run("left")), paragraph(run("right", "<w:b/>")))
        + paragraph(run("let x"), style("SourceCode"))
        + paragraph(run("let y"), style("SourceCode"))
        + paragraph(run("Meaning"), style("Definition"))
        + paragraph(run("Indented"), '<w:ind w:left="1440"/>')
        + paragraph(revision("ins", run("added")), mark=INSERTED)
    )
    note = f'<w:footnote w:id="2">{paragraph(start(4) + run("noted") + end(4))}</w:footnote>'
    return package(
        paragraph(start(1) + run("across"))
        + paragraph(run("two ") + start(2) + run("nested") + end(2))
        + paragraph(run("paragraphs") + end(1))
        + paragraph(start(3) + run("nobody") + end(3))
        + paragraph(revision("ins", start(4) + run("inside") + end(4)))
        + paragraph(run("note") + '<w:r><w:footnoteReference w:id="2"/></w:r>')
        + paragraph(run("item"), ITEM),
        comment(1, rich)
        + comment(2, paragraph(run("Inner")), 'w:author="Otis"')
        + comment(3, paragraph(run("Unsigned")), 'w:date="2024-01-01"')
        + comment(4, paragraph(run("One")) + paragraph() + paragraph(run("Two"))),
        note,
    )


def fields():
    link = field("begin") + instruction() + field("separate")
    simple = '<w:fldSimple w:instr="{}">{}</w:fldSimple>'.format
    return package(
        paragraph(link + run("a ") + revision("ins", run("b ")) + run("c") + field("end"))
        + paragraph(
            "".join(revision("ins", part) for part in (field("begin"), instruction(), field("separate"), run("typed"), field("end")))
            + run(" after")
        )
        + paragraph(field("begin") + run("kept ") + instruction() + run("too ") + field("separate") + run("text") + field("end"))
        + paragraph(link + f'<w:hyperlink w:anchor="here">{run("inner")}</w:hyperlink>' + run(" outer") + field("end"))
        + paragraph(link + run("a ") + link + run("b") + field("end") + run(" c") + field("end"))
        + paragraph(simple("SEQ Table", run("1")) + simple("PAGE", run("2")) + simple("ADDIN X", run("3")) + run(" fields"))
        + paragraph(field("begin") + instruction() + run("never closed"))
    )


def index_entries():
    def entry(text, *result):
        return field("begin") + instruction(text) + "".join(result) + field("end")

    link = field("begin") + instruction() + field("separate")
    simple = '<w:fldSimple w:instr="{}">{}</w:fldSimple>'.format
    return package(
        paragraph(run("bare") + entry(" XE term ") + run(" quoted") + entry(' XE "sea kale:wild" '))
        + paragraph(run("all") + entry(' XE "t" \\i \\b \\y "k" \\t "see other" \\r mark '))
        + paragraph(run("shown") + entry(' XE "t" ', field("separate"), run("result")) + run("after"))
        + paragraph(simple("XE one", run("lost")) + simple(" XE &quot;a \\&quot;b&quot; ", ""))
        + paragraph(entry(' XE "unclosed ') + entry(' XE \\b "late" ') + entry(" XE ") + run("odd"))
        + paragraph(link + run("a") + entry(' XE "in a link" ') + run("b") + field("end"))
        + paragraph(run("Head") + entry(' XE "head" '), style("Heading1"))
        + paragraph(field("begin") + instruction(' HYPERLINK "un') + field("separate") + run("text") + field("end"))
    )


def captions_and_rules():
    caption = style("TableCaption")
    return package(
        paragraph(run("one"), caption, DELETED)
        + table(paragraph(run("A")))
        + paragraph(run("two"), caption)
        + table(paragraph(run("B")))
        + paragraph(run("three"), mark=DELETED)
        + paragraph(run("four"), caption)
        + table(paragraph(run("C")))
        + f"<w:p>{RULE}</w:p>"
        + f"<w:p>{run('before')}{RULE}{run('after')}</w:p>"
        + f"<w:p>{RULE}{RULE}</w:p>"
        + f"<w:p>{start(1)}{run('noted')}{end(1)}</w:p>",
        comment(1, f"<w:p>{run('A')}</w:p><w:p>{RULE}</w:p><w:p>{run('B')}{RULE}</w:p>"),
        styles={**STYLES, "TableCaption": "Table Caption"},
        namespaces=' xmlns:v="urn:schemas-microsoft-com:vml"',
    )


FIXTURES = {
    "revision-paragraph-marks.docx": paragraph_marks,
    "comment-text.docx": comment_text,
    "revision-fields.docx": fields,
    "index-entries.docx": index_entries,
    "captions-and-rules.docx": captions_and_rules,
}

if __name__ == "__main__":
    for name, content in FIXTURES.items():
        if "--check" not in sys.argv[1:]:
            (HERE / name).write_bytes(content())
        elif (HERE / name).read_bytes() != content():
            sys.exit(f"{name} differs from what this script makes")
