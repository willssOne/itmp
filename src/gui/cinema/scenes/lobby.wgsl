// The cover, far out of focus: what is on screen until a film can start.
@fragment
fn fs_lobby(v: Full) -> @location(0) vec4<f32> {
    let p = centred(v.uv);
    return vec4<f32>(soft_at(v.uv) * 0.32 * (1.0 - 0.5 * dot(p, p)), 1.0);
}
