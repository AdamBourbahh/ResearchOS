//! Fixed-host, single-record provider clients for user-initiated imports.
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};

use core_domain::{Author, IpcError, IpcErrorCode, Paper};
use parking_lot::Mutex;
use reqwest::{
    StatusCode,
    blocking::{Client, Response},
};
use serde::Deserialize;
use url::Url;

type Result<T> = std::result::Result<T, IpcError>;
const METADATA_MAX: u64 = 4 * 1024 * 1024;
const PDF_MAX: u64 = 100 * 1024 * 1024;
static ARXIV: Mutex<Option<Instant>> = Mutex::new(None);
static CROSSREF: Mutex<Option<Instant>> = Mutex::new(None);

fn error(message: impl Into<String>) -> IpcError {
    IpcError::new(IpcErrorCode::Network, message)
}
fn invalid(message: impl Into<String>) -> IpcError {
    IpcError::new(IpcErrorCode::InvalidInput, message)
}

fn request<T>(
    url: Url,
    lock: &Mutex<Option<Instant>>,
    delay: Duration,
    host: &'static str,
    consume: impl FnOnce(Response) -> Result<T>,
) -> Result<T> {
    let mut next = lock.lock();
    if let Some(until) = *next {
        let wait = until.saturating_duration_since(Instant::now());
        if wait > delay {
            return Err(error(format!(
                "Provider rate limit. Try again in {} seconds.",
                wait.as_secs().max(1)
            )));
        }
        std::thread::sleep(wait);
    }
    *next = Some(Instant::now() + delay);
    let client = Client::builder()
        .timeout(Duration::from_secs(60))
        .connect_timeout(Duration::from_secs(10))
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
    if response.status() == StatusCode::NOT_FOUND {
        return Err(IpcError::new(
            IpcErrorCode::NotFound,
            "No paper found. Check the identifier or import a BibTeX file.",
        ));
    }
    let response = response
        .error_for_status()
        .map_err(|err| error(err.to_string()))?;
    if !response.status().is_success() {
        return Err(error("Unexpected provider redirect"));
    }
    consume(response)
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

pub fn arxiv(value: &str) -> Result<Paper> {
    let id = arxiv_id(value)?;
    let mut url =
        Url::parse("https://export.arxiv.org/api/query").map_err(|err| error(err.to_string()))?;
    url.query_pairs_mut().append_pair("id_list", &id);
    let bytes = request(
        url,
        &ARXIV,
        Duration::from_secs(3),
        "export.arxiv.org",
        metadata,
    )?;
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
        .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "arXiv did not return this paper"))?;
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

pub fn download_arxiv(value: &str) -> Result<tempfile::NamedTempFile> {
    let id = arxiv_id(value)?;
    let mut url = Url::parse("https://arxiv.org/pdf/").map_err(|err| error(err.to_string()))?;
    url.path_segments_mut()
        .map_err(|_| error("Invalid arXiv PDF base URL"))?
        .pop_if_empty()
        .extend(id.split('/'));
    request(
        url,
        &ARXIV,
        Duration::from_secs(3),
        "arxiv.org",
        |mut response| {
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
            let copied = std::io::copy(&mut response.take(PDF_MAX + 1 - 5), &mut output)
                .map_err(io_error)?;
            if copied + 5 > PDF_MAX {
                return Err(error("arXiv PDF exceeds 100 MiB"));
            }
            Ok(output)
        },
    )
}
fn io_error(err: std::io::Error) -> IpcError {
    IpcError::new(IpcErrorCode::Io, err.to_string())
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

pub fn doi(value: &str) -> Result<(Paper, Vec<String>)> {
    let id = doi_id(value)?;
    let mut url =
        Url::parse("https://api.crossref.org/works/").map_err(|err| error(err.to_string()))?;
    url.path_segments_mut()
        .map_err(|_| error("Invalid Crossref base URL"))?
        .pop_if_empty()
        .extend(id.split('/'));
    let bytes = request(
        url,
        &CROSSREF,
        Duration::from_millis(250),
        "api.crossref.org",
        metadata,
    )?;
    decode_doi(&bytes, &id)
}

fn decode_doi(bytes: &[u8], id: &str) -> Result<(Paper, Vec<String>)> {
    let work = serde_json::from_slice::<Crossref>(bytes)
        .map_err(|err| error(err.to_string()))?
        .message;
    let returned = doi_id(&work.doi)?;
    if returned != id {
        return Err(error("Crossref returned a different DOI"));
    }
    let mut paper = paper_stem(
        "doi",
        id,
        work.title.first().map(String::as_str).unwrap_or(id),
    )?;
    paper.doi = Some(returned);
    paper.venue = work.container_title.first().map(|v| clean(v, 500));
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
    paper.abstract_text = work.abstract_text.map(|raw| strip_markup(&raw));
    let refs = work
        .reference
        .into_iter()
        .filter_map(|r| doi_id(&r.doi?).ok())
        .take(5_000)
        .collect();
    Ok((paper, refs))
}

fn strip_markup(raw: &str) -> String {
    let mut inside = false;
    let plain: String = raw
        .chars()
        .filter_map(|c| match c {
            '<' => {
                inside = true;
                Some(' ')
            }
            '>' => {
                inside = false;
                None
            }
            c => (!inside).then_some(c),
        })
        .collect();
    let decoded = quick_xml::escape::unescape(&plain).unwrap_or(std::borrow::Cow::Borrowed(&plain));
    clean(&decoded, 20_000)
}

fn clean(text: &str, cap: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(cap)
        .collect()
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
        added: core_storage::now_ms(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(doi_id("https://www.example.test/10.1234/Example").is_err());
    }

    #[test]
    fn provider_retry_after_short_circuits_followup_request() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let url = Url::parse(&format!(
            "http://{}/fixture",
            listener.local_addr().expect("address")
        ))
        .expect("url");
        let mock = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("request");
            let mut bytes = [0; 4096];
            let _ = socket.read(&mut bytes).expect("headers");
            socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 30\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").expect("rate limit");
        });
        let gate = Mutex::new(None);
        let request_fixture = || {
            request(
                url.clone(),
                &gate,
                Duration::from_millis(250),
                "127.0.0.1",
                metadata,
            )
        };
        let first = request_fixture().expect_err("429");
        assert!(first.message.contains("30 seconds"));
        mock.join().expect("mock fixture");
        let second = request_fixture().expect_err("backoff");
        assert!(second.message.contains("Provider rate limit"));
    }
}
