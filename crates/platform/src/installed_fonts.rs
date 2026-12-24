//! Font files installed with the operating system.
//!
//! Ordo ships every face it needs to draw a slide. This reads the one optional
//! face it does not ship (Decision 317).

use std::{
    fs::File,
    io::{self, Read as _},
    path::{Path, PathBuf},
};

/// Largest font file read; Arial Black is under 200 KiB, so more is not it.
pub const MAXIMUM_FONT_FILE_BYTES: usize = 8 * 1024 * 1024;

/// Where Windows installs Arial Black; `None` elsewhere.
pub fn arial_black_path() -> Option<PathBuf> {
    if cfg!(windows) {
        let windows = std::env::var_os("WINDIR")?;
        Some(Path::new(&windows).join("Fonts").join("ariblk.ttf"))
    } else {
        None
    }
}

/// The whole file, refusing one above [`MAXIMUM_FONT_FILE_BYTES`].
pub fn read_font_file(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    // One byte past the limit shows the file is too large without reading it all.
    File::open(path)?
        .take(MAXIMUM_FONT_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAXIMUM_FONT_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("the font file is above the {MAXIMUM_FONT_FILE_BYTES} byte limit"),
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary(name: &str, bytes: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("ordo-font-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn a_font_file_at_the_limit_is_read_whole() {
        let path = temporary("limit", &vec![7; MAXIMUM_FONT_FILE_BYTES]);
        let read = read_font_file(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(
            read == vec![7; MAXIMUM_FONT_FILE_BYTES],
            "read {} bytes",
            read.len()
        );
    }

    #[test]
    fn a_font_file_above_the_limit_is_refused() {
        let path = temporary("over", &vec![7; MAXIMUM_FONT_FILE_BYTES + 1]);
        let error = read_font_file(&path).unwrap_err();
        std::fs::remove_file(path).unwrap();
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
    }

    #[test]
    fn a_missing_font_file_is_reported_as_missing() {
        let path = std::env::temp_dir().join("ordo-font-that-does-not-exist.ttf");
        let error = read_font_file(&path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[cfg(windows)]
    #[test]
    fn arial_black_is_looked_for_in_the_windows_font_directory() {
        let path = arial_black_path().expect("Windows sets WINDIR");
        assert!(path.ends_with(Path::new("Fonts").join("ariblk.ttf")));
    }
}
