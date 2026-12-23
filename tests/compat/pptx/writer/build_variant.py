#!/usr/bin/env python3
"""Derive house-style.pptx from reference.pptx.

It has two slide masters, relationships numbered with gaps, media, fonts, a
table style, moved placeholders, footers and a last view of its own. Run with
--check to compare the checked-in file with what this script makes.
"""

import io
import pathlib
import re
import sys
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
MAIN = "application/vnd.openxmlformats-officedocument.presentationml."
PRESENTATION = "ppt/presentation.xml"
RELATIONSHIPS = "ppt/_rels/presentation.xml.rels"
MASTER = "ppt/slideMasters/slideMaster1.xml"
MASTER_RELATIONSHIPS = "ppt/slideMasters/_rels/slideMaster1.xml.rels"
CONTENT = "ppt/slideLayouts/slideLayout2.xml"
COLUMNS = "ppt/slideLayouts/slideLayout4.xml"
NUMBERS = {1: 3, 2: 5, 3: 14, 4: 12, 5: 15, 6: 13}
PICTURE = (
    '<p:pic><p:nvPicPr><p:cNvPr id="77" name="Shell"/><p:cNvPicPr/><p:nvPr userDrawn="1"/></p:nvPicPr>'
    '<p:blipFill><a:blip r:embed="rId60"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="0" y="0"/>'
    '<a:ext cx="100000" cy="100000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>'
)


def build():
    with zipfile.ZipFile(HERE / "reference.pptx") as package:
        names = package.namelist()
        members = {name: package.read(name) for name in names}
    text = {name: content.decode() for name, content in members.items()}

    def insert(name, before, addition):
        head, found, tail = text[name].rpartition(before)
        assert found, (name, before)
        text[name] = head + addition + found + tail

    def renumber(match):
        return f'{match[1]}"rId{NUMBERS[int(match[2])]}"'

    text[RELATIONSHIPS] = re.sub(r'(Id=)"rId(\d)"', renumber, text[RELATIONSHIPS])
    text[PRESENTATION] = re.sub(r'(r:id=)"rId(\d)"', renumber, text[PRESENTATION])
    text["ppt/slideMasters/slideMaster2.xml"] = text[MASTER]
    text["ppt/slideMasters/_rels/slideMaster2.xml.rels"] = text[MASTER_RELATIONSHIPS]
    insert(RELATIONSHIPS, "</Relationships>", f'<Relationship Id="rId8" Type="{OFFICE}/slideMaster" Target="slideMasters/slideMaster2.xml"/>')
    insert(PRESENTATION, "</p:sldMasterIdLst>", '<p:sldMasterId id="2147483690" r:id="rId8"/>')
    insert(MASTER_RELATIONSHIPS, "</Relationships>", f'<Relationship Id="rId60" Type="{OFFICE}/image" Target="../media/image4.png"/>')
    insert(MASTER, "</p:spTree>", PICTURE)
    text[CONTENT] = text[CONTENT].replace('<p:cNvPr id="1" name=""/>', '<p:cNvPr id="91" name="Everything"/>', 1)
    text[COLUMNS] = re.sub(
        r'<a:off x="(\d+)" y="(\d+)"/>',
        lambda match: f'<a:off x="{int(match[1]) + 123456}" y="{int(match[2]) + 65432}"/>',
        text[COLUMNS],
    )
    text["ppt/tableStyles.xml"] = text["ppt/tableStyles.xml"].replace(
        "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}", "{0F6B3C52-1D2E-4A7B-9C11-5E8A7D4C2B10}"
    )
    text["ppt/viewProps.xml"] = text["ppt/viewProps.xml"].replace("<p:viewPr ", '<p:viewPr lastView="sldSorterView" ', 1)
    text[PRESENTATION] = text[PRESENTATION].replace('cy="5143500" type="screen16x9"', 'cy="6858000" type="screen4x3"')
    insert("[Content_Types].xml", "</Types>", (
        '<Default Extension="png" ContentType="image/png"/><Default Extension="fntdata" ContentType="application/x-fontdata"/>'
        f'<Override PartName="/ppt/slideMasters/slideMaster2.xml" ContentType="{MAIN}slideMaster+xml"/>'
    ))
    members = {name: content.encode() for name, content in text.items()}
    members["ppt/media/image4.png"] = (HERE / "limpet.png").read_bytes()
    members["ppt/fonts/font1.fntdata"] = b"not a font"
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w", zipfile.ZIP_STORED) as package:
        for name, content in members.items():
            package.writestr(zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0)), content)
    return output.getvalue()


if __name__ == "__main__":
    target = HERE / "house-style.pptx"
    if "--check" in sys.argv[1:]:
        sys.exit(target.read_bytes() != build())
    target.write_bytes(build())
