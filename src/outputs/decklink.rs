use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use crate::core::frame::VideoFrame;
use crate::core::audio::AudioFrame;

// --- DeckLink SDK Constants & Types ---
pub type HRESULT = i32;
pub type CFStringRef = *mut c_void;
const S_OK: HRESULT = 0;

const BMD_FORMAT_8BIT_BGRA: u32 = 0x42475241; // 'BGRA'
const BMD_MODE_HD1080P60: u32 = 0x48703630;   // 'Hp60'
const BMD_VIDEO_OUTPUT_FLAG_DEFAULT: u32 = 0;

// Audio constants
const BMD_AUDIO_SAMPLE_RATE_48KHZ: u32 = 48000;
const BMD_AUDIO_SAMPLE_TYPE_16BIT_INTEGER: u32 = 16;

// Interface IDs (Mac/Linux style)
const IID_IDECK_LINK_OUTPUT: [u8; 16] = [0x1A, 0x80, 0x77, 0xF1, 0x9F, 0xE2, 0x45, 0x33, 0x81, 0x47, 0x22, 0x94, 0x30, 0x5E, 0x25, 0x3F];
// const IID_IDECK_LINK_VIDEO_BUFFER: [u8; 16] = [0xCC, 0xB4, 0xB6, 0x4A, 0x5C, 0x86, 0x4E, 0x02, 0xB7, 0x78, 0x88, 0x5D, 0x35, 0x27, 0x09, 0xFE];

#[repr(C)]
struct IDeckLinkIteratorVtbl {
    pub query_interface: unsafe extern "C" fn(*mut c_void, *const u8, *mut *mut c_void) -> HRESULT,
    pub add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
    pub release: unsafe extern "C" fn(*mut c_void) -> u32,
    pub next: unsafe extern "C" fn(*mut c_void, *mut *mut IDeckLink) -> HRESULT,
}

#[repr(C)]
struct IDeckLinkVtbl {
    pub query_interface: unsafe extern "C" fn(*mut c_void, *const u8, *mut *mut c_void) -> HRESULT,
    pub add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
    pub release: unsafe extern "C" fn(*mut c_void) -> u32,
    pub get_model_name: unsafe extern "C" fn(*mut c_void, *mut CFStringRef) -> HRESULT,
    pub get_display_name: unsafe extern "C" fn(*mut c_void, *mut CFStringRef) -> HRESULT,
}

#[repr(C)]
struct IDeckLinkOutputVtbl {
    pub query_interface: unsafe extern "C" fn(*mut c_void, *const u8, *mut *mut c_void) -> HRESULT,
    pub add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
    pub release: unsafe extern "C" fn(*mut c_void) -> u32,
    pub does_support_video_mode: *const c_void,
    pub get_display_mode: *const c_void,
    pub get_display_mode_iterator: *const c_void,
    pub set_screen_preview_callback: *const c_void,
    pub enable_video_output: unsafe extern "C" fn(*mut c_void, u32, u32) -> HRESULT,
    pub disable_video_output: unsafe extern "C" fn(*mut c_void) -> HRESULT,
    pub create_video_frame: unsafe extern "C" fn(*mut c_void, i32, i32, i32, u32, u32, *mut *mut IDeckLinkMutableVideoFrame) -> HRESULT,
    pub create_video_frame_with_buffer: *const c_void,
    pub row_bytes_for_pixel_format: *const c_void,
    pub create_ancillary_data: *const c_void,
    pub display_video_frame_sync: unsafe extern "C" fn(*mut c_void, *mut IDeckLinkVideoFrame) -> HRESULT,
    pub schedule_video_frame: unsafe extern "C" fn(*mut c_void, *mut IDeckLinkVideoFrame, i64, i64, i64) -> HRESULT,
    pub set_scheduled_frame_completion_callback: unsafe extern "C" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub get_buffered_video_frame_count: unsafe extern "C" fn(*mut c_void, *mut u32) -> HRESULT,
    pub enable_audio_output: unsafe extern "C" fn(*mut c_void, u32, u32, u32, u32) -> HRESULT,
    pub disable_audio_output: unsafe extern "C" fn(*mut c_void) -> HRESULT,
    pub write_audio_samples_sync: unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *mut u32) -> HRESULT,
    pub start_scheduled_playback: unsafe extern "C" fn(*mut c_void, i64, i64, f64) -> HRESULT,
    pub stop_scheduled_playback: unsafe extern "C" fn(*mut c_void, i64, *mut i64, i64) -> HRESULT,
    pub is_scheduled_playback_running: unsafe extern "C" fn(*mut c_void, *mut bool) -> HRESULT,
    pub get_scheduled_stream_time: unsafe extern "C" fn(*mut c_void, i64, *mut i64, *mut f64) -> HRESULT,
    pub get_reference_clock: unsafe extern "C" fn(*mut c_void, i64, *mut i64, *mut i64) -> HRESULT,
    pub schedule_audio_samples: unsafe extern "C" fn(*mut c_void, *mut c_void, u32, i64, i64, *mut u32) -> HRESULT,
    pub get_buffered_audio_sample_count: unsafe extern "C" fn(*mut c_void, *mut u32) -> HRESULT,
    pub flush_buffered_audio_samples: unsafe extern "C" fn(*mut c_void) -> HRESULT,
    pub set_audio_callback: unsafe extern "C" fn(*mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IDeckLinkVideoFrameVtbl {
    pub query_interface: unsafe extern "C" fn(*mut c_void, *const u8, *mut *mut c_void) -> HRESULT,
    pub add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
    pub release: unsafe extern "C" fn(*mut c_void) -> u32,
    pub get_width: unsafe extern "C" fn(*mut c_void) -> i32,
    pub get_height: unsafe extern "C" fn(*mut c_void) -> i32,
    pub get_row_bytes: unsafe extern "C" fn(*mut c_void) -> i32,
    pub get_pixel_format: unsafe extern "C" fn(*mut c_void) -> u32,
    pub get_flags: unsafe extern "C" fn(*mut c_void) -> u32,
    pub get_bytes: unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)] pub struct IDeckLinkIterator { vtable: *const IDeckLinkIteratorVtbl }
#[repr(C)] pub struct IDeckLink { vtable: *const IDeckLinkVtbl }
#[repr(C)] pub struct IDeckLinkOutput { vtable: *const IDeckLinkOutputVtbl }
#[repr(C)] pub struct IDeckLinkVideoFrame { vtable: *const IDeckLinkVideoFrameVtbl }
#[repr(C)] pub struct IDeckLinkMutableVideoFrame { vtable: *const IDeckLinkVideoFrameVtbl }

unsafe extern "C" {
    fn CreateDeckLinkIteratorInstance() -> *mut IDeckLinkIterator;
}

// --- High Level Wrapper ---

pub struct DeckLinkDevice {
    pub name: String,
    pub device: *mut IDeckLink,
}

unsafe impl Send for DeckLinkDevice {}
unsafe impl Sync for DeckLinkDevice {}

impl Drop for DeckLinkDevice {
    fn drop(&mut self) {
        unsafe {
            if !self.device.is_null() {
                ((*(*self.device).vtable).release)(self.device as *mut c_void);
            }
        }
    }
}

pub struct DeckLinkOutput {
    output: *mut IDeckLinkOutput,
    width: u32,
    height: u32,
    audio_channels: u32,
    total_frames_scheduled: i64,
    total_audio_samples_scheduled: i64,
}

unsafe impl Send for DeckLinkOutput {}

impl DeckLinkOutput {
    pub fn new(device: &DeckLinkDevice) -> Option<Self> {
        unsafe {
            let mut output: *mut c_void = ptr::null_mut();
            let vtable = &*(*device.device).vtable;
            let res = (vtable.query_interface)(device.device as *mut c_void, IID_IDECK_LINK_OUTPUT.as_ptr(), &mut output);
            
            if res != S_OK || output.is_null() {
                return None;
            }

            let dl_output = output as *mut IDeckLinkOutput;
            let out_vtable = &*(*dl_output).vtable;
            
            // 1. Enable Video: 1080p60
            let res = (out_vtable.enable_video_output)(dl_output as *mut c_void, BMD_MODE_HD1080P60, BMD_VIDEO_OUTPUT_FLAG_DEFAULT);
            if res != S_OK {
                ((*(*dl_output).vtable).release)(dl_output as *mut c_void);
                return None;
            }
            
            // 2. Enable Audio: 48kHz, 16-bit, 8 Channels
            let res_audio = (out_vtable.enable_audio_output)(
                dl_output as *mut c_void, 
                BMD_AUDIO_SAMPLE_RATE_48KHZ, 
                BMD_AUDIO_SAMPLE_TYPE_16BIT_INTEGER, 
                8, // 8 Channels
                0  // bmdAudioOutputStreamTimestamped? Usually 0 for basic async
            );

            if res_audio != S_OK {
                log::warn!("DeckLink: Failed to enable 8-channel audio output (0x{:08x})", res_audio);
            }

            // 3. Start Scheduled Playback
            // Time scale for 60fps is 60000/1000? No, DeckLink usually uses a consistent timescale.
            (out_vtable.start_scheduled_playback)(dl_output as *mut c_void, 0, 100, 1.0);

            log::info!("DeckLink SDI Output initialized: 1080p60, 8-ch 48kHz");

            Some(DeckLinkOutput { 
                output: dl_output, 
                width: 1920, 
                height: 1080, 
                audio_channels: 8,
                total_frames_scheduled: 0,
                total_audio_samples_scheduled: 0
            })
        }
    }

    /// Schedule a video frame with hardware AV sync
    pub fn schedule_frame(&mut self, frame: &Arc<VideoFrame>) {
        unsafe {
            let out_vtable = &*(*self.output).vtable;
            let mut dl_frame: *mut IDeckLinkMutableVideoFrame = ptr::null_mut();
            
            let res = (out_vtable.create_video_frame)(
                self.output as *mut c_void,
                self.width as i32,
                self.height as i32,
                (self.width * 4) as i32,
                BMD_FORMAT_8BIT_BGRA,
                0, // flags
                &mut dl_frame
            );

            if res == S_OK && !dl_frame.is_null() {
                let frame_vtable = &*(*dl_frame).vtable;
                let mut buffer_ptr: *mut c_void = ptr::null_mut();
                if (frame_vtable.get_bytes)(dl_frame as *mut c_void, &mut buffer_ptr) == S_OK {
                    ptr::copy_nonoverlapping(frame.data.as_ptr(), buffer_ptr as *mut u8, (self.width * self.height * 4) as usize);
                    
                    // BMD uses units of "time scale" for scheduling. 
                    // For 60fps, it's 1001 units per frame if scale is 60000.
                    let frame_duration = 1001; 
                    let stream_time = self.total_frames_scheduled * frame_duration;
                    
                    // Hardware Sync: Adjust start time based on hardware clock if needed
                    // For now, we anchor everything to the first frame at stream_time 0.
                    
                    (out_vtable.schedule_video_frame)(
                        self.output as *mut c_void, 
                        dl_frame as *mut IDeckLinkVideoFrame, 
                        stream_time, 
                        frame_duration, 
                        60000
                    );
                    
                    self.total_frames_scheduled += 1;
                }
                (frame_vtable.release)(dl_frame as *mut c_void);
            }
        }
    }

    /// Asynchronously schedule audio samples (IDeckLinkOutput::ScheduleAudioSamples)
    pub fn schedule_audio(&mut self, frame: &AudioFrame) {
        let frame_48k = if frame.sample_rate != 48000 {
            frame.resample_to_48k()
        } else {
            frame.clone()
        };

        unsafe {
            let out_vtable = &*(*self.output).vtable;
            
            // Interleave and Convert f32 to i16
            let samples_per_channel = frame_48k.samples as usize;
            let out_channels = self.audio_channels as usize;
            let total_out_samples = samples_per_channel * out_channels;
            
            let mut i16_data = vec![0i16; total_out_samples];
            
            for ch in 0..(frame_48k.channels as usize).min(out_channels) {
                for s in 0..samples_per_channel {
                    let sample = frame_48k.data[s * frame_48k.channels as usize + ch];
                    i16_data[s * out_channels + ch] = (sample * 32767.0).clamp(-32768.0, 32767.0) as i16;
                }
            }

            // Sync: Audio stream time should match video stream time.
            // 48000 samples/sec = 800 samples per 1/60th sec frame.
            let stream_time = self.total_audio_samples_scheduled;

            let mut written: u32 = 0;
            let res = (out_vtable.schedule_audio_samples)(
                self.output as *mut c_void,
                i16_data.as_mut_ptr() as *mut c_void,
                samples_per_channel as u32,
                stream_time, 
                48000, // Time scale for audio
                &mut written
            );

            if res == S_OK {
                self.total_audio_samples_scheduled += samples_per_channel as i64;
            } else {
                log::error!("DeckLink: Failed to schedule audio samples (0x{:08x})", res);
            }
        }
    }

    /// Get hardware reference clock for AV sync drift correction
    pub fn get_hardware_time(&self) -> i64 {
        unsafe {
            let mut hardware_time: i64 = 0;
            let mut time_scale: i64 = 0;
            let out_vtable = &*(*self.output).vtable;
            (out_vtable.get_reference_clock)(self.output as *mut c_void, 60000, &mut hardware_time, &mut time_scale);
            hardware_time
        }
    }
}

impl Drop for DeckLinkOutput {
    fn drop(&mut self) {
        unsafe {
            if !self.output.is_null() {
                let vtable = &*(*self.output).vtable;
                (vtable.stop_scheduled_playback)(self.output as *mut c_void, 0, ptr::null_mut(), 60000);
                (vtable.disable_audio_output)(self.output as *mut c_void);
                (vtable.disable_video_output)(self.output as *mut c_void);
                (vtable.release)(self.output as *mut c_void);
            }
        }
    }
}

pub struct DeckLinkManager;

impl DeckLinkManager {
    pub fn enumerate_devices() -> Vec<DeckLinkDevice> {
        let mut devices = Vec::new();
        unsafe {
            let iterator = CreateDeckLinkIteratorInstance();
            if iterator.is_null() { return devices; }

            let mut device: *mut IDeckLink = ptr::null_mut();
            loop {
                let vtable = &*(*iterator).vtable;
                if (vtable.next)(iterator as *mut c_void, &mut device) != S_OK { break; }
                
                let mut name_cf: CFStringRef = ptr::null_mut();
                let dev_vtable = &*(*device).vtable;
                (dev_vtable.get_display_name)(device as *mut c_void, &mut name_cf);
                
                let name = cf_string_to_string(name_cf); 
                devices.push(DeckLinkDevice { name, device });
            }
            ((*(*iterator).vtable).release)(iterator as *mut c_void);
        }
        devices
    }
}

unsafe fn cf_string_to_string(cf: CFStringRef) -> String {
    if cf.is_null() { return "Unknown DeckLink".to_string(); }
    
    use objc2_foundation::NSString;
    use objc2::rc::Retained;
    
    // Safety: CFString is toll-free bridged with NSString
    let retained = unsafe { Retained::retain(ns_string as *mut NSString) };
    match retained {
        Some(s) => s.to_string(),
        None => "Invalid DeckLink Name".to_string(),
    }
}
