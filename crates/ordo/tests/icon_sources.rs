//! A bundled icon is SVG source, not the name of an asset. An `svg()` given it
//! as a path looks for an asset that isn't there and paints nothing, while
//! still taking its room. No test can see the pixels, so the sources are read.

use std::path::Path;

fn path_calls(dir: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("source directory must be readable") {
        let path = entry.expect("directory entry must be readable").path();
        if path.is_dir() {
            path_calls(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let source = std::fs::read_to_string(&path).expect("source must be readable");
            for (at, line) in source.lines().enumerate() {
                // `entry.path()` reads a directory and takes no argument.
                if line
                    .split(".path(")
                    .skip(1)
                    .any(|rest| !rest.starts_with(')'))
                {
                    found.push(format!("{}:{}", path.display(), at + 1));
                }
            }
        }
    }
}

#[test]
fn every_icon_is_drawn_from_its_source_and_never_looked_up_as_a_path() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for source in ["ordo/src", "ui/src"] {
        path_calls(&crates.join(source), &mut found);
    }
    assert!(found.is_empty(), "use .data(icon.as_bytes()): {found:#?}");
}
