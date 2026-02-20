struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) tex_coords: vec2<f32>,
};

struct LayerUniform {
    pos: vec2<f32>,
    scale: vec2<f32>,
    opacity: f32,
};

@group(0) @binding(0) var t_diffuse: texture_2d<f32>;
@group(0) @binding(1) var s_diffuse: sampler;
@group(0) @binding(2) var<uniform> layer: LayerUniform;

@vertex
fn vs_main(@builtin(vertex_index) in_vertex_index: u32) -> VertexOutput {
    var out: VertexOutput;
    // x_raw, y_raw are in range [-1, 1] for a full screen quad
    let x_raw = f32(i32(in_vertex_index & 1u) * 2 - 1); 
    let y_raw = f32(i32(in_vertex_index & 2u) - 1);
    
    // Map [-1, 1] to [0, 1] for relative placement
    let x_rel = x_raw * 0.5 + 0.5;
    let y_rel = y_raw * 0.5 + 0.5;

    // Apply transform: pos is top-left in NDC [-1, 1], scale is NDC size [0, 2]
    out.position = vec4<f32>(
        layer.pos.x + x_rel * layer.scale.x,
        layer.pos.y - (1.0 - y_rel) * layer.scale.y,
        0.0,
        1.0
    );
    
    out.tex_coords = vec2<f32>(x_rel, 1.0 - y_rel);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    var color = textureSample(t_diffuse, s_diffuse, in.tex_coords);
    return vec4<f32>(color.rgb, color.a * layer.opacity);
}

// Special fragment shader for UYVY to RGBA conversion
@fragment
fn fs_uyvy(in: VertexOutput) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(t_diffuse));
    let x = in.tex_coords.x * dims.x;
    
    // UYVY: [U0, Y0, V0, Y1] -> mapped as RGBA
    // We sample the 4-byte chunk
    let color = textureSample(t_diffuse, s_diffuse, in.tex_coords);
    
    let u = color.r - 0.5;
    let y0 = color.g;
    let v = color.b - 0.5;
    let y1 = color.a;
    
    // Determine if we are the left or right pixel of the UYVY pair
    let y = select(y1, y0, fract(x) < 0.5);
    
    let r = y + 1.402 * v;
    let g = y - 0.344136 * u - 0.714136 * v;
    let b = y + 1.772 * u;
    
    return vec4<f32>(r, g, b, layer.opacity);
}
