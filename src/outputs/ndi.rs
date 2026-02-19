use crate::inputs::ndi_ffi::*;
use std::ffi::CString;
use crate::core::frame::VideoFrame;

pub struct NdiSender {
    send_instance: NDIlib_send_instance_t,
}

impl NdiSender {
    pub fn new(name: &str) -> Option<Self> {
        unsafe {
            let name_cstr = CString::new(name).unwrap();
            let mut create_settings: NDIlib_send_create_t = std::mem::zeroed();
            create_settings.p_ndi_name = name_cstr.as_ptr();
            create_settings.clock_video = true;
            create_settings.clock_audio = false;

            let send_instance = NDIlib_send_create(&create_settings);
            if send_instance.is_null() {
                None
            } else {
                Some(Self { send_instance })
            }
        }
    }

    pub fn send_frame(&self, frame: &VideoFrame) {
        unsafe {
            let mut video_frame: NDIlib_video_frame_v2_t = std::mem::zeroed();
            video_frame.xres = frame.width as i32;
            video_frame.yres = frame.height as i32;
            video_frame.FourCC = NDIlib_FourCC_video_type_e_NDIlib_FourCC_type_BGRA;
            video_frame.p_data = frame.data.as_ptr() as *mut u8;
            video_frame.__bindgen_anon_1.line_stride_in_bytes = (frame.width * 4) as i32;
            video_frame.frame_rate_N = 30000;
            video_frame.frame_rate_D = 1001;
            video_frame.picture_aspect_ratio = 16.0 / 9.0;

            NDIlib_send_send_video_v2(self.send_instance, &video_frame);
        }
    }
}

impl Drop for NdiSender {
    fn drop(&mut self) {
        unsafe {
            NDIlib_send_destroy(self.send_instance);
        }
    }
}
