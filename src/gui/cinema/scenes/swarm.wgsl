// SWARM: the cover as ~200k glowing sparks. Plane (assembled / relief / dust), a tube the camera flies down on the hook, words that pull sparks onto them.
const SW_GRID: u32 = 448u;
const SW_HALF: f32 = 0.45;
const SW_LEN: f32 = 4.2;
const SW_FIG: f32 = 0.38;      // the share of sparks that stand as the cover at the far end of the tube
const SW_SHARE: f32 = 0.14;
const SW_PI: f32 = 3.1415927;
const SW_MAIN: u32 = 200704u;   // the cover's sparks; the instances after them are dust
const SW_DUST: u32 = 96000u;

// 1x1 state textures: t_flow = (assembled, relief, tube, words), t_dye = (yaw, distance, lens, pitch), t_sim2.x = how far the tube has streamed past.
// The cover's mean brightness this frame (1x1): lets white and dark covers make the same amount of light.

struct SwarmCam {
    eye: vec3<f32>,
    lens: f32,
    dist: f32,
}

struct SwarmOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) glow: vec3<f32>,
}

// What the sparks burn like: the cover's own colours, embers, ice or stars.
fn swarm_burn(c: vec3<f32>) -> vec3<f32> {
    let k = i32(b_layer[0].knobs.x);
    if k == 0 {
        return c;
    }
    let y = luma(c);
    if k == 1 {
        return y * mix(vec3<f32>(2.1, 0.42, 0.05), vec3<f32>(1.5, 1.05, 0.55), sat(y * 1.6));
    }
    if k == 2 {
        return y * mix(vec3<f32>(0.25, 0.75, 2.2), vec3<f32>(0.85, 1.08, 1.4), sat(y * 1.6));
    }
    return y * vec3<f32>(1.06, 1.0, 0.92);
}

fn swarm_h(i: u32, k: u32) -> f32 {
    return unit(scramble(i * 0x9E3779B1u + k * 0x85EBCA77u + 0x27D4EB2Fu));
}

// Each particle owns one jittered cell of the cover.
fn swarm_spot(i: u32) -> vec2<f32> {
    let c = vec2<f32>(f32(i % SW_GRID), f32(i / SW_GRID));
    return (c + vec2<f32>(swarm_h(i, 1u), swarm_h(i, 2u))) / f32(SW_GRID);
}

// The camera always looks at the cover; its shot (yaw, distance, lens, pitch) is smoothed by a sim.
fn swarm_cam(st: vec4<f32>, travel: f32) -> SwarmCam {
    let c = dye_at(vec2<f32>(0.5, 0.5));
    let cp = cos(c.w);
    var eye = vec3<f32>(sin(c.x) * c.y * cp, sin(c.w) * c.y, -cos(c.x) * c.y * cp);
    eye += vec3<f32>(0.04 * sin(travel * 0.21), 0.03 * sin(travel * 0.13), 0.0) * st.z;
    return SwarmCam(eye, c.z, c.y);
}

fn swarm_curl(p: vec2<f32>, z: f32) -> vec2<f32> {
    let e = 0.03;
    let dx = noise3(vec3<f32>(p.x + e, p.y, z)) - noise3(vec3<f32>(p.x - e, p.y, z));
    let dy = noise3(vec3<f32>(p.x, p.y + e, z)) - noise3(vec3<f32>(p.x, p.y - e, z));
    return vec2<f32>(dy, -dx) / (2.0 * e);
}

fn swarm_sdbox(q: vec2<f32>, b: vec2<f32>) -> f32 {
    let d = abs(q) - b;
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0);
}

// --- states --- //

@fragment
fn fs_swarm_state(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let old = flow_at(vec2<f32>(0.5, 0.5));
    let a_t = max(l.focus, l.extra.z);
    // The hook's tunnel can be left out: then the cover stays where it is.
    let fly = select(l.cut.w, 0.0, l.knobs.y > 0.5);
    let target_s = vec4<f32>(a_t, (1.0 - a_t) * (1.0 - fly), fly, l.extra.y);
    if l.extra.x < 1.5 {
        return target_s;
    }
    let r = vec4<f32>(2.4, 2.4, 3.2, 6.0);
    return old + (target_s - old) * (vec4<f32>(1.0) - exp(-l.extra.w * r));
}

@fragment
fn fs_swarm_cam(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let k = i32(floor(l.cut.x)) % 4;
    let t = l.cut.y;
    var tg = vec4<f32>(0.0, 1.55, 1.4, 0.02);
    if k == 1 {
        tg = vec4<f32>(0.70, 1.5, 1.38, 0.14);
    } else if k == 2 {
        tg = vec4<f32>(-0.35, 1.05, 1.22, -0.06);
    } else if k == 3 {
        tg = vec4<f32>(0.22, 2.3 + 0.12 * sin(t * 0.4), 1.32, 0.22);
    }
    tg.x += 0.035 * sin(t * 0.7 + f32(k));
    tg.w += 0.012 * sin(t * 0.5);
    // The break is the picture's own shot: the whole cover pulls back small into space.
    // The break: the whole cover fills about two thirds of the frame and turns slowly, so its relief shows in 3D.
    tg = mix(tg, vec4<f32>(0.6 * sin(t * 0.21) + 0.15 * sin(t * 0.53), 2.05 - 0.05 * sin(t * 0.17), 1.45, 0.1 + 0.06 * sin(t * 0.29)), l.focus);

    // In the hook the camera sits in the tube, looking down it.
    tg = mix(tg, vec4<f32>(0.0, 0.8, 1.0, 0.0), select(l.cut.w, 0.0, l.knobs.y > 0.5));
    let old = dye_at(vec2<f32>(0.5, 0.5));
    if l.extra.x < 1.5 {
        return tg;
    }
    return old + (tg - old) * (1.0 - exp(-l.extra.w * 3.0));
}

// How far the tube has streamed past the camera (integrated, so it never jumps).
@fragment
fn fs_swarm_fwd(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let prev = textureSampleLevel(t_sim2, s_linear, vec2<f32>(0.5, 0.5), 0.0);
    let st = flow_at(vec2<f32>(0.5, 0.5));
    let e = st.z;
    // the tube rushes harder on every kick
    let speed = 0.4 + 0.9 * l.energy + 0.6 * l.bass * l.energy + 1.2 * l.beat * e;
    // when the words let go, a burst: prev.z remembers last frame's word amount, so a drop in it fires the burst
    let burst = max(prev.y * exp(-l.extra.w * 2.5), clamp((prev.z - st.w) * 4.0, 0.0, 1.0));
    return vec4<f32>(prev.x + l.extra.w * e * speed, burst, st.w, 1.0);
}

// The cover's mean brightness on a 6x6 grid, once a frame.
@fragment
fn fs_swarm_lum(v: Full) -> @location(0) vec4<f32> {
    var acc = 0.0;
    for (var j = 0; j < 6; j++) {
        for (var i = 0; i < 6; i++) {
            let uv = (vec2<f32>(f32(i), f32(j)) + 0.5) / 6.0;
            acc += luma(quick_image(uv));
        }
    }
    return vec4<f32>(acc / 36.0, 0.0, 0.0, 1.0);
}

// --- sparks --- //

// Dust: a second cloud in the cover's own colours, spread in depth around the figure: near ones big and soft, far ones
// small and dim. In the hook it streams slowly past the camera, as dots, never as dashes.
fn swarm_dust(vid: u32, i: u32, st: vec4<f32>, fly: f32, cam: SwarmCam) -> SwarmOut {
    let l = b_layer[0];
    let h1 = swarm_h(i, 41u);
    let h2 = swarm_h(i, 42u);
    let h3 = swarm_h(i, 43u);
    let h4 = swarm_h(i, 44u);
    let h5 = swarm_h(i, 45u);
    // half of the dust is left out, so the dust stays a haze of points rather than a wash of colour
    if h4 > select(0.55, select(1.1, -1.0, l.knobs.z > 1.5), l.knobs.z > 0.5) {
        var off: SwarmOut;
        off.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        off.local = vec2<f32>(0.0);
        off.glow = vec3<f32>(0.0);
        return off;
    }
    var P = vec3<f32>((h1 - 0.5) * 3.4, (h2 - 0.5) * 2.4, (h3 - 0.5) * 6.0);
    let zq = fract(P.z / 6.0 + fly * 0.02 * (0.5 + h4) + 0.5);
    P.z = (zq - 0.5) * 6.0;
    P = vec3<f32>(P.xy + 0.05 * vec2<f32>(sin(l.travel * 0.1 + h4 * 6.0), cos(l.travel * 0.13 + h5 * 6.0)), P.z);
    let fwd = normalize(-cam.eye);
    let asp = l.res.x / l.res.y;
    var o: SwarmOut;
    o.local = vec2<f32>(0.0);
    o.glow = vec3<f32>(0.0);
    o.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
    let q = project(P, cam.eye, vec3<f32>(0.0), 0.0, cam.lens);
    // nothing within reach of the lens (it would blur the whole frame), nothing far beyond the figure
    if q.z < cam.dist * 0.6 || q.z > cam.dist * 2.6 {
        return o;
    }
    let dz = max(abs(q.z - cam.dist) - 0.25, 0.0);
    let sz = clamp(0.0011 + dz * 0.02, 0.0011, 0.0045);
    let gain = pow(0.0011 / sz, 0.7);
    let corner = vec2<f32>(f32(vid & 1u) * 2.0 - 1.0, f32((vid >> 1u) & 1u) * 2.0 - 1.0);
    let hy = sz * 2.0 * 1.9;
    let hx = hy * l.res.y / l.res.x;
    let ndc = vec2<f32>(q.x * 2.0 / asp, q.y * 2.0);
    o.pos = vec4<f32>(ndc + corner * vec2<f32>(hx, hy), 0.0, 1.0);
    o.local = corner;
    // the cover's colour at a random place of it, normalised like the sparks
    let lum_avg = textureSampleLevel(t_sim3, s_linear, vec2<f32>(0.5, 0.5), 0.0).x;
    let norm = clamp(0.3 / max(lum_avg, 0.04), 0.55, 2.4);
    let col = swarm_burn(vivid(quick_image(vec2<f32>(h4, h5)), 1.5) * norm) * select(1.0, 1.9, l.knobs.z == 1.0);
    // dust in the lyric box is dimmed, so the words stay on a calm dark ground
    let box = l.text_box;
    let bc = vec2<f32>(((box.x + box.z) * 0.5 - 0.5) * asp, 0.5 - (box.y + box.w) * 0.5);
    let bh = vec2<f32>((box.z - box.x) * 0.5 * asp, (box.w - box.y) * 0.5);
    let calm = 1.0 - smoothstep(-0.02, 0.1, swarm_sdbox(q.xy - bc, bh)) * st.w;
    let near_fade = smoothstep(0.02, 0.4, q.z);
    o.glow = col * (0.035 + 0.05 * h3) * gain * calm * near_fade * (0.6 + 0.4 * st.x) * (1.0 - 0.6 * st.z);
    return o;
}

@vertex
fn vs_swarm(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> SwarmOut {
    let l = b_layer[0];
    let st = flow_at(vec2<f32>(0.5, 0.5));
    let fwdst = textureSampleLevel(t_sim2, s_linear, vec2<f32>(0.5, 0.5), 0.0);
    let fly = fwdst.x;
    let bst = fwdst.y;
    let cam = swarm_cam(st, l.travel);
    if iid >= SW_MAIN {
        return swarm_dust(vid, iid - SW_MAIN, st, fwdst.x, cam);
    }
    let asp = l.res.x / l.res.y;
    let fwd = normalize(-cam.eye);
    let rgt = normalize(cross(fwd, vec3<f32>(0.0, 1.0, 0.0)));
    let upv = cross(rgt, fwd);
    let look = vec3<f32>(0.0);

    let uv = swarm_spot(iid);
    let h1 = swarm_h(iid, 3u);
    let h2 = swarm_h(iid, 4u);
    let h5 = swarm_h(iid, 5u);
    // The cover, normalised: a white cover and a dark one both give the cloud the same light; colours pushed away from grey.
    let lum_avg = textureSampleLevel(t_sim3, s_linear, vec2<f32>(0.5, 0.5), 0.0).x;
    let norm = clamp(0.3 / max(lum_avg, 0.04), 0.55, 2.4);
    let col0 = vivid(quick_image(uv), 1.3);
    let col = swarm_burn(col0 * norm);
    let d = luma(encoded(col0));
    let bulge = noise2(uv * 3.2 + vec2<f32>(5.0, 1.0)) - 0.5;
    let p0 = vec2<f32>(0.5 - uv.x, 0.5 - uv.y) * 2.0 * SW_HALF;

    // Plane: assembled (flat) and relief (breathing with the bass).
    let z_flat = -(d - 0.5) * 0.05 + bulge * 0.03;
    // waves run out through the relief with the bass, and a slower ripple with the mids
    let wave = sin(length(p0) * 16.0 - l.travel * 2.4) * 0.045 * l.bass + sin(p0.x * 9.0 + l.travel * 1.1) * 0.02 * l.mid;
    let z_rel = -(d - 0.5) * 0.30 + bulge * 0.16 + (h1 - 0.5) * 0.03 + wave;
    let breath = 1.0 + 0.3 * l.bass * st.y;
    var pl = vec3<f32>(p0 * (1.0 + 0.012 * l.bass * st.y), mix(z_flat, z_rel, st.y) * breath);

    // Dust pulled off the edges of the cover.
    let edge = max(abs(p0.x), abs(p0.y)) / SW_HALF;
    let dust = smoothstep(0.82, 1.0, edge) * step(0.45, h2) * st.y;
    let life = fract(h1 * 7.0 + l.travel * 0.05);
    let outd = normalize(p0 + vec2<f32>(1e-4));
    pl += vec3<f32>(outd * life * 0.6 * dust + vec2<f32>(0.0, 0.2 * life * dust), (life * 0.12 - 0.06) * dust);
    let dust_a = mix(1.0, sin(SW_PI * life), dust);

    // Tube: the cover wrapped around the camera's axis; it streams past (the camera flies down it).
    let phi = uv.x * 2.0 * SW_PI + fly * 0.05;
    let z0 = (uv.y - 0.5) * SW_LEN;
    let zr = z0 - fly - cam.eye.z;
    // the whole length lies in front of the camera, so the far rings close the middle of the frame
    let zw = cam.eye.z + (zr - SW_LEN * floor(zr / SW_LEN));
    let rr = 0.6 + 0.18 * d + (h1 - 0.5) * 0.05 + 0.03 * sin(zw * 5.0 - fly * 1.3 + phi * 3.0);
    var tu = vec3<f32>(rr * cos(phi), rr * sin(phi), zw);
    // The way out: the cover itself stands at the end of the tube and swells on every kick.
    let is_fig = step(swarm_h(iid, 6u), SW_FIG);
    let fig_z = 2.9 + z_rel * 1.6 - 0.25 * l.beat * l.energy;
    tu = mix(tu, vec3<f32>(p0 * 2.0 * (1.0 + 0.05 * l.bass), cam.eye.z + fig_z), is_fig);

    // Hook: sparks leave the plane in a staggered burst and settle into the tube.
    let ez = smoothstep(0.03, 0.97, st.z);
    let ew = smoothstep(0.0, 1.0, clamp(ez * 1.6 - h2 * 0.6, 0.0, 1.0));
    var P = mix(pl, tu, ew);
    let burst = sin(SW_PI * ew) * (0.4 + h2) * 0.18;
    P = vec3<f32>(P.xy + outd * burst, P.z);

    // Kick: a ring of shock travels out through the cloud.
    let age = -log(max(l.beat, 0.002)) / 5.2;
    let rho = length(P.xy);
    let rs = 0.05 + 1.5 * age;
    // it leaves the very middle alone (it would punch a black hole there), and the figure at the end of the tube
    let ring = exp(-pow((rho - rs) / 0.07, 2.0)) * smoothstep(0.05, 0.3, rho) * (1.0 - is_fig * ew);
    P = vec3<f32>(P.xy + P.xy / max(rho, 1e-3) * exp(-age * 3.0) * (0.02 + 0.07 * l.bass) * ring, P.z);

    // Curl-like drift.
    let cv = swarm_curl(P.xy * 2.4 + vec2<f32>(0.0, l.travel * 0.02), P.z * 1.7 + l.travel * 0.04);
    P = vec3<f32>(P.xy + cv * 0.03 * (0.25 + 0.6 * st.y + 0.8 * st.z), P.z);

    // Words: a share of the sparks finds a letter pixel in the lyric box and settles on it, in reading order as the line is sung.
    let box = l.text_box;
    var hold = 0.0;
    var tgt = P;
    // a word's sparks burst outward from its letters when the line leaves
    let ex = normalize(vec3<f32>(h1 - 0.5, h2 - 0.5, h5 - 0.5) + vec3<f32>(1e-3)) * bst * (0.3 + 0.7 * h2);
    if h5 < SW_SHARE && st.w > 0.01 {
        var found = 0.0;
        var best = vec2<f32>(0.5);
        for (var k = 0u; k < 8u; k++) {
            let c = mix(box.xy, box.zw, vec2<f32>(swarm_h(iid, 16u + 2u * k), swarm_h(iid, 17u + 2u * k)));
            if words_lod(c, 1.5).a > 0.8 {

                found = 1.0;
                best = c;
                break;
            }
        }
        let front = l.cut.z / 1.15;
        let frac = (best.x - box.x) / max(box.z - box.x, 0.02);
        let ign = smoothstep(frac - 0.12, frac + 0.04, front);
        hold = st.w * ign * found;
        let jit = (vec2<f32>(swarm_h(iid, 30u), swarm_h(iid, 31u)) - 0.5) * 0.008;
        tgt = cam.eye + ray(centred(best + jit), cam.eye, look, 0.0, cam.lens) * cam.dist + ex * 0.5;
    }
    let hs = smoothstep(0.0, 1.0, hold);
    P = mix(P, tgt, hs);
    // the flight in curls a little, so the sparks visibly fly to their letters
    P = P + vec3<f32>(tgt.y - P.y, P.x - tgt.x, 0.0) * 0.12 * sin(SW_PI * hs);

    // The rest of the cloud keeps clear of the lyric box: nudged aside and dimmed.
    var dim = 1.0;
    if st.w > 0.01 && hs < 0.999 {
        let sp = project(P, cam.eye, look, 0.0, cam.lens);
        let bc = vec2<f32>(((box.x + box.z) * 0.5 - 0.5) * asp, 0.5 - (box.y + box.w) * 0.5);
        let bh = vec2<f32>((box.z - box.x) * 0.5 * asp, (box.w - box.y) * 0.5);
        let mask = (1.0 - smoothstep(-0.01, mix(0.09, 0.2, st.z), swarm_sdbox(sp.xy - bc, bh))) * st.w * (1.0 - hs);
        // nudged in proportion to the distance, so no hole opens in the middle of the box
        let off = sp.xy - bc;
        let dv = off * min(0.16, 0.03 / max(length(off), 1e-3)) * mask;
        P = P + (rgt * dv.x + upv * dv.y) * (sp.z / cam.lens);
        dim = 1.0 - mask * (0.55 + mix(0.4, 0.22, step(swarm_h(iid, 6u), SW_FIG)) * st.z);
    }

    var o: SwarmOut;
    o.local = vec2<f32>(0.0);
    o.glow = vec3<f32>(0.0);
    let q = project(P, cam.eye, look, 0.0, cam.lens);
    if q.z < 0.05 {
        o.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        return o;
    }

    // Depth of field: away from the words' plane a spark is a larger, dimmer disc; on the plane it is a tiny sharp point.
    let far = max(q.z - cam.dist, 0.0) * ew;
    let dz = max(abs(q.z - cam.dist) - 0.18 - far * 0.93, 0.0);
    let sz = clamp(0.0011 + dz * 0.03, 0.0011, mix(0.007, 0.0095, ew)) * select(1.0, 1.9, l.knobs.w > 0.5);

    let gain = pow(0.0011 / sz, 0.7) * select(1.0, 0.6, l.knobs.w > 0.5);
    let corner = vec2<f32>(f32(vid & 1u) * 2.0 - 1.0, f32((vid >> 1u) & 1u) * 2.0 - 1.0);
    let hy = sz * 2.0 * 1.9;
    let hx = hy * l.res.y / l.res.x;
    let ndc = vec2<f32>(q.x * 2.0 / asp, q.y * 2.0);
    o.pos = vec4<f32>(ndc + corner * vec2<f32>(hx, hy), 0.0, 1.0);
    o.local = corner;

    let zrel = zw - cam.eye.z;
    let tube_a = smoothstep(0.05, 0.6, zrel) * (1.0 - smoothstep(1.2, 2.7, zrel));
    let fig_a = 2.6 * (1.0 - smoothstep(0.34, 0.45, length(p0)));
    let fT = mix(1.0, mix(tube_a, fig_a, is_fig), ew);
    let kick = 1.0 + 2.2 * exp(-age * 6.0) * ring;
    let spark_s = pow(max(0.0, sin(l.time * (3.0 + h2 * 9.0) + h1 * 60.0)), 24.0) * step(0.86, h2) * l.high * 1.6;
    // A smaller cover on screen gets fewer light per spark, so the total light stays the same.
    let area = clamp(SW_HALF * cam.lens / max(cam.dist, 0.2) / 0.42, 0.0, 1.2);
    // Highlights are compressed so a white cover keeps its shape instead of burning out.
    let base = col * 0.6 / (0.6 + luma(col)) * 1.4 * (0.7 + 0.5 * st.x) * kick * dim * dust_a * fT * area * area * mix(1.0, 0.8, ew);
    let spark = mix(col, vec3<f32>(1.0, 0.96, 0.9), 0.4) * hs * 2.6 + vec3<f32>(1.0, 0.98, 0.95) * spark_s * 5.0 * min(fT, 1.0);

    // The words light the sparks around them.
    let suv = vec2<f32>(0.5 + q.x / asp, 0.5 - q.y);
    let lit = halo_at(suv) * col * 0.4 * min(fT, 1.0);
    // in the hook the tube's pieces are the light of the scene: brighter, so the tunnel reads as the cover's own pieces
    o.glow = (base * mix(1.0, 2.6, ew) + spark + lit) * gain;
    return o;
}

@fragment
fn fs_swarm_dot(o: SwarmOut) -> @location(0) vec4<f32> {
    let r2 = dot(o.local, o.local);
    let f = exp(-r2 * 2.6) * step(r2, 1.0);
    return vec4<f32>(o.glow * f, 0.0);
}

// The space: deep black, a faint nebula shaped by the blurred cover, and a dark calm zone behind the words.
@fragment
fn fs_swarm(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let st = flow_at(vec2<f32>(0.5, 0.5));
    let p = centred(v.uv);
    var c = vec3<f32>(0.002, 0.002, 0.0028) * (1.0 - 0.5 * length(p));
    // the nebula: the cover, blurred and out of focus, drifting slowly and brighter in the tunnel
    let warp = vec2<f32>(noise2(p * 1.3 + vec2<f32>(l.travel * 0.02, 0.0)), noise2(p * 1.3 + vec2<f32>(9.1, -l.travel * 0.015))) - vec2<f32>(0.5);
    let neb = soft_at(vec2<f32>(0.5) + (p + warp * 0.4) * 0.9);
    c += swarm_burn(neb) * (0.06 + 0.08 * st.z + 0.03 * l.bass) * exp(-dot(p, p) * 0.7);
    // motes, far and near
    let m = motes(p, l.time, 9.0, 0.06, 0.8) + motes(p, l.time * 1.3, 17.0, 0.04, 0.5) * 0.6;
    c += vec3<f32>(0.9, 0.95, 1.0) * m * 0.05;
    // a dark calm zone behind the words, so they are the brightest thing in the shot
    let box = l.text_box;
    let bc = vec2<f32>(((box.x + box.z) * 0.5 - 0.5) * aspect(), 0.5 - (box.y + box.w) * 0.5);
    let bh = vec2<f32>((box.z - box.x) * 0.5 * aspect(), (box.w - box.y) * 0.5);
    let calm = 1.0 - smoothstep(-0.02, 0.14, swarm_sdbox(p - bc, bh));
    c *= 1.0 - 0.9 * calm * st.w;
    return vec4<f32>(c, 1.0);
}
