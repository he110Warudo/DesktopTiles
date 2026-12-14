use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Default, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}
#[derive(Default, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum View {
    #[default]
    Grid,
    List,
}
#[derive(Default, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    #[default]
    Name,
    Size,
    Modified,
    Type,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: Theme,
    pub start_with_windows: bool,
    // Keep older preferences on disk even when this build does not expose them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desktop_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_thumbnails: Option<bool>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Appearance {
    pub opacity: f32,
    pub corner_radius: i32,
    pub icon_size: i32,
    pub color: Option<u32>,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            opacity: 0.94,
            corner_radius: 16,
            icon_size: 46,
            color: None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Sort {
    pub field: Field,
    pub ascending: bool,
}
impl Default for Sort {
    fn default() -> Self {
        Self {
            field: Field::Name,
            ascending: true,
        }
    }
}
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}
impl Default for Size {
    fn default() -> Self {
        Self {
            width: 420,
            height: 336,
        }
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Monitor {
    pub interface: Option<String>,
    pub origin: Option<Position>,
    pub id: Option<String>,
    pub dpi: u32,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Widget {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub path: PathBuf,
    pub position: Position,
    pub size: Size,
    pub monitor: Monitor,
    pub appearance: Appearance,
    pub view: View,
    pub sort: Sort,
    pub locked: bool,
    pub collapsed: bool,
    pub show_hidden: bool,
    pub show_extensions: bool,
    pub filter: String,
    pub snap_grid: bool,
    pub snap_edges: bool,
    pub palette: u8,
}
impl Default for Widget {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: "folder".into(),
            title: String::new(),
            path: PathBuf::new(),
            position: Position { x: 96, y: 96 },
            size: Size::default(),
            monitor: Monitor::default(),
            appearance: Appearance::default(),
            view: View::Grid,
            sort: Sort::default(),
            locked: false,
            collapsed: false,
            show_hidden: false,
            show_extensions: true,
            filter: String::new(),
            snap_grid: false,
            snap_edges: false,
            palette: 0,
        }
    }
}
impl Widget {
    pub fn folder(path: PathBuf, index: usize) -> Self {
        let offset = (index % 9) as i32 * 36;
        Self {
            id: stamp().to_string(),
            title: folder_name(&path),
            path,
            position: Position {
                x: 96 + offset,
                y: 96 + offset,
            },
            ..Self::default()
        }
    }
    pub fn normalize(&mut self) {
        if self.palette > 2 {
            self.palette = 0;
        }
        if self.filter.encode_utf16().count() > 160 || self.filter.contains('\0') {
            self.filter.clear();
        }
        self.appearance.opacity = self.appearance.opacity.clamp(0.35, 1.);
        self.appearance.icon_size = self.appearance.icon_size.clamp(20, 96);
        self.appearance.corner_radius = self.appearance.corner_radius.clamp(0, 32);
        self.size.width = self.size.width.clamp(344, 1050);
        self.size.height = self.size.height.clamp(244, 874);
    }
}
pub fn folder_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub settings: Settings,
    pub widgets: Vec<Widget>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            version: 2,
            settings: Settings::default(),
            widgets: vec![],
        }
    }
}
fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

fn decode(data: &[u8]) -> io::Result<Config> {
    let mut value: serde_json::Value = serde_json::from_slice(data)?;
    match value.get("version").and_then(|v| v.as_u64()) {
        None if value.get("version").is_some() => return Err(io::ErrorKind::InvalidData.into()),
        None | Some(0) => {
            // v0 stored a list of folder paths instead of widget records.
            if let Some(paths) = value.get("folders") {
                let paths: Vec<PathBuf> = serde_json::from_value(paths.clone())?;
                value["widgets"] = serde_json::to_value(
                    paths
                        .into_iter()
                        .enumerate()
                        .map(|(i, p)| Widget::folder(p, i))
                        .collect::<Vec<_>>(),
                )?;
            }
            if !value.is_object() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            value["version"] = 1.into();
        }
        Some(1 | 2) => (),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "配置来自新版 DesktopTiles，已停止加载",
            ));
        }
    }
    if !value.get("widgets").is_some_and(|v| v.is_array()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut cfg: Config = serde_json::from_value(value)?;
    cfg.version = 2;
    let mut ids = HashSet::new();
    for (i, w) in cfg.widgets.iter_mut().enumerate() {
        if w.kind != "folder" {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "无法识别的卡片类型",
            ));
        }
        if w.id.is_empty() || !ids.insert(w.id.clone()) {
            w.id = format!("{}-{i}", stamp());
        }
        w.normalize();
    }
    Ok(cfg)
}
// Oversized layouts must never enter corruption recovery or overwrite the original.
const MAX_CONFIG_BYTES: usize = 4 * 1024 * 1024;
fn check_size(bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_CONFIG_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "配置超过 4 MiB，已保留原文件",
        ));
    }
    Ok(())
}
fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_CONFIG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    check_size(&bytes)?;
    Ok(bytes)
}
fn read(path: &Path) -> io::Result<Config> {
    decode(&read_bytes(path)?)
}
pub fn load(path: &Path) -> io::Result<(Config, bool)> {
    match read(path) {
        Ok(c) => Ok((c, false)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            match read(&path.with_extension("json.bak")) {
                Ok(c) => Ok((c, true)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((Config::default(), false)),
                Err(e) => Err(e),
            }
        }
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
            ) =>
        {
            let backup = path.with_extension("json.bak");
            let cfg = match read(&backup) {
                Ok(c) => c,
                Err(e) if e.kind() == io::ErrorKind::Unsupported => return Err(e),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::InvalidData
                            | io::ErrorKind::UnexpectedEof
                            | io::ErrorKind::NotFound
                    ) =>
                {
                    Config::default()
                }
                Err(e) => return Err(e),
            };
            fs::rename(
                path,
                path.with_extension(format!("json.corrupt-{}", stamp())),
            )?;
            Ok((cfg, true))
        }
        Err(e) => Err(e),
    }
}
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}-{}", std::process::id(), stamp()));
    let mut file = fs::File::create_new(&tmp)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub fn save(path: &Path, cfg: &Config) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(cfg)?;
    check_size(&bytes)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    match read_bytes(path) {
        Ok(old) => {
            decode(&old)?;
            if old == bytes {
                return Ok(());
            }
            replace(&path.with_extension("json.bak"), &old)?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    replace(path, &bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saving_preserves_legacy_settings() {
        let cfg = decode(br#"{"version":2,"settings":{"desktopMode":"bottom","showThumbnails":true},"widgets":[]}"#).unwrap();
        let saved = serde_json::to_value(cfg).unwrap();
        assert_eq!(saved["settings"]["desktopMode"], "bottom");
        assert_eq!(saved["settings"]["showThumbnails"], true);
    }
    #[test]
    fn migration() {
        let c = decode(br#"{"version":0,"folders":["D:\\work"]}"#).unwrap();
        assert_eq!(c.widgets[0].title, "work");
        let c = decode(&serde_json::to_vec(&c).unwrap()).unwrap();
        assert_eq!(c.version, 2);
        assert!(c.widgets[0].show_extensions);
        assert!(decode(br#"{"version":3}"#).is_err());
    }
    #[test]
    fn oversized_config_is_never_moved_or_overwritten() {
        let fixture = crate::fixture::Fixture::new();
        let dir = fixture.path();
        let path = dir.join("config.json");
        let data = vec![b' '; MAX_CONFIG_BYTES + 1];
        fs::write(&path, &data).unwrap();
        assert!(matches!(load(&path), Err(e) if e.kind() == io::ErrorKind::Unsupported));
        assert!(save(&path, &Config::default()).is_err());
        assert_eq!(fs::read(&path).unwrap(), data);
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    }

    #[test]
    fn recovery() {
        let fixture = crate::fixture::Fixture::new();
        let dir = fixture.path();
        let file = dir.join("config.json");
        let mut cfg = Config::default();
        save(&file, &cfg).unwrap();
        cfg.widgets.push(Widget::default());
        save(&file, &cfg).unwrap();
        fs::write(&file, b"{").unwrap();
        let (recovered, warn) = load(&file).unwrap();
        assert!(warn && recovered.widgets.is_empty());
        assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
    }
}
