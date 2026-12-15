//! Coordinator-owned whole-page raster extraction for agent automation.
use mupdf::{Colorspace, Matrix, pdf::PdfDocument};
use viewer_core::PixelTile;

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn rotate_rgba(
    width: u32,
    height: u32,
    rgba: &[u8],
    rotation: u16,
) -> (u32, u32, Vec<u8>) {
    let (out_width, out_height) = if matches!(rotation, 90 | 270) {
        (height, width)
    } else {
        (width, height)
    };
    let mut out = vec![0; rgba.len()];
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = match rotation {
                90 => (height - 1 - y, x),
                180 => (width - 1 - x, height - 1 - y),
                270 => (y, width - 1 - x),
                _ => (x, y),
            };
            let source = ((y * width + x) * 4) as usize;
            let target = ((dy * out_width + dx) * 4) as usize;
            out[target..target + 4].copy_from_slice(&rgba[source..source + 4]);
        }
    }
    (out_width, out_height, out)
}

pub(crate) fn render_page(
    doc: &PdfDocument,
    page: usize,
    scale_milli: u32,
    rotation: u16,
) -> Result<PixelTile, String> {
    if scale_milli == 0 {
        return Err("Page raster scale must be non-zero".into());
    }
    if !matches!(rotation, 0 | 90 | 180 | 270) {
        return Err("Page raster rotation must be 0, 90, 180, or 270 degrees".into());
    }
    let pages = doc.page_count().map_err(err)?;
    if page >= pages as usize {
        return Err("Page is outside the document".into());
    }
    let native = doc.load_page(page as i32).map_err(err)?;
    let bounds = native.bounds().map_err(err)?;
    let scale = scale_milli as f32 / crate::constants::SCALE_MILLI_FACTOR;
    let width = (bounds.width() * scale).ceil();
    let height = (bounds.height() * scale).ceil();
    if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return Err("Page raster dimensions are invalid".into());
    }
    let (out_width, out_height) = if matches!(rotation, 90 | 270) {
        (height as u64, width as u64)
    } else {
        (width as u64, height as u64)
    };
    let pixels = out_width
        .checked_mul(out_height)
        .ok_or("Page raster dimensions exceed the 18,000,000 pixel or 8,192 dimension limit")?;
    if out_width.max(out_height) > crate::constants::DETECTION_MAX_DIMENSION as u64
        || pixels as f64 > crate::constants::DETECTION_MAX_PIXELS
    {
        return Err(
            "Page raster dimensions exceed the 18,000,000 pixel or 8,192 dimension limit".into(),
        );
    }
    let pixmap = native
        .to_pixmap(
            &Matrix::new_scale(scale, scale),
            &Colorspace::device_rgb(),
            false,
            true,
        )
        .map_err(err)?;
    let width = width as u32;
    let height = height as u32;
    if pixmap.width() as u32 != width || pixmap.height() as u32 != height {
        return Err("Rendered page dimensions did not match the requested raster".into());
    }
    let stride = pixmap.stride() as usize;
    let samples = pixmap.samples();
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height as usize {
        let row = &samples[y * stride..][..width as usize * 3];
        for pixel in row.as_chunks::<3>().0 {
            rgba.extend_from_slice(&[
                pixel[0],
                pixel[1],
                pixel[2],
                crate::constants::ALPHA_OPAQUE,
            ]);
        }
    }
    let (width, height, rgba) = rotate_rgba(width, height, &rgba, rotation);
    Ok(PixelTile {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::rotate_rgba;

    #[test]
    fn clockwise_rotation_swaps_dimensions() {
        let rgba = vec![
            1, 0, 0, 255, 2, 0, 0, 255, // first row
            3, 0, 0, 255, 4, 0, 0, 255, // second row
        ];
        let (width, height, rotated) = rotate_rgba(2, 2, &rgba, 90);
        assert_eq!((width, height), (2, 2));
        assert_eq!(&rotated[0..4], &[3, 0, 0, 255]);
        assert_eq!(&rotated[4..8], &[1, 0, 0, 255]);
    }
}
