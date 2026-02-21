use crate::inputs::ndi_ffi::*;
use std::ffi::{CStr, CString};
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Clone, Debug)]
pub struct NdiInput {
    pub name: String,
    pub address: String,
}

impl NdiInput {
    /// Find NDI sources, optionally filtering by group
    pub fn find_sources(group: Option<&str>) -> Vec<Self> {
        let mut sources = Vec::new();
        unsafe {
            if !NDIlib_initialize() {
                return sources;
            }

            let mut find_create: NDIlib_find_create_t = std::mem::zeroed();
            find_create.show_local_sources = true;
            
            if let Some(g) = group {
                if let Ok(cstr) = CString::new(g) {
                    find_create.p_groups = cstr.as_ptr();
                } else {
                    eprintln!("Error: Invalid group name (contained null byte)");
                    return sources;
                }
            }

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

/// A handle to a background NDI capture task
pub struct AsyncNdiReceiver {
    receiver: watch::Receiver<Arc<crate::core::frame::VideoFrame>>,
    _abort_handle: tokio::task::JoinHandle<()>,
}

impl AsyncNdiReceiver {
    pub fn new(source_name: &str) -> Option<Self> {
        let name = source_name.to_string();
        let black = Arc::new(crate::core::frame::VideoFrame::new_black(1920, 1080, crate::core::frame::PixelFormat::Rgba));
        let (tx, rx) = watch::channel(black);

        let join_handle = tokio::task::spawn_blocking(move || {
            let receiver = match NdiReceiver::internal_new(&name) {
                Some(r) => r,
                None => {
                    log::error!("Failed to create NDI receiver for {}", name);
                    return;
                }
            };
            
            let mut last_capture_time = std::time::Instant::now();
            let black_frame = Arc::new(crate::core::frame::VideoFrame::new_black(1920, 1080, crate::core::frame::PixelFormat::Rgba));
            let mut jitter_buffer = JitterBuffer::new();

            loop {
                // 1. Capture new frames from NDI
                if let Some(frame) = receiver.receive_frame() {
                    last_capture_time = std::time::Instant::now();
                    jitter_buffer.push(Arc::new(frame));
                }

                // 2. Adaptive Jitter Timeout Logic
                if last_capture_time.elapsed().as_millis() > 2000 {
                    let _ = tx.send(black_frame.clone());
                    std::thread::sleep(std::time::Duration::from_millis(500));
                } else if let Some(frame) = jitter_buffer.pop() {
                    // 3. Send the stabilized frame to the UI
                    if tx.send(frame).is_err() {
                        break; // Receiver dropped
                    }
                }

                // Precise sleep to maintain target framerate and avoid busy wait
                std::thread::sleep(std::time::Duration::from_micros(1000));
            }
        });

        Some(Self {
            receiver: rx,
            _abort_handle: join_handle,
        })
    }

    pub fn get_latest_frame(&self) -> Arc<crate::core::frame::VideoFrame> {
        self.receiver.borrow().clone()
    }
}

/// Adaptive Jitter Buffer for NDI Frames
struct JitterBuffer {
    frames: std::collections::VecDeque<Arc<crate::core::frame::VideoFrame>>,
    target_delay_ns: i64,
    last_arrival_to_ts_diff: Option<i64>,
    jitter_ema: f64, // Exponential Moving Average of jitter
}

impl JitterBuffer {
    fn new() -> Self {
        Self {
            frames: std::collections::VecDeque::with_capacity(30),
            target_delay_ns: 20_000_000, // Initial 20ms in 1ns units (Wait, NDI is 100ns)
            // Let's use 100ns units consistently for internal logic where possible
            // 20ms = 200,000 units of 100ns
            last_arrival_to_ts_diff: None,
            jitter_ema: 0.0,
        }
    }

    fn push(&mut self, frame: Arc<crate::core::frame::VideoFrame>) {
        if frame.timestamp == 0 {
            self.frames.push_back(frame);
            return;
        }

        // 1. Calculate the difference between system clock and NDI timestamp
        let now_ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as i64;
        let now_ndi = now_ns / 100;
        let current_diff = now_ndi - frame.timestamp;

        // 2. Calculate Jitter (variance in arrival time)
        if let Some(last_diff) = self.last_arrival_to_ts_diff {
            let jitter = (current_diff - last_diff).abs() as f64;
            // Update EMA with alpha = 0.1
            self.jitter_ema = 0.9 * self.jitter_ema + 0.1 * jitter;

            // 3. Adaptively adjust target delay
            // Buffer should be roughly jitter_ema * multiplier (e.g., 2.0 or 3.0)
            let desired_delay = (self.jitter_ema * 2.5) as i64;
            // Clamp desired delay between 10ms and 150ms
            let clamped_delay = desired_delay.clamp(100_000, 1_500_000);
            
            // Slowly move target towards desired (smoother transitions)
            if clamped_delay > self.target_delay_ns {
                self.target_delay_ns = clamped_delay; // Fast increase
            } else {
                self.target_delay_ns = (self.target_delay_ns as f64 * 0.999 + clamped_delay as f64 * 0.001) as i64; // Slow decrease
            }
        }
        self.last_arrival_to_ts_diff = Some(current_diff);
        self.frames.push_back(frame);
    }

    fn pop(&mut self) -> Option<Arc<crate::core::frame::VideoFrame>> {
        let first = self.frames.front()?;
        if first.timestamp == 0 {
             return self.frames.pop_front();
        }

        let now_ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as i64;
        let now_ndi = now_ns / 100;
        
        // Check if the first frame has sat in the buffer long enough
        // We use the timestamp + target_delay relative to the arrival offset
        if let Some(diff) = self.last_arrival_to_ts_diff {
            let release_time = first.timestamp + diff + self.target_delay_ns;
            if now_ndi >= release_time {
                return self.frames.pop_front();
            }
        } else {
            return self.frames.pop_front();
        }

        // If buffer is getting too deep, drop old frames or force pop
        if self.frames.len() > 20 {
             return self.frames.pop_front();
        }

        None
    }
}

struct NdiReceiver {
    recv: NDIlib_recv_instance_t,
}

impl NdiReceiver {
    fn internal_new(source_name: &str) -> Option<Self> {
        unsafe {
            let desc = match std::ffi::CString::new(source_name) {
                Ok(d) => d,
                Err(e) => {
                    log::error!("Invalid NDI source name '{}': {}", source_name, e);
                    return None;
                }
            };
            let mut source: NDIlib_source_t = std::mem::zeroed();
            source.p_ndi_name = desc.as_ptr() as *mut i8;

            let mut recv_create: NDIlib_recv_create_v3_t = std::mem::zeroed();
            recv_create.source_to_connect_to = source;
            recv_create.color_format = NDIlib_recv_color_format_e_NDIlib_recv_color_format_fastest;
            recv_create.bandwidth = NDIlib_recv_bandwidth_e_NDIlib_recv_bandwidth_highest;
            recv_create.allow_video_fields = true; 

            let recv = NDIlib_recv_create_v3(&recv_create);
            if recv.is_null() {
                None
            } else {
                Some(Self { recv })
            }
        }
    }

    fn receive_frame(&self) -> Option<crate::core::frame::VideoFrame> {
        unsafe {
            let mut video_frame: NDIlib_video_frame_v2_t = std::mem::zeroed();
            let mut audio_frame: NDIlib_audio_frame_v2_t = std::mem::zeroed();
            let mut metadata_frame: NDIlib_metadata_frame_t = std::mem::zeroed();

            let frame_type = NDIlib_recv_capture_v2(
                self.recv,
                &mut video_frame,
                &mut audio_frame,
                &mut metadata_frame,
                100, // Slightly longer timeout for background capture
            );

            if frame_type == NDIlib_frame_type_e_NDIlib_frame_type_video {
                let width = video_frame.xres as usize;
                let height = video_frame.yres as usize;
                let fourcc = video_frame.FourCC;
                let (format, pixel_bpp) = match fourcc {
                    NDIlib_FourCC_video_type_e_NDIlib_FourCC_type_UYVY => (crate::core::frame::PixelFormat::Uyvy, 2),
                    NDIlib_FourCC_video_type_e_NDIlib_FourCC_type_BGRA |
                    NDIlib_FourCC_video_type_e_NDIlib_FourCC_type_BGRX => (crate::core::frame::PixelFormat::Bgra, 4),
                    NDIlib_FourCC_video_type_e_NDIlib_FourCC_type_P216 => (crate::core::frame::PixelFormat::P216, 4),
                    _ => (crate::core::frame::PixelFormat::Rgba, 4),
                };

                let src_stride = video_frame.__bindgen_anon_1.line_stride_in_bytes as usize;
                let dst_stride = width * pixel_bpp;
                let data_size = height * dst_stride;
                
                let mut data = crate::core::frame::PooledBuffer::new(data_size);
                let src_ptr = video_frame.p_data;

                if src_stride == dst_stride {
                    std::ptr::copy_nonoverlapping(src_ptr, data.as_mut_ptr(), data_size);
                } else {
                    for y in 0..height {
                        let src_line_ptr = src_ptr.add(y * src_stride);
                        let dst_line_ptr = &mut data[y * dst_stride..(y + 1) * dst_stride];
                        std::ptr::copy_nonoverlapping(src_line_ptr, dst_line_ptr.as_mut_ptr(), dst_stride);
                    }
                }
                
                NDIlib_recv_free_video_v2(self.recv, &video_frame);
                
                Some(crate::core::frame::VideoFrame {
                    width: width as u32,
                    height: height as u32,
                    format,
                    data,
                    timestamp: video_frame.timestamp,
                })
            } else if frame_type == NDIlib_frame_type_e_NDIlib_frame_type_audio {
                NDIlib_recv_free_audio_v2(self.recv, &audio_frame);
                None
            } else if frame_type == NDIlib_frame_type_e_NDIlib_frame_type_metadata {
                NDIlib_recv_free_metadata(self.recv, &metadata_frame);
                None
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ndi_null_safety() {
        // Test that a string with a null byte doesn't cause a panic in CString creation
        let result = NdiReceiver::internal_new("Invalid\0Source");
        assert!(result.is_none());
    }
}
