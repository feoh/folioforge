\newcommand{\blockvalue}{block}

First \newcommand*{\twice}[1]{#1#1} $\twice{z}$.

Next \providecommand{\blockvalue}{replacement} \blockvalue ends here.

Then \renewcommand{\blockvalue}{renewed} $\blockvalue$.

Finally \def \triple #1{#1#1#1} \triple{a}.

In a later paragraph $\twice{b}$, $\blockvalue$ and $\triple{c}$.

A malformed definition: \newcommand{\unfinished token} and \unfinished.
