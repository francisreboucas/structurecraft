//! Logos and other images of a project (RFC 0017 §3): PNG files, decoded before they are
//! accepted, since they are hostile input.

use base64::Engine;
use core_bim::ImageFile;

/// Largest file (bytes) and side (pixels).
pub const MAX_BYTES: usize = 1 << 20;
pub const MAX_SIDE: u32 = 4000;

/// An image's pixels, RGBA.
#[derive(Debug, Clone, PartialEq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn too_large() -> String {
    format!("the image is larger than {} MiB", MAX_BYTES >> 20)
}

/// Reads a PNG within the limits.
pub fn decode(png: &[u8]) -> Result<Pixels, String> {
    if png.len() > MAX_BYTES {
        return Err(too_large());
    }
    let bad = |e: png::DecodingError| format!("not a PNG that can be read: {e}");
    let mut d = png::Decoder::new(std::io::Cursor::new(png));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().map_err(bad)?;
    // checked before the pixels are given memory
    let (width, height) = (r.info().width, r.info().height);
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(format!(
            "the image is {width} × {height} px; the most is {MAX_SIDE} px a side"
        ));
    }
    let size = r
        .output_buffer_size()
        .ok_or("the image is too large to read")?;
    let mut buf = vec![0; size];
    let frame = r.next_frame(&mut buf).map_err(bad)?;
    let data = &buf[..frame.buffer_size()];
    let rgba: Vec<u8> = match frame.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|v| [*v, *v, *v, 255]).collect(),
        png::ColorType::GrayscaleAlpha => data
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Indexed => return Err("not a PNG that can be read".into()),
    };
    Ok(Pixels {
        width,
        height,
        rgba,
    })
}

/// A PNG as the project keeps it, checked.
pub fn admit(name: &str, png: &[u8]) -> Result<ImageFile, String> {
    let p = decode(png)?;
    Ok(ImageFile {
        name: name.into(),
        width: p.width,
        height: p.height,
        png: encode(png),
    })
}

pub fn encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The bytes of a base64 text (spaces and line breaks ignored).
pub fn bytes(text: &str) -> Result<Vec<u8>, String> {
    if text.len() > MAX_BYTES * 2 {
        return Err(too_large());
    }
    let clean: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(clean)
        .map_err(|e| format!("not base64: {e}"))
}

/// The pixels of an image of the project.
pub fn pixels(i: &ImageFile) -> Result<Pixels, String> {
    decode(&bytes(&i.png)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, color: png::ColorType, data: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(color);
        e.write_header().unwrap().write_image_data(data).unwrap();
        out
    }

    #[test]
    fn pngs_are_read_and_others_refused() {
        let p = png(2, 1, png::ColorType::Rgb, &[255, 0, 0, 0, 0, 255]);
        let i = admit("logo", &p).unwrap();
        assert_eq!((i.width, i.height), (2, 1));
        assert_eq!(pixels(&i).unwrap().rgba, [255, 0, 0, 255, 0, 0, 255, 255]);
        let grey = png(1, 1, png::ColorType::Grayscale, &[7]);
        assert_eq!(decode(&grey).unwrap().rgba, [7, 7, 7, 255]);
        assert!(decode(b"GIF89a").is_err());
        assert!(decode(&p[..p.len() - 20]).is_err(), "cut short");
        let wide = png(4001, 1, png::ColorType::Grayscale, &[0; 4001]);
        assert!(decode(&wide).unwrap_err().contains("4001"));
        assert!(bytes("***").is_err());
    }
}
