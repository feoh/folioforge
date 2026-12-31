"""Write Folioforge's own PPTX reference document.

The parts go to crates/folio-formats/src/pptx/reference, where the writer
embeds them, and packed to reference.pptx, which both tools get in matrix
comparisons. Most positions, sizes and shape names are the same as in Pandoc's
reference document: see "Default PowerPoint parts" in LICENSES.md.
"""
import pathlib
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
PARTS = HERE.parents[3] / "crates/folio-formats/src/pptx/reference"
OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
HEAD = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
NAMESPACES = (
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    f'xmlns:r="{OFFICE}" '
    'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"'
)
MAIN = "application/vnd.openxmlformats-officedocument."
PACKAGE_PARTS = {"[Content_Types].xml": "content-types.xml", "_rels/.rels": "package.rels.xml"}
WIDTH, HEIGHT = 9144000, 5143500
MARGIN, BODY_TOP, BODY_HEIGHT = 457200, 1200150, 3394472
FULL = WIDTH - 2 * MARGIN
HALF = (FULL - 152400) // 2


def frame(x, y, width, height):
    return f'<a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{width}" cy="{height}"/></a:xfrm>'


def levels(name, sizes, extra, bullets=False):
    out = []
    for level, size in enumerate(sizes):
        indent = 285750 if bullets else 0
        left = 342900 + 400050 * level if bullets else 342900 * level
        marker = f'<a:buFont typeface="Arial"/><a:buChar char="{"•–"[level % 2]}"/>' if bullets else "<a:buNone/>"
        out.append(
            f'<a:lvl{level + 1}pPr marL="{left}" indent="{-indent}" algn="{name}" defTabSz="457200" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1">'
            f'<a:spcBef><a:spcPct val="20000"/></a:spcBef>{marker}'
            f'<a:defRPr sz="{size}" kern="1200"{extra}><a:solidFill><a:schemeClr val="tx1"/></a:solidFill>'
            '<a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr>'
            f"</a:lvl{level + 1}pPr>"
        )
    return "".join(out)


class Shapes:
    def __init__(self):
        self.items = []

    def add(self, name, placeholder, box=None, text="", style="", body="<a:bodyPr/>"):
        number = len(self.items) + 2
        geometry = f"<p:spPr>{frame(*box)}</p:spPr>" if box else "<p:spPr/>"
        self.items.append(
            f'<p:sp><p:nvSpPr><p:cNvPr id="{number}" name="{name} {number - 1}"/>'
            f'<p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph {placeholder}/></p:nvPr></p:nvSpPr>'
            f"{geometry}<p:txBody>{body}<a:lstStyle>{style}</a:lstStyle>{text}</p:txBody></p:sp>"
        )
        return self

    def footers(self, boxes=False):
        y, height = 4767263, 273844
        place = lambda x, width: (x, y, width, height) if boxes else None
        small = lambda align: (
            f'<a:lvl1pPr algn="{align}"><a:defRPr sz="1200"/></a:lvl1pPr>' if boxes else ""
        )
        self.add("Date Placeholder", 'type="dt" sz="half" idx="10"' if not boxes else 'type="dt" sz="half" idx="2"', place(MARGIN, 2133600), "<a:p><a:endParaRPr lang=\"en-US\"/></a:p>", small("l"))
        self.add("Footer Placeholder", 'type="ftr" sz="quarter" idx="11"' if not boxes else 'type="ftr" sz="quarter" idx="3"', place(3124200, 2895600), "<a:p><a:endParaRPr lang=\"en-US\"/></a:p>", small("ctr"))
        return self.add("Slide Number Placeholder", 'type="sldNum" sz="quarter" idx="12"' if not boxes else 'type="sldNum" sz="quarter" idx="4"', place(6553200, 2133600), NUMBER, small("r"))

    def tree(self, name=None):
        label = f' name="{name}"' if name else ""
        background = "" if name else '<p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg>'
        return (
            f'<p:cSld{label}>{background}<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>'
            '<p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>'
            f'{"".join(self.items)}</p:spTree></p:cSld>'
        )


def text(content):
    return f'<a:p><a:r><a:rPr lang="en-US"/><a:t>{content}</a:t></a:r></a:p>'


NUMBER = '<a:p><a:fld id="{5F0E3C52-8B1B-4C57-9D0B-6A7C6E3F1A01}" type="slidenum"><a:rPr lang="en-US"/><a:t>‹#›</a:t></a:fld><a:endParaRPr lang="en-US"/></a:p>'
TITLE = text("Click to edit the title")
OUTLINE = "".join(
    f'<a:p><a:pPr lvl="{level}"/><a:r><a:rPr lang="en-US"/><a:t>Level {level + 1}</a:t></a:r></a:p>' for level in range(5)
)
PLAIN = lambda size, bold="": f'<a:lvl1pPr marL="0" indent="0"><a:buNone/><a:defRPr sz="{size}"{bold}/></a:lvl1pPr>'


def layouts():
    yield "Title Slide", "title", (
        Shapes()
        .add("Title", 'type="ctrTitle"', (685800, 1597819, 7772400, 1102519), TITLE)
        .add("Subtitle", 'type="subTitle" idx="1"', (1371600, 2914650, 6400800, 1314450), text("Click to edit the subtitle"), '<a:lvl1pPr marL="0" indent="0" algn="ctr"><a:buNone/><a:defRPr/></a:lvl1pPr>')
        .footers()
    )
    yield "Title and Content", "obj", (
        Shapes().add("Title", 'type="title"', None, TITLE).add("Content Placeholder", 'idx="1"', None, OUTLINE).footers()
    )
    yield "Section Header", "secHead", (
        Shapes()
        .add("Title", 'type="title"', (722313, 3305176, 7772400, 1021556), TITLE, '<a:lvl1pPr algn="l"><a:defRPr sz="4000" b="1"/></a:lvl1pPr>', '<a:bodyPr anchor="t"/>')
        .add("Text Placeholder", 'type="body" idx="1"', (722313, 2180035, 7772400, 1125140), text("Click to edit the text"), PLAIN(2000), '<a:bodyPr anchor="b"/>')
        .footers()
    )
    yield "Two Content", "twoObj", (
        Shapes()
        .add("Title", 'type="title"', None, TITLE)
        .add("Content Placeholder", 'sz="half" idx="1"', (MARGIN, BODY_TOP, HALF, BODY_HEIGHT), OUTLINE)
        .add("Content Placeholder", 'sz="half" idx="2"', (WIDTH - MARGIN - HALF, BODY_TOP, HALF, BODY_HEIGHT), OUTLINE)
        .footers()
    )
    column = WIDTH - MARGIN - 4041775
    yield "Comparison", "twoTxTwoObj", (
        Shapes()
        .add("Title", 'type="title"', None, TITLE)
        .add("Text Placeholder", 'type="body" idx="1"', (MARGIN, 1151335, 4040188, 479822), text("Click to edit the text"), PLAIN(2400, ' b="1"'), '<a:bodyPr anchor="b"/>')
        .add("Content Placeholder", 'sz="half" idx="2"', (MARGIN, 1631156, 4040188, 2963466), OUTLINE)
        .add("Text Placeholder", 'type="body" sz="quarter" idx="3"', (column, 1151335, 4041775, 479822), text("Click to edit the text"), PLAIN(2400, ' b="1"'), '<a:bodyPr anchor="b"/>')
        .add("Content Placeholder", 'sz="quarter" idx="4"', (column, 1631156, 4041775, 2963466), OUTLINE)
        .footers()
    )
    yield "Title Only", "titleOnly", Shapes().add("Title", 'type="title"', None, TITLE).footers()
    yield "Blank", "blank", Shapes().footers()
    yield "Content with Caption", "objTx", (
        Shapes()
        .add("Title", 'type="title"', (MARGIN, 204788, 3008313, 871538), TITLE, '<a:lvl1pPr algn="l"><a:defRPr sz="2000" b="1"/></a:lvl1pPr>', '<a:bodyPr anchor="b"/>')
        .add("Content Placeholder", 'idx="1"', (3575050, 204788, 5111750, 4389835), OUTLINE)
        .add("Text Placeholder", 'type="body" sz="half" idx="2"', (MARGIN, 1076326, 3008313, 3518297), text("Click to edit the text"), PLAIN(1400))
        .footers()
    )
    yield "Picture with Caption", "picTx", (
        Shapes()
        .add("Title", 'type="title"', (1792288, 3600450, 5486400, 425054), TITLE, '<a:lvl1pPr algn="l"><a:defRPr sz="2000" b="1"/></a:lvl1pPr>', '<a:bodyPr anchor="b"/>')
        .add("Picture Placeholder", 'type="pic" idx="1"', (1792288, 459581, 5486400, 3086100), "<a:p><a:endParaRPr lang=\"en-US\"/></a:p>", PLAIN(3200))
        .add("Text Placeholder", 'type="body" sz="half" idx="2"', (1792288, 4025503, 5486400, 603647), text("Click to edit the text"), PLAIN(1400))
        .footers()
    )
    yield "Quotation", "tx", (
        Shapes().add("Text Placeholder", 'type="body" idx="1"', (1371600, 1371600, 6400800, 2400300), text("Click to edit the text"), PLAIN(3200, ' i="1"'), '<a:bodyPr anchor="ctr"/>').footers()
    )
    yield "Content Only", "objOnly", Shapes().add("Content Placeholder", 'idx="1"', (MARGIN, 205979, FULL, 4388643), OUTLINE).footers()


def relationships(*entries):
    body = "".join(f'<Relationship Id="rId{i + 1}" Type="{OFFICE}/{kind}" Target="{target}"/>' for i, (kind, target) in enumerate(entries))
    return f'{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{body}</Relationships>'


COLOR_MAP = 'bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"'


def theme(name):
    colors = {
        "dk1": "1B1F24", "lt1": "FFFFFF", "dk2": "24445C", "lt2": "EEF2F4", "accent1": "2F6F9F", "accent2": "B4532A",
        "accent3": "5E8C3A", "accent4": "7A5BA6", "accent5": "2C9C9C", "accent6": "C98A1B", "hlink": "1F5FBF", "folHlink": "6B4FA0",
    }
    scheme = "".join(f'<a:{key}><a:srgbClr val="{value}"/></a:{key}>' for key, value in colors.items())
    font = '<a:latin typeface="{}"/><a:ea typeface=""/><a:cs typeface=""/>'
    fill = '<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>'
    line = lambda width: f'<a:ln w="{width}">{fill}<a:prstDash val="solid"/></a:ln>'
    effect = "<a:effectStyle><a:effectLst/></a:effectStyle>"
    return (
        f'{HEAD}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="{name}"><a:themeElements>'
        f'<a:clrScheme name="{name}">{scheme}</a:clrScheme>'
        f'<a:fontScheme name="{name}"><a:majorFont>{font.format("Calibri")}</a:majorFont><a:minorFont>{font.format("Calibri")}</a:minorFont></a:fontScheme>'
        f'<a:fmtScheme name="{name}"><a:fillStyleLst>{fill * 3}</a:fillStyleLst><a:lnStyleLst>{line(9525)}{line(19050)}{line(28575)}</a:lnStyleLst>'
        f"<a:effectStyleLst>{effect * 3}</a:effectStyleLst><a:bgFillStyleLst>{fill * 3}</a:bgFillStyleLst></a:fmtScheme>"
        "</a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>"
    )


def parts():
    out = {}
    names = list(layouts())
    for index, (name, kind, shapes) in enumerate(names, 1):
        out[f"ppt/slideLayouts/slideLayout{index}.xml"] = (
            f'{HEAD}<p:sldLayout {NAMESPACES} type="{kind}" preserve="1">{shapes.tree(name)}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>'
        )
        out[f"ppt/slideLayouts/_rels/slideLayout{index}.xml.rels"] = relationships(("slideMaster", "../slideMasters/slideMaster1.xml"))
    count = len(names)
    master = (
        Shapes()
        .add("Title Placeholder", 'type="title"', (MARGIN, 205979, FULL, 857250), TITLE, body='<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" anchor="ctr"><a:normAutofit/></a:bodyPr>')
        .add("Text Placeholder", 'type="body" idx="1"', (MARGIN, BODY_TOP, FULL, BODY_HEIGHT), OUTLINE, body='<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720"><a:normAutofit/></a:bodyPr>')
        .footers(boxes=True)
    )
    ids = "".join(f'<p:sldLayoutId id="{2147483649 + i}" r:id="rId{i + 1}"/>' for i in range(count))
    out["ppt/slideMasters/slideMaster1.xml"] = (
        f"{HEAD}<p:sldMaster {NAMESPACES}>{master.tree()}<p:clrMap {COLOR_MAP}/><p:sldLayoutIdLst>{ids}</p:sldLayoutIdLst>"
        f'<p:txStyles><p:titleStyle>{levels("ctr", [4000], "")}</p:titleStyle><p:bodyStyle>{levels("l", [2800, 2400, 2000, 1800, 1800, 1800, 1800, 1800, 1800], "", True)}</p:bodyStyle>'
        f'<p:otherStyle>{levels("l", [1800] * 9, "")}</p:otherStyle></p:txStyles></p:sldMaster>'
    )
    out["ppt/slideMasters/_rels/slideMaster1.xml.rels"] = relationships(
        *[("slideLayout", f"../slideLayouts/slideLayout{i + 1}.xml") for i in range(count)], ("theme", "../theme/theme1.xml")
    )
    notes = (
        Shapes()
        .add("Slide Image Placeholder", 'type="sldImg" idx="2"', (685800, 1143000, 5486400, 3086100))
        .add("Notes Placeholder", 'type="body" sz="quarter" idx="3"', (685800, 4400550, 5486400, 3600450), OUTLINE)
        .add("Slide Number Placeholder", 'type="sldNum" sz="quarter" idx="5"', (3884613, 8685213, 2971800, 458787), NUMBER)
    )
    out["ppt/notesMasters/notesMaster1.xml"] = (
        f'{HEAD}<p:notesMaster {NAMESPACES}>{notes.tree()}<p:clrMap {COLOR_MAP}/><p:notesStyle>{levels("l", [1200] * 9, "")}</p:notesStyle></p:notesMaster>'
    )
    out["ppt/notesMasters/_rels/notesMaster1.xml.rels"] = relationships(("theme", "../theme/theme2.xml"))
    out["ppt/theme/theme1.xml"] = theme("Folioforge")
    out["ppt/theme/theme2.xml"] = theme("Folioforge Notes")
    out["ppt/presentation.xml"] = (
        f'{HEAD}<p:presentation {NAMESPACES} saveSubsetFonts="1" autoCompressPictures="0"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst>'
        '<p:notesMasterIdLst><p:notesMasterId r:id="rId2"/></p:notesMasterIdLst>'
        f'<p:sldSz cx="{WIDTH}" cy="{HEIGHT}" type="screen16x9"/><p:notesSz cx="6858000" cy="9144000"/><p:defaultTextStyle>{levels("l", [1800] * 9, "")}</p:defaultTextStyle></p:presentation>'
    )
    out["ppt/_rels/presentation.xml.rels"] = relationships(
        ("slideMaster", "slideMasters/slideMaster1.xml"), ("notesMaster", "notesMasters/notesMaster1.xml"), ("presProps", "presProps.xml"),
        ("viewProps", "viewProps.xml"), ("theme", "theme/theme1.xml"), ("tableStyles", "tableStyles.xml"),
    )
    out["ppt/presProps.xml"] = f"{HEAD}<p:presentationPr {NAMESPACES}/>"
    out["ppt/viewProps.xml"] = (
        f'{HEAD}<p:viewPr {NAMESPACES}><p:normalViewPr><p:restoredLeft sz="15620"/><p:restoredTop sz="94660"/></p:normalViewPr>'
        '<p:slideViewPr><p:cSldViewPr><p:cViewPr varScale="1"><p:scale><a:sx n="100" d="100"/><a:sy n="100" d="100"/></p:scale><p:origin x="0" y="0"/></p:cViewPr><p:guideLst/></p:cSldViewPr></p:slideViewPr><p:gridSpacing cx="76200" cy="76200"/></p:viewPr>'
    )
    out["ppt/tableStyles.xml"] = (
        f'{HEAD}<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}"/>'
    )
    out["docProps/app.xml"] = (
        f'{HEAD}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Folioforge</Application><Slides>0</Slides></Properties>'
    )
    out["_rels/.rels"] = relationships(("officeDocument", "ppt/presentation.xml"), ("extended-properties", "docProps/app.xml"))
    kinds = {
        "slideLayout": "presentationml.slideLayout+xml", "slideMaster": "presentationml.slideMaster+xml", "notesMaster": "presentationml.notesMaster+xml",
        "theme": "theme+xml", "presentation": "presentationml.presentation.main+xml", "presProps": "presentationml.presProps+xml",
        "viewProps": "presentationml.viewProps+xml", "tableStyles": "presentationml.tableStyles+xml", "app": "extended-properties+xml",
    }
    overrides = "".join(
        f'<Override PartName="/{name}" ContentType="{MAIN}{kinds[pathlib.PurePosixPath(name).stem.rstrip("0123456789")]}"/>'
        for name in sorted(out) if name.endswith(".xml")
    )
    out["[Content_Types].xml"] = (
        f'{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/>'
        f'<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>{overrides}</Types>'
    )
    return out


def main():
    PARTS.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(HERE / "reference.pptx", "w", zipfile.ZIP_DEFLATED) as package:
        for name, content in sorted(parts().items()):
            entry = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            package.writestr(entry, content)
            part = PACKAGE_PARTS.get(name) or name.replace("/", "-").replace("_rels-", "rels-")
            (PARTS / part).write_text(content, encoding="utf-8")


main()
