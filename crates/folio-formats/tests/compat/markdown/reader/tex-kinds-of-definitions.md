\let\a=\b
\let\c tide

$\a$ $\c$ *\let\a=z* $\a$

\DeclareMathOperator*{\op}{arg max}
\gdef\g{x}\edef\e{\g y}\renewcommand{\g}{z}\long\global\def\l#1{l#1}

$\op \g \e \l{q}$

\def\pair(#1,#2);{<#1|#2>}\def\sep#1.{[#1]}

$\pair(a,{b,);});c$ $\pair(a)$ $\sep{a.}b.$

\newcommand{\two}[2][d]
  {#1-#2}

$\two{x}$ $\two[y] x$ $\two[y]$ \two[y]{x} \two{x} y

\NewDocumentCommand{\x}{s o O{d} m t+ v}{#1#2#3#4#5#6}

$\x{a}|b|$ $\x*[p][q]{a}+{b}$

x \DeclareRobustCommand\r[1]{r#1} y \r{s}
