use crate::{LabError, Result, Series};
use core_domain::BandMode;
pub const IPC_BINARY_VERSION: u16 = 1;

/// ROS1, little endian, four-byte aligned, optionally sharing identical x arrays.
pub fn encode(series: &[Series], mode: BandMode) -> Result<Vec<u8>> {
    let band = mode != BandMode::None;
    let shared = series.len() > 1 && series.iter().skip(1).all(|s| s.x == series[0].x);
    let mut out = Vec::new();
    out.extend_from_slice(b"ROS1");
    out.extend_from_slice(&IPC_BINARY_VERSION.to_le_bytes());
    out.extend_from_slice(&(if band { 2u16 } else { 1u16 }).to_le_bytes());
    out.extend_from_slice(&(series.len() as u32).to_le_bytes());
    out.extend_from_slice(&u32::from(shared).to_le_bytes());
    for (i, s) in series.iter().enumerate() {
        let n = s.x.len();
        if n > 8192
            || s.y.len() != n
            || (band
                && (s.lo.as_ref().map(Vec::len) != Some(n)
                    || s.hi.as_ref().map(Vec::len) != Some(n)))
        {
            return Err(LabError::Invalid("invalid series lengths".into()));
        }
        out.extend_from_slice(&(s.id.len() as u32).to_le_bytes());
        out.extend_from_slice(s.id.as_bytes());
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(&(n as u32).to_le_bytes());
        out.extend_from_slice(&s.n_source.to_le_bytes());
        let mut floats = |values: &[f32]| {
            for v in values {
                out.extend_from_slice(&v.to_le_bytes());
            }
        };
        if !shared || i == 0 {
            floats(&s.x);
        }
        floats(&s.y);
        if band {
            floats(s.lo.as_deref().unwrap_or_default());
            floats(s.hi.as_deref().unwrap_or_default());
        }
    }
    Ok(out)
}
