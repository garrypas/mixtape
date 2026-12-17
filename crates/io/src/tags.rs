//! A file's tags (title, artist, album) and cover art, for the music video's captions.
//!
//! Tags and pictures come from untrusted files: text is cleaned and cut short, and pictures are
//! decoded (JPEG and PNG only) with size and memory limits, then shrunk.

use std::io::Cursor;
use std::path::Path;

use symphonia::core::meta::{MetadataRevision, StandardTag, StandardVisualKey, Visual};

/// Longest tag kept (characters).
const MAX_TAG_CHARS: usize = 200;
/// Biggest embedded picture decoded (bytes), and its largest side (pixels).
const MAX_PICTURE_BYTES: usize = 32 << 20;
const MAX_PICTURE_SIDE: u32 = 6_000;
/// Pictures are shrunk to fit in this square (pixels).
const PICTURE_SIDE: u32 = 600;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub artwork: Option<Picture>,
}

/// RGBA, 8 bits a channel, not premultiplied.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Reads the file's tags and front cover. Anything that can't be read is left out.
pub fn read_tags(path: &Path) -> Tags {
    let mut tags = Tags::default();
    let Ok(mut format) = crate::decode::open(path) else {
        return tags;
    };
    let mut visuals: Vec<Visual> = vec![];
    let mut metadata = format.metadata();
    loop {
        if let Some(rev) = metadata.current() {
            collect(rev, &mut tags, &mut visuals);
        }
        if metadata.pop().is_none() {
            break;
        }
    }
    // The front cover if it's marked, else the first picture.
    let cover = visuals
        .iter()
        .find(|v| v.usage == Some(StandardVisualKey::FrontCover))
        .or_else(|| visuals.first());
    tags.artwork = cover.and_then(|v| decode_picture(&v.data));
    tags
}

fn collect(rev: &MetadataRevision, tags: &mut Tags, visuals: &mut Vec<Visual>) {
    let containers = std::iter::once(&rev.media).chain(rev.per_track.iter().map(|t| &t.metadata));
    for c in containers {
        for tag in &c.tags {
            let (slot, value) = match &tag.std {
                Some(StandardTag::TrackTitle(v)) => (&mut tags.title, v),
                Some(StandardTag::Artist(v)) => (&mut tags.artist, v),
                Some(StandardTag::AlbumArtist(v)) if tags.artist.is_none() => (&mut tags.artist, v),
                Some(StandardTag::Album(v)) => (&mut tags.album, v),
                _ => continue,
            };
            if slot.is_none() {
                *slot = clean(value);
            }
        }
        visuals.extend(c.visuals.iter().cloned());
    }
}

/// Without control characters, trimmed, at most [`MAX_TAG_CHARS`]; `None` if empty.
pub fn clean(s: &str) -> Option<String> {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_TAG_CHARS)
        .collect();
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// Decodes a JPEG or PNG, within limits, shrunk to fit [`PICTURE_SIDE`].
pub fn decode_picture(data: &[u8]) -> Option<Picture> {
    if data.len() > MAX_PICTURE_BYTES {
        return None;
    }
    let mut reader = image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_PICTURE_SIDE);
    limits.max_image_height = Some(MAX_PICTURE_SIDE);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let img = if img.width() > PICTURE_SIDE || img.height() > PICTURE_SIDE {
        img.thumbnail(PICTURE_SIDE, PICTURE_SIDE)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some(Picture {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_cleaned() {
        assert_eq!(clean("  A\u{0}B\n "), Some("A B".into()));
        assert_eq!(clean(" \t"), None);
        assert_eq!(clean(&"x".repeat(1000)).unwrap().len(), MAX_TAG_CHARS);
    }

    #[test]
    fn pictures_decode_within_limits() {
        // A 2×1 PNG.
        let mut png = vec![];
        image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255])
            .unwrap()
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let p = decode_picture(&png).unwrap();
        assert_eq!((p.width, p.height), (2, 1));
        assert_eq!(&p.rgba[..4], &[255, 0, 0, 255]);
        // Rubbish, and a PNG header claiming a huge picture, are refused.
        assert_eq!(decode_picture(b"not a picture"), None);
        let mut huge = png.clone();
        huge[16..24].copy_from_slice(&[0, 1, 0, 0, 0, 1, 0, 0]); // 65536 × 65536
        assert_eq!(decode_picture(&huge), None);
    }

    #[test]
    fn missing_file_has_no_tags() {
        assert_eq!(read_tags(Path::new("/no/such/file.mp3")), Tags::default());
    }
}
