//! What an image says about itself, read from its bytes: its size, its colour, and the EXIF of a photograph (the
//! camera, the time, and where it was taken). They become fields of the note made for the image, named for what they are and not for this app: `width`, `height`,
//! `colorscale`, and the EXIF tag's own name (`Make`, `GPSLatitude`) for each entry that is text or a number.

use std::io::Cursor;

/// Name and text of each field to put on an image's note, in the order they are written.
pub fn fields(bytes: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(size) = imagesize::blob_size(bytes) {
        out.push(("width".to_string(), size.width.to_string()));
        out.push(("height".to_string(), size.height.to_string()));
    }
    if let Some(color) = color(bytes) {
        out.push(("colorscale".to_string(), color));
    }
    out.extend(exif_fields(bytes));
    out
}

/// The longest side an image kept in the vault may have, in pixels.
pub const MAX_SIDE: u32 = 1024;

/// The image with its longest side no more than `MAX_SIDE`, in the format it came in, its proportions kept. An image
/// that is small enough, one that cannot be told the size of, a format that is not a still picture of pixels (an
/// animation, a drawing), and one the system will not shrink are given back as they were.
pub fn shrunk(mime: &str, bytes: &[u8]) -> Vec<u8> {
    let ext = match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/bmp" => "bmp",
        _ => return bytes.to_vec(),
    };
    match imagesize::blob_size(bytes) {
        Ok(size) if size.width.max(size.height) > MAX_SIDE as usize => {}
        _ => return bytes.to_vec(),
    }
    match shrink_with_sips(ext, bytes) {
        Ok(smaller) => smaller,
        Err(e) => {
            eprintln!("could not scale an image down to {MAX_SIDE}px, keeping it as it is: {e}");
            bytes.to_vec()
        }
    }
}

fn shrink_with_sips(ext: &str, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let id = uuid::Uuid::new_v4();
    let tmp_in = std::env::temp_dir().join(format!("coqui-shrink-in-{id}.{ext}"));
    let tmp_out = std::env::temp_dir().join(format!("coqui-shrink-out-{id}.{ext}"));
    std::fs::write(&tmp_in, bytes).map_err(|e| e.to_string())?;
    let output = std::process::Command::new("/usr/bin/sips")
        .args(["-Z", &MAX_SIDE.to_string()])
        .arg(&tmp_in)
        .arg("--out")
        .arg(&tmp_out)
        .output();
    let _ = std::fs::remove_file(&tmp_in);
    let out = match output {
        Ok(o) if o.status.success() => std::fs::read(&tmp_out).map_err(|e| e.to_string()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(e) => Err(e.to_string()),
    };
    let _ = std::fs::remove_file(&tmp_out);
    out
}

fn bits(n: u8) -> String {
    format!("{n}-bit")
}

/// The colour model and depth, from the header of the formats that say: PNG, JPEG, GIF and BMP.
pub fn color(b: &[u8]) -> Option<String> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") && b.len() >= 26 {
        let (depth, kind) = (b[24], b[25]);
        return Some(match kind {
            0 => format!("grayscale {}", bits(depth)),
            2 => format!("RGB {}", bits(depth)),
            3 => format!("indexed {}", bits(depth)),
            4 => format!("grayscale with alpha {}", bits(depth)),
            6 => format!("RGBA {}", bits(depth)),
            _ => return None,
        });
    }
    if b.starts_with(b"\xff\xd8") {
        // the first start-of-frame marker holds the precision and the number of components
        let mut i = 2;
        while i + 9 < b.len() {
            if b[i] != 0xff {
                i += 1;
                continue;
            }
            let marker = b[i + 1];
            if marker == 0xff {
                i += 1;
                continue;
            }
            let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
            if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                let (precision, components) = (b[i + 4], b[i + 9]);
                return Some(match components {
                    1 => format!("grayscale {}", bits(precision)),
                    3 => format!("RGB {}", bits(precision)),
                    4 => format!("CMYK {}", bits(precision)),
                    _ => return None,
                });
            }
            i += 2 + len;
        }
        return None;
    }
    if (b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a")) && b.len() > 10 {
        let packed = b[10];
        return (packed & 0x80 != 0).then(|| format!("indexed, {} colors", 1u32 << ((packed & 7) + 1)));
    }
    if b.starts_with(b"BM") && b.len() >= 30 {
        let bpp = u16::from_le_bytes([b[28], b[29]]);
        return match bpp {
            1 | 4 | 8 => Some(format!("indexed, {} colors", 1u32 << bpp)),
            24 => Some("RGB 8-bit".into()),
            32 => Some("RGBA 8-bit".into()),
            _ => None,
        };
    }
    None
}

/// Degrees, minutes and seconds as decimal degrees.
fn degrees(dms: &[exif::Rational]) -> Option<f64> {
    (dms.len() == 3).then(|| dms[0].to_f64() + dms[1].to_f64() / 60.0 + dms[2].to_f64() / 3600.0)
}

/// `2024:05:01 12:30:00` as `2024-05-01T12:30:00`, so it is a time the vault can compare.
fn iso(exif_time: &str) -> Option<String> {
    let (date, time) = exif_time.trim().split_once(' ')?;
    let date = date.replace(':', "-");
    let ok = date.len() == 10 && time.len() == 8 && date.bytes().chain(time.bytes()).all(|b| b.is_ascii_digit() || b == b'-' || b == b':');
    ok.then(|| format!("{date}T{time}"))
}

/// The EXIF entries worth keeping: each text or number under its EXIF name, location as signed decimal degrees, and times
/// as ISO. Binary entries (maker notes, thumbnails) and entries this reader has no name for are left out.
fn exif_fields(bytes: &[u8]) -> Vec<(String, String)> {
    use exif::{In, Tag, Value};
    let Ok(exif) = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)) else { return vec![] };
    let mut out = Vec::new();
    let get = |tag: Tag| exif.get_field(tag, In::PRIMARY);
    let text = |tag: Tag| match get(tag).map(|f| &f.value) {
        Some(Value::Ascii(v)) => Some(v.iter().map(|s| String::from_utf8_lossy(s).trim_end_matches('\0').trim().to_string()).collect::<Vec<_>>().join(" ")),
        _ => None,
    };
    // location first, as numbers: south and west are negative
    let signed = |value: Tag, reference: Tag, negative: &str| -> Option<f64> {
        let Some(Value::Rational(dms)) = get(value).map(|f| &f.value) else { return None };
        let degrees = degrees(dms)?;
        Some(if text(reference).is_some_and(|r| r.eq_ignore_ascii_case(negative)) { -degrees } else { degrees })
    };
    if let Some(lat) = signed(Tag::GPSLatitude, Tag::GPSLatitudeRef, "S") {
        out.push(("GPSLatitude".to_string(), format!("{lat:.6}")));
    }
    if let Some(lon) = signed(Tag::GPSLongitude, Tag::GPSLongitudeRef, "W") {
        out.push(("GPSLongitude".to_string(), format!("{lon:.6}")));
    }
    if let Some(Value::Rational(v)) = get(Tag::GPSAltitude).map(|f| &f.value) {
        if let Some(alt) = v.first() {
            let below = matches!(get(Tag::GPSAltitudeRef).map(|f| &f.value), Some(Value::Byte(b)) if b.first() == Some(&1));
            out.push(("GPSAltitude".to_string(), format!("{:.1}", if below { -alt.to_f64() } else { alt.to_f64() })));
        }
    }
    let skip = [Tag::MakerNote, Tag::UserComment, Tag::GPSLatitude, Tag::GPSLongitude, Tag::GPSAltitude, Tag::GPSLatitudeRef, Tag::GPSLongitudeRef, Tag::GPSAltitudeRef, Tag::ExifIFDPointer, Tag::GPSInfoIFDPointer, Tag::InteropIFDPointer];
    for f in exif.fields().filter(|f| f.ifd_num == In::PRIMARY && !skip.contains(&f.tag)) {
        let name = f.tag.to_string();
        // a name this app keeps for its own properties (`title`, `size`...) cannot be a field, in any case
        let taken = crate::note::RESERVED.contains(&name.to_lowercase().as_str()) || ["width", "height", "colorscale"].contains(&name.to_lowercase().as_str());
        if name.starts_with("Tag(") || taken || out.len() >= 60 {
            continue;
        }
        let value = match &f.value {
            Value::Ascii(_) => {
                let t = text(f.tag).unwrap_or_default();
                if matches!(f.tag, Tag::DateTime | Tag::DateTimeOriginal | Tag::DateTimeDigitized) { iso(&t).unwrap_or(t) } else { t }
            }
            Value::Byte(_) | Value::Short(_) | Value::Long(_) | Value::Rational(_) | Value::SShort(_) | Value::SLong(_) | Value::SRational(_) | Value::Float(_) | Value::Double(_) => {
                f.display_value().with_unit(&exif).to_string()
            }
            _ => continue,
        };
        if !value.is_empty() && value.len() <= 200 {
            out.push((format!("{name}"), value));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG header: the signature, then IHDR with the size, depth and colour type.
    fn png(w: u32, h: u32, depth: u8, kind: u8) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([depth, kind, 0, 0, 0]);
        b
    }

    /// A TIFF block holding Make, Orientation and a GPS position (40.5 N, 74.25 W, 10.5 m), little-endian.
    fn tiff() -> Vec<u8> {
        let mut t: Vec<u8> = b"II*\0\x08\0\0\0".to_vec();
        let entry = |tag: u16, ty: u16, count: u32, value: [u8; 4]| {
            let mut e = tag.to_le_bytes().to_vec();
            e.extend(ty.to_le_bytes());
            e.extend(count.to_le_bytes());
            e.extend(value);
            e
        };
        // IFD0 at 8: three entries; the string and the GPS IFD follow it
        let ifd0_len = 2 + 3 * 12 + 4;
        let make_at = 8 + ifd0_len;
        let gps_at = make_at + 6;
        t.extend(3u16.to_le_bytes());
        t.extend(entry(0x010f, 2, 6, (make_at as u32).to_le_bytes())); // Make: "Canon\0"
        t.extend(entry(0x0112, 3, 1, [6, 0, 0, 0])); // Orientation: 6
        t.extend(entry(0x8825, 4, 1, (gps_at as u32).to_le_bytes())); // GPSInfo
        t.extend(0u32.to_le_bytes());
        t.extend(b"Canon\0");
        // GPS IFD: LatRef, Lat, LonRef, Lon, AltRef, Alt
        let gps_len = 2 + 6 * 12 + 4;
        let rationals = gps_at + gps_len;
        t.extend(6u16.to_le_bytes());
        t.extend(entry(1, 2, 2, *b"N\0\0\0"));
        t.extend(entry(2, 5, 3, (rationals as u32).to_le_bytes()));
        t.extend(entry(3, 2, 2, *b"W\0\0\0"));
        t.extend(entry(4, 5, 3, ((rationals + 24) as u32).to_le_bytes()));
        t.extend(entry(5, 1, 1, [0, 0, 0, 0]));
        t.extend(entry(6, 5, 1, ((rationals + 48) as u32).to_le_bytes()));
        t.extend(0u32.to_le_bytes());
        let rat = |n: u32, d: u32| [n.to_le_bytes(), d.to_le_bytes()].concat();
        for (n, d) in [(40, 1), (30, 1), (0, 1), (74, 1), (15, 1), (0, 1), (21, 2)] {
            t.extend(rat(n, d));
        }
        t
    }

    /// A JPEG: the EXIF block, then a frame header of three components at 8 bits, 64 wide and 32 high.
    fn jpeg_with_exif() -> Vec<u8> {
        let tiff = tiff();
        let mut b = vec![0xff, 0xd8, 0xff, 0xe1];
        b.extend(((tiff.len() + 8) as u16).to_be_bytes());
        b.extend(b"Exif\0\0");
        b.extend(tiff);
        b.extend([0xff, 0xc0, 0, 17, 8, 0, 32, 0, 64, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        b.extend([0xff, 0xd9]);
        b
    }

    #[test]
    fn size_and_colour_come_from_the_header() {
        let f = fields(&png(300, 200, 8, 6));
        assert_eq!(f, [("width".to_string(), "300".to_string()), ("height".to_string(), "200".to_string()), ("colorscale".to_string(), "RGBA 8-bit".to_string())]);
        assert_eq!(color(&png(1, 1, 16, 0)).as_deref(), Some("grayscale 16-bit"));
        assert_eq!(color(&png(1, 1, 8, 3)).as_deref(), Some("indexed 8-bit"));
        assert_eq!(color(b"GIF89a\x02\0\x02\0\xf7\0\0").as_deref(), Some("indexed, 256 colors"));
        let mut bmp = b"BM".to_vec();
        bmp.resize(28, 0);
        bmp.extend(24u16.to_le_bytes());
        assert_eq!(color(&bmp).as_deref(), Some("RGB 8-bit"));
        assert_eq!(color(b"not an image at all, no header"), None);
        assert!(fields(b"not an image at all").is_empty());
    }

    #[test]
    fn a_photograph_says_what_made_it_and_where() {
        let jpeg = jpeg_with_exif();
        let f: std::collections::HashMap<_, _> = fields(&jpeg).into_iter().collect();
        assert_eq!(f["width"], "64");
        assert_eq!(f["height"], "32");
        assert_eq!(f["colorscale"], "RGB 8-bit");
        assert_eq!(f["Make"], "Canon");
        assert_eq!(f["Orientation"], "row 0 at right and column 0 at top", "{f:?}");
        assert_eq!(f["GPSLatitude"], "40.500000");
        assert_eq!(f["GPSLongitude"], "-74.250000", "west is negative");
        assert_eq!(f["GPSAltitude"], "10.5");
        assert!(!f.keys().any(|k| k.contains("Pointer") || k.contains("Ref")), "{f:?}");
    }

    #[test]
    fn exif_times_are_times_and_the_rest_is_left_alone() {
        assert_eq!(iso("2024:05:01 12:30:00").as_deref(), Some("2024-05-01T12:30:00"));
        assert_eq!(iso("2024:05:01"), None);
        assert_eq!(iso("yesterday at noon"), None);
        assert!(exif_fields(&png(1, 1, 8, 2)).is_empty(), "no EXIF is no fields, and no error");
    }

    /// A plain 24-bit BMP, `w` by `h`, every pixel one colour.
    fn bmp(w: u32, h: u32) -> Vec<u8> {
        let row = (w * 3).div_ceil(4) * 4;
        let size = 54 + row * h;
        let mut b = Vec::with_capacity(size as usize);
        b.extend(b"BM");
        b.extend(size.to_le_bytes());
        b.extend([0u8; 4]);
        b.extend(54u32.to_le_bytes());
        b.extend(40u32.to_le_bytes());
        b.extend(w.to_le_bytes());
        b.extend(h.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(24u16.to_le_bytes());
        b.extend([0u8; 24]);
        b.resize(size as usize, 0x80);
        b
    }

    #[test]
    fn a_large_image_is_scaled_down_and_keeps_its_proportions() {
        let out = shrunk("image/bmp", &bmp(2000, 1000));
        let size = imagesize::blob_size(&out).unwrap();
        // sips writes a BMP upside down (a negative height), which is still the size it is
        assert_eq!((size.width, (size.height as u32 as i32).unsigned_abs() as usize), (1024, 512));
    }

    #[test]
    fn a_small_image_and_an_animation_are_left_as_they_are() {
        let small = bmp(800, 600);
        assert_eq!(shrunk("image/bmp", &small), small);
        let big = bmp(2000, 1000);
        assert_eq!(shrunk("image/gif", &big), big);
    }
}
