use slint::Model;
slint::include_modules!();

pub mod core;
pub mod inputs;
pub mod outputs;

fn main() -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    let pgm_window = ProgramWindow::new()?;
    pgm_window.show()?;

    // Bank of 8 Cameras
    let cameras = std::rc::Rc::new(std::cell::RefCell::new((0..8).map(|_| None::<inputs::ndi::NdiReceiver>).collect::<Vec<_>>()));
    let cam_names = std::rc::Rc::new(std::cell::RefCell::new(vec!["NO SOURCE".to_string(); 8]));

    // Frame Cache for Flicker Fix
    let cam_cache = std::rc::Rc::new(std::cell::RefCell::new(vec![None::<core::frame::VideoFrame>; 8]));

    let compositor = std::rc::Rc::new(std::cell::RefCell::new(core::compositor::Compositor::new()));
    let ndi_sender = std::rc::Rc::new(std::cell::RefCell::new(outputs::ndi::NdiSender::new("NDI Switcher PGM")));

    // Black frame fallback
    let black_frame = core::frame::VideoFrame::new_black(1920, 1080, core::frame::PixelFormat::Rgba);

    // Initial cam names in UI
    let initial_names: Vec<slint::SharedString> = vec!["NO SOURCE".into(); 8];
    ui.set_cam_names(std::rc::Rc::new(slint::VecModel::from(initial_names)).into());

    // NDI discovery logic
    ui.on_refresh_sources({
        let ui_handle = ui.as_weak();
        move || {
            if let Some(ui) = ui_handle.upgrade() {
                let sources = inputs::ndi::NdiInput::find_sources();
                let names: Vec<slint::SharedString> = sources.iter().map(|s| s.name.clone().into()).collect();
                let model = std::rc::Rc::new(slint::VecModel::from(names));
                ui.set_ndi_sources(model.into());
            }
        }
    });

    // Initial discovery
    let initial_sources = inputs::ndi::NdiInput::find_sources();
    let names: Vec<slint::SharedString> = initial_sources.iter().map(|s| s.name.clone().into()).collect();
    let model = std::rc::Rc::new(slint::VecModel::from(names));
    ui.set_ndi_sources(model.into());

    // Source assignment
    ui.on_assign_source({
        let ui_handle = ui.as_weak();
        let cameras_rc = cameras.clone();
        let names_rc = cam_names.clone();
        move |source_name| {
            if let Some(ui) = ui_handle.upgrade() {
                let pvw_idx = ui.get_pvw_index() as usize;
                println!("Assigning {} to CAM {}", source_name, pvw_idx + 1);
                
                cameras_rc.borrow_mut()[pvw_idx] = inputs::ndi::NdiReceiver::new(&source_name);
                
                let mut names = names_rc.borrow_mut();
                // Shorten name for display
                let display_name = if source_name.len() > 15 {
                    format!("{}...", &source_name[..12])
                } else {
                    source_name.to_string()
                };
                names[pvw_idx] = display_name;
                
                let slint_names: Vec<slint::SharedString> = names.iter().map(|s| s.clone().into()).collect();
                ui.set_cam_names(std::rc::Rc::new(slint::VecModel::from(slint_names)).into());

                // Update activity status
                let mut active_flags: Vec<bool> = ui.get_cam_active().iter().collect();
                active_flags[pvw_idx] = true;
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
                    "ndi" => ui.set_output_ndi(!ui.get_output_ndi()),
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
                    if visible {
                        let _ = win.show();
                    } else {
                        let _ = win.hide();
                    }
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
                    for y in 800..950 {
                        for x in 200..1720 {
                            let idx = ((y * 1920 + x) * 4) as usize;
                            overlay.data[idx] = 0; overlay.data[idx+1] = 100; overlay.data[idx+2] = 255; overlay.data[idx+3] = 200;
                        }
                    }
                    comp.set_overlay(Some(overlay));
                } else {
                    comp.set_overlay(None);
                }
            }
        }
    });

    // Main composition loop
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(33), {
        let ui_handle = ui.as_weak();
        let out_handle = pgm_window.as_weak();
        let cameras_rc = cameras.clone();
        let comp_rc = compositor.clone();
        let ndi_send_rc = ndi_sender.clone();
        let cache_rc = cam_cache.clone();
        let black_frame = black_frame.clone();
        
        move || {
            if let Some(ui) = ui_handle.upgrade() {
                let mut comp = comp_rc.borrow_mut();
                
                let pgm_idx = ui.get_pgm_index() as usize;
                let pvw_idx = ui.get_pvw_index() as usize;

                // 1. Update Cache
                {
                    let cams = cameras_rc.borrow();
                    let mut cache = cache_rc.borrow_mut();
                    for (i, cam_opt) in cams.iter().enumerate() {
                        if let Some(recv) = cam_opt {
                            if let Some(frame) = recv.receive_frame() {
                                cache[i] = Some(frame);
                            }
                        }
                    }
                }

                // 2. Compose using references to cached frames
                {
                    let cache = cache_rc.borrow();
                    let pgm_ref = cache.get(pgm_idx).and_then(|f| f.as_ref()).unwrap_or(&black_frame);
                    let pvw_ref = cache.get(pvw_idx).and_then(|f| f.as_ref()).unwrap_or(&black_frame);
                    comp.compose(pgm_ref, pvw_ref);
                }

                // 3. Update Display
                let pvw_pixels: &[u8] = &comp.pvw_frame.data;
                let pvw_img = slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                    pvw_pixels, comp.pvw_frame.width, comp.pvw_frame.height
                ));
                ui.set_pvw_image(pvw_img);

                let pgm_pixels: &[u8] = &comp.pgm_frame.data;
                let slint_pgm = slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                    pgm_pixels, comp.pgm_frame.width, comp.pgm_frame.height
                ));
                ui.set_pgm_image(slint_pgm.clone());

                // 4. Outputs
                if ui.get_output_hdmi() && ui.get_external_pgm_visible() {
                    if let Some(out) = out_handle.upgrade() {
                        out.set_pgm_image(slint_pgm);
                    }
                }
                
                if ui.get_output_ndi() {
                    let sender_lock = ndi_send_rc.borrow();
                    if let Some(ref sender) = *sender_lock {
                        sender.send_frame(&comp.pgm_frame);
                    }
                }
            }
        }
    });

    ui.run()
}
