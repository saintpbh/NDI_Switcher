use slint::Model;
slint::include_modules!();

pub mod core;
pub mod inputs;
pub mod outputs;

use nokhwa::utils::ApiBackend;
use nokhwa::query;

use std::sync::Arc;
use std::time::Instant;
use std::io::Write;
use crate::core::{GpuLayer, LayerUniform};

fn main() -> Result<(), slint::PlatformError> {
    env_logger::init();
    async_main()
}

#[tokio::main]
async fn async_main() -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    
    // Initialize GPU Context and dedicated compositors for each bus
    let gpu_ctx = Arc::new(core::gpu_context::GpuContext::new().await.expect("Failed to initialize GPU context"));
    let pgm_gpu_comp = Arc::new(core::gpu_compositor::GpuCompositor::new(gpu_ctx.clone(), 1920, 1080));
    let pvw_gpu_comp = Arc::new(core::gpu_compositor::GpuCompositor::new(gpu_ctx.clone(), 1920, 1080));
    let ui_gpu_comp = Arc::new(core::gpu_compositor::GpuCompositor::new(gpu_ctx.clone(), 1920, 1080));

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

    // Aging Test Logger (Every 60s to file)
    let aging_stats_timer = slint::Timer::default();
    aging_stats_timer.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(60), {
        move || {
            let mut sys = sysinfo::System::new_all();
            sys.refresh_memory();
            sys.refresh_cpu_all();
            let total_mem = sys.total_memory();
            let used_mem = sys.used_memory();
            let cpu_load = sys.global_cpu_usage();
            
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open("aging_test.log") 
            {
                let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
                let log_line = format!(
                    "[{}] RAM: {}/{} MB ({:.2}%), CPU: {:.2}%\n",
                    timestamp,
                    used_mem / 1024 / 1024,
                    total_mem / 1024 / 1024,
                    (used_mem as f32 / total_mem as f32) * 100.0,
                    cpu_load
                );
                let _ = file.write_all(log_line.as_bytes());
            }
        }
    });

    let pgm_window = ProgramWindow::new()?;
    pgm_window.show()?;

    #[derive(Clone, serde::Serialize, serde::Deserialize)]
    struct LayerState {
        source_name: String,
        settings: LayerUniform,
        active: bool,
    }

    #[derive(Clone, serde::Serialize, serde::Deserialize)]
    struct MlpInstance {
        preset_id: i32,
        slots: Vec<LayerState>, // Up to 5 slots per MLP
    }

    #[derive(serde::Serialize, serde::Deserialize)]
    struct AppState {
        pgm_index: i32,
        pvw_index: i32,
        mlps: Vec<MlpInstance>,
        global_layers: Vec<LayerState>,
        cam_names: Vec<String>,
    }

    let save_session = |state: &AppState| {
        if let Ok(json) = serde_json::to_string_pretty(state) {
            let _ = std::fs::write("session.json", json);
        }
    };

    let load_session = || -> Option<AppState> {
        let data = std::fs::read_to_string("session.json").ok()?;
        serde_json::from_str(&data).ok()
    };

    let session = load_session();

    let mlps_state = std::rc::Rc::new(std::cell::RefCell::new(
        session.as_ref().map(|s| s.mlps.clone()).unwrap_or_else(|| {
            vec![
                MlpInstance { 
                    preset_id: 0, 
                    slots: (0..5).map(|i| LayerState { 
                        source_name: format!("CAM {}", i + 1), 
                        settings: LayerUniform::default(), 
                        active: true 
                    }).collect() 
                }; 3
            ]
        })
    ));
    
    let active_mlp_idx = std::rc::Rc::new(std::cell::RefCell::new(0usize));
    let transition_start = std::rc::Rc::new(std::cell::RefCell::new(None::<Instant>));
    
    // Global Layers (for main bus overlays)
    let global_layers_state = std::rc::Rc::new(std::cell::RefCell::new(
        session.as_ref().map(|s| s.global_layers.clone()).unwrap_or_else(|| {
            vec![
                LayerState { 
                    source_name: "".into(), 
                    settings: LayerUniform::default(), 
                    active: false 
                }; 5
            ]
        })
    ));

    if let Some(s) = &session {
        ui.set_pgm_index(s.pgm_index);
        ui.set_pvw_index(s.pvw_index);
    }

    let cameras = std::rc::Rc::new(std::cell::RefCell::new((0..8).map(|_| None::<inputs::ndi::AsyncNdiReceiver>).collect::<Vec<_>>()));
    let cam_names = std::rc::Rc::new(std::cell::RefCell::new(vec!["NO SOURCE".to_string(); 8]));

    // Helper to save all persistent state
    let sync_and_save = {
        let ui_handle = ui.as_weak();
        let mlps_rc = mlps_state.clone();
        let global_layers_rc = global_layers_state.clone();
        let names_rc = cam_names.clone();
        move || {
            if let Some(ui) = ui_handle.upgrade() {
                let state = AppState {
                    pgm_index: ui.get_pgm_index(),
                    pvw_index: ui.get_pvw_index(),
                    mlps: mlps_rc.borrow().clone(),
                    global_layers: global_layers_rc.borrow().clone(),
                    cam_names: names_rc.borrow().clone(),
                };
                save_session(&state);
            }
        }
    };

    // Restore sources if session exists
    if let Some(s) = &session {
        let mut names = cam_names.borrow_mut();
        let mut cams = cameras.borrow_mut();
        for (i, name) in s.cam_names.iter().enumerate().take(8) {
            names[i] = name.clone();
            if !name.is_empty() && name != "NO SOURCE" && !name.starts_with("MLP ") {
                cams[i] = inputs::ndi::AsyncNdiReceiver::new(name);
            }
        }
        
        let slint_names: Vec<slint::SharedString> = names.iter().map(|s| s.clone().into()).collect();
        ui.set_cam_names(std::rc::Rc::new(slint::VecModel::from(slint_names)).into());
        
        // Update cam active status in UI
        let active_flags: Vec<bool> = cams.iter().map(|c| c.is_some()).collect();
        ui.set_cam_active(std::rc::Rc::new(slint::VecModel::from(active_flags)).into());
    }

    // Layer Visibility States (independent for PGM and PVW)
    let pgm_layer_vis = std::rc::Rc::new(std::cell::RefCell::new(vec![false; 5]));
    let pvw_layer_vis = std::rc::Rc::new(std::cell::RefCell::new(vec![false; 5]));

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
    
    builtin_cams.push(slint::SharedString::from("MLP 1"));
    builtin_cams.push(slint::SharedString::from("MLP 2"));
    builtin_cams.push(slint::SharedString::from("MLP 3"));
    
    ui.set_local_cameras(std::rc::Rc::new(slint::VecModel::from(local_cams)).into());
    ui.set_builtin_cameras(std::rc::Rc::new(slint::VecModel::from(builtin_cams)).into());

    // Initialize layer visibility models
    let pgm_vis_init = std::rc::Rc::new(slint::VecModel::from(vec![false; 5]));
    let pvw_vis_init = std::rc::Rc::new(slint::VecModel::from(vec![false; 5]));
    ui.set_pgm_layers_active(pgm_vis_init.into());
    ui.set_pvw_layers_active(pvw_vis_init.into());

    // Source assignment
    ui.on_assign_source({
        let ui_handle = ui.as_weak();
        let cameras_rc = cameras.clone();
        let names_rc = cam_names.clone();
        let saver = sync_and_save.clone();
        move |source_name, target_idx| {
            if let Some(ui) = ui_handle.upgrade() {
                let idx = target_idx as usize;
                if idx >= 8 { return; }
                
                // Clear any MLP binding if re-assigning manually
                if source_name.starts_with("MLP ") {
                    cameras_rc.borrow_mut()[idx] = None;
                } else {
                    cameras_rc.borrow_mut()[idx] = inputs::ndi::AsyncNdiReceiver::new(&source_name);
                }
                
                let mut names = names_rc.borrow_mut();
                names[idx] = source_name.to_string();
                let slint_names: Vec<slint::SharedString> = names.iter().map(|s| s.clone().into()).collect();
                ui.set_cam_names(std::rc::Rc::new(slint::VecModel::from(slint_names)).into());
                
                let mut active_flags: Vec<bool> = ui.get_cam_active().iter().collect();
                active_flags[idx] = true;
                ui.set_cam_active(std::rc::Rc::new(slint::VecModel::from(active_flags)).into());
                
                saver();
            }
        }
    });

    ui.on_assign_mlp_to_button({
        let ui_handle = ui.as_weak();
        let names_rc = cam_names.clone();
        let saver = sync_and_save.clone();
        move |cam_idx, mlp_idx| {
            if let Some(ui) = ui_handle.upgrade() {
                let idx = cam_idx as usize;
                let mut names = names_rc.borrow_mut();
                names[idx] = format!("MLP {}", mlp_idx + 1);
                
                let slint_names: Vec<slint::SharedString> = names.iter().map(|s| s.clone().into()).collect();
                ui.set_cam_names(std::rc::Rc::new(slint::VecModel::from(slint_names)).into());
                
                saver();
                log::info!("Assigned MLP {} to Button {}", mlp_idx + 1, cam_idx + 1);
            }
        }
    });

    ui.on_assign_cam_to_slot({
        let mlps_rc = mlps_state.clone();
        let ui_handle = ui.as_weak();
        let saver = sync_and_save.clone();
        move |mlp_idx, slot_idx, cam_idx| {
            let mut mlps = mlps_rc.borrow_mut();
            if let Some(mlp) = mlps.get_mut(mlp_idx as usize) {
                if let Some(slot) = mlp.slots.get_mut(slot_idx as usize) {
                    if cam_idx == -1 {
                        if let Some(ui) = ui_handle.upgrade() {
                            slot.source_name = ui.get_layer_settings_source().to_string();
                        }
                    } else {
                        slot.source_name = format!("CAM {}", cam_idx);
                    }
                    slot.active = true;
                    saver();
                    log::info!("Assigned {} to MLP {} Slot {}", slot.source_name, mlp_idx + 1, slot_idx + 1);
                }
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
        let pgm_vis_rc = pgm_layer_vis.clone();
        let pvw_vis_rc = pvw_layer_vis.clone();
        let ts_rc = transition_start.clone();
        let saver = sync_and_save.clone();
        move || {
            *ts_rc.borrow_mut() = Some(Instant::now());
            if let Some(ui) = ui_handle.upgrade() {
                let pgm = ui.get_pgm_index();
                let pvw = ui.get_pvw_index();
                
                // Swap Background
                if ui.get_nt_bkgd() {
                    ui.set_pgm_index(pvw);
                    ui.set_pvw_index(pgm);
                }

                // Swap Layers based on Next Transition selection
                let mut pgm_vis = pgm_vis_rc.borrow_mut();
                let mut pvw_vis = pvw_vis_rc.borrow_mut();
                
                let nts = [ui.get_nt_usk1(), ui.get_nt_usk2(), ui.get_nt_mlp1(), ui.get_nt_mlp2(), ui.get_nt_mlp3()];
                for i in 0..5 {
                    if nts[i] {
                        let tmp = pgm_vis[i];
                        pgm_vis[i] = pvw_vis[i];
                        pvw_vis[i] = tmp;
                    }
                }
                
                // Update UI state
                let pgm_model = std::rc::Rc::new(slint::VecModel::from(pgm_vis.clone()));
                let pvw_model = std::rc::Rc::new(slint::VecModel::from(pvw_vis.clone()));
                ui.set_pgm_layers_active(pgm_model.into());
                ui.set_pvw_layers_active(pvw_model.into());
                
                saver();
            }
        }
    });

    ui.on_take({
        let ui_handle = ui.as_weak();
        let pgm_vis_rc = pgm_layer_vis.clone();
        let pvw_vis_rc = pvw_layer_vis.clone();
        let ts_rc = transition_start.clone();
        let saver = sync_and_save.clone();
        move || {
            *ts_rc.borrow_mut() = Some(Instant::now());
            if let Some(ui) = ui_handle.upgrade() {
                // For now Take is same as Cut, in future can add auto-transition
                let pgm = ui.get_pgm_index();
                let pvw = ui.get_pvw_index();
                
                if ui.get_nt_bkgd() {
                    ui.set_pgm_index(pvw);
                    ui.set_pvw_index(pgm);
                }

                let mut pgm_vis = pgm_vis_rc.borrow_mut();
                let mut pvw_vis = pvw_vis_rc.borrow_mut();
                
                let nts = [ui.get_nt_usk1(), ui.get_nt_usk2(), ui.get_nt_mlp1(), ui.get_nt_mlp2(), ui.get_nt_mlp3()];
                for i in 0..5 {
                    if nts[i] {
                        let tmp = pgm_vis[i];
                        pgm_vis[i] = pvw_vis[i];
                        pvw_vis[i] = tmp;
                    }
                }

                let pgm_model = std::rc::Rc::new(slint::VecModel::from(pgm_vis.clone()));
                let pvw_model = std::rc::Rc::new(slint::VecModel::from(pvw_vis.clone()));
                ui.set_pgm_layers_active(pgm_model.into());
                ui.set_pvw_layers_active(pvw_model.into());
                
                saver();
            }
        }
    });

    ui.on_select_pvw({
        let ui_handle = ui.as_weak();
        let saver = sync_and_save.clone();
        move |index| {
            if let Some(ui) = ui_handle.upgrade() {
                ui.set_pvw_index(index);
                saver();
            }
        }
    });

    ui.on_select_pgm({
        let ui_handle = ui.as_weak();
        let saver = sync_and_save.clone();
        move |index| {
            if let Some(ui) = ui_handle.upgrade() {
                ui.set_pgm_index(index);
                saver();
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

    ui.on_open_layer_settings({
        let ui_handle = ui.as_weak();
        let mlps_rc = mlps_state.clone();
        let active_idx_rc = active_mlp_idx.clone();
        move |target_mlp_id| {
            if let Some(ui) = ui_handle.upgrade() {
                let mlps = mlps_rc.borrow();
                let idx = target_mlp_id as usize;
                *active_idx_rc.borrow_mut() = idx;
                
                if let Some(mlp) = mlps.get(idx) {
                    ui.set_layer_settings_target_id(target_mlp_id);
                    ui.set_layer_settings_title(format!("MLP {} CONFIG", idx + 1).into());
                    
                    // Default to Slot 0 view for now
                    if let Some(slot) = mlp.slots.get(0) {
                        ui.set_layer_settings_source(slot.source_name.clone().into());
                        ui.set_layer_settings_pos_x(slot.settings.pos[0]);
                        ui.set_layer_settings_pos_y(slot.settings.pos[1]);
                        ui.set_layer_settings_scale_x(slot.settings.scale[0]);
                        ui.set_layer_settings_scale_y(slot.settings.scale[1]);
                        ui.set_layer_settings_zoom(slot.settings.zoom);
                        ui.set_layer_settings_opacity(slot.settings.opacity);
                    }
                    ui.set_show_layer_settings(true);
                }
            }
        }
    });

    // We need a specific callback for selecting a SLOT within an MLP
    // For now we'll reuse apply_layer_settings as Slot selection/update

    ui.on_live_update({
        let mlps_rc = mlps_state.clone();
        let layers_rc = global_layers_state.clone();
        move |target_id, slot_id, src, px, py, sx, sy, zm, cl, ct, cr, cb, op| {
            if target_id < 2 {
                // USK 1/2
                let mut layers = layers_rc.borrow_mut();
                if let Some(layer) = layers.get_mut(target_id as usize) {
                    layer.source_name = src.to_string();
                    layer.settings.pos = [px, py];
                    layer.settings.scale = [sx, sy];
                    layer.settings.zoom = zm;
                    layer.settings.crop = [cl, ct, cr, cb];
                    layer.settings.opacity = op;
                    layer.active = true;
                }
            } else {
                // MLP 1/2/3
                let mut mlps = mlps_rc.borrow_mut();
                let mlp_idx = (target_id - 2) as usize;
                if let Some(mlp) = mlps.get_mut(mlp_idx) {
                    if let Some(slot) = mlp.slots.get_mut(slot_id as usize) {
                        slot.source_name = src.to_string();
                        slot.settings.pos = [px, py];
                        slot.settings.scale = [sx, sy];
                        slot.settings.zoom = zm;
                        slot.settings.crop = [cl, ct, cr, cb];
                        slot.settings.opacity = op;
                        slot.active = true;
                    }
                }
                // Also update the global layer state for this MLP as a container
                let mut layers = layers_rc.borrow_mut();
                if let Some(layer) = layers.get_mut(target_id as usize) {
                    layer.active = true; // Ensure it's active if being edited
                }
            }
        }
    });

    ui.on_apply_layer_settings({
        let mlps_rc = mlps_state.clone();
        let layers_rc = global_layers_state.clone();
        let saver = sync_and_save.clone();
        move |target_id, slot_id, src, px, py, sx, sy, zm, cl, ct, cr, cb, op| {
            if target_id < 2 {
                let mut layers = layers_rc.borrow_mut();
                if let Some(layer) = layers.get_mut(target_id as usize) {
                    layer.source_name = src.to_string();
                    layer.settings.pos = [px, py];
                    layer.settings.scale = [sx, sy];
                    layer.settings.zoom = zm;
                    layer.settings.crop = [cl, ct, cr, cb];
                    layer.settings.opacity = op;
                    layer.active = true;
                }
            } else {
                let mut mlps = mlps_rc.borrow_mut();
                let mlp_idx = (target_id - 2) as usize;
                if let Some(mlp) = mlps.get_mut(mlp_idx) {
                    if let Some(slot) = mlp.slots.get_mut(slot_id as usize) {
                        slot.source_name = src.to_string();
                        slot.settings.pos = [px, py];
                        slot.settings.scale = [sx, sy];
                        slot.settings.zoom = zm;
                        slot.settings.crop = [cl, ct, cr, cb];
                        slot.settings.opacity = op;
                        slot.active = true;
                    }
                }
                let mut layers = layers_rc.borrow_mut();
                if let Some(layer) = layers.get_mut(target_id as usize) {
                    layer.active = true;
                }
            }
            saver();
            log::info!("Layer Settings Applied to Target {}, Slot {}: Source={}, Zoom={}", target_id, slot_id, src, zm);
        }
    });

    ui.on_select_slot({
        let ui_handle = ui.as_weak();
        let mlps_rc = mlps_state.clone();
        let layers_rc = global_layers_state.clone();
        move |target_id, slot_id| {
            if let Some(ui) = ui_handle.upgrade() {
                if target_id < 2 {
                    let layers = layers_rc.borrow();
                    if let Some(layer) = layers.get(target_id as usize) {
                        ui.set_layer_settings_source(layer.source_name.clone().into());
                        ui.set_layer_settings_pos_x(layer.settings.pos[0]);
                        ui.set_layer_settings_pos_y(layer.settings.pos[1]);
                        ui.set_layer_settings_scale_x(layer.settings.scale[0]);
                        ui.set_layer_settings_scale_y(layer.settings.scale[1]);
                        ui.set_layer_settings_zoom(layer.settings.zoom);
                        ui.set_layer_settings_crop_left(layer.settings.crop[0]);
                        ui.set_layer_settings_crop_top(layer.settings.crop[1]);
                        ui.set_layer_settings_crop_right(layer.settings.crop[2]);
                        ui.set_layer_settings_crop_bottom(layer.settings.crop[3]);
                        ui.set_layer_settings_opacity(layer.settings.opacity);
                    }
                } else {
                    let mlps = mlps_rc.borrow();
                    let mlp_idx = (target_id - 2) as usize;
                    if let Some(mlp) = mlps.get(mlp_idx) {
                        if let Some(slot) = mlp.slots.get(slot_id as usize) {
                            ui.set_layer_settings_source(slot.source_name.clone().into());
                            ui.set_layer_settings_pos_x(slot.settings.pos[0]);
                            ui.set_layer_settings_pos_y(slot.settings.pos[1]);
                            ui.set_layer_settings_scale_x(slot.settings.scale[0]);
                            ui.set_layer_settings_scale_y(slot.settings.scale[1]);
                            ui.set_layer_settings_zoom(slot.settings.zoom);
                            ui.set_layer_settings_crop_left(slot.settings.crop[0]);
                            ui.set_layer_settings_crop_top(slot.settings.crop[1]);
                            ui.set_layer_settings_crop_right(slot.settings.crop[2]);
                            ui.set_layer_settings_crop_bottom(slot.settings.crop[3]);
                            ui.set_layer_settings_opacity(slot.settings.opacity);
                        }
                    }
                }
            }
        }
    });

    ui.on_apply_preset({
        let ui_handle = ui.as_weak();
        let mlps_rc = mlps_state.clone();
        let active_idx_rc = active_mlp_idx.clone();
        let saver = sync_and_save.clone();
        move |preset_id| {
            if let Some(ui) = ui_handle.upgrade() {
                let mut mlps = mlps_rc.borrow_mut();
                let active_idx = *active_idx_rc.borrow();
                if let Some(mlp) = mlps.get_mut(active_idx) {
                    mlp.preset_id = preset_id;
                    
                    // Update active slots based on preset
                    let active_slots: Vec<bool> = match preset_id {
                        0 => vec![true, true, false, false, false], // 1+1
                        1 => vec![true, true, true, false, false],  // 1+2
                        2 => vec![true, true, true, false, false],  // 3 STRIPES
                        5 => vec![true, true, true, true, false],   // GRID 4
                        _ => vec![true, false, false, false, false],
                    };
                    
                    let model = std::rc::Rc::new(slint::VecModel::from(active_slots.clone()));
                    match active_idx {
                        0 => ui.set_mlp1_active_slots(model.into()),
                        1 => ui.set_mlp2_active_slots(model.into()),
                        2 => ui.set_mlp3_active_slots(model.into()),
                        _ => {}
                    }

                    match preset_id {
                        0 => { // SIDE SLICE 1+1
                            mlp.slots[0] = LayerState { source_name: "CAM 1".into(), settings: LayerUniform { pos: [-0.5, 0.0], scale: [1.0, 2.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            mlp.slots[1] = LayerState { source_name: "CAM 2".into(), settings: LayerUniform { pos: [0.5, 0.0], scale: [1.0, 2.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            for i in 2..5 { mlp.slots[i].active = false; }
                        },
                        1 => { // SIDE SLICE 1+2
                            mlp.slots[0] = LayerState { source_name: "CAM 1".into(), settings: LayerUniform { pos: [-0.5, 0.0], scale: [1.0, 2.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            mlp.slots[1] = LayerState { source_name: "CAM 2".into(), settings: LayerUniform { pos: [0.5, 0.5], scale: [1.0, 1.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            mlp.slots[2] = LayerState { source_name: "CAM 3".into(), settings: LayerUniform { pos: [0.5, -0.5], scale: [1.0, 1.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            for i in 3..5 { mlp.slots[i].active = false; }
                        },
                        2 => { // 3 STRIPES
                            mlp.slots[0] = LayerState { source_name: "CAM 1".into(), settings: LayerUniform { pos: [-0.66, 0.0], scale: [0.66, 2.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            mlp.slots[1] = LayerState { source_name: "CAM 2".into(), settings: LayerUniform { pos: [0.0, 0.0], scale: [0.66, 2.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            mlp.slots[2] = LayerState { source_name: "CAM 3".into(), settings: LayerUniform { pos: [0.66, 0.0], scale: [0.66, 2.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            for i in 3..5 { mlp.slots[i].active = false; }
                        },
                        3 => { // PIP TOP RIGHT
                            mlp.slots[0] = LayerState { source_name: "CAM 1".into(), settings: LayerUniform { pos: [0.0, 0.0], scale: [2.0, 2.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            mlp.slots[1] = LayerState { source_name: "CAM 2".into(), settings: LayerUniform { pos: [0.5, 0.5], scale: [0.8, 0.8], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            for i in 2..5 { mlp.slots[i].active = false; }
                        },
                        4 => { // PIP BOTTOM RIGHT
                            mlp.slots[0] = LayerState { source_name: "CAM 1".into(), settings: LayerUniform { pos: [0.0, 0.0], scale: [2.0, 2.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            mlp.slots[1] = LayerState { source_name: "CAM 2".into(), settings: LayerUniform { pos: [0.5, -0.5], scale: [0.8, 0.8], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            for i in 2..5 { mlp.slots[i].active = false; }
                        },
                        5 => { // GRID 4
                            mlp.slots[0] = LayerState { source_name: "CAM 1".into(), settings: LayerUniform { pos: [-0.5, 0.5], scale: [1.0, 1.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            mlp.slots[1] = LayerState { source_name: "CAM 2".into(), settings: LayerUniform { pos: [0.5, 0.5], scale: [1.0, 1.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            mlp.slots[2] = LayerState { source_name: "CAM 3".into(), settings: LayerUniform { pos: [-0.5, -0.5], scale: [1.0, 1.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            mlp.slots[3] = LayerState { source_name: "CAM 4".into(), settings: LayerUniform { pos: [0.5, -0.5], scale: [1.0, 1.0], crop: [0.0; 4], zoom: 1.0, opacity: 1.0, _padding: [0.0; 2] }, active: true };
                            mlp.slots[4].active = false;
                        },
                        _ => {}
                    }
                    
                    // Refresh UI view for current slot
                    if let Some(slot) = mlp.slots.get(0) {
                        ui.set_layer_settings_source(slot.source_name.clone().into());
                        ui.set_layer_settings_pos_x(slot.settings.pos[0]);
                        ui.set_layer_settings_pos_y(slot.settings.pos[1]);
                        ui.set_layer_settings_scale_x(slot.settings.scale[0]);
                        ui.set_layer_settings_scale_y(slot.settings.scale[1]);
                        ui.set_layer_settings_zoom(slot.settings.zoom);
                        ui.set_layer_settings_crop_left(slot.settings.crop[0]);
                        ui.set_layer_settings_crop_top(slot.settings.crop[1]);
                        ui.set_layer_settings_crop_right(slot.settings.crop[2]);
                        ui.set_layer_settings_crop_bottom(slot.settings.crop[3]);
                        ui.set_layer_settings_opacity(slot.settings.opacity);
                    }
                }
            }
            saver();
        }
    });

    // Cached MLP frames to avoid redundant composition
    let cached_mlp_frames = std::rc::Rc::new(std::cell::RefCell::new(vec![
        Arc::new(core::frame::VideoFrame::new_black(1920, 1080, core::frame::PixelFormat::Rgba)),
        Arc::new(core::frame::VideoFrame::new_black(1920, 1080, core::frame::PixelFormat::Rgba)),
        Arc::new(core::frame::VideoFrame::new_black(1920, 1080, core::frame::PixelFormat::Rgba)),
    ]));

    // Main composition loop
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(16), {
        let mlps_rc = mlps_state.clone();
        let black_frame = black_frame.clone();
        let pgm_gpu_comp = pgm_gpu_comp.clone();
        let pvw_gpu_comp = pvw_gpu_comp.clone();
        let ui_gpu_comp = ui_gpu_comp.clone();
        let cam_names_rc = cam_names.clone();
        let pgm_vis_rc = pgm_layer_vis.clone();
        let pvw_vis_rc = pvw_layer_vis.clone();
        let layers_rc = global_layers_state.clone();
        let ui_handle = ui.as_weak();
        let out_handle = pgm_window.as_weak();
        let cameras_rc = cameras.clone();
        let comp_rc = compositor.clone();
        let ndi_send_rc = ndi_sender.clone();
        let cached_mlps = cached_mlp_frames.clone();
        
        move || {
            if let Some(ui) = ui_handle.upgrade() {
                let mut comp = comp_rc.borrow_mut();
                
                // 1. Compose MLP Instances 1, 2, 3
                let mut mlp_frames = Vec::new();
                {
                    let mlps = mlps_rc.borrow();
                    let cams = cameras_rc.borrow();
                    let names = cam_names_rc.borrow();
                    let pgm_vis = pgm_vis_rc.borrow();
                    let pvw_vis = pvw_vis_rc.borrow();
                    let pgm_idx = ui.get_pgm_index() as usize;
                    let pvw_idx = ui.get_pvw_index() as usize;
                    let target_id = ui.get_layer_settings_target_id() as usize;
                    let mut cached = cached_mlps.borrow_mut();

                    // Optimization: Check which MLPs are actually needed for PGM, PVW or UI Preview
                    let mut needed = [false; 3];
                    
                    // Main Bus check
                    if let Some(name) = names.get(pgm_idx) {
                        if name.starts_with("MLP ") {
                            let id = name.trim_start_matches("MLP ").parse::<usize>().unwrap_or(1) - 1;
                            if id < 3 { needed[id] = true; }
                        }
                    }
                    if let Some(name) = names.get(pvw_idx) {
                        if name.starts_with("MLP ") {
                            let id = name.trim_start_matches("MLP ").parse::<usize>().unwrap_or(1) - 1;
                            if id < 3 { needed[id] = true; }
                        }
                    }
                    // Overlay layers check
                    for i in 2..5 {
                        if pgm_vis[i] || pvw_vis[i] { needed[i-2] = true; }
                    }
                    // UI Preview check
                    if target_id >= 2 && target_id < 5 {
                        needed[target_id - 2] = true;
                    }

                    for (i, mlp) in mlps.iter().enumerate() {
                        if !needed[i] {
                            mlp_frames.push(cached[i].clone());
                            continue;
                        }

                        let mut stack = Vec::new();
                        for slot in &mlp.slots {
                            if !slot.active { continue; }
                            
                            let frame = if slot.source_name.starts_with("CAM ") {
                                let cam_id = slot.source_name.trim_start_matches("CAM ").parse::<usize>().unwrap_or(1) - 1;
                                cams.get(cam_id).and_then(|c| c.as_ref()).map(|c| c.get_latest_frame()).unwrap_or_else(|| black_frame.clone())
                            } else {
                                // Try to find by name in cam_names or ndi_sources
                                let mut found_frame = None;
                                if let Some(idx) = names.iter().position(|r| r == &slot.source_name) {
                                    found_frame = cams.get(idx).and_then(|c| c.as_ref()).map(|c| c.get_latest_frame());
                                }
                                
                                if found_frame.is_none() && !slot.source_name.is_empty() {
                                    // Try matching directly as NDI source if it's not in the 8 slots
                                    // (This requires a way to get *any* active receiver by name)
                                    // For now, let's at least check if it's currently assigned somewhere
                                }
                                
                                found_frame.unwrap_or_else(|| black_frame.clone())
                            };
                            
                            stack.push(GpuLayer { frame, settings: slot.settings });
                        }
                        
                        let data = ui_gpu_comp.compose(&stack);
                        let frame = Arc::new(core::frame::VideoFrame {
                            width: 1920, height: 1080, format: core::frame::PixelFormat::Rgba, data,
                            timestamp: 0, // MLP is composite, so use 0 for now
                        });
                        cached[i] = frame.clone();
                        mlp_frames.push(frame);
                    }
                }

                // 2. Main Bus Composition
                let pgm_idx = ui.get_pgm_index() as usize;
                let pvw_idx = ui.get_pvw_index() as usize;

                let get_bus_frame = |idx: usize| {
                    let names = cam_names_rc.borrow();
                    let bf = black_frame.clone(); // Local ref for move closure
                    if let Some(name) = names.get(idx) {
                        if name.starts_with("MLP ") {
                             let mlp_id = name.trim_start_matches("MLP ").parse::<usize>().unwrap_or(1) - 1;
                             return mlp_frames.get(mlp_id).cloned().unwrap_or_else(|| bf.clone());
                        }
                    }
                    
                    let cams = cameras_rc.borrow();
                    cams.get(idx).and_then(|c| c.as_ref()).map(|c: &inputs::ndi::AsyncNdiReceiver| c.get_latest_frame()).unwrap_or_else(|| bf)
                };

                let pgm_frame = get_bus_frame(pgm_idx);
                let pvw_frame = get_bus_frame(pvw_idx);

                // Settings for full-screen background
                let bkgd_settings = LayerUniform {
                    pos: [0.0, 0.0],
                    scale: [2.0, 2.0],
                    crop: [0.0; 4],
                    zoom: 1.0,
                    opacity: 1.0,
                    _padding: [0.0; 2],
                };

                // GPU Composition
                let mut pgm_stack = vec![GpuLayer { frame: pgm_frame.clone(), settings: bkgd_settings }];
                let mut pvw_stack = vec![GpuLayer { frame: pvw_frame.clone(), settings: bkgd_settings }];

                // Add active USK and MLP layers
                {
                    let pgm_vis = pgm_vis_rc.borrow();
                    let pvw_vis = pvw_vis_rc.borrow();
                    let layers = layers_rc.borrow();
                    let cams = cameras_rc.borrow();
                    let names = cam_names_rc.borrow();

                    for i in 0..5 {
                        // PGM
                        if pgm_vis[i] {
                            if i < 2 { // USK 1, 2
                                let usk = &layers[i];
                                let frame = if usk.source_name.starts_with("CAM ") {
                                    let id = usk.source_name.trim_start_matches("CAM ").parse::<usize>().unwrap_or(1) - 1;
                                    cams.get(id).and_then(|c| c.as_ref()).map(|c| c.get_latest_frame()).unwrap_or_else(|| black_frame.clone())
                                } else if let Some(idx) = names.iter().position(|n| n == &usk.source_name) {
                                    cams.get(idx).and_then(|c| c.as_ref()).map(|c| c.get_latest_frame()).unwrap_or_else(|| black_frame.clone())
                                } else {
                                    black_frame.clone()
                                };
                                pgm_stack.push(GpuLayer { frame, settings: usk.settings });
                            } else { // MLP 1, 2, 3
                                let mlp_id = i - 2;
                                if let Some(frame) = mlp_frames.get(mlp_id) {
                                    pgm_stack.push(GpuLayer { frame: frame.clone(), settings: layers[i].settings });
                                }
                            }
                        }

                        // PVW
                        if pvw_vis[i] {
                            if i < 2 { // USK 1, 2
                                let usk = &layers[i];
                                let frame = if usk.source_name.starts_with("CAM ") {
                                    let id = usk.source_name.trim_start_matches("CAM ").parse::<usize>().unwrap_or(1) - 1;
                                    cams.get(id).and_then(|c| c.as_ref()).map(|c| c.get_latest_frame()).unwrap_or_else(|| black_frame.clone())
                                } else if let Some(idx) = names.iter().position(|n| n == &usk.source_name) {
                                    cams.get(idx).and_then(|c| c.as_ref()).map(|c| c.get_latest_frame()).unwrap_or_else(|| black_frame.clone())
                                } else {
                                    black_frame.clone()
                                };
                                pvw_stack.push(GpuLayer { frame, settings: usk.settings });
                            } else { // MLP 1, 2, 3
                                let mlp_id = i - 2;
                                if let Some(frame) = mlp_frames.get(mlp_id) {
                                    pvw_stack.push(GpuLayer { frame: frame.clone(), settings: layers[i].settings });
                                }
                            }
                        }
                    }
                }

                // 3. Add USK/MLP layers (Global ones)
                // In Step 4, these will be the ones swapped by Cut/Take
                
                if let Some(ref overlay) = comp.overlay_frame {
                    pgm_stack.push(GpuLayer { 
                        frame: overlay.clone(), 
                        settings: LayerUniform::default() 
                    });
                    pvw_stack.push(GpuLayer { 
                        frame: overlay.clone(), 
                        settings: LayerUniform::default() 
                    });
                }

                let pgm_data = pgm_gpu_comp.compose(&pgm_stack);
                let pvw_data = pvw_gpu_comp.compose(&pvw_stack);

                // Latency Logging
                {
                    let mut ts = transition_start.borrow_mut();
                    if let Some(start) = *ts {
                        let duration = start.elapsed();
                        log::debug!("Transition Latency: {}ms", duration.as_millis());
                        *ts = None;
                    }
                }

                // Update UI Display
                let pvw_img = slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                    &pvw_data, 1920, 1080
                ));
                ui.set_pvw_image(pvw_img);

                let slint_pgm = slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                    &pgm_data, 1920, 1080
                ));
                ui.set_pgm_image(slint_pgm.clone());

                // 4. Update MLP Preview for UI
                let target_id = ui.get_layer_settings_target_id() as usize;
                if target_id >= 2 {
                    let mlp_id = target_id - 2;
                    if let Some(mlp_frame) = mlp_frames.get(mlp_id) {
                        let mlp_img = slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                            &mlp_frame.data, 1920, 1080
                        ));
                        ui.set_mlp_preview_image(mlp_img);
                    }
                } else {
                    // For USK, maybe just show its resolved frame or black?
                    // For now, clear it or show main pvw
                }

                // Sync the internal CPU compositor state for NDI sender (which still expects it for now)
                comp.pgm_frame = Arc::new(core::frame::VideoFrame {
                    width: 1920, height: 1080, format: core::frame::PixelFormat::Rgba, data: pgm_data,
                    timestamp: 0, 
                });

                // External window & NDI Output
                if ui.get_output_hdmi() && ui.get_external_pgm_visible() {
                    if let Some(out) = out_handle.upgrade() { out.set_pgm_image(slint_pgm); }
                }
                
                if ui.get_output_ndi() {
                    let sender_lock = ndi_send_rc.borrow();
                    if let Some(ref sender) = *sender_lock { 
                        sender.send_frame(comp.pgm_frame.clone()); 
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
