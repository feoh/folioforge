#let template(title: [], authors: (), body) = {
  set document(title: title, author: authors)
  show heading: it => block(smallcaps(it.body))
  align(center, text(2em, title))
  grid(columns: authors.len(), ..authors)
  line(length: 100%)
  body
}
#show: template.with(title: [My *paper*], authors: ("A", "B"))

= One
text

== Two
more
