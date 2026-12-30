\newenvironment{fen}[1][d]{\textbf{#1}}{\hfill}

\begin{fen}
x
\end{fen}

$\begin{fen}[y]x\end{fen}$ and \emph{\begin{fen}x\end{fen}}

\newenvironment{fen}{a}{b}

\renewenvironment{fen}{\begin{proof}}{\end{proof}}

\begin{fen}\newcommand{\a}{q}\a\end{fen}

$\a$

\NewDocumentEnvironment{moor}{m}{[#1}{#1]}

\begin{moor}{x}y\end{moor}
