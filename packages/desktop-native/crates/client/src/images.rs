//! Local composer images. The protocol's inline `images` field is supported by
//! both older hosts and current hosts, and keeps this client independent of the
//! optional binary file-transfer capability.
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use paseo_native_protocol::{Value, json};
use serde::{Deserialize, Serialize};
use std::{
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

pub const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_IMAGES: usize = 10;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ComposerImage {
    pub id: String,
    pub path: PathBuf,
    pub size: usize,
}
pub fn read_bounded(path: &Path) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path).context("无法读取图片")?;
    ensure!(
        file.metadata()?.len() <= MAX_IMAGE_BYTES as u64,
        "图片不能超过 20 MB"
    );
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_IMAGE_BYTES, "图片不能超过 20 MB");
    Ok(bytes)
}
pub fn import_image(bytes: &[u8], directory: &Path) -> Result<ComposerImage> {
    ensure!(bytes.len() <= MAX_IMAGE_BYTES, "图片不能超过 20 MB");
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .context("无法读取图片，请使用截图、PNG、JPEG 或 WebP")?;
    ensure!(
        u64::from(image.width()) * u64::from(image.height()) <= 32_000_000,
        "图片尺寸过大"
    );
    // Screenshots may be CF_DIB/BMP; normalize to PNG for vision providers.
    let mut output = Cursor::new(Vec::new());
    image.write_to(&mut output, image::ImageFormat::Png)?;
    let bytes = output.into_inner();
    ensure!(bytes.len() <= MAX_IMAGE_BYTES, "转换后的图片不能超过 20 MB");
    std::fs::create_dir_all(directory)?;
    let id = uuid::Uuid::new_v4().to_string();
    let path = directory.join(format!("{id}.png"));
    std::fs::write(&path, &bytes)?;
    Ok(ComposerImage {
        id,
        path,
        size: bytes.len(),
    })
}
pub fn validate_batch(images: &[ComposerImage]) -> Result<()> {
    ensure!(images.len() <= MAX_IMAGES, "每条消息最多添加 10 张图片");
    ensure!(
        images
            .iter()
            .try_fold(0usize, |n, i| n.checked_add(i.size))
            .is_some_and(|n| n <= MAX_IMAGE_BYTES),
        "每条消息的图片总大小不能超过 20 MB"
    );
    Ok(())
}
pub fn read_batch(images: &[ComposerImage]) -> Result<Vec<Vec<u8>>> {
    validate_batch(images)?;
    let mut total = 0;
    images
        .iter()
        .map(|image| {
            let bytes = read_bounded(&image.path).context("附件丢失，请移除后重新粘贴图片")?;
            total += bytes.len();
            ensure!(total <= MAX_IMAGE_BYTES, "图片总大小不能超过 20 MB");
            ensure!(
                bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "图片附件格式错误，请重新添加"
            );
            Ok(bytes)
        })
        .collect()
}
pub fn encode(images: &[ComposerImage]) -> Result<Vec<Value>> {
    Ok(read_batch(images)?
        .into_iter()
        .map(|bytes| json!({"data":STANDARD.encode(bytes),"mimeType":"image/png"}))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_bitmap_normalizes_to_png_and_missing_or_oversized_batches_fail() {
        let dir = std::env::temp_dir().join(format!("paseo-image-test-{}", uuid::Uuid::new_v4()));
        let image = image::DynamicImage::new_rgb8(3, 2);
        let mut bmp = Cursor::new(Vec::new());
        image.write_to(&mut bmp, image::ImageFormat::Bmp).unwrap();
        let attachment = import_image(bmp.get_ref(), &dir).unwrap();
        let wire = encode(std::slice::from_ref(&attachment)).unwrap();
        let png = STANDARD.decode(wire[0]["data"].as_str().unwrap()).unwrap();
        assert_eq!(image::load_from_memory(&png).unwrap().width(), 3);
        assert_eq!(wire[0]["mimeType"], "image/png");
        assert!(validate_batch(&vec![attachment.clone(); 11]).is_err());
        assert!(import_image(b"invalid", &dir).is_err());
        std::fs::remove_file(&attachment.path).unwrap();
        assert!(encode(&[attachment]).is_err());
        std::fs::remove_dir(&dir).unwrap();
    }
}
