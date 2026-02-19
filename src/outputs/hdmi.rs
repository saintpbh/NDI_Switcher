use crate::core::frame::VideoFrame;

pub struct HdmiOutput {
    // In a real implementation, this might manage a second window or a GPU buffer.
    // For now, it's a placeholder struct that could hold a reference to a Slint window.
}

impl HdmiOutput {
    pub fn new() -> Self {
        Self {}
    }

    pub fn send_frame(&self, _frame: &VideoFrame) {
        // This will be called by the main loop to push PGM to the HDMI window.
        // The actual display logic will happen in main.rs where the Slint window lives.
    }
}
