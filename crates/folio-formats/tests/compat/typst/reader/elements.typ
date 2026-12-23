= Head <h>
text

*b* <x> foo

#[a] <x>

#box[a *b*] c

#box[a

b]

#block[a]<z>

#block[a

b] tail

#block(width: 3cm)

a #block[b] c

#align(center)[hi]

#align(center + horizon, [hi])

a #align(center)[hi] b

#rect[a]

#rect(width: 2cm)

a #rect[b] c

#circle[a] #square[b] #ellipse[c] #polygon((0pt,0pt)) #line()

#line(length: 100%)

#line(start: (0pt,0pt), end: (1pt,1pt))

#pad(x: 1em)[a]

#place(top)[a]

#columns(2)[a]

#stack(dir: ltr, [a], [b])

#stack([a], 1cm, [b])

#move(dx: 1pt)[a] #scale(50%)[b] #rotate(10deg)[c] #hide[d]

#h(1cm)a#v(1cm)b

a#h(1cm)b

#pagebreak()

#colbreak()

a#parbreak()b

a#linebreak()b

a \
b

#text(fill: red)[a b]

#text(size: 12pt, "a")

#text(weight: "bold")[a]

#text(style: "italic")[a]

#smallcaps[a] #underline[b] #overline[c] #strike[d] #highlight[e] #sub[f] #super[g] #upper[h] #lower("I") #emph[j] #strong[k]

#quote[a b]

#quote(block: true, attribution: [me])[a b]

#quote(attribution: [me])[a b]

#quote(block: true)[a

b]

#par[a]

#lorem(5)

#outline()

#numbering("1.a", 1, 2)

#repeat[.]

#document[a]

#page[a]

#layout(size => [a])

#place[x]

#pagebreak(weak: true)
a

#heading[a]

#heading(level: 3)[a]

#heading(depth: 2, offset: 1)[a]

#footnote[a

b] x

#emph[a

b]

#link("http://x.y")

#link("mailto:a@b.c")

http://example.org/a_b.

#link(<foo>)[bar]

#link((page: 1, x: 0pt, y: 0pt))[bar]

#link("tel:123")

#block[a] <z>

#block[a]
<z>

#figure([x], caption: [c])<f>

#table(columns: 1, [a])<t>

#raw("a", block: true)<r> b

`a`<r> b

```x
a
```<r>

#heading[a]<h>

= a<h>

$x$<e>

$ x $ <e>

$ x $<e>

a<x>b

a <x>

b

#image("a.png")<i>

#box[a]<b>

#link("u")[a]<l>

#emph[- a]

#strong[a

b]

#underline[a

b]

#text(red)[a

b]

#text(weight: "bold")[a

b]

#smallcaps[a

b]

#strike[a

b]

#highlight[a

b]

#link("u")[a

b]

#super[a

b]

#align(center)[a

b]

#align(center, table(columns: 1, [a]))

#box(table(columns: 1, [a]))

#box[- a]

#rotate(10deg)[a

b]

#move[a

b]

#hide[a

b]

x #smallcaps[- a] y

x #text(red)[- a] y

x #text(red)[= h] y

x #align(right)[= h] y

x #box[= h] y

x #strong[#table[a]] y

x $ y $ z

x #image("a.png") z

#image("a.png", alt: "alt b", width: 3cm, height: 50%)

#image("a.png", width: 50% + 1cm, height: 2em)

#image("a.png", width: auto)

#figure(image("a.png"), caption: "c d", kind: "x", supplement: [S])

#figure(image("a.png"))

#figure(```py
x
```, caption: [a

b])

#figure([a

b])

#figure(caption: [c])[= h
x]

#figure(caption: [c], table(columns: 2, [a], table(columns:1,[b])))

#figure(caption: figure.caption(position: top)[c])[x]

#place(top)[a

b]

#v(1em)

a #v(1em) b

a #h(1fr) b #h(1em) c

#skew(ax: 10deg)[a]

#rect(rect[a])

#outline(title: "x")
a

#smartquote() a #smartquote()

#metadata("a")

#html.elem("div", attrs: (id: "a", class: "b c", k: "v"))[a]

#html.div(class: "x")[a] #html.span[b] #html.p[c] #html.em[x]

#html.elem("section")[a]

#html.frame[a]

#divider()

#overline[a]

#pad(1em)[a

b]

#grid(columns: 2, [a],[b],[c])

#par[a] b

a #par[b] c

#figure(quote(block: true)[a], caption: [b])

#footnote[- a
- b]

#footnote(<x>)

#footnote.entry[a]

#counter("a").display()

#counter(heading).display("1.")

#state("a", 5)

#locate(loc => [a])

#style(s => [a])

#query(heading)

#measure([a])

#context [a]

#context { let x = 1; x }
