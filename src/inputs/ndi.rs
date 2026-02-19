use crate::inputs::ndi_ffi::*;
use std::ffi::CStr;

#[derive(Clone)]
pub struct NdiInput {
    pub name: String,
    pub address: String,
}

impl NdiInput {
    pub fn find_sources() -> Vec<Self> {
        let mut sources = Vec::new();
        unsafe {
            if !NDIlib_initialize() {
                return sources;
            }

            let mut find_create: NDIlib_find_create_t = std::mem::zeroed();
            find_create.show_local_sources = true;

            let finder = NDIlib_find_create_v2(&find_create);
            if finder.is_null() {
                return sources;
            }

            // Wait a bit for sources to be found
            NDIlib_find_wait_for_sources(finder, 1000);

            let mut num_sources: u32 = 0;
            let p_sources = NDIlib_find_get_current_sources(finder, &mut num_sources);

            if !p_sources.is_null() {
                let sources_slice = std::slice::from_raw_parts(p_sources, num_sources as usize);
                for src in sources_slice {
                    let name = CStr::from_ptr(src.p_ndi_name).to_string_lossy().into_owned();
                    let address = CStr::from_ptr(src.__bindgen_anon_1.p_url_address).to_string_lossy().into_owned();
                    sources.push(Self { name, address });
                }
            }

            NDIlib_find_destroy(finder);
        }
        sources
    }
}

pub struct NdiReceiver {
    recv: NDIlib_recv_instance_t,
}

impl NdiReceiver {
    pub fn new(source_name: &str) -> Option<Self> {
        unsafe {
            let desc = std::ffi::CString::new(source_name).unwrap();
            let mut source: NDIlib_source_t = std::mem::zeroed();
            source.p_ndi_name = desc.as_ptr() as *mut i8;

            let mut recv_create: NDIlib_recv_create_v3_t = std::mem::zeroed();
            recv_create.source_to_connect_to = source;
            recv_create.color_format = NDIlib_recv_color_format_e_NDIlib_recv_color_format_RGBX_RGBA;
            recv_create.bandwidth = NDIlib_recv_bandwidth_e_NDIlib_recv_bandwidth_highest;
            recv_create.allow_video_fields = false;

            let recv = NDIlib_recv_create_v3(&recv_create);
            if recv.is_null() {
                None
            } else {
                Some(Self { recv })
            }
        }
    }

    pub fn receive_frame(&self) -> Option<crate::core::frame::VideoFrame> {
        unsafe {
            let mut video_frame: NDIlib_video_frame_v2_t = std::mem::zeroed();
            let mut audio_frame: NDIlib_audio_frame_v2_t = std::mem::zeroed();
            let mut metadata_frame: NDIlib_metadata_frame_t = std::mem::zeroed();

            // Short timeout (10ms) to keep UI responsive
            let frame_type = NDIlib_recv_capture_v2(
                self.recv,
                &mut video_frame,
                &mut audio_frame,
                &mut metadata_frame,
                10, 
            );

            if frame_type == NDIlib_frame_type_e_NDIlib_frame_type_video {
                let width = video_frame.xres as usize;
                let height = video_frame.yres as usize;
                let src_stride = video_frame.__bindgen_anon_1.line_stride_in_bytes as usize;
                let dst_stride = width * 4;
                
                let mut data = vec![0u8; height * dst_stride];
                let src_ptr = video_frame.p_data;

                // Copy line by line to handle stride/pitch correctly (Fixes skewed images)
                for y in 0..height {
                    let src_line_ptr = src_ptr.add(y * src_stride);
                    let dst_line_ptr = &mut data[y * dst_stride..(y + 1) * dst_stride];
                    
                    std::ptr::copy_nonoverlapping(src_line_ptr, dst_line_ptr.as_mut_ptr(), dst_stride);
                }
                
                NDIlib_recv_free_video_v2(self.recv, &video_frame);
                
                Some(crate::core::frame::VideoFrame {
                    width: width as u32,
                    height: height as u32,
                    format: crate::core::frame::PixelFormat::Rgba,
                    data,
                })
            } else {
                None
            }
        }
    }
}

impl Drop for NdiReceiver {
    fn drop(&mut self) {
        unsafe {
            NDIlib_recv_destroy(self.recv);
        }
    }
}
