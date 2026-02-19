#[derive(Clone)]
pub enum PixelFormat {
    Rgba,
    Uyvy,
    Bgra, // Added for compatibility with some capture sources
}

#[derive(Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub data: Vec<u8>,
}

impl VideoFrame {
    pub fn new_black(width: u32, height: u32, format: PixelFormat) -> Self {
        let bpp = match format {
            PixelFormat::Rgba | PixelFormat::Bgra => 4,
            PixelFormat::Uyvy => 2,
        };
        let size = (width * height * bpp) as usize;
        Self {
            width,
            height,
            format,
            data: vec![0; size],
        }
    }

    /// Convert to RGBA (for Slint/Display) - OLD METHOD (Fallback)
    pub fn to_rgba8(&self) -> Vec<u8> {
        match self.format {
            PixelFormat::Rgba => self.data.clone(),
            PixelFormat::Bgra => {
                let mut rgba = Vec::with_capacity(self.data.len());
                for chunk in self.data.chunks_exact(4) {
                    rgba.push(chunk[2]); // R
                    rgba.push(chunk[1]); // G
                    rgba.push(chunk[0]); // B
                    rgba.push(chunk[3]); // A
                }
                rgba
            }
            PixelFormat::Uyvy => {
                let mut rgba = Vec::with_capacity((self.width * self.height * 4) as usize);
                for chunk in self.data.chunks_exact(4) {
                    // UYVY: [U0, Y0, V0, Y1]
                    let u = chunk[0] as f32 - 128.0;
                    let y0 = chunk[1] as f32;
                    let v = chunk[2] as f32 - 128.0;
                    let y1 = chunk[3] as f32;

                    let r_off = 1.402 * v;
                    let g_off = -0.344136 * u - 0.714136 * v;
                    let b_off = 1.772 * u;

                    // Pixel 0
                    rgba.push((y0 + r_off).clamp(0.0, 255.0) as u8);
                    rgba.push((y0 + g_off).clamp(0.0, 255.0) as u8);
                    rgba.push((y0 + b_off).clamp(0.0, 255.0) as u8);
                    rgba.push(255);

                    // Pixel 1
                    rgba.push((y1 + r_off).clamp(0.0, 255.0) as u8);
                    rgba.push((y1 + g_off).clamp(0.0, 255.0) as u8);
                    rgba.push((y1 + b_off).clamp(0.0, 255.0) as u8);
                    rgba.push(255);
                }
                rgba
            }
        }
    }

    /// Basic alpha blending of an overlay onto this frame
    pub fn blend_overlay(&mut self, overlay: &VideoFrame) {
        if self.width != overlay.width || self.height != overlay.height {
            return;
        }
        
        // This handles blending regardless of BGRA/RGBA as long as they are 4-byte
        let overlay_data = if matches!(overlay.format, PixelFormat::Bgra) {
            // If overlay is BGRA, we swap BR for the blender if the destination is RGBA
            // For now, let's assume destination is ALWAYS RGBA for composition
            overlay.to_rgba8()
        } else {
            overlay.data.clone()
        };

        for (s_pixel, o_pixel) in self.data.chunks_exact_mut(4).zip(overlay_data.chunks_exact(4)) {
            let alpha = o_pixel[3] as f32 / 255.0;
            if alpha < 0.01 { continue; } // Skip transparent
            
            let inv_alpha = 1.0 - alpha;
            s_pixel[0] = (o_pixel[0] as f32 * alpha + s_pixel[0] as f32 * inv_alpha) as u8;
            s_pixel[1] = (o_pixel[1] as f32 * alpha + s_pixel[1] as f32 * inv_alpha) as u8;
            s_pixel[2] = (o_pixel[2] as f32 * alpha + s_pixel[2] as f32 * inv_alpha) as u8;
            s_pixel[3] = 255; 
        }
    }
}
