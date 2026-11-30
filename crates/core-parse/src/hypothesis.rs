use core_domain::{Hypothesis, HypothesisId, UnixMillis};
use serde_yaml_ng::Value;

/// YAML frontmatter; the filename owns identity, timestamps default to file mtime.
pub fn parse_hypothesis(
    text: &str,
    id: &HypothesisId,
    mtime: UnixMillis,
) -> Result<Hypothesis, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (yaml, _) = crate::note::split_frontmatter(text);
    let mut value: Value =
        serde_yaml_ng::from_str(yaml.ok_or("hypothesis needs YAML frontmatter")?)
            .map_err(|e| e.to_string())?;
    let map = value
        .as_mapping_mut()
        .ok_or("hypothesis frontmatter must be a mapping")?;
    if let Some(existing) = map.get(Value::from("id"))
        && existing.as_str() != Some(id.as_str())
    {
        return Err("hypothesis id must match its filename".into());
    }
    map.insert(Value::from("id"), Value::from(id.as_str()));
    for key in ["created", "updated"] {
        map.entry(Value::from(key)).or_insert(Value::from(mtime));
    }
    let h: Hypothesis = serde_yaml_ng::from_value(value).map_err(|e| e.to_string())?;
    if h.statement.trim().is_empty() {
        return Err("hypothesis statement is empty".into());
    }
    Ok(h)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frontmatter_defaults_and_validation() {
        let id = "H-01".parse().expect("id");
        let h = parse_hypothesis(
            "---\nstatement: Warmup reduces spikes\nstatus: testing\n---\nEvidence",
            &id,
            42,
        )
        .expect("parse");
        assert_eq!(h.created, 42);
        assert_eq!(h.status, core_domain::HypothesisStatus::Testing);
        assert!(parse_hypothesis("---\nid: H-02\nstatement: s\n---\n", &id, 1).is_err());
        assert!(parse_hypothesis("---\nstatement: ''\n---\n", &id, 1).is_err());
        assert!(parse_hypothesis("no frontmatter", &id, 1).is_err());
    }
}
