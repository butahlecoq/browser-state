//! Guard against per-site logic in the engine and adapter.
//!
//! Oracle and task fixtures may name a site; production engine code may not.
//! A site-specific branch makes a live result uninterpretable.

use std::path::{Path, PathBuf};

const SOURCE_ROOTS: &[&str] = &[
    "../state-core/src",
    "../adapter-api/src",
    "../adapter-cdp/src",
    "../engine/src",
    "../harness/src",
];

const FORBIDDEN: &[&str] = &["booking", "trip.com"];

#[test]
fn engine_crates_do_not_name_the_live_sites() {
    for root in SOURCE_ROOTS {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(root);
        let mut files = Vec::new();
        collect(&directory, &mut files);
        assert!(!files.is_empty(), "no source files under {directory:?}");
        for file in files {
            let text = std::fs::read_to_string(&file).expect("read source");
            let lower = text.to_ascii_lowercase();
            for forbidden in FORBIDDEN {
                assert!(
                    !lower.contains(forbidden),
                    "{file:?} names {forbidden:?}; site-specific logic belongs in a task oracle, not the engine"
                );
            }
        }
    }
}

fn collect(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).expect("read source directory") {
        let entry = entry.expect("directory entry");
        let path = entry.path();
        if path.is_dir() {
            collect(&path, files);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs") {
            files.push(path);
        }
    }
}
