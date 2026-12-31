use crate::{lease::Lease, mcp::Engine};
use anyhow::{Context, Result, ensure};
use image::{
    Delay, DynamicImage, Frame, ImageFormat, ImageReader, Limits,
    codecs::gif::{GifEncoder, Repeat},
    imageops::FilterType,
};
use serde::Deserialize;
use std::{io::Cursor, path::Path, time::Duration};
use tempfile::NamedTempFile;
use tokio::time::{Instant, sleep_until};

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Region {
    pub fn validate(self) -> Result<()> {
        ensure!(
            self.width > 0
                && self.height > 0
                && self
                    .x
                    .checked_add(self.width)
                    .is_some_and(|edge| edge <= 8192)
                && self
                    .y
                    .checked_add(self.height)
                    .is_some_and(|edge| edge <= 8192),
            "use a positive pixel rectangle within the screen"
        );
        Ok(())
    }
}

fn decode(png: &[u8]) -> Result<DynamicImage> {
    let mut reader = ImageReader::with_format(Cursor::new(png), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?)
}

pub fn crop(png: &[u8], region: Region) -> Result<Vec<u8>> {
    region.validate()?;
    let image = decode(png)?;
    ensure!(
        region.x + region.width <= image.width() && region.y + region.height <= image.height(),
        "the requested rectangle is outside the current screen"
    );
    let mut output = Cursor::new(Vec::new());
    image
        .crop_imm(region.x, region.y, region.width, region.height)
        .write_to(&mut output, ImageFormat::Png)?;
    Ok(output.into_inner())
}

pub async fn record(
    engine: &mut Engine,
    path: &Path,
    seconds: u64,
    fps: u8,
    width: u32,
) -> Result<()> {
    ensure!(
        path.extension().is_some_and(|extension| extension == "gif"),
        "choose a .gif output file"
    );
    ensure!(
        path.symlink_metadata().is_err(),
        "the output file already exists"
    );
    let parent = path
        .parent()
        .filter(|part| !part.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = NamedTempFile::new_in(parent).context("create a private GIF file")?;
    let _lease = Lease::acquire()?;
    let mut encoder = GifEncoder::new_with_speed(file.as_file_mut(), 10);
    encoder.set_repeat(Repeat::Infinite)?;
    let interval = Duration::from_millis(1000 / u64::from(fps));
    let start = Instant::now();
    let until = start + Duration::from_secs(seconds);
    let mut next = start;
    let mut pending = None;
    let mut size = None;
    loop {
        if next >= until {
            break;
        }
        sleep_until(next).await;
        let (png, source_width, source_height) = engine.screen_frame().await?;
        let dims = (source_width, source_height);
        ensure!(
            size.is_none_or(|old| old == dims),
            "the screen orientation changed while recording"
        );
        size = Some(dims);
        let time = Instant::now();
        let frame = decode(&png)?
            .resize(width, 1000, FilterType::Triangle)
            .into_rgba8();
        if let Some((previous, recorded_at)) = pending.replace((frame, time)) {
            encode_frame(&mut encoder, previous, time - recorded_at)?;
        }
        next = (next + interval).max(Instant::now());
    }
    let (last, recorded_at) = pending.context("no screen frames were captured")?;
    encode_frame(
        &mut encoder,
        last,
        until.saturating_duration_since(recorded_at).max(interval),
    )?;
    drop(encoder);
    file.as_file().sync_all()?;
    file.persist_noclobber(path).context("save the new GIF")?;
    Ok(())
}

fn encode_frame<W: std::io::Write>(
    encoder: &mut GifEncoder<W>,
    frame: image::RgbaImage,
    delay: Duration,
) -> Result<()> {
    let millis = delay.as_millis().clamp(10, 65_000) as u32;
    encoder.encode_frame(Frame::from_parts(
        frame,
        0,
        0,
        Delay::from_numer_denom_ms(millis, 1),
    ))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_selects_only_the_requested_pixels() -> Result<()> {
        let mut source = Cursor::new(Vec::new());
        let frame =
            image::RgbaImage::from_fn(3, 2, |x, _| image::Rgba([(x * 10) as u8, 20, 30, 255]));
        DynamicImage::ImageRgba8(frame).write_to(&mut source, ImageFormat::Png)?;
        let cropped = crop(
            source.get_ref(),
            Region {
                x: 1,
                y: 0,
                width: 2,
                height: 2,
            },
        )?;
        let result = decode(&cropped)?.into_rgba8();
        assert_eq!(result.dimensions(), (2, 2));
        assert_eq!(result.get_pixel(0, 0).0, [10, 20, 30, 255]);
        assert!(
            crop(
                source.get_ref(),
                Region {
                    x: 2,
                    y: 0,
                    width: 2,
                    height: 2
                }
            )
            .is_err()
        );
        Ok(())
    }
}
