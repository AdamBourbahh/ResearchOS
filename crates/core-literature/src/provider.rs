//! Fixed-host, single-record provider clients for user-initiated imports.
use std::{
    io::{Read, Write},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use core_domain::{Author, Paper};
use parking_lot::Mutex;
use reqwest::{
    StatusCode,
    blocking::{Client, Response},
};
use serde::Deserialize;
use url::Url;

use crate::ProviderError;

type Result<T> = std::result::Result<T, ProviderError>;
const METADATA_MAX: u64 = 4 * 1024 * 1024;
const PDF_MAX: u64 = 100 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Blocking reqwest applies this per operation: waiting for the response headers and each
/// body read. There is deliberately no total deadline, so a slow but live PDF download
/// completes (its size is capped by `PDF_MAX` instead).
const READ_TIMEOUT: Duration = Duration::from_secs(30);
static ARXIV: Mutex<Option<Instant>> = Mutex::new(None);
static CROSSREF: Mutex<Option<Instant>> = Mutex::new(None);

fn error(message: impl Into<String>) -> ProviderError {
    ProviderError::Network(message.into())
}
fn invalid(message: impl Into<String>) -> ProviderError {
    ProviderError::InvalidInput(message.into())
}
fn io_error(err: std::io::Error) -> ProviderError {
    ProviderError::Io(err.to_string())
}

/// Per-provider politeness gate: the earliest instant of the next request.
#[derive(Clone, Copy)]
struct Gate<'a> {
    next: &'a Mutex<Option<Instant>>,
    delay: Duration,
    host: &'static str,
}

const ARXIV_API: Gate<'static> = Gate {
    next: &ARXIV,
    delay: Duration::from_secs(3),
    host: "export.arxiv.org",
};
const ARXIV_PDF: Gate<'static> = Gate {
    next: &ARXIV,
    delay: Duration::from_secs(3),
    host: "arxiv.org",
};
const CROSSREF_API: Gate<'static> = Gate {
    next: &CROSSREF,
    delay: Duration::from_millis(250),
    host: "api.crossref.org",
};

/// Send one GET and return the response once its headers arrived. The gate is held only
/// until then, so a long body download never blocks other requests to the same provider.
fn send(url: Url, gate: Gate<'_>, read_timeout: Duration) -> Result<Response> {
    let mut next = gate.next.lock();
    if let Some(until) = *next {
        let wait = until.saturating_duration_since(Instant::now());
        if wait > gate.delay {
            return Err(error(format!(
                "Provider rate limit. Try again in {} seconds.",
                wait.as_secs().max(1)
            )));
        }
        std::thread::sleep(wait);
    }
    *next = Some(Instant::now() + gate.delay);
    let host = gate.host;
    let client = Client::builder()
        .timeout(read_timeout)
        .connect_timeout(CONNECT_TIMEOUT)
        .user_agent(concat!("ResearchOS/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() < 3
                && attempt.url().scheme() == "https"
                && attempt.url().host_str() == Some(host)
                && attempt.url().port().is_none()
                && attempt.url().username().is_empty()
                && attempt.url().password().is_none()
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|err| error(err.to_string()))?;
    let response = client
        .get(url)
        .send()
        .map_err(|err| error(err.to_string()))?;
    if response.status() == StatusCode::TOO_MANY_REQUESTS {
        let wait = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(30)
            .clamp(1, 300);
        *next = Some(Instant::now() + Duration::from_secs(wait));
        return Err(error(format!(
            "Provider rate limit. Try again in {wait} seconds."
        )));
    }
    drop(next);
    if response.status() == StatusCode::NOT_FOUND {
        return Err(ProviderError::NotFound(
            "No paper found. Check the identifier or import a BibTeX file.".into(),
        ));
    }
    let response = response
        .error_for_status()
        .map_err(|err| error(err.to_string()))?;
    if !response.status().is_success() {
        return Err(error("Unexpected provider redirect"));
    }
    Ok(response)
}

fn metadata(response: Response) -> Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|size| size > METADATA_MAX)
    {
        return Err(error("Provider metadata is too large"));
    }
    let mut bytes = Vec::new();
    response
        .take(METADATA_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| error(err.to_string()))?;
    if bytes.len() as u64 > METADATA_MAX {
        return Err(error("Provider metadata is too large"));
    }
    Ok(bytes)
}

fn decoded_path(path: &str) -> Result<String> {
    percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .map(|value| value.into_owned())
        .map_err(|_| invalid("Invalid URL encoding"))
}

fn doi_id(value: &str) -> Result<String> {
    let raw = value.trim();
    let value = if let Ok(url) = Url::parse(raw)
        && matches!(url.scheme(), "https" | "http")
    {
        if url.host_str() != Some("doi.org")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(invalid("Use a DOI or a doi.org URL"));
        }
        decoded_path(url.path().trim_start_matches('/'))?
    } else {
        raw.strip_prefix("doi:")
            .or_else(|| raw.strip_prefix("DOI:"))
            .unwrap_or(raw)
            .trim()
            .to_owned()
    };
    let Some((prefix, suffix)) = value.split_once('/') else {
        return Err(invalid("Enter a DOI such as 10.1234/example"));
    };
    let prefix_ok = prefix
        .strip_prefix("10.")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
    if !prefix_ok
        || suffix.is_empty()
        || value.len() > 512
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
        || suffix
            .split('/')
            .any(|s| s.is_empty() || matches!(s, "." | ".."))
    {
        return Err(invalid("Invalid DOI"));
    }
    Ok(value.to_ascii_lowercase())
}

fn arxiv_id(value: &str) -> Result<String> {
    let raw = value.trim();
    let id = if let Ok(url) = Url::parse(raw)
        && matches!(url.scheme(), "http" | "https")
    {
        if !matches!(
            url.host_str(),
            Some("arxiv.org" | "www.arxiv.org" | "export.arxiv.org")
        ) || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(invalid("Use an arXiv ID or arxiv.org URL"));
        }
        let path = url
            .path()
            .strip_prefix("/abs/")
            .or_else(|| url.path().strip_prefix("/pdf/"))
            .ok_or_else(|| invalid("Use an arXiv abstract or PDF URL"))?;
        decoded_path(path.strip_suffix(".pdf").unwrap_or(path))?
    } else {
        raw.strip_prefix("arXiv:")
            .or_else(|| raw.strip_prefix("arxiv:"))
            .unwrap_or(raw)
            .trim()
            .to_owned()
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let base = match id.rsplit_once('v') {
        Some((base, v)) if digits(v) => base,
        _ => &id,
    };
    let ok = if let Some((category, number)) = base.split_once('/') {
        !category.is_empty()
            && category.len() <= 32
            && category
                .bytes()
                .all(|b| b.is_ascii_alphabetic() || b"-.".contains(&b))
            && !matches!(category, "." | "..")
            && number.len() == 7
            && digits(number)
    } else {
        base.split_once('.').is_some_and(|(year_month, number)| {
            year_month.len() == 4
                && digits(year_month)
                && (4..=5).contains(&number.len())
                && digits(number)
        })
    };
    if !ok || id.len() > 64 {
        return Err(invalid("Invalid arXiv identifier"));
    }
    Ok(id)
}

#[derive(Deserialize)]
struct Feed {
    #[serde(default)]
    entry: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    id: String,
    title: String,
    published: Option<String>,
    summary: Option<String>,
    doi: Option<String>,
    journal_ref: Option<String>,
    #[serde(default)]
    author: Vec<ArxivAuthor>,
}
#[derive(Deserialize)]
struct ArxivAuthor {
    name: String,
}

/// Fetch one arXiv record (ID, `arXiv:` ID, abstract or PDF URL) from the Atom API.
pub fn arxiv(value: &str) -> Result<Paper> {
    let id = arxiv_id(value)?;
    let mut url =
        Url::parse("https://export.arxiv.org/api/query").map_err(|err| error(err.to_string()))?;
    url.query_pairs_mut().append_pair("id_list", &id);
    let bytes = metadata(send(url, ARXIV_API, READ_TIMEOUT)?)?;
    decode_arxiv(&bytes, &id)
}

fn decode_arxiv(bytes: &[u8], requested: &str) -> Result<Paper> {
    let feed: Feed = quick_xml::de::from_reader(bytes).map_err(|err| error(err.to_string()))?;
    let (entry, id) = feed
        .entry
        .into_iter()
        .find_map(|entry| {
            let id = arxiv_id(&entry.id).ok()?;
            let matches = id == requested
                || id
                    .strip_prefix(requested)
                    .and_then(|tail| tail.strip_prefix('v'))
                    .is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()));
            matches.then_some((entry, id))
        })
        .ok_or_else(|| ProviderError::NotFound("arXiv did not return this paper".into()))?;
    let authors = entry
        .author
        .into_iter()
        .take(200)
        .filter_map(|author| {
            let name = author.name.trim();
            if name.is_empty() {
                return None;
            }
            let (given, family) = name
                .rsplit_once(' ')
                .map_or((None, name), |(given, family)| {
                    (Some(given.to_owned()), family)
                });
            Some(Author {
                family: family.into(),
                given,
            })
        })
        .collect();
    let mut paper = paper_stem("arxiv", &id, &entry.title)?;
    paper.arxiv_id = Some(id);
    paper.doi = entry.doi.as_deref().and_then(|doi| doi_id(doi).ok());
    paper.authors = authors;
    paper.year = entry
        .published
        .as_deref()
        .and_then(|date| date.get(..4))
        .and_then(|year| year.parse().ok());
    paper.venue = entry
        .journal_ref
        .map(|venue| clean(&venue, 500))
        .or(Some("arXiv".into()));
    paper.abstract_text = entry.summary.map(|text| clean(&text, 20_000));
    Ok(paper)
}

/// Download the PDF of an arXiv record into a temporary file (at most 100 MiB).
pub fn download_arxiv(value: &str) -> Result<tempfile::NamedTempFile> {
    let id = arxiv_id(value)?;
    let mut url = Url::parse("https://arxiv.org/pdf/").map_err(|err| error(err.to_string()))?;
    url.path_segments_mut()
        .map_err(|_| error("Invalid arXiv PDF base URL"))?
        .pop_if_empty()
        .extend(id.split('/'));
    save_pdf(send(url, ARXIV_PDF, READ_TIMEOUT)?)
}

fn save_pdf(mut response: Response) -> Result<tempfile::NamedTempFile> {
    if response.content_length().is_some_and(|size| size > PDF_MAX) {
        return Err(error("arXiv PDF exceeds 100 MiB"));
    }
    let mut head = [0; 5];
    response
        .read_exact(&mut head)
        .map_err(|err| error(err.to_string()))?;
    if &head != b"%PDF-" {
        return Err(error("arXiv did not return a PDF"));
    }
    let mut output = tempfile::NamedTempFile::new().map_err(io_error)?;
    output.write_all(&head).map_err(io_error)?;
    let copied =
        std::io::copy(&mut response.take(PDF_MAX + 1 - 5), &mut output).map_err(io_error)?;
    if copied + 5 > PDF_MAX {
        return Err(error("arXiv PDF exceeds 100 MiB"));
    }
    Ok(output)
}

#[derive(Deserialize)]
struct Crossref {
    message: CrossrefWork,
}
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct CrossrefWork {
    #[serde(rename = "DOI")]
    doi: String,
    #[serde(default)]
    title: Vec<String>,
    #[serde(default)]
    container_title: Vec<String>,
    #[serde(default)]
    author: Vec<CrossrefAuthor>,
    #[serde(default)]
    reference: Vec<CrossrefReference>,
    issued: Option<CrossrefDate>,
    #[serde(rename = "abstract")]
    abstract_text: Option<String>,
}
#[derive(Deserialize)]
struct CrossrefAuthor {
    family: Option<String>,
    given: Option<String>,
}
#[derive(Deserialize)]
struct CrossrefReference {
    #[serde(rename = "DOI")]
    doi: Option<String>,
}
#[derive(Deserialize)]
struct CrossrefDate {
    #[serde(rename = "date-parts")]
    date_parts: Vec<Vec<Option<u16>>>,
}

/// Fetch one Crossref work (DOI or doi.org URL) and the DOIs of its references.
pub fn doi(value: &str) -> Result<(Paper, Vec<String>)> {
    let id = doi_id(value)?;
    let mut url =
        Url::parse("https://api.crossref.org/works/").map_err(|err| error(err.to_string()))?;
    url.path_segments_mut()
        .map_err(|_| error("Invalid Crossref base URL"))?
        .pop_if_empty()
        .extend(id.split('/'));
    let bytes = metadata(send(url, CROSSREF_API, READ_TIMEOUT)?)?;
    decode_doi(&bytes, &id)
}

/// Tag recording the DOI the user asked for when Crossref answered with the canonical DOI
/// of an alias.
const DOI_ALIAS_TAG: &str = "doi-alias:";

fn decode_doi(bytes: &[u8], id: &str) -> Result<(Paper, Vec<String>)> {
    let work = serde_json::from_slice::<Crossref>(bytes)
        .map_err(|err| error(err.to_string()))?
        .message;
    let returned = doi_id(&work.doi)?;
    let title = work
        .title
        .first()
        .map(|title| strip_markup(title, 500))
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| returned.clone());
    let mut paper = paper_stem("doi", &returned, &title)?;
    if returned != id {
        // Crossref resolved an alias: keep the canonical DOI, remember the requested one.
        paper.tags.push(format!("{DOI_ALIAS_TAG}{id}"));
    }
    paper.doi = Some(returned);
    paper.venue = work.container_title.first().map(|v| strip_markup(v, 500));
    paper.authors = work
        .author
        .into_iter()
        .take(200)
        .filter_map(|a| {
            Some(Author {
                family: clean(&a.family?, 200),
                given: a.given.map(|given| clean(&given, 200)),
            })
        })
        .collect();
    paper.year = work
        .issued
        .and_then(|d| d.date_parts.first()?.first().copied().flatten());
    paper.abstract_text = work.abstract_text.map(|raw| strip_markup(&raw, 20_000));
    let refs = work
        .reference
        .into_iter()
        .filter_map(|r| doi_id(&r.doi?).ok())
        .take(5_000)
        .collect();
    Ok((paper, refs))
}

/// Remove JATS/HTML tags and decode entities. Block-level tags become a space; inline
/// tags (`<i>`, `<sub>`, ...) vanish so `H<sub>2</sub>O` stays one word.
fn strip_markup(raw: &str, cap: usize) -> String {
    let mut plain = String::with_capacity(raw.len());
    let mut tag: Option<String> = None;
    for c in raw.chars() {
        match (&mut tag, c) {
            (None, '<') => tag = Some(String::new()),
            (Some(name), '>') => {
                let name = name.trim_start_matches('/');
                let name = name
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("");
                let local = name.rsplit(':').next().unwrap_or(name);
                if matches!(
                    local.to_ascii_lowercase().as_str(),
                    "p" | "title" | "sec" | "list" | "list-item" | "br" | "break" | "abstract"
                ) {
                    plain.push(' ');
                }
                tag = None;
            }
            (Some(name), c) => name.push(c),
            (None, c) => plain.push(c),
        }
    }
    let decoded = quick_xml::escape::unescape(&plain).unwrap_or(std::borrow::Cow::Borrowed(&plain));
    clean(&decoded, cap)
}

fn clean(text: &str, cap: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(cap)
        .collect()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn paper_stem(source: &str, id: &str, title: &str) -> Result<Paper> {
    let stem: String = id
        .chars()
        .take(55)
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let cite_key = format!("{source}-{stem}").parse()?;
    Ok(Paper {
        cite_key,
        title: clean(title, 500),
        authors: Vec::new(),
        year: None,
        venue: None,
        doi: None,
        arxiv_id: None,
        pdf_path: None,
        abstract_text: None,
        tags: Vec::new(),
        added: now_ms(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        net::{TcpListener, TcpStream},
        sync::mpsc,
    };

    #[test]
    fn arxiv_atom_and_legacy_ids() {
        let xml = br#"<feed xmlns:arxiv="http://arxiv.org/schemas/atom"><entry><id>https://arxiv.org/abs/cs.AI/0102001v2</id><title> An example </title><published>2001-02-05T00:00:00Z</published><author><name>Ada Lovelace</name></author><arxiv:doi>10.1234/Example</arxiv:doi></entry></feed>"#;
        let p = decode_arxiv(xml, "cs.AI/0102001").expect("Atom entry");
        assert_eq!(p.arxiv_id.as_deref(), Some("cs.AI/0102001v2"));
        assert_eq!(p.doi.as_deref(), Some("10.1234/example"));
        assert_eq!(p.authors[0].family, "Lovelace");
        assert!(decode_arxiv(xml, "cs.AI/0102001v1").is_err());
        assert!(arxiv_id("https://arxiv.org.evil.test/abs/2401.12345").is_err());
    }

    #[test]
    fn crossref_references_and_url_validation() {
        let json = br#"{"message":{"DOI":"10.1234/Example","title":["Test"],"abstract":"<jats:p>A &amp; B</jats:p>","issued":{"date-parts":[[2024,1]]},"reference":[{"DOI":"10.4567/Ref"},{}]}}"#;
        let id = doi_id("https://doi.org/10.1234/Example").expect("DOI");
        let (paper, refs) = decode_doi(json, &id).expect("Crossref record");
        assert_eq!(paper.abstract_text.as_deref(), Some("A & B"));
        assert_eq!(paper.year, Some(2024));
        assert_eq!(refs, ["10.4567/ref"]);
        assert!(paper.tags.is_empty());
        assert!(doi_id("https://www.example.test/10.1234/Example").is_err());
    }

    #[test]
    fn crossref_titles_drop_jats_markup() {
        let json = br#"{"message":{"DOI":"10.1234/t","title":["<i>In vivo</i> imaging of H<sub>2</sub>O &amp; <jats:italic>E. coli</jats:italic>"],"container-title":["<b>Nature</b>"]}}"#;
        let (paper, _) = decode_doi(json, "10.1234/t").expect("Crossref record");
        assert_eq!(paper.title, "In vivo imaging of H2O & E. coli");
        assert_eq!(paper.venue.as_deref(), Some("Nature"));
    }

    #[test]
    fn crossref_alias_keeps_the_canonical_doi_and_records_the_request() {
        let json = br#"{"message":{"DOI":"10.9999/Canonical","title":["Moved"]}}"#;
        let (paper, _) = decode_doi(json, "10.1234/alias").expect("alias resolved");
        assert_eq!(paper.doi.as_deref(), Some("10.9999/canonical"));
        assert_eq!(paper.cite_key.as_str(), "doi-10-9999-canonical");
        assert_eq!(paper.tags, ["doi-alias:10.1234/alias"]);
        let broken = br#"{"message":{"DOI":"not a doi","title":["X"]}}"#;
        assert!(decode_doi(broken, "10.1234/alias").is_err());
    }

    fn fixture() -> (TcpListener, Url) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
        let url = Url::parse(&format!(
            "http://{}/fixture",
            listener.local_addr().expect("address")
        ))
        .expect("url");
        (listener, url)
    }

    fn accept(listener: &TcpListener) -> TcpStream {
        let (mut socket, _) = listener.accept().expect("request");
        let mut bytes = [0; 4096];
        let _ = socket.read(&mut bytes).expect("headers");
        socket
    }

    fn gate(next: &Mutex<Option<Instant>>) -> Gate<'_> {
        Gate {
            next,
            delay: Duration::from_millis(10),
            host: "127.0.0.1",
        }
    }

    #[test]
    fn provider_retry_after_short_circuits_followup_request() {
        let (listener, url) = fixture();
        let mock = std::thread::spawn(move || {
            accept(&listener).write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 30\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").expect("rate limit");
        });
        let next = Mutex::new(None);
        let gate = Gate {
            delay: Duration::from_millis(250),
            ..gate(&next)
        };
        let first = send(url.clone(), gate, READ_TIMEOUT).expect_err("429");
        assert!(first.to_string().contains("30 seconds"));
        mock.join().expect("mock fixture");
        let second = send(url, gate, READ_TIMEOUT).expect_err("backoff");
        assert!(second.to_string().contains("Provider rate limit"));
    }

    #[test]
    fn slow_pdf_body_does_not_block_metadata_requests() {
        let (pdf_listener, pdf_url) = fixture();
        let (meta_listener, meta_url) = fixture();
        let (headers_sent, headers_seen) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let pdf_server = std::thread::spawn(move || {
            let mut socket = accept(&pdf_listener);
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\n%PDF-",
                )
                .expect("headers");
            socket.flush().expect("flush");
            headers_sent.send(()).expect("signal");
            released.recv().expect("release");
            socket.write_all(b"1.4 end").expect("body");
        });
        let meta_server = std::thread::spawn(move || {
            accept(&meta_listener)
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .expect("metadata");
        });
        static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
        let download = std::thread::spawn(move || {
            save_pdf(send(pdf_url, gate(&NEXT), READ_TIMEOUT)?)
                .map(|file| std::fs::read(file.path()).expect("saved PDF"))
        });
        headers_seen
            .recv_timeout(Duration::from_secs(10))
            .expect("PDF headers");
        let (done, finished) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(send(meta_url, gate(&NEXT), READ_TIMEOUT).and_then(metadata));
        });
        let body = finished
            .recv_timeout(Duration::from_secs(10))
            .expect("metadata request must not wait for the PDF body")
            .expect("metadata");
        assert_eq!(body, b"ok");
        release.send(()).expect("release PDF body");
        assert_eq!(
            download.join().expect("download thread").expect("PDF"),
            b"%PDF-1.4 end"
        );
        pdf_server.join().expect("PDF fixture");
        meta_server.join().expect("metadata fixture");
    }

    #[test]
    fn body_reads_have_no_total_deadline() {
        let (listener, url) = fixture();
        let server = std::thread::spawn(move || {
            let mut socket = accept(&listener);
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 15\r\nConnection: close\r\n\r\n%PDF-",
                )
                .expect("headers");
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(60));
                socket.write_all(b"x").expect("drip");
                socket.flush().expect("flush");
            }
        });
        let next = Mutex::new(None);
        let started = Instant::now();
        let file = save_pdf(send(url, gate(&next), Duration::from_millis(400)).expect("headers"))
            .expect("slow but live body");
        assert!(started.elapsed() > Duration::from_millis(400));
        assert_eq!(
            std::fs::read(file.path()).expect("saved"),
            b"%PDF-xxxxxxxxxx"
        );
        server.join().expect("fixture");
    }
}
