use crate::core::frame::{VideoFrame, PixelFormat};
use std::sync::Arc;

pub struct Compositor {
    pub pgm_frame: Arc<VideoFrame>,
    pub pvw_frame: Arc<VideoFrame>,
    pub overlay_frame: Option<Arc<VideoFrame>>,
}

impl Compositor {
    pub fn new() -> Self {
        let black = Arc::new(VideoFrame::new_black(1920, 1080, PixelFormat::Rgba));
        Self {
            pgm_frame: black.clone(),
            pvw_frame: black,
            overlay_frame: None,
        }
    }

    /// Compose the final PGM and PVW frames
    pub fn compose(&mut self, base_pgm: Arc<VideoFrame>, base_pvw: Arc<VideoFrame>) {
        // If no overlay, we can just share the Arcs directly (zero copy)
        if self.overlay_frame.is_none() {
            self.pgm_frame = base_pgm;
            self.pvw_frame = base_pvw;
        } else {
            // When an overlay is active, we need to blend. 
            // Blending currently requires RGBA destination.
            let mut pgm = if matches!(base_pgm.format, PixelFormat::Rgba) {
                (*base_pgm).clone()
            } else {
                VideoFrame {
                    width: base_pgm.width,
                    height: base_pgm.height,
                    format: PixelFormat::Rgba,
                    data: base_pgm.to_rgba8(),
                    timestamp: base_pgm.timestamp,
                }
            };

            let mut pvw = if matches!(base_pvw.format, PixelFormat::Rgba) {
                (*base_pvw).clone()
            } else {
                VideoFrame {
                    width: base_pvw.width,
                    height: base_pvw.height,
                    format: PixelFormat::Rgba,
                    data: base_pvw.to_rgba8(),
                    timestamp: base_pvw.timestamp,
                }
            };
            
            if let Some(ref overlay) = self.overlay_frame {
                pgm.blend_overlay(overlay);
                pvw.blend_overlay(overlay);
            }
            
            self.pgm_frame = Arc::new(pgm);
            self.pvw_frame = Arc::new(pvw);
        }
    }
    
    pub fn set_overlay(&mut self, overlay: Option<Arc<VideoFrame>>) {
        self.overlay_frame = overlay;
    }
}
