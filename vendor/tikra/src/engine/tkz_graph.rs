//! The local tkz-graph vertex and edge commands, lowered to native TikZ paths.

use std::fmt::Write;

pub(super) fn definitions() -> String {
    let mut definitions = String::from(
        r"
\def\tikra@graph@unit{3}
\def\tikra@graph@width{0.8pt}
\def\tikra@graph@color{black}
\def\tikra@graph@labeltext{black}
\def\tikra@graph@labelfill{white}
\def\SetGraphUnit#1{\def\tikra@graph@unit{#1}}
\pgfkeys{
  /tikra graph/init/unit/.code={\SetGraphUnit{#1}},
  /tikra graph/init/vstyle/.is choice,
  /tikra graph/init/vstyle/Normal/.code={
    \tikzset{VertexStyle/.style={circle,draw,fill=white,inner sep=2pt,minimum size=12pt,line width=0.5pt}}
  },
  /tikra graph/edge/lw/.store in=\tikra@graph@width,
  /tikra graph/edge/color/.store in=\tikra@graph@color,
  /tikra graph/edge/style/.code={\tikzset{tikra graph edge options/.style={#1}}},
  /tikra graph/edge/label/.store in=\tikra@graph@label,
  /tikra graph/edge/labeltext/.store in=\tikra@graph@labeltext,
  /tikra graph/edge/labelcolor/.store in=\tikra@graph@labelfill,
  /tikra graph/edge/labelstyle/.code={\tikzset{tikra graph label options/.style={#1}}},
  /tikra graph/vertex/x/.store in=\tikra@graph@x,
  /tikra graph/vertex/y/.store in=\tikra@graph@y,
  /tikra graph/vertex/L/.store in=\tikra@graph@vertexlabel,
  /tikra graph/vertex/style/.code={\tikzset{tikra graph vertex options/.style={#1}}},
  /tikra graph/vertex/unit/.store in=\tikra@graph@unit
}
\tikzset{VertexStyle/.style={circle,draw,fill=white,inner sep=2pt,minimum size=12pt,line width=0.5pt},EdgeStyle/.style={},LabelStyle/.style={},tikra graph edge options/.style={},tikra graph label options/.style={},tikra graph vertex options/.style={}}
\def\GraphInit{\pgfutil@ifnextchar[{\tikra@graph@init}{\tikra@graph@init[]}}
\def\tikra@graph@init[#1]{\pgfkeys{/tikra graph/init/.cd,#1}}
\def\SetUpEdge{\pgfutil@ifnextchar[{\tikra@graph@setup}{\tikra@graph@setup[]}}
\def\tikra@graph@setup[#1]{\pgfkeys{/tikra graph/edge/.cd,#1}}
\def\Vertex{\pgfutil@ifnextchar[{\tikra@graph@vertex}{\tikra@graph@vertex[]}}
\def\tikra@graph@vertex[#1]#2{
  \begingroup
  \pgfkeys{/tikra graph/vertex/.cd,x=0,y=0,L={#2},style={},#1}
  \node[VertexStyle,tikra graph vertex options] (#2) at (\tikra@graph@x,\tikra@graph@y) {\tikra@graph@vertexlabel};
  \endgroup
}
\def\tikra@graph@relative#1#2[#3](#4)#5{
  \begingroup
  \pgfkeys{/tikra graph/vertex/.cd,L={#5},style={},#3}
  \node[VertexStyle,tikra graph vertex options] (#5) at ($(#4.center)+(#1\tikra@graph@unit,#2\tikra@graph@unit)$) {\tikra@graph@vertexlabel};
  \endgroup
}
\def\Edge{\pgfutil@ifnextchar[{\tikra@graph@edge}{\tikra@graph@edge[]}}
\def\tikra@graph@edge[#1](#2)(#3){
  \begingroup
  \pgfkeys{/tikra graph/edge/.cd,label={},#1}
  \ifx\tikra@graph@label\pgfutil@empty
    \draw[line width=\tikra@graph@width,draw=\tikra@graph@color,EdgeStyle,tikra graph edge options] (#2) to (#3);
  \else
    \draw[line width=\tikra@graph@width,draw=\tikra@graph@color,EdgeStyle,tikra graph edge options] (#2)
      to node[rectangle,draw=none,fill=\tikra@graph@labelfill,text=\tikra@graph@labeltext,
        inner sep=1pt,LabelStyle,tikra graph label options] {\tikra@graph@label} (#3);
  \fi
  \endgroup
}
",
    );
    for (name, x, y) in [
        ("EA", "", "0*"),
        ("WE", "-", "0*"),
        ("NO", "0*", ""),
        ("SO", "0*", "-"),
        ("NOEA", "", ""),
        ("NOWE", "-", ""),
        ("SOEA", "", "-"),
        ("SOWE", "-", "-"),
    ] {
        writeln!(
            definitions,
            r"\def\{name}{{\pgfutil@ifnextchar[{{\tikra@graph@relative{{{x}}}{{{y}}}}}{{\tikra@graph@relative{{{x}}}{{{y}}}[]}}}}",
        )
        .unwrap();
    }
    definitions
}
