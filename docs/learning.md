# Study and reproducibility in ResearchOS

Choose **Study** in the top bar or use the command palette to open **Study review**, the **Concept map**, or **Export reproducibility capsule**. The three views share the Study pane.

## Review cards

Add a directive to a Markdown note. Start the prompt on the same line and put the answer underneath.

```markdown
::recall [variance] What does the variance measure?
The expected squared deviation from the mean.
:::

#derivation [variance-shift] Derive the variance of a shifted variable
Expand $E[(X+c-E[X+c])^2]$ and cancel the shift.
:::
```

End an answer with `:::` or start the next directive or ATX heading. A directive inside a fenced code block is treated as example text. Use a unique anchor in brackets per note to preserve history when editing a prompt. An unlabeled card follows its prompt text. A note move changes its workspace-relative identity.

Choose **Show answer**, then rate the card with **Again**, **Hard**, **Good**, or **Easy**. The four rating buttons also respond to keys 1–4 while focus is inside the card. FSRS uses 90% target retention with a ten-minute retry after **Again**. Review events are stored in `.researchos/srs/reviews.jsonl` and replay after reopening the workspace or rebuilding SQLite.

## Concept prerequisites

Create `courses/statistics/concepts.yaml`:

```yaml
title: Statistics
concepts:
  - id: variance
    title: Variance
    note: notes/variance
    cards: [variance]
  - id: variance-shift
    title: Variance under translation
    note: notes/variance
    cards: [variance-shift]
    prerequisites: [variance]
```

Use the workspace-relative note ID without `.md`. Omit `cards` to associate every review card in the note. The concept map opens notes and links to prerequisites and dependent concepts. It reports duplicate IDs, missing prerequisites, and cycles by course.

An unreviewed concept is **Unseen**. Reviewed concepts become **Learning**, and a derivation rated Good or Easy makes its concept **Derived**. A concept becomes **Mastered** when its assigned cards have at least 21 days of FSRS stability, their latest ratings are Good or Easy, and every prerequisite is mastered.

## Exports

The capsule ZIP contains indexed Markdown notes, hypotheses, experiment logs and per-run metadata, BibTeX source files, matrices, and course definitions. It includes `study.tex`, `references.bib`, and `manifest.json` with the Git HEAD SHA when available, worktree status, and a BLAKE3 checksum for each source file. The archive excludes review history, app metadata and settings, literature sidecars and PDFs, symlinks, and hidden files.

You can save the study sheet and bibliography separately. The study sheet preserves question and answer text and can be compiled with XeLaTeX or LuaLaTeX. Export names must be new filenames.

Run `pwsh scripts/e2e/run-study.ps1` against the release build for the review and concept workflow across a restart. Rust workflow tests also open and inspect the generated capsule, LaTeX, and BibTeX.
