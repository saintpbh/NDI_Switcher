use crate::inputs::ndi_ffi::*;
use std::ffi::CString;
use crate::core::frame::VideoFrame;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread;

pub struct NdiSender {
    tx: Sender<Arc<VideoFrame>>,
}

impl NdiSender {
    pub fn new(name: &str) -> Option<Self> {
        let (tx, rx) = channel::<Arc<VideoFrame>>();
        let name_owned = name.to_string();

        // Spawn a dedicated thread for NDI sending
        thread::spawn(move || {
            unsafe {
                let name_cstr = match CString::new(name_owned.clone()) {
                    Ok(c) => c,
                    Err(_) => {
                        eprintln!("CRITICAL: Invalid NDI sender name '{}'", name_owned);
                        return;
                    }
                };
                let mut create_settings: NDIlib_send_create_t = std::mem::zeroed();
                create_settings.p_ndi_name = name_cstr.as_ptr();
                create_settings.clock_video = true;
                create_settings.clock_audio = false;

                let send_instance = NDIlib_send_create(&create_settings);
                if send_instance.is_null() {
                    eprintln!("CRITICAL: Failed to create NDI send instance");
                    return;
                }

                while let Ok(frame) = rx.recv() {
                    let mut video_frame: NDIlib_video_frame_v2_t = std::mem::zeroed();
                    video_frame.xres = frame.width as i32;
                    video_frame.yres = frame.height as i32;
                    video_frame.FourCC = NDIlib_FourCC_video_type_e_NDIlib_FourCC_type_RGBA;
                    video_frame.p_data = frame.data.as_ptr() as *mut u8;
                    video_frame.__bindgen_anon_1.line_stride_in_bytes = (frame.width * 4) as i32;
                    video_frame.frame_rate_N = 30000;
                    video_frame.frame_rate_D = 1001;
                    video_frame.picture_aspect_ratio = 16.0 / 9.0;

                    NDIlib_send_send_video_v2(send_instance, &video_frame);
                }

                NDIlib_send_destroy(send_instance);
            }
        });

        Some(Self { tx })
    }

    pub fn send_frame(&self, frame: Arc<VideoFrame>) {
        // We use try_send or similar if we want to drop frames when busy, 
        // but for now simple send is fine as it's on a dedicated thread.
        let _ = self.tx.send(frame);
    }
}
