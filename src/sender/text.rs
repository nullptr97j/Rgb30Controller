use std::collections::HashMap;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use anyhow::{Context, Result};

pub struct TextRenderer {
    font: FontVec,
}

pub struct TextBitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>, // RGBA
}

impl TextRenderer {
    pub fn from_bytes(font_data: &[u8]) -> Result<Self> {
        let font = FontVec::try_from_vec(font_data.to_vec())
            .context("Failed to parse embedded TTF")?;
        Ok(Self { font })
    }

    pub fn render(
        &self,
        ch: char,
        size_px: f32,
        color: (u8, u8, u8),
    ) -> Option<TextBitmap> {
        let scale = PxScale::from(size_px);
        let scaled = self.font.as_scaled(scale);

        // Measure advance width and lay out glyphs
        let mut total_width = 0.0f32;
        let id = self.font.glyph_id(ch);
        let glyph = id.with_scale_and_position(scale, point(total_width, 0.0));
        total_width += scaled.h_advance(id);

        let ascent = scaled.ascent();
        let descent = scaled.descent();
        let width = total_width.ceil() as u32;
        let height = (ascent - descent).ceil() as u32;

        let mut pixels = vec![0u8; (width * height * 4) as usize];

        let Some(outlined) = self.font.outline_glyph(glyph) else {
            return None;
        };
        let bounds = outlined.px_bounds();
        outlined.draw(|gx, gy, coverage| {
            let px = bounds.min.x as i32 + gx as i32;
            let py = bounds.min.y as i32 + gy as i32 + ascent as i32;
            if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 {
                return;
            }
            let idx = ((py as u32 * width + px as u32) * 4) as usize;
            pixels[idx] = color.0;
            pixels[idx + 1] = color.1;
            pixels[idx + 2] = color.2;
            pixels[idx + 3] = (coverage * 255.0) as u8;
        });

        Some(TextBitmap { width, height, pixels })
    }
}