use slint::Model;
slint::include_modules!();

pub mod core;
pub mod inputs;
pub mod outputs;

use nokhwa::utils::ApiBackend;
use nokhwa::query;

use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    
    // Initialize GPU Context
    let gpu_ctx = Arc::new(core::gpu_context::GpuContext::new().await.expect("Failed to initialize GPU context"));
    let gpu_compositor = Arc::new(core::gpu_compositor::GpuCompositor::new(gpu_ctx.clone(), 1920, 1080));

    // Resource Monitoring Setup
    let mut sys = sysinfo::System::new_all();
    let mut networks = sysinfo::Networks::new_with_refreshed_list();
    let stats_timer = slint::Timer::default();
    stats_timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(1000), {
        let ui_handle = ui.as_weak();
        move || {
            if let Some(ui) = ui_handle.upgrade() {
                sys.refresh_cpu_all();
                sys.refresh_memory();
                networks.refresh(true);

                // CPU
                ui.set_cpu_load(sys.global_cpu_usage());

                // RAM
                let total_mem = sys.total_memory();
                let used_mem = sys.used_memory();
                ui.set_ram_load((used_mem as f32 / total_mem as f32) * 100.0);

                // Network (Approximation based on current traffic vs 1Gbps)
                let mut total_rx = 0;
                let mut total_tx = 0;
                for (_name, data) in &networks {
                    total_rx += data.received();
                    total_tx += data.transmitted();
                }
                let total_bps = (total_rx + total_tx) * 8;
                let net_load = (total_bps as f32 / 1_000_000_000.0) * 100.0;
                ui.set_net_load(net_load.min(100.0));
                
                // GPU (Placeholder for macOS as it lacks simple API for % usage)
                ui.set_gpu_load(0.0);
            }
        }
    });

    let pgm_window = ProgramWindow::new()?;
    pgm_window.show()?;

    let cameras = std::rc::Rc::new(std::cell::RefCell::new((0..8).map(|_| None::<inputs::ndi::AsyncNdiReceiver>).collect::<Vec<_>>()));
    let cam_names = std::rc::Rc::new(std::cell::RefCell::new(vec!["NO SOURCE".to_string(); 8]));

    let compositor = std::rc::Rc::new(std::cell::RefCell::new(core::compositor::Compositor::new()));
    let ndi_sender_opt = outputs::ndi::NdiSender::new("NDI Switcher PGM");
    if ndi_sender_opt.is_none() {
        println!("CRITICAL: Failed to initialize NDI Sender!");
    } else {
        println!("NDI Sender initialized successfully: 'NDI Switcher PGM'");
    }
    let ndi_sender = std::rc::Rc::new(std::cell::RefCell::new(ndi_sender_opt));

    // Black frame fallback
    let black_frame = Arc::new(core::frame::VideoFrame::new_black(1920, 1080, core::frame::PixelFormat::Rgba));

    // Initial cam names in UI
    let initial_names: Vec<slint::SharedString> = vec!["NO SOURCE".into(); 8];
    ui.set_cam_names(std::rc::Rc::new(slint::VecModel::from(initial_names)).into());

    // NDI discovery logic (Default to no group filtering for now)
    ui.on_refresh_sources({
        let ui_handle = ui.as_weak();
        move |group| {
            if let Some(ui) = ui_handle.upgrade() {
                let group_filter = if group.is_empty() || group == "Public" { None } else { Some(group.as_str()) };
                let sources = inputs::ndi::NdiInput::find_sources(group_filter);
                let names: Vec<slint::SharedString> = sources.iter().map(|s| s.name.clone().into()).collect();
                let model = std::rc::Rc::new(slint::VecModel::from(names));
                ui.set_ndi_sources(model.into());
            }
        }
    });

    // Initial discovery
    let initial_sources = inputs::ndi::NdiInput::find_sources(None);
    let names: Vec<slint::SharedString> = initial_sources.iter().map(|s| s.name.clone().into()).collect();
    let model = std::rc::Rc::new(slint::VecModel::from(names));
    ui.set_ndi_sources(model.into());

    // Camera enumeration
    let devices = query(ApiBackend::Auto).unwrap_or_default();
    let mut local_cams = Vec::new();
    let mut builtin_cams = Vec::new();
    
    for dev in devices {
        let name = dev.human_name();
        if name.contains("FaceTime") || name.contains("Built-in") {
            builtin_cams.push(slint::SharedString::from(name));
        } else {
            local_cams.push(slint::SharedString::from(name));
        }
    }
    
    ui.set_local_cameras(std::rc::Rc::new(slint::VecModel::from(local_cams)).into());
    ui.set_builtin_cameras(std::rc::Rc::new(slint::VecModel::from(builtin_cams)).into());

    // Source assignment
    ui.on_assign_source({
        let ui_handle = ui.as_weak();
        let cameras_rc = cameras.clone();
        let names_rc = cam_names.clone();
        move |source_name, target_idx| {
            if let Some(ui) = ui_handle.upgrade() {
                let idx = target_idx as usize;
                if idx >= 8 { return; }
                
                println!("Assigning {} to CAM {}", source_name, idx + 1);
                
                // Create async receiver for background capture
                // Note: For now we default to NDI, but we'll expand this for local cameras
                cameras_rc.borrow_mut()[idx] = inputs::ndi::AsyncNdiReceiver::new(&source_name);
                
                let mut names = names_rc.borrow_mut();
                let display_name = if source_name.chars().count() > 15 {
                    format!("{}...", source_name.chars().take(12).collect::<String>())
                } else {
                    source_name.to_string()
                };
                names[idx] = display_name;
                
                let slint_names: Vec<slint::SharedString> = names.iter().map(|s| s.clone().into()).collect();
                ui.set_cam_names(std::rc::Rc::new(slint::VecModel::from(slint_names)).into());

                let mut active_flags: Vec<bool> = ui.get_cam_active().iter().collect();
                active_flags[idx] = true;
                ui.set_cam_active(std::rc::Rc::new(slint::VecModel::from(active_flags)).into());
            }
        }
    });

    // Output toggles
    ui.on_toggle_output({
        let ui_handle = ui.as_weak();
        move |output_type| {
            if let Some(ui) = ui_handle.upgrade() {
                match output_type.as_str() {
                    "ndi" => {
                        let active = !ui.get_output_ndi();
                        ui.set_output_ndi(active);
                        println!("NDI Output toggled: {}", active);
                    },
                    "hdmi" => ui.set_output_hdmi(!ui.get_output_hdmi()),
                    "decklink" => ui.set_output_decklink(!ui.get_output_decklink()),
                    _ => {}
                }
            }
        }
    });

    // External PGM window toggle
    ui.on_toggle_external_pgm({
        let ui_handle = ui.as_weak();
        let pgm_window_handle = pgm_window.as_weak();
        move || {
            if let Some(ui) = ui_handle.upgrade() {
                let visible = !ui.get_external_pgm_visible();
                ui.set_external_pgm_visible(visible);
                if let Some(win) = pgm_window_handle.upgrade() {
                    if visible { let _ = win.show(); } else { let _ = win.hide(); }
                }
            }
        }
    });

    ui.on_cut({
        let ui_handle = ui.as_weak();
        move || {
            if let Some(ui) = ui_handle.upgrade() {
                let pgm = ui.get_pgm_index();
                let pvw = ui.get_pvw_index();
                ui.set_pgm_index(pvw);
                ui.set_pvw_index(pgm);
            }
        }
    });

    ui.on_take({
        let ui_handle = ui.as_weak();
        move || {
            if let Some(ui) = ui_handle.upgrade() {
                let pgm = ui.get_pgm_index();
                let pvw = ui.get_pvw_index();
                ui.set_pgm_index(pvw);
                ui.set_pvw_index(pgm);
            }
        }
    });

    ui.on_select_pvw({
        let ui_handle = ui.as_weak();
        move |index| {
            if let Some(ui) = ui_handle.upgrade() {
                ui.set_pvw_index(index);
            }
        }
    });

    ui.on_select_pgm({
        let ui_handle = ui.as_weak();
        move |index| {
            if let Some(ui) = ui_handle.upgrade() {
                ui.set_pgm_index(index);
            }
        }
    });

    ui.on_toggle_dsk({
        let ui_handle = ui.as_weak();
        let comp_rc = compositor.clone();
        move || {
            if let Some(ui) = ui_handle.upgrade() {
                let active = !ui.get_dsk_active();
                ui.set_dsk_active(active);
                
                let mut comp = comp_rc.borrow_mut();
                if active {
                    let mut overlay = core::frame::VideoFrame::new_black(1920, 1080, core::frame::PixelFormat::Rgba);
                    // Draw a simple lower third overlay
                    for y in 800..950 {
                        for x in 200..1720 {
                            let idx = ((y * 1920 + x) * 4) as usize;
                            overlay.data[idx] = 0; overlay.data[idx+1] = 100; overlay.data[idx+2] = 255; overlay.data[idx+3] = 200;
                        }
                    }
                    comp.set_overlay(Some(Arc::new(overlay)));
                } else {
                    comp.set_overlay(None);
                }
            }
        }
    });

    // Main composition loop
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(16), {
        let ui_handle = ui.as_weak();
        let out_handle = pgm_window.as_weak();
        let cameras_rc = cameras.clone();
        let comp_rc = compositor.clone();
        let ndi_send_rc = ndi_sender.clone();
        let black_frame = black_frame.clone();
        let gpu_comp = gpu_compositor.clone();
        
        move || {
            if let Some(ui) = ui_handle.upgrade() {
                let mut comp = comp_rc.borrow_mut();
                
                let pgm_idx = ui.get_pgm_index() as usize;
                let pvw_idx = ui.get_pvw_index() as usize;

                // Pool frames from background tasks
                let (pgm_frame, pvw_frame) = {
                    let cams = cameras_rc.borrow();
                    let pgm = cams.get(pgm_idx).and_then(|c| c.as_ref()).map(|c| c.get_latest_frame()).unwrap_or_else(|| black_frame.clone());
                    let pvw = cams.get(pvw_idx).and_then(|c| c.as_ref()).map(|c| c.get_latest_frame()).unwrap_or_else(|| black_frame.clone());
                    (pgm, pvw)
                };

                // GPU Composition (Fast!)
                // If overlay is active, we include it in the stack
                let mut pgm_stack = vec![pgm_frame.clone()];
                let mut pvw_stack = vec![pvw_frame.clone()];
                
                if let Some(ref overlay) = comp.overlay_frame {
                    pgm_stack.push(overlay.clone());
                    pvw_stack.push(overlay.clone());
                }

                let pgm_data = gpu_comp.compose(&pgm_stack);
                let pvw_data = gpu_comp.compose(&pvw_stack);

                // Update UI Display
                let pvw_img = slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                    &pvw_data, 1920, 1080
                ));
                ui.set_pvw_image(pvw_img);

                let slint_pgm = slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                    &pgm_data, 1920, 1080
                ));
                ui.set_pgm_image(slint_pgm.clone());

                // Sync the internal CPU compositor state for NDI sender (which still expects it for now)
                comp.pgm_frame = Arc::new(core::frame::VideoFrame {
                    width: 1920, height: 1080, format: core::frame::PixelFormat::Rgba, data: pgm_data
                });

                // External window & NDI Output
                if ui.get_output_hdmi() && ui.get_external_pgm_visible() {
                    if let Some(out) = out_handle.upgrade() { out.set_pgm_image(slint_pgm); }
                }
                
                if ui.get_output_ndi() {
                    let sender_lock = ndi_send_rc.borrow();
                    if let Some(ref sender) = *sender_lock { 
                        sender.send_frame(&comp.pgm_frame); 
                    } else {
                        // Attempt to re-initialize if it failed earlier
                        drop(sender_lock);
                        let mut sender_lock = ndi_send_rc.borrow_mut();
                        if sender_lock.is_none() {
                            *sender_lock = outputs::ndi::NdiSender::new("NDI Switcher PGM");
                            if sender_lock.is_some() { println!("NDI Sender re-initialized successfully."); }
                        }
                    }
                }
            }
        }
    });

    ui.run()
}
