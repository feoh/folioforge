# FB2 writer fixture provenance

`minimal.json` is a hand-authored Pandoc JSON document (not produced by the FB2 reader) containing one ordinary paragraph. It is the independent baseline smoke case for the FB2 output route. Its expected behavior was probed with pinned Pandoc 3.14 using `--from=json --to=fb2`; the compatibility runner compares XML structure rather than checking a reader→writer round trip.

`ordinary-field-journal.json` is a hand-authored ordinary field-survey scenario, independent of the FB2 reader. It captures ordered authors, book title/date, two main-body sections, a cross-reference, and a note body in the notes body. Pandoc 3.14's structural XML output is the pinned outcome; the candidate matches it in `xtask compat writer fb2`.

`raw-block.json` records a deliberately lossy unsupported-construct case: Pandoc 3.14 omits raw HTML blocks and leaves an empty FB2 section. The writer matches that omission. A separate unit assertion covers the requested FB2 epigraph and annotation projection.

`cover-body-image.json` is independently authored Pandoc JSON, with both a `cover-image` metadata string and a body `Image` target naming the adjacent local `cover-body.svg` file. The target is a local path, not a data URI. Its source is the exact SVG file in this directory; SHA-256: `81e46ffbe7dd16602ab632572c1fad1c43c7909d61eb4970c8a13507ad8cd1bd`. The JSON fixture SHA-256 is `a60ba378b49a6c0910af8a103c629d2014d4147f00f4042632130f233ab834a6`.

Pinned oracle used: Pandoc 3.14 Linux amd64 archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`; executable `/tmp/pandoc-3.14/bin/pandoc` SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`. From this fixture directory, the explicit local-resource probe was:

```sh
/tmp/pandoc-3.14/bin/pandoc --from=json --to=fb2 --resource-path=. cover-body-image.json -o /tmp/fb2-pandoc-cover-body.xml
```

Pandoc 3.14 does **not** preserve one shared identity for this shape. Exact observed result: the cover references `#image1` with `l:type="inlineImageType" alt=""`; the body references `#image2` with `l:type="imageType" alt="Shared cover and body image"`; it emits two `image/svg+xml` binary elements, IDs `image2` and `image1`, each with the same base64 content `PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxIiBoZWlnaHQ9IjEiPjxyZWN0IHdpZHRoPSIxIiBoZWlnaHQ9IjEiIGZpbGw9IiMxMjM0NTYiLz48L3N2Zz4K`. Decoding either attachment gives the asset above and the same SHA-256. The observed full oracle document is:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0" xmlns:l="http://www.w3.org/1999/xlink"><description><title-info><genre>unrecognised</genre><book-title>Shared media identity</book-title><coverpage><image l:href="#image1" l:type="inlineImageType" alt="" /></coverpage></title-info><document-info><program-used>pandoc</program-used></document-info></description><body><title><p>Shared media identity</p></title><section><image l:href="#image2" l:type="imageType" alt="Shared cover and body image" /></section></body><binary id="image2" content-type="image/svg+xml">PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxIiBoZWlnaHQ9IjEiPjxyZWN0IHdpZHRoPSIxIiBoZWlnaHQ9IjEiIGZpbGw9IiMxMjM0NTYiLz48L3N2Zz4K</binary><binary id="image1" content-type="image/svg+xml">PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxIiBoZWlnaHQ9IjEiPjxyZWN0IHdpZHRoPSIxIiBoZWlnaHQ9IjEiIGZpbGw9IiMxMjM0NTYiLz48L3N2Zz4K</binary></FictionBook>
```

The raw Pandoc output SHA-256 was `aa54207ae7ed73dab4914d0e8551ad07b1188da7569679d8821cd6c79ddaa649`. The writer's fixture output instead intentionally uses one stable ID, `cover-body.svg`, for both references and one `image/svg+xml` attachment with those exact bytes; raw candidate output SHA-256 from `folioforge --from json --to fb2 cover-body-image.json -o /tmp/fb2-folioforge-cover-body.xml` was `942c248267b736d1b23b764cad8dfb2fc1500df0f566024ef4ef7bddf686d7d1`.

The case is registered as `fb2-writer-cover-body-local-image` in `compat/3.14/conformance-cases.json`. It is an intentionally visible oracle discrepancy rather than an assertion that Pandoc deduplicates resources: Pandoc uses separate generated IDs and additionally emits FB2 `l:type` and `alt` attributes that this writer does not currently produce. The compatibility check therefore reports a structural mismatch at the image attributes. The focused writer regression `local_cover_and_body_image_share_a_binary_with_decoded_source_bytes` verifies the writer's stable shared reference, MIME type, decoded source bytes, and source SHA-256 independently of that Pandoc divergence.
