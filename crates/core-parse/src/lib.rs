//! Pure parsers for ResearchOS: Markdown notes and BibTeX files. No I/O.
//!
//! * [`parse_note`]: frontmatter, headings, `[[wikilinks]]`, `![[transclusions]]`,
//!   `[@citations]`, inline `#tags` and a plain-text body for full-text search. Code blocks,
//!   inline code and `$math$` are never scanned for links or tags.
//! * [`parse_bibtex`]: `.bib` files to [`core_domain::Paper`] entries, tolerant of malformed
//!   entries (reported as [`BibError`], parsing continues).

mod bib;
mod bib_write;
mod hypothesis;
mod latex;
mod note;
#[cfg(feature = "pdf")]
pub mod pdf;
mod study;

pub use bib::{BibError, BibParse, parse_bibtex};
pub use bib_write::format_bibtex;
pub use note::{Heading, ParsedLink, ParsedNote, frontmatter_lines, parse_note};

pub use core_domain::LinkKind;
pub use hypothesis::parse_hypothesis;
pub use study::{StudyDirective, parse_study};
