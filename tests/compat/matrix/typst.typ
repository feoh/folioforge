#set document(title: "Tidepool survey handbook", author: "Mara Quill")

= Survey day <survey-day>

Low water exposes _three_ pools, *two* ledges and one #strike[sandbar] gully --- see
#link("https://example.org/tides")[the club site] or @results.
Write H#sub[2]O and m#super[2] by hand; type `count --all` at the desk.#footnote[The kit lives in the _blue_ shed.]

== Before you leave

- Check the tide table
  - low water at 06:40
    - carry a lamp
- Pack the quadrat

+ Walk to the marker post
+ Lay the quadrat
  + Photograph it
  + Count the limpets

/ Quadrat: A square frame, 0.5 m a side.
/ Splash zone: Rock wetted by spray only.

== Results <results>

#figure(
  table(
    columns: 3,
    align: (left, right, center),
    table.header[Pool][Limpets][Notes],
    [North], [14], [shaded],
    [South], [9], [_exposed_],
  ),
  caption: [Counts for May],
)

#figure(
  image("limpet.png", width: 40%, alt: "A limpet"),
  caption: [A limpet on wet rock],
) <fig-limpet>

#quote(block: true)[Leave every stone as you found it.]

```python
def density(count, area):
    return count / area
```

The density is $d = n / a$, so

$ d = 14 / 0.25 $

#let place = [Gannet Cove]
"Fish & chips" at #place afterwards.
