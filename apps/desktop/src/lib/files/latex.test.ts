import { describe, expect, it } from "vitest";
import { parseBlocks } from "../miniMarkdown";
import { latexToMarkdown } from "./latex";

const PAPER = String.raw`\documentclass{article}
\usepackage{amsmath}
\title{Attention Is All You Need}
\author{A. Vaswani \and N. Shazeer}
\date{\today}
\begin{document}
\maketitle
\begin{abstract}
We propose the \textbf{Transformer}.% a comment
\end{abstract}
\section{Introduction}\label{sec:intro}
Recurrent models~\cite{hochreiter1997, cho2014} are \emph{sequential}; see Section~\ref{sec:intro}.
Cost is 50\% lower and $O(n^2)$ in \texttt{attn}.
\subsection{Scaled attention}
\begin{equation}\label{eq:attn}
\mathrm{Attention}(Q,K,V) = \mathrm{softmax}\left(\frac{QK^\top}{\sqrt{d_k}}\right)V
\end{equation}
\begin{align*}
a &= b + c \\
d &= e
\end{align*}
\begin{itemize}
  \item Encoder
  \item Decoder
\end{itemize}
\begin{enumerate}
\item First
\end{enumerate}
\begin{figure}[t]\centering\includegraphics{fig.png}\caption{The model}\end{figure}
\end{document}
ignored after end`;

describe("latexToMarkdown", () => {
  const md = latexToMarkdown(PAPER);

  it("keeps the document structure and drops the preamble", () => {
    expect(md).toContain("# Attention Is All You Need");
    expect(md).toContain("*A. Vaswani ,  N. Shazeer*");
    expect(md).toContain("**Abstract.** We propose the **Transformer**.");
    expect(md).toContain("## Introduction");
    expect(md).toContain("### Scaled attention");
    expect(md).not.toMatch(/documentclass|usepackage|a comment|ignored after end|\\today/);
  });

  it("maps emphasis, citations, references and escapes", () => {
    expect(md).toContain("Recurrent models [hochreiter1997, cho2014] are *sequential*; see Section (sec:intro).");
    expect(md).toContain("Cost is 50% lower and $O(n^2)$ in `attn`.");
  });

  it("turns display environments into $$ blocks, aligned when needed", () => {
    expect(md).toContain("$$\n\\mathrm{Attention}(Q,K,V) = \\mathrm{softmax}\\left(\\frac{QK^\\top}{\\sqrt{d_k}}\\right)V\n$$");
    expect(md).toContain("$$\n\\begin{aligned}\na &= b + c \\\\\nd &= e\n\\end{aligned}\n$$");
    expect(md).not.toContain("eq:attn");
  });

  it("renders lists and figures as readable blocks", () => {
    expect(md).toContain("- Encoder\n- Decoder");
    expect(md).toContain("1. First");
    expect(md).toContain("> *Figure: The model*");
  });

  it("produces blocks the Markdown renderer understands", () => {
    const blocks = parseBlocks(md);
    expect(blocks.filter((b) => b.t === "math")).toHaveLength(2);
    expect(blocks.find((b) => b.t === "ul")).toMatchObject({ items: [[{ t: "text", v: "Encoder" }], [{ t: "text", v: "Decoder" }]] });
    expect(blocks.filter((b) => b.t === "h").map((b) => b.t === "h" && b.level)).toEqual([1, 2, 3]);
  });

  it("handles fragments without a document environment", () => {
    expect(latexToMarkdown(String.raw`Energy \(E = mc^2\) and \[ \int_0^1 x\,dx \]`)).toBe("Energy $E = mc^2$ and \n\n$$\n\\int_0^1 x\\,dx\n$$\n");
  });
});
