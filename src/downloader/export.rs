use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use image::ImageFormat as ImgFmt;
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref};
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::error::{DmangaError, Result};

/// Target image format for saved chapter pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ImageFormat {
    #[default]
    Original,
    Jpeg,
    Png,
    Webp,
}

impl ImageFormat {
    pub const ALL: &[Self] = &[Self::Original, Self::Jpeg, Self::Png, Self::Webp];

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Jpeg => "JPEG",
            Self::Png => "PNG",
            Self::Webp => "WebP",
        }
    }

    pub fn extension(self) -> Option<&'static str> {
        match self {
            Self::Original => None,
            Self::Jpeg => Some("jpg"),
            Self::Png => Some("png"),
            Self::Webp => Some("webp"),
        }
    }

    pub fn step(self, forward: bool) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0);
        let next = if forward {
            (idx + 1) % Self::ALL.len()
        } else if idx == 0 {
            Self::ALL.len() - 1
        } else {
            idx - 1
        };
        Self::ALL[next]
    }
}

/// Output container format for each downloaded chapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum OutputFormat {
    #[default]
    Folder,
    Cbz,
    Zip,
    SevenZ,
    Pdf,
}

impl OutputFormat {
    pub const ALL: &[Self] = &[Self::Folder, Self::Cbz, Self::Zip, Self::SevenZ, Self::Pdf];

    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Cbz => "CBZ",
            Self::Zip => "ZIP",
            Self::SevenZ => "7z",
            Self::Pdf => "PDF",
        }
    }

    pub fn extension(self) -> Option<&'static str> {
        match self {
            Self::Folder => None,
            Self::Cbz => Some("cbz"),
            Self::Zip => Some("zip"),
            Self::SevenZ => Some("7z"),
            Self::Pdf => Some("pdf"),
        }
    }

    pub fn step(self, forward: bool) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0);
        let next = if forward {
            (idx + 1) % Self::ALL.len()
        } else if idx == 0 {
            Self::ALL.len() - 1
        } else {
            idx - 1
        };
        Self::ALL[next]
    }
}

/// Converts raw image bytes to `target` format when needed, returning `(bytes, extension)`.
/// Skips re-encoding when `target` is [`ImageFormat::Original`] or already matches `detected_ext`.
pub fn convert_image_bytes(
    bytes: Vec<u8>,
    detected_ext: &'static str,
    target: ImageFormat,
) -> Result<(Vec<u8>, &'static str)> {
    let Some(target_ext) = target.extension() else {
        return Ok((bytes, detected_ext));
    };
    if detected_ext == target_ext {
        return Ok((bytes, detected_ext));
    }

    let dyn_img = image::load_from_memory(&bytes)
        .map_err(|e| DmangaError::CorruptedArtifact(format!("image decode failed: {e}")))?;

    let mut out = Cursor::new(Vec::new());
    match target {
        ImageFormat::Original => return Ok((bytes, detected_ext)),
        ImageFormat::Jpeg => {
            dyn_img
                .to_rgb8()
                .write_to(&mut out, ImgFmt::Jpeg)
                .map_err(|e| DmangaError::CorruptedArtifact(format!("JPEG encode failed: {e}")))?;
        }
        ImageFormat::Png => {
            dyn_img
                .write_to(&mut out, ImgFmt::Png)
                .map_err(|e| DmangaError::CorruptedArtifact(format!("PNG encode failed: {e}")))?;
        }
        ImageFormat::Webp => {
            dyn_img
                .write_to(&mut out, ImgFmt::WebP)
                .map_err(|e| DmangaError::CorruptedArtifact(format!("WebP encode failed: {e}")))?;
        }
    }
    Ok((out.into_inner(), target_ext))
}

/// Returns the final output path for a chapter given `chapter_dir` and `format`.
pub fn chapter_output_path(chapter_dir: &Path, format: OutputFormat) -> PathBuf {
    match format.extension() {
        Some(ext) => {
            let mut os = chapter_dir.as_os_str().to_os_string();
            os.push(".");
            os.push(ext);
            PathBuf::from(os)
        }
        None => chapter_dir.to_path_buf(),
    }
}

/// Packages all downloaded images in `chapter_dir` into the requested archive/PDF format.
///
/// Writes to a sibling `.part` file first and atomically renames into place before removing
/// the temporary image directory.
pub fn package_chapter(chapter_dir: &Path, format: OutputFormat) -> Result<PathBuf> {
    let Some(ext) = format.extension() else {
        return Ok(chapter_dir.to_path_buf());
    };

    let mut files = collect_sorted_images(chapter_dir)?;
    if files.is_empty() {
        return Ok(chapter_dir.to_path_buf());
    }
    files.sort();

    let final_path = chapter_output_path(chapter_dir, format);
    let mut part_os = final_path.as_os_str().to_os_string();
    part_os.push(".part");
    let part_path = PathBuf::from(part_os);

    let write_res = match format {
        OutputFormat::Folder => unreachable!(),
        OutputFormat::Cbz | OutputFormat::Zip => write_zip(&files, &part_path),
        OutputFormat::SevenZ => write_7z(&files, &part_path),
        OutputFormat::Pdf => write_pdf(&files, &part_path),
    };
    if let Err(e) = write_res {
        let _ = fs::remove_file(&part_path);
        return Err(e);
    }

    // On Windows, rename fails when destination already exists; remove old archive before rename.
    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path).map_err(|e| {
        let _ = fs::remove_file(&part_path);
        DmangaError::Io(e)
    })?;

    // Clean up loose image folder after packaging succeeded.
    if ext != "folder" {
        let _ = fs::remove_dir_all(chapter_dir);
    }
    Ok(final_path)
}

fn collect_sorted_images(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) != Some("part") {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

fn write_zip(files: &[PathBuf], dest: &Path) -> Result<()> {
    let file = File::create(dest)?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

    for path in files {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("page.bin");
        zip.start_file(name, options)
            .map_err(|e| DmangaError::CorruptedArtifact(format!("zip write failed: {e}")))?;
        let bytes = fs::read(path)?;
        zip.write_all(&bytes)?;
    }
    zip.finish()
        .map_err(|e| DmangaError::CorruptedArtifact(format!("zip finish failed: {e}")))?;
    Ok(())
}

fn write_7z(files: &[PathBuf], dest: &Path) -> Result<()> {
    let mut writer = sevenz_rust2::SevenZWriter::create(dest)
        .map_err(|e| DmangaError::CorruptedArtifact(format!("7z create failed: {e}")))?;
    for path in files {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("page.bin")
            .to_string();
        writer
            .push_archive_entry(
                sevenz_rust2::SevenZArchiveEntry::from_path(path, name),
                Some(File::open(path)?),
            )
            .map_err(|e| DmangaError::CorruptedArtifact(format!("7z add entry failed: {e}")))?;
    }
    writer
        .finish()
        .map_err(|e| DmangaError::CorruptedArtifact(format!("7z finish failed: {e}")))?;
    Ok(())
}

fn write_pdf(files: &[PathBuf], dest: &Path) -> Result<()> {
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let page_tree_id = Ref::new(2);
    let mut next_id = 3i32;

    let mut page_ids = Vec::with_capacity(files.len());

    for (idx, path) in files.iter().enumerate() {
        let raw = fs::read(path)?;
        let (jpeg_bytes, width, height) = prepare_pdf_jpeg(&raw)?;

        let page_id = Ref::new(next_id);
        let content_id = Ref::new(next_id + 1);
        let image_id = Ref::new(next_id + 2);
        next_id += 3;
        page_ids.push(page_id);

        let img_name = format!("Im{idx}");
        let w = width as f32;
        let h = height as f32;

        let mut page = pdf.page(page_id);
        page.parent(page_tree_id);
        page.media_box(Rect::new(0.0, 0.0, w, h));
        page.contents(content_id);
        page.resources()
            .x_objects()
            .pair(Name(img_name.as_bytes()), image_id);
        page.finish();

        let mut img_xobj = pdf.image_xobject(image_id, &jpeg_bytes);
        img_xobj.filter(Filter::DctDecode);
        img_xobj.width(width as i32);
        img_xobj.height(height as i32);
        img_xobj.color_space().device_rgb();
        img_xobj.bits_per_component(8);
        img_xobj.finish();

        let mut content = Content::new();
        content.save_state();
        content.transform([w, 0.0, 0.0, h, 0.0, 0.0]);
        content.x_object(Name(img_name.as_bytes()));
        content.restore_state();
        pdf.stream(content_id, &content.finish());
    }

    pdf.pages(page_tree_id)
        .kids(page_ids.iter().copied())
        .count(page_ids.len() as i32);
    pdf.catalog(catalog_id).pages(page_tree_id);

    fs::write(dest, pdf.finish())?;
    Ok(())
}

/// Returns `(rgb_jpeg_bytes, width, height)` for embedding into a PDF `/DCTDecode` image stream.
fn prepare_pdf_jpeg(raw: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(raw)
        .map_err(|e| DmangaError::CorruptedArtifact(format!("PDF image decode failed: {e}")))?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let mut out = Cursor::new(Vec::new());
    rgb.write_to(&mut out, ImgFmt::Jpeg)
        .map_err(|e| DmangaError::CorruptedArtifact(format!("PDF JPEG encode failed: {e}")))?;
    Ok((out.into_inner(), w, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};

    fn sample_png() -> Vec<u8> {
        let img = ImageBuffer::from_pixel(4, 4, Rgb([120u8, 180, 220]));
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, ImgFmt::Png).expect("encode png");
        buf.into_inner()
    }

    #[test]
    fn converts_png_to_jpeg_and_webp() {
        let png = sample_png();
        let (jpg, ext) = convert_image_bytes(png.clone(), "png", ImageFormat::Jpeg).expect("jpg");
        assert_eq!(ext, "jpg");
        assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF]));

        let (webp, ext) = convert_image_bytes(png, "png", ImageFormat::Webp).expect("webp");
        assert_eq!(ext, "webp");
        assert!(webp.starts_with(b"RIFF"));
    }

    #[test]
    fn packages_cbz_7z_and_pdf() {
        let png = sample_png();
        for fmt in [
            OutputFormat::Cbz,
            OutputFormat::Zip,
            OutputFormat::SevenZ,
            OutputFormat::Pdf,
        ] {
            let tmp = tempfile::tempdir().expect("tempdir");
            let ch_dir = tmp.path().join("Ch 1");
            fs::create_dir_all(&ch_dir).expect("mkdir");
            fs::write(ch_dir.join("001.png"), &png).expect("write");

            let out = package_chapter(&ch_dir, fmt).expect("package");
            assert!(out.is_file(), "expected packaged file for {fmt:?}");
            assert!(
                !ch_dir.exists(),
                "temp folder should be removed for {fmt:?}"
            );
            let bytes = fs::read(&out).expect("read out");
            assert!(!bytes.is_empty());
            if fmt == OutputFormat::Pdf {
                assert!(bytes.starts_with(b"%PDF-"));
            }
        }
    }
}
