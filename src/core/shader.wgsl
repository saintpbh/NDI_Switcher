struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) tex_coords: vec2<f32>,
};

struct LayerUniform {
    pos: vec2<f32>,
    scale: vec2<f32>,
    crop: vec4<f32>, // Left, Top, Right, Bottom
    zoom: f32,
    opacity: f32,
};

@group(0) @binding(0) var t_diffuse: texture_2d<f32>;
@group(0) @binding(1) var s_diffuse: sampler;
@group(0) @binding(2) var<uniform> layer: LayerUniform;

@vertex
fn vs_main(@builtin(vertex_index) in_vertex_index: u32) -> VertexOutput {
    var out: VertexOutput;
    let x_raw = f32(i32(in_vertex_index & 1u) * 2 - 1); 
    let y_raw = f32(i32(in_vertex_index & 2u) - 1);
    
    let x_rel = x_raw * 0.5 + 0.5;
    let y_rel = y_raw * 0.5 + 0.5;

    // Center-based positioning: pos(0,0) is screen center
    // Scale and Zoom are applied together
    out.position = vec4<f32>(
        layer.pos.x + x_raw * 0.5 * layer.scale.x * layer.zoom,
        layer.pos.y + y_raw * 0.5 * layer.scale.y * layer.zoom,
        0.0,
        1.0
    );
    
    out.tex_coords = vec2<f32>(x_rel, 1.0 - y_rel);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    if (in.tex_coords.x < layer.crop.x || in.tex_coords.x > (1.0 - layer.crop.z) ||
        in.tex_coords.y < layer.crop.y || in.tex_coords.y > (1.0 - layer.crop.w)) {
        discard;
    }
    var color = textureSample(t_diffuse, s_diffuse, in.tex_coords);
    return vec4<f32>(color.rgb, color.a * layer.opacity);
}

// Special fragment shader for UYVY to RGBA conversion
@fragment
fn fs_uyvy(in: VertexOutput) -> @location(0) vec4<f32> {
    if (in.tex_coords.x < layer.crop.x || in.tex_coords.x > (1.0 - layer.crop.z) ||
        in.tex_coords.y < layer.crop.y || in.tex_coords.y > (1.0 - layer.crop.w)) {
        discard;
    }
    let dims = vec2<f32>(textureDimensions(t_diffuse));
    let x = in.tex_coords.x * dims.x;
    
    let color = textureSample(t_diffuse, s_diffuse, in.tex_coords);
    
    let u = color.r - 0.5;
    let y0 = color.g;
    let v = color.b - 0.5;
    let y1 = color.a;
    
    let y = select(y1, y0, fract(x) < 0.5);
    
    let r = y + 1.402 * v;
    let g = y - 0.344136 * u - 0.714136 * v;
    let b = y + 1.772 * u;
    
    return vec4<f32>(r, g, b, layer.opacity);
}
