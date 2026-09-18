use std::collections::HashMap;

use anyhow::Context;

use crate::back::text::{TextBitmap, TextRenderer};

// --- Framebuffer display -----------------------------------------------
pub struct Framebuffer {
    inner: framebuffer::Framebuffer,
    width: usize,
    height: usize,

    font_chars: Option<HashMap<char, TextBitmap>>,
}

fn read_u32(path: &str) -> anyhow::Result<u32> {
    let s = std::fs::read_to_string(path).with_context(|| format!("Failed to read {}", path))?;
    s.trim()
        .parse::<u32>()
        .with_context(|| format!("Failed to parse '{}'", s.trim()))
}

const CHARACTERS: &str =
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789;:_[]*+-/!?=()#\"$%&|<>,{}";

impl Framebuffer {
    pub fn open() -> anyhow::Result<Self> {
        eprintln!("[fb] attempting to open framebuffer");

        let inner = framebuffer::Framebuffer::new("/dev/fb0").context(
            "Failed to open /dev/fb0 — is this running on a console, not under X/Wayland?",
        )?;

        let width = inner.var_screen_info.xres as usize;
        let height = inner.var_screen_info.yres as usize;

        eprintln!(
            "[fb] framebuffer opened (sysfs dims): {}x{}, bbp: {}",
            width, height, inner.var_screen_info.bits_per_pixel
        );

        let font_renderer =
            TextRenderer::from_bytes(include_bytes!("../../assets/TerminalLandMono-Bold.ttf"));
        let font_chars = match font_renderer {
            Ok(font_renderer) => {
                let mut font_chars = HashMap::new();
                for character in CHARACTERS.chars() {
                    if let Some(rendered_char) =
                        font_renderer.render(character, 36.0, (255, 255, 255))
                    {
                        font_chars.insert(character, rendered_char);
                    } else {
                        eprintln!(
                            "Error loading character '{}', it will not be rendered",
                            character
                        );
                    }
                }
                Some(font_chars)
            }
            Err(err) => {
                eprintln!(
                    "Error loading font: ({}), fallbacking to no text rendering",
                    err
                );
                None
            }
        };

        Ok(Self {
            inner,
            width,
            height,
            font_chars,
        })
    }

    pub fn draw_rect(
        &mut self,
        dst_x: i32,
        dst_y: i32,
        width: u16,
        height: u16,
        color: (u8, u8, u8),
    ) -> bool {
        // Clip the destination rectangle against the framebuffer.
        // Use signed math so negative dst_x/dst_y clip correctly.
        let x_start = dst_x.max(0) as usize;
        let y_start = dst_y.max(0) as usize;
        let x_end = (dst_x + width as i32).min(self.width as i32).max(0) as usize;
        let y_end = (dst_y + height as i32).min(self.height as i32).max(0) as usize;

        let line_length = self.inner.fix_screen_info.line_length as usize;

        if x_start >= x_end || y_start >= y_end {
            return false;
        }

        let fb = &mut self.inner.frame;
        for y in y_start..y_end {
            // Destination row offset within the framebuffer.
            let dst_row = y * line_length;

            for x in x_start..x_end {
                let d = dst_row + x * 4;

                // Source is R,G,B. Destination for XRGB8888 in memory is B,G,R,X.
                fb[d] = color.2; // B
                fb[d + 1] = color.1; // G
                fb[d + 2] = color.0; // R
                fb[d + 3] = 255; // X / alpha — leave 0 for XRGB8888
            }
        }
        true
    }

    pub fn blit(&mut self, dst_x: i32, dst_y: i32, img: &[u8], img_w: usize, img_h: usize) -> bool {
        let img_stride = img_w * 4;

        let x_start = dst_x.max(0) as usize;
        let y_start = dst_y.max(0) as usize;
        let x_end = (dst_x + img_w as i32).min(self.width as i32).max(0) as usize;
        let y_end = (dst_y + img_h as i32).min(self.height as i32).max(0) as usize;
        if x_start >= x_end || y_start >= y_end {
            return false;
        }

        let line_length = self.inner.fix_screen_info.line_length as usize;

        let fb = &mut self.inner.frame;
        for y in y_start..y_end {
            let src_y = (y as i32 - dst_y) as usize;
            let src_row = src_y * img_stride;
            let dst_row = y * line_length;

            for x in x_start..x_end {
                let src_x = (x as i32 - dst_x) as usize;
                let s = src_row + src_x * 4;
                let d = dst_row + x * 4;

                let sr = img[s] as u32;
                let sg = img[s + 1] as u32;
                let sb = img[s + 2] as u32;
                let sa = img[s + 3] as u32;

                // Fast paths for fully transparent / fully opaque.
                if sa == 0 {
                    continue; // leave destination untouched
                }
                if sa == 255 {
                    fb[d] = sb as u8;
                    fb[d + 1] = sg as u8;
                    fb[d + 2] = sr as u8;
                    fb[d + 3] = 0;
                    continue;
                }

                // Read destination (memory order B,G,R,X).
                let db = fb[d] as u32;
                let dg = fb[d + 1] as u32;
                let dr = fb[d + 2] as u32;

                // out = src * a + dst * (1 - a),  with a in [0,255].
                // Add 127 for rounding, then divide by 255.
                let inv = 255 - sa;
                let or = (sr * sa + dr * inv + 127) / 255;
                let og = (sg * sa + dg * inv + 127) / 255;
                let ob = (sb * sa + db * inv + 127) / 255;

                fb[d] = ob as u8;
                fb[d + 1] = og as u8;
                fb[d + 2] = or as u8;
                fb[d + 3] = 0;
            }
        }
        true
    }

    pub fn draw_text(&mut self, label: &str, mut x: i32, y: i32) {
        if let Some(font_chars) = self.font_chars.take() {
            for ch in label.chars() {
                if let Some(ch) = font_chars.get(&ch) {
                    self.blit(
                        x,
                        y,
                        &ch.pixels,
                        ch.width as _,
                        ch.height as _
                    );
                    x += ch.width as i32 + 2;
                }
            }
            self.font_chars = Some(font_chars);
        }
    }

    fn calculate_text_width(&self, label: &str) -> i32 {
        let mut width = 0i32;

        if let Some(font_chars) = &self.font_chars {
            for ch in label.chars() {
                if let Some(ch) = font_chars.get(&ch) {
                    width += ch.width as i32 + 2;
                }
            }

            if width > 0 {
                width -= 2;
            }
        }

        width
    }

    pub fn draw_status(&mut self, r: u8, g: u8, b: u8, label: &str) -> anyhow::Result<()> {
        self.clear();

        let center_x = self.width as i32 / 2;
        let center_y = self.height as i32 / 2;

        let text_width = self.calculate_text_width(label);

        self.draw_text(label, center_x - text_width / 2, center_y - 70);
        self.draw_rect(center_x-32, center_y+32, 64, 64, (r, g, b));
        Ok(())
    }

    pub fn clear(&mut self) {
        self.inner.frame.fill(0);
    }
}
