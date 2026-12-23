| Left | Center | Right | Default |
|:-----|:------:|------:|---------|
| 1 | *a* `|` | \| | [x](y) |
| a very long cell with many words in it to exceed the width of the line | b | c | d |
| x | y |
| x | y | z | w | extra |

a|b
-|-
c|d
e

|a|b|
|:-:|:-|

| a | b |
|---+---|
| c | d |

|  a  |
|-----|
|  c  |

a
-
b

| a | b
|---|---
| c | $x|y$
| <b a="|">d</b> | e

  : caption *here* {.striped tbl-colwidths="[1,2]"}

text

Table: before

| a | b |
|---|---|
| c | d |

+-------------------+------+
| Right             | Left |
+==================:+:=====+
| - a               | > q  |
| - b               |      |
|                   | p    |
| ``` {.py}         |      |
| code              |      |
| ```               |      |
+-------------------+------+
| 日本語            | x    |
+-------------------+------+

+---+---+
| a | b |
+---+---+
| c     |
+---+---+

+---+---+
| a | b |
+   +---+
| c | d |
+---+---+

+:--+--:+
| a | b |
+===+===+
|   | y |
+---+---+

+---+
| a

+---+---+
| a | b |
+===+===+
| c | d |
+===+===+

+---+---+
| a | b |
+---+---+
| c | d |
+===+===+
| e | f |
+===+===+

 A   B
--- ---
 1   2
 3   4

Text after.

 A    B
---- ----
long cell x
 1    2
---- ----

 A   B
--- ---

----- -----
 a     b

 c     d
----- -----

: headless

-------------------
 A         B
--------- ---------
 a         b
           c

 d         e
-------------------

: cap *x* {#t .c}

| a | b |
|:-:|--|
| c \\| d | `|` |
| x

 a | b
---|--:
1 | 2 | 3

: after

|a|
|-|
|b|

|a|b|
|-|-|

| | |
|-|-|
|a|b|
Table: tc

  Right     Left     Center     Default
-------     ------ ----------   -------
     12     12        12            12
    123     123       123          123

Table:  simple.

-------     ------ ----------   -------
     12     12        12             12
    123     123       123           123
-------     ------ ----------   -------

---- ----
a    b
---- ----

-------------------------------------------------------------
 Centered   Default           Right Left
  Header    Aligned         Aligned Aligned
----------- ------- --------------- -------------------------
   First    row                12.0 Example of a row that
                                    spans multiple lines.

  Second    row                 5.0 Here's another one. Note
                                    the blank line between
                                    rows.
-------------------------------------------------------------

Table: cap
 more

----------- -------
   First    row *x*
            b

  Second    - row
----------- -------
