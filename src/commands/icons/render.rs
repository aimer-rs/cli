//! Decoding the source image and rendering it at the sizes a platform needs.

use anyhow::{Context, bail};
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::codecs::png::PngEncoder;
use image::imageops::{self, FilterType};
use image::{ExtendedColorType, ImageEncoder, ImageFormat, RgbaImage};

use super::layout::Format;

/// The decoded source image: always a square.
pub(super) struct Source {
    image: RgbaImage,
}

impl Source {
    /// Decode a PNG, rejecting an image that is not square, because squeezing it
    /// into a square icon would distort it.
    pub fn decode(bytes: &[u8]) -> anyhow::Result<Self> {
        let image = image::load_from_memory_with_format(bytes, ImageFormat::Png)
            .context("the icon source is not a readable PNG")?
            .to_rgba8();
        let (width, height) = image.dimensions();
        if width != height {
            bail!("the icon source is {width}×{height}, but an icon must be square");
        }
        if width == 0 {
            bail!("the icon source is empty");
        }
        Ok(Self { image })
    }

    /// Whether any pixel is not fully opaque.
    pub fn has_transparency(&self) -> bool {
        self.image.pixels().any(|pixel| pixel.0[3] < u8::MAX)
    }

    /// Pixels per side.
    pub fn size(&self) -> u32 {
        self.image.width()
    }

    /// The encoded bytes of one generated file.
    pub fn render(&self, format: Format) -> anyhow::Result<Vec<u8>> {
        match format {
            Format::Png(size) => encode_png(&self.scaled(size)),
            Format::Ico(sizes) => {
                let frames = sizes
                    .iter()
                    .map(|&size| {
                        let scaled = self.scaled(size);
                        IcoFrame::as_png(scaled.as_raw(), size, size, ExtendedColorType::Rgba8)
                            .with_context(|| format!("encoding the {size}px icon frame"))
                    })
                    .collect::<anyhow::Result<Vec<_>>>()?;
                let mut out = Vec::new();
                IcoEncoder::new(&mut out)
                    .encode_images(&frames)
                    .context("encoding the ICO")?;
                Ok(out)
            }
        }
    }

    fn scaled(&self, size: u32) -> RgbaImage {
        if size == self.size() {
            self.image.clone()
        } else {
            imageops::resize(&self.image, size, size, FilterType::Lanczos3)
        }
    }
}

fn encode_png(image: &RgbaImage) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            ExtendedColorType::Rgba8,
        )
        .context("encoding a PNG icon")?;
    Ok(out)
}
