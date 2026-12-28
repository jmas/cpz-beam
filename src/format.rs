//! Small formatting helpers for the pages.

use std::path::Path;

/// A short name for a shared folder.
pub fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// Bytes as a short human size.
pub fn bytes(size: u64) -> String {
    const KIB: f64 = 1024.0;
    let n = size as f64;
    if n < KIB {
        return format!("{size} B");
    }
    if n < KIB * KIB {
        return format!("{:.0} KB", n / KIB);
    }
    if n < KIB * KIB * KIB {
        return format!("{:.1} MB", n / (KIB * KIB));
    }
    format!("{:.2} GB", n / (KIB * KIB * KIB))
}

/// Shows a path under home as `~/...`.
pub fn abbreviate_home(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// A port typed into a dialog.
pub fn parse_port(text: &str) -> Option<u16> {
    let port: u16 = text.trim().parse().ok()?;
    (port >= crate::config::MIN_PORT).then_some(port)
}

pub fn folders(count: usize) -> String {
    match count {
        1 => "1 folder".into(),
        n => format!("{n} folders"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn sizes() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(2048), "2 KB");
        assert_eq!(bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(bytes(2 * 1024 * 1024 * 1024), "2.00 GB");
    }

    #[test]
    fn ports() {
        assert_eq!(parse_port("8500"), Some(8500));
        assert_eq!(parse_port(" 9000 "), Some(9000));
        assert_eq!(parse_port("80"), None);
        assert_eq!(parse_port("abc"), None);
        assert_eq!(parse_port("70000"), None);
    }

    #[test]
    fn names_and_paths() {
        assert_eq!(folder_name(Path::new("/srv/Videos")), "Videos");
        assert_eq!(
            abbreviate_home(&PathBuf::from("/srv/Videos"), Path::new("/srv")),
            "~/Videos"
        );
        assert_eq!(
            abbreviate_home(&PathBuf::from("/mnt/usb"), Path::new("/srv")),
            "/mnt/usb"
        );
        assert_eq!(folders(1), "1 folder");
        assert_eq!(folders(2), "2 folders");
    }
}
