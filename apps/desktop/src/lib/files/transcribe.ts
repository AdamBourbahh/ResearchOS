/** Where a transcription of page `page` of `pdf` is written (`lectures/w3.pdf` -> `lectures/w3.p3.md`). */
export function transcriptionTarget(pdf: string, page: number): string {
  return `${pdf.replace(/\.pdf$/i, "")}.p${page}.md`;
}

/** Editor-mode request asking the agent to transcribe a rendered handwritten page. */
export function transcriptionRequest(pdf: string, page: number, image: string): string {
  return [
    `Transcribe page ${page} of \`${pdf}\` (handwritten notes). The rendered page is the image \`${image}\`; read it.`,
    `Write the content as clean Markdown with LaTeX math ($...$ and $$...$$) to \`${transcriptionTarget(pdf, page)}\`.`,
    "Keep the derivation steps in order, turn diagrams into short descriptions or TikZ when simple, and mark anything unreadable as [illegible].",
  ].join("\n");
}
