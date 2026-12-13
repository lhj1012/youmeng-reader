//! 图像解码工具：把磁盘上的 EPUB 插图（PNG/JPEG/GIF/WebP/BMP）解码为 RGBA8，
//! 再转换成 egui 的 `ColorImage` / 纹理用于显示。
//!
//! 内存策略：调用方按“当前页/当前屏”需要才解码并缓存纹理，切页时驱逐旧纹理。

use std::path::Path;

use anyhow::{Context, Result};

/// 解码一张图片为 `(width, height, rgba)`（straight alpha）。
pub fn decode_image_rgba<P: AsRef<Path>>(path: P) -> Result<(u32, u32, Vec<u8>)> {
    let path = path.as_ref();
    let img = image::open(path)
        .with_context(|| format!("打开图片失败: {}", path.display()))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((w, h, rgba.into_raw()))
}

/// 把 RGBA8 转成 egui `ColorImage`。
pub fn color_image_from_rgba(width: u32, height: u32, rgba: &[u8]) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], rgba)
}

/// 从磁盘加载图片并上传为 egui 纹理。返回 `(texture, w, h)`。
pub fn load_image_texture<P: AsRef<Path>>(
    ctx: &egui::Context,
    path: P,
    name: impl Into<String>,
) -> Result<(egui::TextureHandle, u32, u32)> {
    let (w, h, rgba) = decode_image_rgba(&path)?;
    let img = color_image_from_rgba(w, h, &rgba);
    let tex = ctx.load_texture(name, img, egui::TextureOptions::LINEAR);
    Ok((tex, w, h))
}

/// 按目标显示尺寸加载图片：若原图大于 `max_w × max_h`，先等比缩小再上传纹理，
/// 避免把超大原图整份解码并上传成巨大的 GPU 纹理（书架封面 / EPUB 插图尤其明显）。
pub fn load_image_texture_scaled<P: AsRef<Path>>(
    ctx: &egui::Context,
    path: P,
    name: impl Into<String>,
    max_w: f32,
    max_h: f32,
) -> Result<(egui::TextureHandle, u32, u32)> {
    let path = path.as_ref();
    let mut img = image::open(path)
        .with_context(|| format!("打开图片失败: {}", path.display()))?;
    let (w0, h0) = (img.width(), img.height());
    let max_w = max_w.max(1.0).round() as u32;
    let max_h = max_h.max(1.0).round() as u32;
    if w0 > max_w || h0 > max_h {
        // resize 会保持宽高比，结果落在 max_w × max_h 之内。
        img = img.resize(max_w, max_h, image::imageops::FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let teximg =
        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba.into_raw());
    let tex = ctx.load_texture(name, teximg, egui::TextureOptions::LINEAR);
    Ok((tex, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1x1 RGB 红色 PNG（69 字节）。
    const TINY_PNG: [u8; 69] = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8,
        2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 184, 163, 161,
        1, 0, 3, 16, 1, 45, 46, 142, 37, 218, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    #[test]
    fn decodes_png_bytes_to_nonempty_rgba() {
        // 写临时 PNG，走与生产一致的磁盘解码路径。
        let path = std::env::temp_dir().join(format!("youmeng_img_{}.png", std::process::id()));
        std::fs::write(&path, &TINY_PNG).unwrap();
        let (w, h, rgba) = decode_image_rgba(&path).unwrap();
        assert_eq!((w, h), (1, 1));
        assert_eq!(rgba.len(), 4, "RGBA 应为 w*h*4");
        assert_eq!(&rgba[..3], &[220, 40, 40], "应为红色像素");
        let img = color_image_from_rgba(w, h, &rgba);
        assert_eq!(img.size, [1, 1]);
        assert!(!img.pixels.is_empty(), "ColorImage 像素不应为空");
        let _ = std::fs::remove_file(&path);
    }
}
