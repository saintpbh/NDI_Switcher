use std::{env, path::{Path, PathBuf}};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=ui/app.slint");

    // NDI SDK linking configuration
    let sdk_dir = if let Ok(dir) = env::var("NDI_SDK_DIR") {
        PathBuf::from(dir)
    } else {
        #[cfg(target_os = "macos")]
        {
            let possible_paths = vec![
                "/Library/NDI Advanced SDK for Apple",
                "/Library/NDI SDK for macOS",
            ];

            possible_paths
                .into_iter()
                .find(|p| Path::new(p).exists())
                .map(PathBuf::from)
                .expect("NDI SDK not found. Please set NDI_SDK_DIR.")
        }
        #[cfg(not(target_os = "macos"))]
        {
            panic!("Unsupported OS.");
        }
    };

    let lib_dir = sdk_dir.join("lib/macOS");
    let include_dir = sdk_dir.join("include");

    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=dylib=ndi_advanced");
    println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib_dir.display());

    // Generate NDI bindings
    let bindings = bindgen::Builder::default()
        .header(include_dir.join("Processing.NDI.Lib.h").to_str().unwrap())
        .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
        .generate()
        .expect("Unable to generate NDI bindings");

    let out_path = PathBuf::from(env::var("OUT_DIR").unwrap());
    bindings
        .write_to_file(out_path.join("ndi_bindings.rs"))
        .expect("Couldn't write NDI bindings!");

    slint_build::compile("ui/app.slint").unwrap();
}
