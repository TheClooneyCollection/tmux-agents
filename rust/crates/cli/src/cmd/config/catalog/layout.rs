//! Which layout a saved profile takes: the TSV, or its JSON object once the
//! state is format 2.
use std::path::PathBuf;
use ta_core::config::{
    profiles::error,
    projects::{Bytes, Error},
};

/// Whether profiles are saved as JSON: the state is format 2.
pub(super) fn json_layout() -> bool {
    ta_store::state_version::writes_new()
}

/// Where a validated profile is saved, the other layout's file that goes,
/// and the bytes: the TSV as given, or its JSON object (`json`).
pub(super) fn saved(
    tsv: PathBuf,
    json_path: PathBuf,
    data: &[u8],
    json: bool,
) -> Result<(PathBuf, PathBuf, Bytes), Error> {
    if !json {
        return Ok((tsv, json_path, data.to_vec()));
    }
    let converted = ta_store::convert::profile(data).map_err(|e| {
        let text = e.trim_end();
        error(
            text.strip_prefix("chain-profile: ")
                .unwrap_or(text)
                .as_bytes(),
            1,
        )
    })?;
    Ok((json_path, tsv, converted.value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ta_core::config::profiles;

    const ROWS: &[u8] = b"main\tclaude\t\ndesigner\tclaude\t\ninterface\tclaude\t\n\
worker\tcodex\t--x\nreviewer\tclaude\t\nrunner\tclaude\t\nresearcher\tclaude\t\n";

    #[test]
    fn format_two_profiles_save_as_json_and_drop_the_tsv() {
        let (tsv, json) = (PathBuf::from("p.tsv"), PathBuf::from("p.json"));
        let (target, stale, bytes) = saved(tsv.clone(), json.clone(), ROWS, false).unwrap();
        assert_eq!(
            (target, stale, bytes.as_slice()),
            (tsv.clone(), json.clone(), ROWS)
        );
        let (target, stale, bytes) = saved(tsv.clone(), json.clone(), ROWS, true).unwrap();
        assert_eq!((target, stale), (json, tsv));
        assert!(bytes.starts_with(b"{"));
        let read = profiles::rows(&profiles::old_rows(bytes)).unwrap();
        assert_eq!(read, profiles::rows(ROWS).unwrap());
    }
}
