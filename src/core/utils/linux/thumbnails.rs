use super::*;
use crate::core::icons::icon_rgba_at_size;
use crate::core::shell_settings::{PerceivedKind, perceived_kind};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/* Decoding more than this only to shrink it would stall the pictures behind it. */
const LARGEST_FILE: u64 = 400 << 20;
const PATIENCE: Duration = Duration::from_secs(15);

pub(super) struct Loader;

impl Loader {
    pub fn new() -> Self {
        Self
    }

    pub fn load(&self, path: &Path, side: u32) -> Option<ThumbnailImage> {
        picture_of(path, side).or_else(|| {
            let (rgba, width, height) = icon_rgba_at_size(path, side.min(256))?;
            Some(ThumbnailImage {
                size: [width as usize, height as usize],
                rgba,
                is_thumbnail: false,
            })
        })
    }
}

fn picture_of(path: &Path, side: u32) -> Option<ThumbnailImage> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let size = side.to_string();
    let output = || {
        std::env::temp_dir().join(format!(
            "sexplorer-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ))
    };
    match (extension.as_str(), perceived_kind(path)) {
        ("svg", _) if meta.len() < 8 << 20 => {
            let rgba = crate::core::icon_art::render(&std::fs::read(path).ok()?, side)?;
            Some(ThumbnailImage {
                size: [side as usize; 2],
                rgba,
                is_thumbnail: true,
            })
        }
        ("pdf", _) => {
            let output = output();
            let mut command = Command::new("pdftoppm");
            command
                .args([
                    "-png",
                    "-singlefile",
                    "-f",
                    "1",
                    "-l",
                    "1",
                    "-scale-to",
                    &size,
                ])
                .arg(path)
                .arg(&output);
            made_by(command, &output.with_extension("png"), side)
        }
        (_, PerceivedKind::Image) if meta.len() < LARGEST_FILE => decode(path, side),
        (_, PerceivedKind::Video) => {
            let output = output().with_extension("png");
            let mut command = Command::new("ffmpegthumbnailer");
            command
                .args(["-s", &size, "-c", "png", "-i"])
                .arg(path)
                .arg("-o")
                .arg(&output);
            made_by(command, &output, side)
        }
        _ => None,
    }
}

/* Another program makes the picture; one that hangs on a broken file is ended. */
fn made_by(mut command: Command, output: &Path, side: u32) -> Option<ThumbnailImage> {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = child.ok()?;
    let started = Instant::now();
    let done = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if started.elapsed() < PATIENCE => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let image = done.then(|| decode(output, side)).flatten();
    let _ = std::fs::remove_file(output);
    image
}

fn decode(path: &Path, side: u32) -> Option<ThumbnailImage> {
    use image::{DynamicImage, ImageDecoder, ImageReader};
    let mut decoder = ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let orientation = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    if picture.width() > side || picture.height() > side {
        picture = picture.thumbnail(side, side);
    }
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    let picture = picture.into_rgba8();
    Some(ThumbnailImage {
        size: [picture.width() as usize, picture.height() as usize],
        rgba: picture.into_raw(),
        is_thumbnail: true,
    })
}
