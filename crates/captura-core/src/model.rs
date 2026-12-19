//! Data model. `library.json` is shared with the Electron and Tauri versions, so field
//! names stay as they were; unknown fields are kept (`extra`) and written back untouched.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;

pub type Extra = Map<String, Value>;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Gps { pub lat: f64, pub lon: f64 }

/// Which render of the thumbnail file is on disk (see `Record::thumb_valid`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ThumbInfo { pub v: i64, pub mtime: f64, pub g: i64 }

/// User data attached to a photo: never derived from the file, must survive rescans.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct User {
    pub star: bool,
    pub hidden: bool,
    pub caption: String,
    pub tags: Vec<String>,
    pub albums: Vec<String>,
    /// Non-destructive edits (rot, flip, angle, crop, auto, adj, filter); typed in the pipeline module.
    pub edits: Option<Value>,
    #[serde(rename = "editsV")]
    pub edits_v: i64,
    /// 16-hex-digit dHash for duplicate detection.
    pub hash: Option<String>,
    /// Made by Captura's screenshot tool.
    pub captured: bool,
    pub thumb: Option<ThumbInfo>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// One indexed file, as stored in `library.json`.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Record {
    pub id: String,
    pub path: String,
    pub root: String,
    pub folder: String,
    pub name: String,
    pub ext: String,
    pub size: u64,
    pub mtime: f64,
    pub w: u32,
    pub h: u32,
    pub ts: f64,
    pub dated: bool,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<f64>,
    pub fnumber: Option<f64>,
    pub exposure: Option<f64>,
    pub focal: Option<f64>,
    pub gps: Option<Gps>,
    /// Outside every watched folder (opened from Explorer or just captured).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub loose: bool,
    pub user: User,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Album {
    pub id: String,
    pub name: String,
    pub created: f64,
    pub cover: Option<Value>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct LibraryFile {
    pub version: i64,
    pub folders: Vec<String>,
    pub albums: Vec<Album>,
    pub photos: HashMap<String, Record>,
    pub settings: Extra,
    #[serde(rename = "scannedAt")]
    pub scanned_at: Option<f64>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for LibraryFile {
    fn default() -> Self {
        Self { version: 1, folders: vec![], albums: vec![], photos: HashMap::new(), settings: Map::new(), scanned_at: None, extra: Map::new() }
    }
}

/// What the UI works with: file facts plus the user's data, flattened.
#[derive(Clone, Debug, Default)]
pub struct Photo {
    pub id: String,
    pub path: String,
    pub root: String,
    pub folder: String,
    pub name: String,
    pub ext: String,
    pub size: u64,
    pub mtime: f64,
    pub w: u32,
    pub h: u32,
    pub ts: f64,
    pub dated: bool,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<f64>,
    pub fnumber: Option<f64>,
    pub exposure: Option<f64>,
    pub focal: Option<f64>,
    pub gps: Option<Gps>,
    pub loose: bool,
    pub star: bool,
    pub hidden: bool,
    pub caption: String,
    pub tags: Vec<String>,
    pub albums: Vec<String>,
    pub edits: Option<Value>,
    pub edits_v: i64,
    pub hash: Option<String>,
    pub captured: bool,
    /// Cache-busting token of a valid thumbnail (`None` = needs (re)generation).
    pub thumb: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanStatus { pub running: bool, pub found: u64, pub done: u64, pub root: String, pub version: u64 }

/// Partial update of the user data of several photos.
#[derive(Clone, Debug, Default)]
pub struct PhotoPatch {
    pub star: Option<bool>,
    pub hidden: Option<bool>,
    pub caption: Option<String>,
    pub tags: Option<Vec<String>>,
    pub add_tag: Option<String>,
    pub add_album: Option<String>,
    pub remove_album: Option<String>,
    /// `Some(Value::Null)` clears the edits; any change bumps `editsV` (invalidates the thumbnail).
    pub edits: Option<Value>,
}

/// A folder listing for the standalone viewer (a file opened from Explorer).
pub struct Browse { pub folder: String, pub index: usize, pub in_library: bool, pub photos: Vec<Photo> }
