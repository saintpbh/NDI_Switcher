# NDI Switcher

A high-performance NDI video switcher built in Rust using Slint for the UI.

## Features
- **Dual Monitor Output**: Side-by-side PREVIEW and PROGRAM monitors.
- **Source Management**: Assign NDI sources to 8 independent CAM slots.
- **Stability**: Fixed NDI stride/pitch issues for compatibility with all sources (including Scan Converter).
- **Premium UI**: Studio Dark theme tailored for broadcast professionals.
- **External Output**: Toggleable external Program output window.

## Development
```bash
cargo run
```

## Technologies
- **Rust**: Core logic and performance optimization.
- **Slint**: Hardware-accelerated GUI.
- **NDI SDK**: High-quality video over IP.
