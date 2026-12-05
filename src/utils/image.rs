/// Detects the true image file extension from raw magic bytes.
///
/// Returns `None` if the payload is empty or does not match a known image signature
/// (e.g. HTML error pages or Cloudflare challenge responses).
pub fn detect_image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 12 {
        return None;
    }

    // JPEG: FF D8 FF
    if bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("jpg");
    }

    // PNG: 89 50 4E 47 0D 0A 1A 0A
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("png");
    }

    // WEBP: "RIFF" .... "WEBP"
    if &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }

    // GIF: "GIF87a" or "GIF89a"
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("gif");
    }

    // AVIF / HEIF ISO BMFF container: .... "ftyp" ("avif" | "avis" | "mif1")
    if &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if brand == b"avif" || brand == b"avis" || brand == b"mif1" {
            return Some("avif");
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_supported_magic_bytes_and_rejects_html() {
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0];
        jpg.resize(16, 0);
        assert_eq!(detect_image_extension(&jpg), Some("jpg"));

        let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        png.resize(16, 0);
        assert_eq!(detect_image_extension(&png), Some("png"));

        let webp = b"RIFF\x24\x00\x00\x00WEBPxxxx";
        assert_eq!(detect_image_extension(webp), Some("webp"));

        let avif = b"\x00\x00\x00\x1cftypavif\x00\x00\x00\x00";
        assert_eq!(detect_image_extension(avif), Some("avif"));

        let html = b"<!DOCTYPE html><html>Cloudflare</html>";
        assert_eq!(detect_image_extension(html), None);
    }
}
