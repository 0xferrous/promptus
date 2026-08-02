use std::{fs, path::PathBuf};

use promptus_core::{Limits, SurfaceDocument, validate_surface};

#[test]
fn all_golden_fixtures_parse_and_validate() {
    let fixture_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let mut count = 0;
    for entry in fs::read_dir(fixture_dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|v| v.to_str()) != Some("json") {
            continue;
        }
        count += 1;
        let bytes = fs::read(&path).unwrap();
        let surface: SurfaceDocument = serde_json::from_slice(&bytes)
            .unwrap_or_else(|error| panic!("{} did not parse: {error}", path.display()));
        if let Err(errors) = validate_surface(&surface, &Limits::default()) {
            panic!(
                "{} did not validate:\n{}",
                path.display(),
                errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }
    }
    assert!(count >= 7);
}
