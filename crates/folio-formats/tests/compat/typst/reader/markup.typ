a
#let x = 1
b

a

#let x = 1

b

#let x = 1
#let y = 2
a #x#y

a // c
b

a /* c */ b

a   b

a
   b

- a
- b

- c

- a

  b
- c

- a
+ b
/ c: d

3. a
4. b

3. a
7. b

+ a

+ b

#enum(start: 3)[a][b]

#enum(numbering: "a)")[a][b]

#enum(numbering: "(i)", enum.item(5)[a])

#enum(enum.item(5)[a],[b])

#list(list.item[a],[b])

/ a b: c

  d
/ e: f

#terms(terms.item[a][b])

#terms(([a],[b]))

#list(tight: false)[a][b]

-a

a --- b -- c ... d -? e

a~b \u{1F600} \# \\ x\_y

"a 'b' c" it's "x"

```
x
 y
```

`a` `` b `` ```rust fn a``` ``` a ```

#raw("a\nb")

#raw("a", block: true, lang: "py")

a ```py
b
``` c

#raw(lang: "py", "a")

@foo @foo[p. 3] @foo.

#cite(<a>, supplement: [p. 2]) #cite(<a>, form: "prose") #cite(<a>, <b>)

= A <a>
@a #ref(<a>, supplement: [S])

#figure([x], caption: [c]) <f>
see @f

x #move[a

b] y

x #hide[a] y

x #page[a] y

x #outline() y

x #colbreak() y

x #pagebreak() y

x #metadata(1) y

x #html.div[a] y

x #state("a") y

x #line() y

x #v(1em) y

x#v(1em)y

x#h(1pt)y#h(1cm)z#h(2em)w#h(50%)q#h(0.2em)r#h(3fr)s#h(-1em)t

x #counter(page).step() y

x #overline[a

b] y

x #underline[= a] y

#text(weight: 700)[a] #text(weight: 400)[a] #text(weight: "regular")[b] #text(weight: "semibold")[c] #text(weight: "black")[d] #text(style: "oblique")[e] #text(font: "x")[a] #text(baseline: 1em)[f]

x #figure([a]) y

x #par[a] #par[b]

#stack(dir: ttb, spacing: 1em, [a], [- b])

#columns(3, gutter: 1em)[a

b]

#box[a #box[b]]

#box()

#box(width: 1em)[] x

#align([a])

#align(center)[#image("a.png")]

#align(center)[]

#align(center, block[a])

#footnote[]

a #footnote[b] <x> #footnote(<x>)

#link("u", [])

#link("u")[*a* b]

#ref(<a>)

#cite(<a>, form: none) #cite(<b>, form: "year") #cite(<b>, form: "author") #cite(<b>, form: "full")

@a[p] b @c; d

@a, @b

@a-b.c:d_e. x

#cite(<a>, supplement: [p. 3 *x*])

#document(title: "x")[a]

#heading(level: 2, numbering: "1.", outlined: false)[a]<h>

======= deep

=a

= a
b
c

= a \ b

= #image("a.png")

=

#quote(block: true, attribution: <x>)[a]

#quote(block: true, quotes: true)[a]

#quote(attribution: [b], block: true)[- a]

#terms([a: b])

#raw("a\tb", block: true)

#raw("")

#pagebreak(to: "odd")

#rect(fill: red)[a

b]<r>

#place(top + right, dx: 1cm, [x]) y

#pad(left: 1cm, [x]) y

"a" 'b' "c 'd'" 80's rock'n'roll '90s "'x'" ("y") -"z"-

"a
b"

"c

a"b"c 5'6" ''

*"a"* "_b_" _"c"_

#["a] b"

"#emph[a]" "#[a]"

a-b a--b -5 5-3 -- ---x

-?x

https://a.b/c(d)e, http://x.y/z. (http://q.r/s)

a@b.c \@x

\ a

a\
b\ c \

a /* /* n */ */ b

/* c */
a

- a // c
- b

<a>

<a> <b>

漢字。
続く あ
い

#h(1em, weak: true)a

#"a

b"

#"- a"

#rotate(1deg)[a
] b

#place(top)[a
] b

#pad(1em)[a
] b

#highlight[a
] b

#sub[a
] b

#footnote[a
] b

#box[a

] b

#text(red)[a

] b

#[a
] b

#[a

] b

*a
* b

#hide[a
] b

#move[a
] b

#box[#text(red)[a
]] b

#box[#strong[a
]] b

#text(weight: "bold")[a
] b

#text(red)[#strong[a
]] b

#heading[a

]

#quote[a

] b

#terms(([a
],[b
]))

#cite(<a>)[
]b

#figure(caption: [a
])[b
]

#box[
- a
]

#box[
]

#text(red)[
]b

#highlight[
a #text(red)[ x
]
]

#par[a
]
