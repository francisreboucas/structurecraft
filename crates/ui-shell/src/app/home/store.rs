//! What the Home screen knows about each recent project without opening it: an engineering
//! summary and a thumbnail, written to the app's storage while the project is open, and a probe
//! of the file (does it exist, when was it written, how many proposals wait) read on a worker
//! thread so that a slow or unreachable folder never holds up the screen.
//!
//! Nothing here is part of the project: the `.stcad` format does not change, and a project
//! copied to another machine gets its summary the first time it is open there.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Thumbnail size in pixels (3:2).
pub(crate) const THUMB_PX: [usize; 2] = [360, 240];

/// The state of a project the last time it was open in the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Summary {
    /// Modification time of the project file when the summary was written (ms since the
    /// epoch): a later time means the project changed outside the app since (CLI, an agent).
    pub file_mtime_ms: u64,
    pub revision: u64,
    pub workspace: String,
    /// Unit preset tag ("si", "mks", "imperial").
    pub units: String,
    pub elements: usize,
    /// Worst utilization over the checks that apply (`None`: nothing was checked).
    pub worst: Option<f64>,
    /// Elements with at least one failing check.
    pub failing: usize,
    /// Revision the thumbnail shows, if one was written.
    #[serde(default)]
    pub thumb_revision: Option<u64>,
}

/// One recent project as the worker found it.
pub(crate) struct Probe {
    pub path: PathBuf,
    pub exists: bool,
    pub mtime_ms: Option<u64>,
    pub proposals: usize,
    pub summary: Option<Summary>,
    pub thumb: Option<egui::ColorImage>,
}

impl Probe {
    /// The file changed after the summary was written: the summary may no longer be right.
    pub fn changed_outside(&self) -> bool {
        match (&self.summary, self.mtime_ms) {
            (Some(s), Some(m)) => m > s.file_mtime_ms + 1000,
            _ => false,
        }
    }
}

/// Folder of the summaries and thumbnails.
fn dir() -> Option<PathBuf> {
    eframe::storage_dir("StructureCraft").map(|d| d.join("home"))
}

/// FNV-1a over the path: a stable file name across runs and platforms.
fn key(path: &Path) -> String {
    let h = path
        .to_string_lossy()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    format!("{h:016x}")
}

fn summary_file(path: &Path) -> Option<PathBuf> {
    dir().map(|d| d.join(format!("{}.json", key(path))))
}

fn thumb_file(path: &Path) -> Option<PathBuf> {
    dir().map(|d| d.join(format!("{}.png", key(path))))
}

pub(crate) fn mtime_ms(path: &Path) -> Option<u64> {
    let t = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub(crate) fn read_summary(path: &Path) -> Option<Summary> {
    let text = std::fs::read_to_string(summary_file(path)?).ok()?;
    serde_json::from_str(&text).ok()
}

/// Writes the summary of `path`, keeping the revision of a thumbnail already written.
pub(crate) fn write_summary(path: &Path, mut s: Summary) {
    let Some(file) = summary_file(path) else {
        return;
    };
    if s.thumb_revision.is_none() {
        s.thumb_revision = read_summary(path).and_then(|old| old.thumb_revision);
    }
    if let Some(d) = file.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(text) = serde_json::to_string(&s) {
        let _ = std::fs::write(file, text);
    }
}

/// Writes the thumbnail of `path` at `revision` and records it in the summary.
pub(crate) fn write_thumb(path: &Path, revision: u64, image: &egui::ColorImage) {
    let (Some(file), Some(png)) = (thumb_file(path), encode_png(image)) else {
        return;
    };
    if let Some(d) = file.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if std::fs::write(file, png).is_ok()
        && let Some(mut s) = read_summary(path)
    {
        s.thumb_revision = Some(revision);
        write_summary(path, s);
    }
}

/// Forgets what is stored for `path` (it left the recent list).
pub(crate) fn forget(path: &Path) {
    for f in [summary_file(path), thumb_file(path)].into_iter().flatten() {
        let _ = std::fs::remove_file(f);
    }
}

fn encode_png(image: &egui::ColorImage) -> Option<Vec<u8>> {
    let [w, h] = image.size;
    let data: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
    let size = resvg::tiny_skia::IntSize::from_wh(w as u32, h as u32)?;
    resvg::tiny_skia::Pixmap::from_vec(data, size)?
        .encode_png()
        .ok()
}

fn decode_png(bytes: &[u8]) -> Option<egui::ColorImage> {
    let p = resvg::tiny_skia::Pixmap::decode_png(bytes).ok()?;
    Some(egui::ColorImage::from_rgba_premultiplied(
        [p.width() as usize, p.height() as usize],
        p.data(),
    ))
}

/// Probes `paths` on a worker thread; results arrive one by one on the receiver, and
/// `ctx` repaints as they do.
pub(crate) fn probe(paths: Vec<PathBuf>, ctx: egui::Context) -> Receiver<Probe> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for path in paths {
            let mtime = mtime_ms(&path);
            let exists = mtime.is_some() || path.exists();
            let summary = exists.then(|| read_summary(&path)).flatten();
            let thumb = summary
                .as_ref()
                .filter(|s| s.thumb_revision.is_some())
                .and_then(|_| std::fs::read(thumb_file(&path)?).ok())
                .and_then(|b| decode_png(&b));
            let probe = Probe {
                exists,
                mtime_ms: mtime,
                proposals: if exists {
                    app_api::pending_proposal_count(&path)
                } else {
                    0
                },
                summary,
                thumb,
                path,
            };
            if tx.send(probe).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });
    rx
}

/// The `.stcad` files in the office templates folder, sorted by name (on a worker thread).
pub(crate) fn list_templates(folder: PathBuf, ctx: egui::Context) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut v: Vec<PathBuf> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|e| e == app_api::core_bim::FILE_EXTENSION)
            })
            .collect();
        v.sort_by_key(|p| p.file_name().map(|n| n.to_ascii_lowercase()));
        let _ = tx.send(v);
        ctx.request_repaint();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_stable_and_distinct() {
        let a = key(Path::new("D:/obras/galpao.stcad"));
        assert_eq!(a, key(Path::new("D:/obras/galpao.stcad")));
        assert_ne!(a, key(Path::new("D:/obras/galpao2.stcad")));
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn png_round_trip() {
        let mut img = egui::ColorImage::filled([4, 3], egui::Color32::WHITE);
        img.pixels[5] = egui::Color32::BLACK;
        let back = decode_png(&encode_png(&img).unwrap()).unwrap();
        assert_eq!(back.size, [4, 3]);
        assert_eq!(back.pixels, img.pixels);
    }

    #[test]
    fn a_summary_older_than_the_file_is_flagged() {
        let s = Summary {
            file_mtime_ms: 10_000,
            revision: 3,
            workspace: "br-abnt".into(),
            units: "si".into(),
            elements: 4,
            worst: Some(0.8),
            failing: 0,
            thumb_revision: None,
        };
        let probe = |m| Probe {
            path: PathBuf::new(),
            exists: true,
            mtime_ms: Some(m),
            proposals: 0,
            summary: Some(s.clone()),
            thumb: None,
        };
        assert!(!probe(10_500).changed_outside());
        assert!(probe(60_000).changed_outside());
    }
}
