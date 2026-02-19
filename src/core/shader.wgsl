struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) tex_coords: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) in_vertex_index: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32(i32(in_vertex_index & 1u) * 2 - 1);
    let y = f32(i32(in_vertex_index & 2u) - 1);
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    out.tex_coords = vec2<f32>(x * 0.5 + 0.5, 1.0 - (y * 0.5 + 0.5));
    return out;
}

@group(0) @binding(0) var t_diffuse: texture_2d<f32>;
@group(0) @binding(1) var s_diffuse: sampler;

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(t_diffuse, s_diffuse, in.tex_coords);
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
    // fract(x) goes 0.0 -> 1.0 across a single UYVY texel (which represents 2 RGBA pixels)
    let y = select(y1, y0, fract(x) < 0.5);
    
    let r = y + 1.402 * v;
    let g = y - 0.344136 * u - 0.714136 * v;
    let b = y + 1.772 * u;
    
    return vec4<f32>(r, g, b, 1.0);
}
