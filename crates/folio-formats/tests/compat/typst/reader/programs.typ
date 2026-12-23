#let items = (
  (name: "Lamp", price: 12.5, qty: 2),
  (name: "Rope", price: 8, qty: 3),
)
#let total = items.map(i => i.price * i.qty).sum()

= Invoice

#table(
  columns: (1fr, auto, auto, auto),
  align: (left, right, right, right),
  table.header[*Item*][*Price*][*Qty*][*Sum*],
  ..items.map(i => ([#i.name], [#i.price], [#i.qty], [#(i.price * i.qty)])).flatten(),
  table.footer[Total][][][#total],
)

The total is #total euro, or #calc.round(total * 1.19, digits: 2) with tax.

#let fib(n) = if n < 2 { n } else { fib(n - 1) + fib(n - 2) }
#for i in range(8) [
  + F(#i) = #fib(i)
]

#let entries = ("one", "two", "three")
#entries.enumerate(start: 1).map(((i, e)) => [#i. #e]).join([, ], last: [ and ]).

#list(..entries)
#enum(..entries.map(upper))

#let data = (a: (1, 2), b: (3, 4))
#for (key, values) in data {
  [*#key*: ]
  for v in values [#v; ]
  parbreak()
}

Hello #if true { "world" } else { "nobody" }! #{ let x = 3; [x is #x] }

#{
  let rows = ()
  for i in range(3) { rows.push(([#i], [#(i * i)])) }
  table(columns: 2, ..rows.flatten())
}

#let f(..args) = {
  let named = args.named()
  let pos = args.pos()
  [#pos.len() positional, #named.len() named: #named.keys().join(", ")]
}
#f(1, 2, a: 3, b: 4)

#let s = "The quick brown fox"
#s.split(" ").map(w => w.at(0)).join() #s.replace("quick", "slow") #s.len() #s.contains("fox")
#s.split(" ").rev().join(" ")

#0.05

#12345678.9

#33.5%

#33.33%

#0.5%

#(1cm + 2pt)

#(1cm + 1cm)

#(2 * 1cm)

#(1cm / 2)

#(1cm / 2cm)

#(1cm - 2pt)

#(-1cm)

#(50% * 2)

#(50% * 1cm)

#(1fr + 2fr)

#(10deg * 2)

#(1em + 1cm + 5%)

#(1cm < 2cm)

#(5 == "5")

#(10 * 1.5)

#calc.rem(7, 3)

#calc.quo(7, 2)

#calc.pow(2, 10)

#calc.pow(2.0, 3)

#calc.pow(2, 0.5)

#calc.sqrt(16)

#calc.round(3.14159, digits: 2)

#calc.round(3.7)

#calc.min(3,1,2) #calc.max(1.5,2) #calc.clamp(5,1,3) #calc.even(2) #calc.odd(2) #calc.gcd(12,18) #calc.lcm(4,6) #calc.fact(5) #calc.perm(5,2) #calc.binom(5,2)

#calc.round(2.5) #calc.round(-2.5) #calc.round(1234, digits: -2)

#("a" < "b") #((1,2) == (1,2)) #((a:1) == (a:1)) #([a] == [a])

#(1 + 1.5) #(1 - 0.5) #(2 * 2.0)

#range(5) #range(1,4) #range(0,10,step:3) #range(5,1,step:-1)

#lorem(60)

#upper("aß") #lower([ÀB]) #upper([a *b*])

#numbering("1.", 3) #numbering("1.1", 1, 2) #numbering("a)", 27) #numbering("i", 4) #numbering("I", 9) #numbering("(A)", 3) #numbering("*", 1) #numbering("*", 8) #numbering("1", 1,2,3) #numbering("一", 3)

#numbering("Fig. 1", 3)

#numbering("1.a)", 1, 2, 3)

#numbering((..n) => [x#n.pos().at(0)], 3)

#symbol("a", ("x", "b")) #symbol("a", ("x", "b")).x

#str(123) #str("a") #str([a])

#int("0x1")

#float("1e3")

#label("a b")

#str.from-unicode(97) #str.to-unicode("a")

#"abc".at(5)

#(1,2).at(5)

#(1,2).at(-1) #(1,2).at(5, default: 0) #"abc".at(-1) #"héllo".len() #"héllo".slice(1,3)

#(a: 1).at("b")

#"a-b-c".split("-") #"a b  c".split() #"abc".split("") #"a1b2".split(regex("[0-9]"))

#"aXbX".replace("X", "-", count: 1) #"a12b3".replace(regex("[0-9]+"), m => "<" + m.text + ">") #"ab".replace(regex("(a)(b)"), "$2$1")

#"  a ".trim() #"xxaxx".trim("x") #"xxaxx".trim("x", at: start) #"xxaxx".trim("x", repeat: false) #"12a3".trim(regex("[0-9]"))

#"a12b".match(regex("([0-9])([0-9])")) #"a".match("b")

#"abab".matches("a") #"abab".position("b") #"abab".find(regex("b."))

#(3,1,2).sorted(key: x => -x) #("b","a").sorted() #((1,2),(3,)).flatten() #(1,2,3).join() #("a","b").join(", ", last: " and ") #([a],[b]).join([, ])

#(1,2,3,4).slice(1, count: 2) #(1,2,3).slice(-2) #(1,2).zip((3,4),(5,6)) #(("a",1),).to-dict() #(1,1,2).dedup() #(1,2,3).reduce((a,b)=>a+b) #(1,2,3).windows(2) #(1,2,0,3).split(0)

#(1,2).enumerate(start: 1) #(1,2).sum(default: 0) #().sum(default: 0)

#().join()

#(1,(2,"a"),none)

#("a": 1, b-c: 2)

#(("a"): 1)

#let k = "z"; #((k): 1)

#(..(1,2), 3) #(..(a:1), b: 2)

#(1,).map(x => x + 1).at(0)

#{ let (a, b) = (b: 1, a: 2); a }

#(x => x)(3)

#type(sym.arrow.r)

#{ for i in range(3) { i } }

#{ for i in range(3) { (i,) } }

#{ for i in range(3) { str(i) } }

#{ let a = (); for i in range(3) { a.push(i) }; a }

#while true { break }

#{ if true { 1 } }

#(if false { 1 })

#{ return 5 }

#let x = { 1 } ; #x

#{ false and panic() }

#("a", "b") #(1.0, 2pt)

#("ab" * 0) #((1,2) * 2)

#(2 * "ab")

#(1, 2) + 3

#{ [a]; [b] }#{ none }

#{ "a" + "b"; [c] }

#repr("tab\there\nnl")

#"a\nb" #"a\tb" #"\u{41}"

#"a  b"

#" a "
