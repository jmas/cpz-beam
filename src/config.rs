//! Beam's saved settings and the tiny text format they live in.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const APP_NAME: &str = "Beam";
pub const DEFAULT_PORT: u16 = 8500;
pub const MIN_PORT: u16 = 1024;
pub const MAX_NAME_CHARS: usize = 63;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub name: String,
    pub port: u16,
    pub enabled: bool,
    pub uuid: String,
    pub folders: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            name: APP_NAME.into(),
            port: DEFAULT_PORT,
            enabled: true,
            uuid: String::new(),
            folders: Vec::new(),
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Config {
        let mut cfg = Config::default();
        if let Ok(text) = fs::read_to_string(path) {
            for line in text.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                match key {
                    "name" => {
                        let name = clean_name(value);
                        if !name.is_empty() {
                            cfg.name = name;
                        }
                    }
                    "port" => {
                        if let Ok(port) = value.parse::<u16>()
                            && port >= MIN_PORT
                        {
                            cfg.port = port;
                        }
                    }
                    "enabled" => cfg.enabled = value == "1" || value == "true",
                    "uuid" => cfg.uuid = value.trim().to_string(),
                    "folder" if !value.is_empty() => {
                        let folder = PathBuf::from(value);
                        if !cfg.folders.contains(&folder) {
                            cfg.folders.push(folder);
                        }
                    }
                    _ => {}
                }
            }
        }
        if cfg.uuid.is_empty() {
            cfg.uuid = make_uuid();
            let _ = cfg.save(path);
        }
        cfg
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut text = String::new();
        let _ = writeln!(text, "version=1");
        let _ = writeln!(text, "name={}", clean_name(&self.name));
        let _ = writeln!(text, "port={}", self.port);
        let _ = writeln!(text, "enabled={}", if self.enabled { 1 } else { 0 });
        let _ = writeln!(text, "uuid={}", self.uuid);
        for folder in &self.folders {
            let _ = writeln!(text, "folder={}", folder.to_string_lossy());
        }
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    pub fn server(&self) -> crate::backend::ServerConfig {
        crate::backend::ServerConfig {
            name: self.name.clone(),
            uuid: self.uuid.clone(),
            port: self.port,
            folders: self.folders.clone(),
        }
    }

    pub fn add_folder(&mut self, folder: &Path) -> bool {
        if self.folders.iter().any(|f| f == folder) {
            return false;
        }
        self.folders.push(folder.to_path_buf());
        true
    }

    pub fn remove_folder(&mut self, index: usize) -> Option<PathBuf> {
        (index < self.folders.len()).then(|| self.folders.remove(index))
    }
}

/// A device name with control characters and line breaks taken out.
pub fn clean_name(text: &str) -> String {
    let mut out: String = text
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_NAME_CHARS)
        .collect();
    while out.len() > 1 && out.ends_with(' ') {
        out.pop();
    }
    out
}

/// The user's home folder for a data folder, in tests too.
pub fn roots(data_dir: &Path) -> PathBuf {
    let tail: Vec<_> = data_dir
        .components()
        .rev()
        .take(3)
        .map(|c| c.as_os_str().to_os_string())
        .collect();
    if tail.len() == 3 && tail[0] == "cpz-beam" && tail[1] == "share" && tail[2] == ".local" {
        data_dir
            .ancestors()
            .nth(3)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| data_dir.to_path_buf())
    } else {
        data_dir.to_path_buf()
    }
}

fn make_uuid() -> String {
    let mut seed: u128 = 0x9e37_79b9_7f4a_7c15;
    if let Ok(id) = fs::read("/etc/machine-id") {
        for (i, b) in id.iter().enumerate() {
            seed ^= (*b as u128) << ((i % 16) * 8);
        }
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut lo = seed ^ now;
    let mut hi = (now.rotate_left(41) ^ (std::process::id() as u128) << 64)
        .wrapping_mul(0xbf58_476d_1ce4_e5b9);
    for _ in 0..3 {
        lo ^= lo >> 33;
        lo = lo.wrapping_mul(0xff51_afd7_ed55_8ccd);
        lo ^= lo >> 33;
        hi ^= hi >> 29;
        hi = hi.wrapping_mul(0x94d0_49bb_1331_11eb);
        hi ^= hi >> 32;
    }
    let mut v = (hi << 64) | lo;
    // UUID version 4, variant 1.
    v = (v & !(0xf_u128 << 76)) | (4_u128 << 76);
    v = (v & !(0x3_u128 << 62)) | (0x2_u128 << 62);
    let hex = format!("{v:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cpz-beam-config-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn round_trip() {
        let dir = scratch("roundtrip");
        let path = dir.join("config");
        let mut cfg = Config::load(&path);
        assert_eq!(cfg.name, "Beam");
        assert_eq!(cfg.port, DEFAULT_PORT);
        assert!(cfg.enabled);
        assert!(!cfg.uuid.is_empty());
        cfg.name = "Living room".into();
        cfg.port = 9000;
        cfg.enabled = false;
        cfg.folders.push(PathBuf::from("/srv/Videos"));
        cfg.folders.push(PathBuf::from("/srv/Music"));
        cfg.save(&path).unwrap();
        let again = Config::load(&path);
        assert_eq!(again, cfg);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn bad_values_are_ignored() {
        let dir = scratch("bad");
        let path = dir.join("config");
        fs::write(
            &path,
            "version=1\nname=\nport=80\nenabled=yes\nfolder=/a\nfolder=/a\n",
        )
        .unwrap();
        let cfg = Config::load(&path);
        assert_eq!(cfg.name, "Beam");
        assert_eq!(cfg.port, DEFAULT_PORT);
        assert!(!cfg.enabled);
        assert_eq!(cfg.folders, vec![PathBuf::from("/a")]);
        assert!(!cfg.uuid.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn name_is_cleaned_and_limited() {
        assert_eq!(clean_name("  Living\u{7} room  "), "Living room");
        assert_eq!(clean_name(&"a".repeat(80)).len(), MAX_NAME_CHARS);
        assert_eq!(clean_name("   "), "");
    }

    #[test]
    fn home_is_found_from_the_data_folder() {
        let data = Path::new("/srv/.local/share/cpz-beam");
        assert_eq!(roots(data), Path::new("/srv"));
        assert_eq!(roots(Path::new("/tmp/x")), Path::new("/tmp/x"));
    }
}
