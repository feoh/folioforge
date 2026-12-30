#!/usr/bin/env python3
"""Derive further reference documents from the parts that Folioforge ships.

Run with --check to compare the checked-in files with what this script makes.
"""

import io
import re
import sys
import zipfile

from build_reference import HERE, build

OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
WORD = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
NAMESPACES = f'xmlns:w="{WORD}" xmlns:r="{OFFICE}"'
RELATIONSHIPS = "word/_rels/document.xml.rels"
TRANSLATED = {
    "Heading1": "berschrift1",
    "Heading2": "berschrift2",
    "BodyText": "Textkrper",
    "FirstParagraph": "ErsterAbsatz",
    "Compact": "Kompakt",
    "Title": "Titel",
    "BlockText": "Blocktext",
    "FootnoteText": "Funotentext",
    "FootnoteReference": "Funotenzeichen",
    "VerbatimChar": "Quelltext",
    "Hyperlink": "Verweis",
    "TableCaption": "Tabellentitel",
    "Table": "Tabelle",
}
LOST = ["Definition", "DefinitionTerm", "ImageCaption", "SectionNumber"]


def parts():
    with zipfile.ZipFile(io.BytesIO(build())) as package:
        return {name: package.read(name).decode() for name in package.namelist()}


def insert(members, name, before, addition):
    head, found, tail = members[name].rpartition(before)
    assert found, (name, before)
    members[name] = head + addition + found + tail


def localized_styles():
    """Identifiers as Word derives them from German names, and missing styles."""
    members = parts()
    styles = members["word/styles.xml"]
    for old, new in TRANSLATED.items():
        styles = styles.replace(f'"{old}"', f'"{new}"')
    for name in LOST:
        styles = re.sub(
            rf'<w:style [^>]*w:styleId="{name}">.*?</w:style>\s*', "", styles, flags=re.S
        )
    members["word/styles.xml"] = styles
    insert(
        members,
        "word/styles.xml",
        "</w:styles>",
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Code"><w:name w:val="source code"/></w:style>'
        '<w:style w:type="character" w:customStyle="1" w:styleId="KW"><w:name w:val="KeywordTok"/></w:style>'
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Mine"><w:name w:val="my style"/></w:style>',
    )
    return members


def page_setup():
    """Landscape sections, headers and footers, media, lists and settings."""
    members = parts()
    text = f"<w:%s {NAMESPACES}><w:p><w:r><w:t>%s</w:t></w:r></w:p></w:%s>"
    kinds = {"header1": "hdr", "header2": "hdr", "footer1": "ftr"}
    for number, (name, tag) in enumerate(kinds.items(), 20):
        members[f"word/{name}.xml"] = text % (tag, name, tag)
        insert(
            members,
            RELATIONSHIPS,
            "</Relationships>",
            f'<Relationship Id="rId{number}" Type="{OFFICE}/{name[:-1]}" Target="{name}.xml"/>',
        )
        insert(
            members,
            "[Content_Types].xml",
            "</Types>",
            f'<Override PartName="/word/{name}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{name[:-1]}+xml"/>',
        )
    members["word/_rels/header1.xml.rels"] = (
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        f'<Relationship Id="rId1" Type="{OFFICE}/image" Target="media/shell.png"/></Relationships>'
    )
    members["word/media/shell.png"] = (HERE / "limpet.png").read_bytes()
    members["word/media/drawing.EMF"] = "not a drawing"
    insert(
        members,
        "[Content_Types].xml",
        "</Types>",
        '<Default Extension="png" ContentType="image/png"/><Default Extension="EMF" ContentType="image/x-emf"/>',
    )
    section = (
        '<w:sectPr><w:headerReference w:type="default" r:id="rId20"/><w:headerReference w:type="first" r:id="rId21"/>'
        '<w:footerReference w:type="default" r:id="rId22"/><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>'
        '<w:pgMar w:top="567" w:right="850" w:bottom="567" w:left="1701" w:header="400" w:footer="400" w:gutter="284"/>'
        '<w:cols w:num="2" w:space="425"/><w:titlePg/></w:sectPr>'
    )
    document = members["word/document.xml"]
    document = document.replace("<w:document ", f'<w:document xmlns:r="{OFFICE}" ', 1) if "xmlns:r=" not in document else document
    members["word/document.xml"] = document
    insert(members, "word/document.xml", "<w:sectPr>", f"<w:p><w:pPr>{section}</w:pPr></w:p>")
    members["word/numbering.xml"] = (
        f'<w:numbering {NAMESPACES}><w:abstractNum w:abstractNumId="3"><w:lvl w:ilvl="0"><w:start w:val="1"/>'
        '<w:numFmt w:val="upperRoman"/></w:lvl></w:abstractNum><w:abstractNum w:abstractNumId="1500"/>'
        '<w:num w:numId="2"><w:abstractNumId w:val="3"/></w:num><w:num w:numId="1700"><w:abstractNumId w:val="1500"/></w:num></w:numbering>'
    )
    members["word/settings.xml"] = (
        f'<w:settings {NAMESPACES}><w:zoom w:percent="75"/><w:zoom w:percent="50"/><w:mirrorMargins/><w:mailMerge/>'
        '<w:evenAndOddHeaders/><w:footnotePr><w:numFmt w:val="lowerRoman"/></w:footnotePr><w:decimalSymbol w:val=","/></w:settings>'
    )
    return members


def body_pictures():
    """Pictures in the text, among them a linked one, around a header."""
    members = parts()
    members["word/header1.xml"] = f"<w:hdr {NAMESPACES}><w:p><w:r><w:t>Harbour office</w:t></w:r></w:p></w:hdr>"
    members["word/media/quay.png"] = (HERE / "limpet.png").read_bytes()
    members["word/media/buoy.svg"] = (
        '<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><circle r="2"/></svg>'
    )
    for number, kind, target in [
        (21, "image", 'Target="media/quay.png"'),
        (24, "header", 'Target="header1.xml"'),
        (23, "image", 'Target="media/buoy.svg"'),
        (30, "image", 'Target="https://example.org/pier.png" TargetMode="External"'),
    ]:
        insert(
            members,
            RELATIONSHIPS,
            "</Relationships>",
            f'<Relationship Id="rId{number}" Type="{OFFICE}/{kind}" {target}/>',
        )
    return members


def lost_picture():
    """A relationship to a picture that is not in the package."""
    members = parts()
    insert(
        members,
        RELATIONSHIPS,
        "</Relationships>",
        f'<Relationship Id="rId21" Type="{OFFICE}/image" Target="media/quay.png"/>',
    )
    return members


VARIANTS = {
    "localized-styles.docx": localized_styles,
    "page-setup.docx": page_setup,
    "body-pictures.docx": body_pictures,
    "lost-picture.docx": lost_picture,
}


def pack(members):
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w", zipfile.ZIP_STORED) as package:
        for name, content in members.items():
            package.writestr(zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0)), content)
    return output.getvalue()


if __name__ == "__main__":
    for name, variant in VARIANTS.items():
        target = HERE / name
        if "--check" in sys.argv[1:]:
            if target.read_bytes() != pack(variant()):
                sys.exit(f"{name} differs from what this script makes")
        else:
            target.write_bytes(pack(variant()))
