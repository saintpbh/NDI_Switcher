#[derive(Clone, PartialEq, Debug)]
pub enum PixelFormat {
    Rgba,
    Uyvy,
    Bgra, // Added for compatibility with some capture sources
    P216, // NDI 10-bit (4:2:2)
}

#[derive(Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub data: PooledBuffer,
    pub timestamp: i64, // NDI 100ns units timestamp
}

/// A wrapper around Vec<u8> that returns itself to the GLOBAL_BUFFER_POOL when dropped
pub struct PooledBuffer(pub Vec<u8>);

impl PooledBuffer {
    pub fn new(size: usize) -> Self {
        Self(GLOBAL_BUFFER_POOL.acquire(size))
    }
}

impl std::ops::Deref for PooledBuffer {
    type Target = [u8];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for PooledBuffer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Clone for PooledBuffer {
    fn clone(&self) -> Self {
        // Clones still need a new buffer from the pool to be "pooled"
        let mut new_buf = Self::new(self.0.len());
        new_buf.0.copy_from_slice(&self.0);
        new_buf
    }
}

impl Drop for PooledBuffer {
    fn drop(&mut self) {
        let buf = std::mem::take(&mut self.0);
        if !buf.is_empty() {
            GLOBAL_BUFFER_POOL.release(buf);
        }
    }
}

/// A simple pool to reuse Vec<u8> buffers and avoid allocations
pub struct BufferPool {
    pool: std::sync::Mutex<Vec<Vec<u8>>>,
    capacity: usize,
}

impl BufferPool {
    pub fn new(capacity: usize) -> Self {
        Self {
            pool: std::sync::Mutex::new(Vec::with_capacity(capacity)),
            capacity,
        }
    }

    pub fn acquire(&self, size: usize) -> Vec<u8> {
        let mut pool = self.pool.lock().unwrap();
        if let Some(mut buf) = pool.pop() {
            if buf.len() != size {
                buf.resize(size, 0);
            }
            buf
        } else {
            vec![0u8; size]
        }
    }

    pub fn release(&self, buf: Vec<u8>) {
        if buf.is_empty() { return; }
        let mut pool = self.pool.lock().unwrap();
        if pool.len() < self.capacity {
            pool.push(buf);
        }
    }
}

lazy_static::lazy_static! {
    pub static ref GLOBAL_BUFFER_POOL: BufferPool = BufferPool::new(64);
}

impl VideoFrame {
    pub fn new_black(width: u32, height: u32, format: PixelFormat) -> Self {
        let bpp = match format {
            PixelFormat::Rgba | PixelFormat::Bgra | PixelFormat::P216 => 4,
            PixelFormat::Uyvy => 2,
        };
        let size = (width * height * bpp) as usize;
        Self {
            width,
            height,
            format,
            data: PooledBuffer::new(size),
            timestamp: 0,
        }
    }

    /// Convert to RGBA (for Slint/Display) - OLD METHOD (Fallback)
    pub fn to_rgba8(&self) -> PooledBuffer {
        match self.format {
            PixelFormat::Rgba => self.data.clone(),
            PixelFormat::Bgra => {
                let mut rgba = PooledBuffer::new(self.data.len());
                for (chunk, out_chunk) in self.data.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
                    out_chunk[0] = chunk[2]; // R
                    out_chunk[1] = chunk[1]; // G
                    out_chunk[2] = chunk[0]; // B
                    out_chunk[3] = chunk[3]; // A
                }
                rgba
            }
            PixelFormat::Uyvy => {
                let mut rgba = PooledBuffer::new((self.width * self.height * 4) as usize);
                for (chunk, out_chunks) in self.data.chunks_exact(4).zip(rgba.chunks_exact_mut(8)) {
                    // UYVY: [U0, Y0, V0, Y1]
                    let u = chunk[0] as i32 - 128;
                    let y0 = chunk[1] as i32;
                    let v = chunk[2] as i32 - 128;
                    let y1 = chunk[3] as i32;

                    let r_off = (179 * v) >> 7;
                    let g_off = (-44 * u - 91 * v) >> 7;
                    let b_off = (227 * u) >> 7;

                    // Pixel 0
                    out_chunks[0] = (y0 + r_off).clamp(0, 255) as u8;
                    out_chunks[1] = (y0 + g_off).clamp(0, 255) as u8;
                    out_chunks[2] = (y0 + b_off).clamp(0, 255) as u8;
                    out_chunks[3] = 255;

                    // Pixel 1
                    out_chunks[4] = (y1 + r_off).clamp(0, 255) as u8;
                    out_chunks[5] = (y1 + g_off).clamp(0, 255) as u8;
                    out_chunks[6] = (y1 + b_off).clamp(0, 255) as u8;
                    out_chunks[7] = 255;
                }
                rgba
            }
            PixelFormat::P216 => {
                let mut rgba = PooledBuffer::new((self.width * self.height * 4) as usize);
                let y_plane_size = (self.width * self.height) as usize;
                let u16_data: &[u16] = unsafe {
                    std::slice::from_raw_parts(self.data.as_ptr() as *const u16, self.data.len() / 2)
                };

                for y in 0..self.height as usize {
                    for x in 0..(self.width as usize / 2) {
                        let y_idx0 = y * self.width as usize + x * 2;
                        let y_idx1 = y_idx0 + 1;
                        let _uv_idx = y_plane_size + (y * (self.width as usize / 2) + x);

                        // Downsample high 8 bits for UI display compatibility
                        let Y0 = (u16_data[y_idx0] >> 8) as i32;
                        let Y1 = (u16_data[y_idx1] >> 8) as i32;
                        // For semi-planar P216, U and V are interleaved after all Ys
                        // Standard P216: Y0, Y1, ... followed by U0, V0, U1, V1...
                        let U = (u16_data[y_plane_size + x*2] >> 8) as i32 - 128;
                        let V = (u16_data[y_plane_size + x*2 + 1] >> 8) as i32 - 128;

                        let r_off = (179 * V) >> 7;
                        let g_off = (-44 * U - 91 * V) >> 7;
                        let b_off = (227 * U) >> 7;

                        let out_idx0 = y_idx0 * 4;
                        rgba[out_idx0] = (Y0 + r_off).clamp(0, 255) as u8;
                        rgba[out_idx0+1] = (Y0 + g_off).clamp(0, 255) as u8;
                        rgba[out_idx0+2] = (Y0 + b_off).clamp(0, 255) as u8;
                        rgba[out_idx0+3] = 255;

                        let out_idx1 = y_idx1 * 4;
                        rgba[out_idx1] = (Y1 + r_off).clamp(0, 255) as u8;
                        rgba[out_idx1+1] = (Y1 + g_off).clamp(0, 255) as u8;
                        rgba[out_idx1+2] = (Y1 + b_off).clamp(0, 255) as u8;
                        rgba[out_idx1+3] = 255;
                    }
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
        
        // This handles blending regardless of BGRA/RGBA/P216 as long as they are converted for blending
        let overlay_rgba = if matches!(overlay.format, PixelFormat::Bgra | PixelFormat::P216) {
            overlay.to_rgba8()
        } else {
            overlay.data.clone()
        };

        for (s_pixel, o_pixel) in self.data.chunks_exact_mut(4).zip(overlay_rgba.chunks_exact(4)) {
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
