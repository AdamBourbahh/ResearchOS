# Literature in ResearchOS

Open the command palette with Ctrl/Cmd+K and choose **Open paper library** or **Import paper**. The library searches metadata and indexed PDF text. Pick a paper to read it, add highlights, or open its citation neighborhood.

## Import and read papers

- **arXiv** accepts an ID, abstract URL, or PDF URL. If you specify a version, the app requests that version. The app saves metadata first and then downloads the PDF. If the download fails, reopen the paper and choose **Download arXiv PDF**.
- **DOI** accepts an identifier or a `doi.org` URL. ResearchOS saves the Crossref record and available reference DOIs. If Crossref answers an alias DOI with its canonical DOI, the paper keeps the canonical DOI and a `doi-alias:<requested DOI>` keyword. Choose **Attach PDF** to add a local copy. For a DOI registered with another provider, import a bibliography instead.
- **BibTeX** copies the selected UTF-8 file into `library/` and preserves its bytes, including custom fields and macros. The only exception is a relative `file` link: it is rewritten so that it still points at the same PDF from the copy. A link to a PDF outside the workspace becomes its absolute path, which the reader does not open. Resolve parse errors or conflicting keys and identifiers before importing. Keys that differ only in letter case conflict. Existing workspace bibliographies can still be edited directly.
- Saved arXiv and Crossref metadata keeps TeX markup such as `Schr\"odinger` or `{BERT}` when its braces balance. Crossref titles have their JATS markup removed.
- **PDF** offers a standalone import or attachment to an existing citation. Standalone import uses the document title when available and otherwise uses the filename. A paper with a PDF keeps that file when imported again.

The reader offers page navigation, fit width, and zoom. **Find** shows matching indexed pages and snippets. PDF extraction runs after workspace startup and refreshes when files change. Image-only pages can be read, but have no searchable text. The reader supports PDFs up to 100 MiB. The index limits extraction to the first 1,000 pages and 4 MiB of text per paper. A PDF that the text extractor cannot handle is marked as failed and is not retried until the file changes. This also applies when the app closes or crashes during extraction. Replace the file to try again. The PDF text is indexed separately from the bibliography metadata, so editing a `.bib` file does not index the PDF again. A search term in the metadata and a term in the PDF text do not match together.

Select PDF text and choose **Save highlight**. In the Highlights list you can add a note, link workspace entities, or copy a link such as `[[@example2024#p3.6d7ca0a1-4de1-4f76-891f-c2e52a087e43]]`. Ctrl/Cmd+click a link in a note to reopen the page and highlight, or place the cursor in the link and press Ctrl/Cmd+Enter. When a PDF is replaced, the original quote and note remain available and the highlight is marked stale.

## Compare papers and trace relationships

Open **SOTA matrices** to create or open a comparison. Add typed columns and paper rows using their cite keys. Click a header to sort or a cell to edit its value. Numeric metric columns mark the best value using the selected direction. **Export LaTeX** produces a table you can copy or download.

Paste `![[sota:benchmarks]]` into a note for a live preview. Copy a cell link from the editor to jump to a specific row and column, for example `[[sota:benchmarks#example2024.speed]]`.

Open **Citation graph** for the full library, or **Citation neighbors** from a paper. A paper's **Relationships** tab lets you add directed links between library papers. The graph also resolves Crossref references whose target DOI exists in the workspace. Use the **Relationships list** to navigate links with the keyboard.

## Workspace files and verification

Bibliographies are the source of paper metadata. The reader resolves a bibliography's `file` field relative to that bibliography inside the workspace, then tries its managed copy in `library/pdf/`. Highlights and relationships live respectively in `library/highlights/` and `library/relations/`. SOTA matrices live in `sota/<matrix>.json` and use the existing typed cell format. SQLite schema v5 is a rebuildable search cache. Highlight, relationship and SOTA saves detect a concurrent change to the file and ask you to reload. A change made in the instant before the file is replaced can still be overwritten.

Run `pwsh scripts/e2e/run-literature.ps1` against a release build to verify background indexing, PDF rendering, highlight reopening, citation navigation, SOTA editing, live embeds, and byte-exact Markdown saves. Rust tests cover managed file import using generated PDFs and provider responses using local fixtures.
