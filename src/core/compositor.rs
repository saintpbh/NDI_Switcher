use crate::core::frame::{VideoFrame, PixelFormat};

pub struct Compositor {
    pub pgm_frame: VideoFrame,
    pub pvw_frame: VideoFrame,
    pub overlay_frame: Option<VideoFrame>,
}

impl Compositor {
    pub fn new() -> Self {
        Self {
            pgm_frame: VideoFrame::new_black(1920, 1080, PixelFormat::Rgba),
            pvw_frame: VideoFrame::new_black(1920, 1080, PixelFormat::Rgba),
            overlay_frame: None,
        }
    }

    /// Compose the final PGM and PVW frames
    pub fn compose(&mut self, base_pgm: &VideoFrame, base_pvw: &VideoFrame) {
        // Copy base frames to output
        self.pgm_frame = base_pgm.clone();
        self.pvw_frame = base_pvw.clone();

        // If overlay is active, blend it onto PGM (and optionally PVW)
        if let Some(ref overlay) = self.overlay_frame {
            self.pgm_frame.blend_overlay(overlay);
            // In many switchers, PVW also shows the overlay if it's "previewed"
            self.pvw_frame.blend_overlay(overlay);
        }
    }
    
    pub fn set_overlay(&mut self, overlay: Option<VideoFrame>) {
        self.overlay_frame = overlay;
    }
}
