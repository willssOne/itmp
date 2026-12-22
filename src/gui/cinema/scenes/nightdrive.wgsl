// NIGHT DRIVE: inside a car at night, in the rain. The windscreen is the picture.
// Pass 1 (t_flow, half size): the wet highway beyond the glass, out of focus: lamps, car lights and signs as bokeh,
// their long reflections, dark buildings, the cover on roadside billboards, a tunnel of light for the hook.
// Pass 2 (t_dye): that view blurred, which is what the misted glass shows.
// Pass 3: the glass itself in focus (mist, beads, running drops that lens the view), the wiper, the words
// standing just beyond the glass, and the dark edges of the cabin.
// Screen space is `centred` (y up, one unit tall). World: metres, road at y = 0, driving along +z.

struct NightdriveView {
    camh: f32,
    hor: f32,      // screen height of the horizon
    lens: f32,
    glass: f32,    // how close the eye is to the glass
}

// The head only leans forward, back, up and down. It always looks where the car goes: the road runs to the middle.
fn nightdrive_setup(k: i32) -> NightdriveView {
    if k == 1 {
        return NightdriveView(1.2, -0.10, 1.4, 1.35);
    }
    if k == 2 {
        // low and close to the glass
        return NightdriveView(0.98, -0.12, 1.28, 1.9);
    }
    if k == 3 {
        return NightdriveView(1.6, -0.05, 1.0, 0.85);
    }
    return NightdriveView(1.35, -0.08, 1.15, 1.0);
}

fn nightdrive_view() -> NightdriveView {
    let l = b_layer[0];
    // the shot counter starts at 1
    let s = max(l.pace.z - 1.0, 0.0);
    let k = i32(floor(s));
    let m = smoothstep(0.0, 1.0, fract(s));
    let a = nightdrive_setup(k % 4);
    let b = nightdrive_setup((k + 1) % 4);
    var v = NightdriveView(mix(a.camh, b.camh, m), mix(a.hor, b.hor, m), mix(a.lens, b.lens, m), mix(a.glass, b.glass, m));
    v.hor += sin(l.time * 0.33) * 0.006 + (0.5 - 0.5 * cos(TAU * l.pace.y)) * 0.0025;
    v.camh = mix(v.camh, v.camh * 0.92, l.cut.w);
    return v;
}

// World point (y above the road) to screen; z = depth.
fn nightdrive_proj(w: vec3<f32>, v: NightdriveView) -> vec3<f32> {
    let d = max(w.z, 0.001);
    return vec3<f32>(v.lens * w.x / d, v.lens * (w.y - v.camh) / d + v.hor, w.z);
}

// --- the colours of the night, taken from the cover --- //

fn nightdrive_amber() -> vec3<f32> {
    return mix(vec3<f32>(1.0, 0.46, 0.13), lamp(0), 0.3);
}

fn nightdrive_neon(i: i32) -> vec3<f32> {
    return lamp(1 + (i % 3));
}

fn nightdrive_night() -> vec3<f32> {
    var a = (paint(0) + paint(1) + paint(2)) / 3.0;
    a = a / max(luma(a), 0.05);
    return mix(vec3<f32>(0.35, 0.6, 1.5), a, 0.3);
}

// --- bokeh --- //

// A clean disc of an out-of-focus lamp: flat, soft edge, a slightly brighter rim.
fn nightdrive_disc(d: f32, r: f32) -> f32 {
    let q = d / r;
    if q >= 1.08 {
        return 0.0;
    }
    return (1.0 - smoothstep(0.86, 1.06, q)) * (0.72 + 0.45 * smoothstep(0.45, 0.93, q));
}

// The lamp and its long reflection in the wet road. `s` screen place, `my` screen height of its mirror image.
fn nightdrive_light(p: vec2<f32>, rip: f32, s: vec2<f32>, my: f32, r: f32, c: vec3<f32>, hor: f32, pull: f32) -> vec3<f32> {
    var out = vec3<f32>(0.0);
    let dx = p.x - s.x;
    if abs(dx) < r * 3.5 * pull {
        let d = vec2<f32>(dx / pull, p.y - s.y);
        out += c * nightdrive_disc(length(d), r);
        // a faint glow in the wet air
        out += c * exp(-dot(d, d) / (r * r * 3.0)) * 0.07;
        if p.y < hor {
            let w = r * 0.62;
            let x = (dx + rip * (0.006 + r * 0.35)) / w;
            let len = 0.05 + (hor - my) * 0.55;
            let y = (p.y - my) / len;
            let fall = select(exp(-y * y * 9.0), exp(-y * y * 1.4), y < 0.0);
            let band = noise2(vec2<f32>(s.x * 37.0 + p.x * 9.0, (p.y - hor) * 26.0 / (0.12 + hor - p.y) * 2.0));
            out += c * exp(-x * x * x * x) * fall * (0.04 + 0.62 * band * band);
        }
    }
    return out;
}

// --- the billboards --- //

// Everything that stands beside the road comes towards us at this speed, in metres a beat.
const nightdrive_SPEED: f32 = 13.0;
const nightdrive_TUNNEL_SPEED: f32 = 18.0;

// A billboard with the cover: a real thing in the world. `c` its middle, `h` half its height, `side` 1 right of the
// road or -1 left, turned to the road by an angle (sn, cs), `fade` how much of it is there.
struct NightdriveBoard {
    c: vec3<f32>,
    h: f32,
    side: f32,
    sn: f32,
    cs: f32,
    fade: f32,
}

// Board `i` (0 the next one, 1 the one behind it). On the open road they stand on legs on alternating verges; in the
// tunnel they are screens bolted to the walls.
fn nightdrive_board(i: i32, tunnel: bool) -> NightdriveBoard {
    let l = b_layer[0];
    // one passes every 32 beats on the road and every 16 in the tunnel: a sight now and then, not a fence
    let gap = select(416.0, 288.0, tunnel);
    let run = l.pace.y * select(nightdrive_SPEED, nightdrive_TUNNEL_SPEED, tunnel) + select(230.0, 150.0, tunnel);
    let n = floor(run / gap);
    let z = (f32(i) + 1.0) * gap - (run - n * gap);
    let side = select(-1.0, 1.0, ((i32(n) + i) & 1) == 0);
    if tunnel {
        let h = 2.6;
        return NightdriveBoard(vec3<f32>(side * (10.9 - h * 0.66), 4.0, z), h, side, 0.751, 0.66, (1.0 - smoothstep(95.0, 130.0, z)) * l.cut.w);
    }
    // the left verge lies beyond the oncoming lanes, so what stands there is bigger
    let k = select(1.0, 1.6, side < 0.0);
    return NightdriveBoard(vec3<f32>(side * 16.8 * k, 9.9 * k, z), 6.4 * k, side, 0.292, 0.956, (1.0 - smoothstep(140.0, 200.0, z)) * (1.0 - l.cut.w));
}

// What the ray `dir` from height `eye` sees of a board, in true perspective: picture, steel frame, the walkway with its
// lamps and the braced legs down to the ground. `soft` is the blur in frame heights; `rough` for reflections.
fn nightdrive_board_at(eye: f32, dir: vec3<f32>, B: NightdriveBoard, lens: f32, soft: f32, tunnel: bool, rough: bool) -> vec4<f32> {
    let u = vec3<f32>(B.cs, 0.0, -B.side * B.sn);
    let rel = vec3<f32>(B.c.x, B.c.y - eye, B.c.z);
    let dn = -dir.x * B.side * B.sn - dir.z * B.cs;
    let t = (-rel.x * B.side * B.sn - rel.z * B.cs) / min(dn, -0.001);
    if t < 4.0 || B.fade <= 0.0 {
        return vec4<f32>(0.0);
    }
    let x = dir * t - rel;
    let a = dot(x, u) / B.h;
    let b = x.y / B.h;
    let ground = -B.c.y / B.h;
    if abs(a) > 1.3 || b > 1.2 || b < ground {
        return vec4<f32>(0.0);
    }
    let e = soft * t / (lens * B.h) + 0.004;
    let m = max(abs(a), abs(b));
    let night = nightdrive_night();
    let street = nightdrive_amber();
    let steel = night * 0.0035 + street * 0.010;
    var col = steel;
    var cov = 1.0 - smoothstep(1.075 - e, 1.075 + e, m);
    if cov > 0.0 {
        let uv = vec2<f32>(a * 0.5 + 0.5, 0.5 - b * 0.5);
        var pic: vec3<f32>;
        if rough {
            pic = soft_at(uv);
        } else {
            let o = vec2<f32>(max(e * 0.22, 0.0012));
            pic = 0.25 * (quick_image(uv + o) + quick_image(uv - o) + quick_image(uv + vec2<f32>(o.x, -o.y)) + quick_image(uv + vec2<f32>(-o.x, o.y)));
        }
        // four lamps on the walkway wash it with light from below; the lit sheet shows even under a black cover
        let wash = 0.62 + 0.75 * exp(-(b + 1.0) * 1.35) * (0.80 + 0.20 * cos(a * TAU * 2.0));
        pic = (pow(pic, vec3<f32>(0.92)) * 1.15 + vec3<f32>(0.010, 0.009, 0.008)) * wash;
        if tunnel {
            pic = (pow(pic, vec3<f32>(0.92)) + lamp(1) * 0.008) * 1.1;
        }
        // the frame: dark steel, its inner lip catching the light
        let lip = exp(-pow((m - 1.01) / (0.012 + e), 2.0));
        col = mix(steel + street * lip * 0.07, pic, 1.0 - smoothstep(0.985 - e, 0.985 + e, m));
    }
    if tunnel {
        return vec4<f32>(col, cov * B.fade);
    }
    if b < -1.05 {
        // the walkway
        let walk = smoothstep(1.16 + e, 1.16 - e, abs(a)) * smoothstep(-1.23 - e, -1.23 + e, b) * smoothstep(-1.13 + e, -1.13 - e, b);
        // the legs and the cross between them
        let g = (b - ground) / (-1.15 - ground);
        let q = a / 0.56;
        var frame = smoothstep(0.055 + e, 0.055 - e, abs(abs(a) - 0.56));
        let cross_ = min(abs(q - (2.0 * g - 1.0)), abs(q + (2.0 * g - 1.0)));
        frame = max(frame, smoothstep(0.045 + e, 0.045 - e, cross_ * 0.56) * step(abs(q), 1.0) * 0.9);
        frame *= step(b, -1.15);
        // lit from the walkway above and by the street, brighter on the edge towards the road
        let lit = steel * 1.6 + vec3<f32>(1.0, 0.78, 0.52) * (0.020 + 0.085 * exp(-(1.0 - g) * 2.6)) * (0.55 + 0.9 * smoothstep(0.0, 0.05, -(abs(a) - 0.56) * B.side * sign(a)));
        let more = max(walk, frame);
        col = mix(lit, col, cov);
        cov = max(cov, more);
    }
    // the lamp heads on their arms, just in front of the lower edge
    let la = (fract((a + 1.0) * 2.0) - 0.5) * 0.5;
    if abs(a) < 1.0 && !rough {
        let d = length(vec2<f32>(la, b + 1.12));
        col += vec3<f32>(1.0, 0.80, 0.55) * exp(-d * d / (0.0009 + e * e)) * 1.6;
    }
    return vec4<f32>(col, cov * B.fade);
}

// The tunnel along a ray: concrete, cross bars of light in the roof, lamps and strips on the walls.
// rgb light, a = how solid the walls are.
fn nightdrive_tunnel(dir: vec3<f32>, camh: f32, beats: f32, pulse: f32) -> vec4<f32> {
    let amber = nightdrive_amber();
    var tw = 1e5;
    if abs(dir.x) > 0.0001 {
        tw = 11.0 / abs(dir.x);
    }
    var tc = 1e5;
    if dir.y > 0.0001 {
        tc = max(7.0 - camh, 1.0) / dir.y;
    }
    let t = min(tw, tc);
    let z = dir.z * t;
    if z < 0.0 || z > 400.0 {
        return vec4<f32>(0.0);
    }
    let run = z + beats * nightdrive_TUNNEL_SPEED;
    let soft = 0.06 + t * 0.006;
    let far = exp(-z * 0.014);
    var col = vec3<f32>(0.004, 0.0035, 0.004) + amber * 0.012 * far;
    // one bar or lamp to every 9 m, two to a beat
    let cell = fract(run / 9.0);
    let along = abs(cell - 0.5) * 9.0;
    let avg = smoothstep(1.5, 6.0, soft);
    let n = i32(floor(run / 9.0));
    if tc < tw {
        let x = dir.x * t;
        let bar = mix(1.0 - smoothstep(0.55, 0.55 + soft * 1.5, along), 0.13, avg);
        let span = 1.0 - smoothstep(5.0, 5.6 + soft, abs(x));
        var c = amber * 2.6;
        if (n & 3) == 0 {
            c = nightdrive_neon(n >> 3) * 2.8;
        }
        // a bar right overhead fills a lot of the frame: keep it low so that passing ones never flash
        col += c * bar * span * mix(0.22, 1.0, smoothstep(5.0, 30.0, z));
        col += vec3<f32>(2.2, 1.9, 1.6) * (1.0 - smoothstep(0.1, 0.1 + soft, abs(abs(x) - 8.0))) * 0.5;
    } else {
        let y = camh + dir.y * t;
        let y1 = abs(y);
        col += amber * 1.9 * mix(0.35, 1.0, smoothstep(4.0, 18.0, z)) * mix(1.0 - smoothstep(0.7, 0.7 + soft * 2.0, along), 0.16, avg) * (1.0 - smoothstep(0.18, 0.18 + soft, abs(y1 - 4.6)));
        let dash = mix(smoothstep(0.25, 0.4, fract(run / 22.0)) * (1.0 - smoothstep(0.85, 0.95, fract(run / 22.0))), 0.45, avg);
        col += vec3<f32>(1.5, 0.05, 0.03) * (1.0 - smoothstep(0.07, 0.07 + soft, abs(y1 - 1.1))) * dash;
        col += nightdrive_neon(1) * 1.1 * (1.0 - smoothstep(0.04, 0.04 + soft, abs(y1 - 6.2)));
        // ribs
        col *= 1.0;
        col += amber * 0.025 * (1.0 - smoothstep(0.2, 0.2 + soft, abs(fract(run / 4.5) - 0.5) * 4.5)) * far;
    }
    return vec4<f32>(col * (0.35 + 0.65 * far), smoothstep(420.0, 150.0, z));
}

// --- pass 1: the road beyond the glass --- //

@fragment
fn fs_nightdrive_world(f: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let v = nightdrive_view();
    let p = centred(f.uv);
    let hook = l.cut.w;
    let beats = l.pace.y;
    let night = nightdrive_night();
    let amber = nightdrive_amber();
    let below = v.hor - p.y;
    let pulse = 0.85 + 0.25 * l.bass + 0.25 * l.beat;

    // sky: deep blue-black, the city's glow low down
    var col = night * (0.0022 + 0.014 * exp(-max(p.y - v.hor, 0.0) * 6.0));
    col += amber * 0.012 * exp(-max(p.y - v.hor, 0.0) * 12.0) * exp(-p.x * p.x * 2.0);
    col += night * 0.004 * fbm(p * 2.2 + vec2<f32>(l.time * 0.01, 0.0), 3) * step(v.hor, p.y);

    let dir = vec3<f32>(p.x / v.lens, (p.y - v.hor) / v.lens, 1.0);

    // buildings: two walls of dark blocks with a few soft windows
    let run = beats * nightdrive_SPEED;
    for (var i = 0; i < 2; i++) {
        let wall = select(-46.0, 27.0, i == 1);
        if dir.x * wall <= 0.001 {
            continue;
        }
        let t = wall / dir.x;
        if dir.z * t > 260.0 || t <= 0.0 {
            continue;
        }
        let z = dir.z * t + run;
        let y = v.camh + dir.y * t;
        let cell = floor(z / 17.0);
        let rr = rand23(vec2<i32>(i32(cell), i + 3));
        let top = 5.0 + 34.0 * rr.x * rr.x;
        let soft = max(t * 0.012, 0.25);
        let body = (1.0 - smoothstep(top - soft, top + soft, y)) * step(0.0, y) * smoothstep(0.0, soft / 17.0 * 2.0, fract(z / 17.0)) * step(0.22, rr.y);
        if body > 0.0 {
            let far = smoothstep(30.0, 230.0, dir.z * t);
            var b = night * mix(0.0016, 0.008, far);
            let q = vec2<f32>(z / 3.4, y / 3.2);
            let r = rand23(vec2<i32>(i32(floor(q.x)), i32(floor(q.y)) * 7 + i));
            if r.x < 0.13 {
                let d = length((fract(q) - vec2<f32>(0.5)) * vec2<f32>(3.4, 3.2));
                let rad = 0.8 + soft * 0.8;
                let wc = select(vec3<f32>(1.0, 0.62, 0.3), mix(nightdrive_neon(i32(rr.z * 3.0)), vec3<f32>(0.8), 0.35), r.y < 0.3);
                b += wc * (0.05 + 0.3 * r.z * r.z) * (1.0 - smoothstep(rad * 0.6, rad * 1.2, d)) * (1.0 - far * 0.6);
            }
            col = mix(col, b, body * (1.0 - far * 0.45));
        }
    }

    // the road: black, wet, a little of the sky in it
    var rip = 0.0;
    if below > 0.0 {
        let t = v.camh * v.lens / max(below, 0.004);
        let wx = dir.x * t / max(1.0, 0.001);
        let wz = dir.z * t + beats * nightdrive_SPEED;
        let near = exp(-t * 0.035);
        rip = (noise2(vec2<f32>(wx * 0.9, wz * 0.55)) - 0.5) * 2.0 * near + (noise2(vec2<f32>(p.x * 60.0, p.y * 140.0)) - 0.5) * 0.7;
        var road = night * (0.0025 + 0.012 * exp(-below * 9.0));
        road *= 0.75 + 0.5 * noise2(vec2<f32>(wx * 0.5, wz * 0.12));
        let aa = 0.04 + t * 0.006;
        let lane = max(1.0 - smoothstep(0.08, 0.08 + aa, abs(abs(wx) - 3.6)), 0.0);
        let edge = 1.0 - smoothstep(0.1, 0.1 + aa, abs(abs(wx) - 8.4));
        let dash = smoothstep(0.55, 0.62, fract(wz / 11.0)) * (1.0 - smoothstep(0.93, 1.0, fract(wz / 11.0)));
        road += (lane * dash + edge * 0.6) * vec3<f32>(0.05, 0.045, 0.04) * near;
        col = road * smoothstep(0.0, 0.012, below) + col * (1.0 - smoothstep(0.0, 0.012, below));
    }

    // the far city: small discs of every colour heaped along the horizon
    let hy = p.y - v.hor;
    if hy > -0.01 && hy < 0.2 {
        let q = vec2<f32>(p.x, hy) / 0.038;
        let c0 = vec2<i32>(floor(q));
        for (var j = -1; j <= 0; j++) {
            for (var i = -1; i <= 0; i++) {
                let c = c0 + vec2<i32>(i, j) + select(vec2<i32>(0), vec2<i32>(1, 0), fract(q.x) > 0.5) + select(vec2<i32>(0), vec2<i32>(0, 1), fract(q.y) > 0.5);
                let r = rand23(c);
                if r.x > 0.55 * exp(-f32(c.y) * 0.55) || c.y < 0 {
                    continue;
                }
                let at = vec2<f32>(c) + vec2<f32>(0.5) + (r.yz - vec2<f32>(0.5)) * 0.6;
                let rad = 0.22 + 0.34 * fract(r.y * 7.0);
                var tint = amber;
                if r.z < 0.2 {
                    tint = nightdrive_neon(i32(r.y * 9.0));
                } else if r.z < 0.34 {
                    tint = vec3<f32>(0.7, 0.8, 1.0);
                } else if r.z < 0.46 {
                    tint = vec3<f32>(1.0, 0.08, 0.04);
                }
                col += tint * nightdrive_disc(length(q - at), rad) * (0.1 + 0.6 * fract(r.z * 13.0) * fract(r.z * 13.0));
            }
        }
    }

    // the hook: into a tunnel, faster; lights rush over the roof and down both walls
    var front = 1.0;
    if hook > 0.01 {
        let in_ = smoothstep(0.0, 1.0, hook);
        var tc = nightdrive_tunnel(dir, v.camh, beats, pulse);
        if below > 0.0 {
            // the same walls, seen in the wet road and pulled long
            var m = vec3<f32>(0.0);
            for (var i = 0; i < 6; i++) {
                let dy = -dir.y * (0.45 + 0.22 * f32(i)) + rip * 0.016;
                m += nightdrive_tunnel(vec3<f32>(dir.x + rip * 0.008, max(dy, 0.001), dir.z), -v.camh, beats, pulse).rgb
                    * vec3<f32>(1.0);
            }
            tc = vec4<f32>(m / 6.0 * (0.25 + 0.4 * sat(0.55 + rip)), 0.9);
        }
        col = col * (1.0 - 0.7 * in_ * tc.a) + tc.rgb * in_;
        // the lamps of the open road stay where they are nearer than the walls
        front = 1.0 - 0.7 * in_ * tc.a;
    }
    // billboards with the cover, the further one first, and their light in the wet road
    var seen = 0.0;
    for (var k = 0; k < 4; k++) {
        let tunnel = k >= 2;
        let B = nightdrive_board(1 - (k & 1), tunnel);
        if B.fade <= 0.0 {
            continue;
        }
        let S = nightdrive_board_at(v.camh, dir, B, v.lens, 0.004, tunnel, false);
        col = mix(col, S.rgb, S.a);
        seen = max(seen * (1.0 - S.a), S.a);
        // its glow in the wet air
        let mid = nightdrive_proj(B.c, v);
        let r = v.lens * B.h / mid.z;
        let dd = (p - mid.xy) / r;
        col += soft_at(vec2<f32>(0.5)) * exp(-dot(dd, dd) * 0.5) * 0.030 * B.fade * (1.0 - S.a);
        if below > 0.0 {
            var m = vec3<f32>(0.0);
            for (var j = 0; j < 5; j++) {
                let up = -dir.y * (0.62 + 0.19 * f32(j)) + rip * 0.010;
                let R = nightdrive_board_at(-v.camh, vec3<f32>(dir.x + rip * 0.012, max(up, 0.0005), dir.z), B, v.lens, 0.016, tunnel, true);
                m += R.rgb * R.a;
            }
            col += m / 5.0 * (0.42 + 0.35 * rip) * smoothstep(0.0, 0.01, below);
        }
    }
    let ground_ = col;
    col = vec3<f32>(0.0);

    // street lamps, both verges, one passing per beat
    let phase = fract(beats);
    let gap = 13.0;
    for (var side = 0; side < 2; side++) {
        let x = select(-9.5, 9.5, side == 1);
        for (var k = 0; k < 13; k++) {
            let z = (f32(k) + 1.0 - phase) * gap - 4.0 + f32(side) * 5.0;
            let at = nightdrive_proj(vec3<f32>(x, 7.0, z), v);
            if at.z < 1.5 {
                continue;
            }
            let r = 0.015 + 0.34 / at.z;
            let fade = (1.0 - smoothstep(120.0, 165.0, z)) * smoothstep(1.5, 6.0, at.z);
            let my = v.lens * (-7.0 - v.camh) / at.z + v.hor;
            col += nightdrive_light(p, rip, at.xy, my, r, amber * 2.2 * fade * pulse / (1.0 + r * 9.0), v.hor, 1.0);
        }
    }

    // cars ahead: pairs of red tail lights drifting nearer and further
    for (var k = 0; k < 5; k++) {
        let r = rand23(vec2<i32>(k, 41));
        let x = (f32(k % 3) - 1.0) * 3.6 + 1.8 * step(f32(k), 2.5);
        let z = 13.0 + f32(k) * 13.0 + 7.0 * sin(l.travel * (0.07 + 0.05 * r.x) + r.y * TAU);
        for (var s = -1; s <= 1; s += 2) {
            let at = nightdrive_proj(vec3<f32>(x + f32(s) * 0.75, 0.85, z), v);
            if at.z < 4.0 {
                continue;
            }
            let rad = 0.011 + 0.36 / at.z;
            let my = v.lens * (-0.85 - v.camh) / at.z + v.hor;
            col += nightdrive_light(p, rip, at.xy, my, rad, vec3<f32>(3.2, 0.09, 0.05) * (0.85 + 0.4 * l.beat), v.hor, 1.0);
        }
    }
    // oncoming head lights beyond the barrier
    for (var k = 0; k < 4; k++) {
        let r = rand23(vec2<i32>(k, 57));
        let z = 150.0 - fract(beats * 2.0 * nightdrive_SPEED / 148.0 + f32(k) * 0.25 + r.x * 0.1) * 148.0;
        for (var s = -1; s <= 1; s += 2) {
            let at = nightdrive_proj(vec3<f32>(-13.0 - 3.0 * step(0.5, r.y) + f32(s) * 0.7, 0.8, z), v);
            if at.z < 4.0 {
                continue;
            }
            let rad = 0.012 + 0.34 / at.z;
            let my = v.lens * (-0.8 - v.camh) / at.z + v.hor;
            let fade = 1.0 - smoothstep(110.0, 150.0, z);
            col += nightdrive_light(p, rip, at.xy, my, rad, vec3<f32>(2.4, 2.3, 2.6) * fade, v.hor, 1.0);
        }
    }
    // signs: tall neon tubes and small round lights in the cover's colours
    for (var k = 0; k < 8; k++) {
        let r = rand23(vec2<i32>(k, 77));
        let sx = select(-1.0, 1.0, (k & 1) == 0);
        let z = fract(f32(k) / 8.0 - beats * nightdrive_SPEED / 150.0) * 150.0 + 6.0;
        let at = nightdrive_proj(vec3<f32>(sx * (13.0 + 7.0 * r.x), 2.5 + 6.0 * r.y, z), v);
        if at.z < 4.0 {
            continue;
        }
        let c = nightdrive_neon(k);
        let fade = (1.0 - smoothstep(100.0, 145.0, z)) * (1.0 - seen);   // they stand behind the billboards
        let tall = v.lens * (1.0 + 2.6 * r.z) / at.z;
        let wide = 0.004 + v.lens * 0.16 / at.z;
        let d = length(vec2<f32>(p.x - at.x, max(abs(p.y - at.y) - tall, 0.0)));
        if (k % 3) != 2 {
            col += c * ((1.0 - smoothstep(wide * 0.6, wide * 1.5, d)) * 1.3 + exp(-d / (wide * 4.0)) * 0.09) * fade;
            if p.y < v.hor {
                let my = v.lens * (-(2.5 + 6.0 * r.y) - v.camh) / at.z + v.hor;
                let x = (p.x - at.x + rip * 0.015) / (wide * 1.3);
                let y = (p.y - my) / (tall * 2.0 + 0.05);
                col += c * exp(-x * x) * exp(-y * y) * 0.28 * fade;
            }
        } else {
            let my = v.lens * (-(2.5 + 6.0 * r.y) - v.camh) / at.z + v.hor;
            col += nightdrive_light(p, rip, at.xy, my, 0.008 + 0.3 / at.z, c * 1.5 * fade, v.hor, 1.0);
        }
    }

    // The lights stand in front of the billboards. What they cover is kept in alpha: the last pass draws the boards once
    // more, sharper, and must leave these lights on top.
    // Lamps between us and a billboard are held back, so that they don't smear over the cover.
    let lights = col * front * (1.0 - 0.82 * seen);
    seen *= exp(-luma(lights) * 3.0);
    return vec4<f32>(ground_ + lights, seen);
}

// --- pass 2: the view through mist --- //

@fragment
fn fs_nightdrive_blur(f: Full) -> @location(0) vec4<f32> {
    let px = vec2<f32>(1.0 / aspect(), 1.0);
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < 24; i++) {
        let a = f32(i) * 2.39996;
        let r = sqrt((f32(i) + 0.5) / 24.0) * 0.05;
        sum += min(flow_at(f.uv + vec2<f32>(cos(a), sin(a)) * r * px).rgb, vec3<f32>(3.0));
    }
    return vec4<f32>(sum / 24.0, 1.0);
}

// --- pass 3: the glass, the words, the cabin --- //

struct NightdriveDrop {
    off: vec2<f32>,   // from the drop's middle, in its own radii
    r: f32,           // radius on screen
    a: f32,           // coverage
    clear: f32,       // mist wiped away here
}

fn nightdrive_none() -> NightdriveDrop {
    return NightdriveDrop(vec2<f32>(0.0), 0.0, 0.0, 0.0);
}

fn nightdrive_over(a: NightdriveDrop, b: NightdriveDrop) -> NightdriveDrop {
    if b.a > a.a {
        return NightdriveDrop(b.off, b.r, b.a, max(a.clear, b.clear));
    }
    return NightdriveDrop(a.off, a.r, a.a, max(a.clear, b.clear));
}

// Beads that sit on the glass. `age`: beats since the wiper passed, so they come back one by one.
fn nightdrive_beads(g: vec2<f32>, cell: f32, salt: i32, many: f32, lo: f32, hi: f32, age: f32) -> NightdriveDrop {
    let q = g / cell;
    let c = vec2<i32>(floor(q));
    let r = rand23(c + vec2<i32>(salt * 131, salt * 57));
    if r.x > many {
        return nightdrive_none();
    }
    let back = smoothstep(0.0, 0.5, age - r.x / many * 1.8 - 0.1);
    if back <= 0.0 {
        return nightdrive_none();
    }
    let rad = mix(lo, hi, r.y * r.y);
    let k = rand23(c + vec2<i32>(salt * 17 + 5, salt * 29 + 9));
    let room = max(0.5 - rad, 0.0);
    let mid = vec2<f32>(0.5) + (k.xy - vec2<f32>(0.5)) * 2.0 * room;
    var d = (fract(q) - mid) / rad;
    // no drop is a perfect circle
    d.y *= 1.0 - 0.14 * k.z;
    d *= 1.0 + 0.09 * sin(atan2(d.y, d.x) * 3.0 + k.z * 40.0) + 0.05 * d.y;
    let m = length(d);
    if m >= 1.0 {
        return nightdrive_none();
    }
    return NightdriveDrop(d, rad * cell, (1.0 - smoothstep(0.84, 1.0, m)) * back, 0.0);
}

// Big drops that stick, slip and run, one to a column, leaving a clear track with beads in it.
// `g` has -y along the way the water runs.
fn nightdrive_runners(g: vec2<f32>, width: f32, salt: i32, t: f32, size: f32, age: f32) -> NightdriveDrop {
    let col = floor(g.x / width);
    let r = rand23(vec2<i32>(i32(col), salt));
    let span = 1.7;
    let period = 3.5 + 6.0 * r.x;
    let clock = t / period + r.y;
    let turn_ = floor(clock);
    let k = rand23(vec2<i32>(i32(col) * 7 + salt, i32(turn_)));
    if k.x > 0.8 {
        return nightdrive_none();
    }
    // it moves in jerks
    let u = fract(clock);
    let steps = 7.0 + floor(k.y * 6.0);
    let su = u * steps;
    let jerk = (floor(su) + smoothstep(0.45, 1.0, fract(su))) / steps;
    let go = mix(u, jerk, 0.85);
    let top = 0.62;
    let yd = top - go * span;
    let rad = size * (0.65 + 0.55 * k.z);
    let room = max(width * 0.5 - rad * 1.2, 0.0);
    let cx = (col + 0.5) * width;
    let wig = sin(g.y * 23.0 + k.y * 30.0) * 0.45 + sin(g.y * 57.0 + k.z * 20.0) * 0.25;
    let wigd = sin(yd * 23.0 + k.y * 30.0) * 0.45 + sin(yd * 57.0 + k.z * 20.0) * 0.25;
    let lane = cx + (r.z - 0.5) * room;
    var out = nightdrive_none();
    var d = vec2<f32>(g.x - (lane + wigd * room), g.y - yd) / rad;
    // a teardrop: blunt below, drawn out above
    d.y /= 1.15 + 0.35 * step(0.0, d.y);
    d.x *= 1.0 + 0.25 * sat(d.y);
    let m = length(d);
    if m < 1.0 {
        out = NightdriveDrop(d, rad, 1.0 - smoothstep(0.82, 1.0, m), 1.0);
    }
    let above = g.y - yd;
    if above > 0.0 && g.y < top {
        let tx = (g.x - (lane + wig * room)) / (rad * 0.8);
        let fresh = 1.0 - smoothstep(0.1, 0.9, above);
        let track = (1.0 - smoothstep(0.6, 1.15, abs(tx))) * fresh;
        out.clear = max(out.clear, track);
        // beads left behind
        let by = g.y / (rad * 0.95);
        let bi = floor(by);
        let br = rand23(vec2<i32>(i32(bi), i32(col) * 3 + salt));
        let brad = rad * (0.16 + 0.26 * br.x) * (0.4 + 0.6 * fresh);
        let bd = vec2<f32>(g.x - (lane + wig * room + (br.y - 0.5) * rad * 0.5), (fract(by) - 0.5) * rad * 0.95) / brad;
        let bm = length(bd);
        if bm < 1.0 && br.z < 0.8 && above > rad * 1.4 && out.a <= 0.0 {
            out = NightdriveDrop(bd, brad, (1.0 - smoothstep(0.8, 1.0, bm)) * smoothstep(0.02, 0.25, fresh), out.clear);
        }
    }
    let wiped = smoothstep(0.1, 0.8, age);
    out.a *= wiped;
    out.clear *= wiped;
    return out;
}

// The wiper: swings out and back once in eight beats. Returns (blade angle, moving 0..1).
const nightdrive_PIVOT: vec2<f32> = vec2<f32>(-0.2, -0.86);
const nightdrive_A0: f32 = 3.02;
const nightdrive_A1: f32 = 0.34;
const nightdrive_HALF: f32 = 1.1;   // beats for one stroke
const nightdrive_CYCLE: f32 = 8.0;

fn nightdrive_wiper_angle(b: f32) -> f32 {
    var s = 0.0;
    if b < nightdrive_HALF {
        s = 0.5 - 0.5 * cos(PI * b / nightdrive_HALF);
    } else if b < 2.0 * nightdrive_HALF {
        s = 0.5 + 0.5 * cos(PI * (b - nightdrive_HALF) / nightdrive_HALF);
    }
    return mix(nightdrive_A0, nightdrive_A1, s);
}

// Beats since the blade last passed this point.
fn nightdrive_wiped(p: vec2<f32>, b: f32) -> f32 {
    let d = p - nightdrive_PIVOT;
    let r = length(d);
    if r < 0.32 || r > 1.34 {
        return 20.0;
    }
    let a = (atan2(d.y, d.x) - nightdrive_A0) / (nightdrive_A1 - nightdrive_A0);
    if a < 0.0 || a > 1.0 {
        return 20.0;
    }
    let t_out = acos(clamp(1.0 - 2.0 * a, -1.0, 1.0)) / PI * nightdrive_HALF;
    let t_back = 2.0 * nightdrive_HALF - t_out;
    var age = b + nightdrive_CYCLE - t_back;
    if b >= t_out {
        age = b - t_out;
    }
    if b >= t_back {
        age = b - t_back;
    }
    return age;
}

// The view with the billboards drawn once more at full size, so that the cover is not made of half-size pixels.
// Alpha: how much of this point is billboard.
fn nightdrive_boards(p: vec2<f32>, under: vec4<f32>) -> vec4<f32> {
    if under.a < 0.004 {
        return vec4<f32>(under.rgb, 0.0);
    }
    let v = nightdrive_view();
    let dir = vec3<f32>(p.x / v.lens, (p.y - v.hor) / v.lens, 1.0);
    var c = vec4<f32>(under.rgb, 0.0);
    for (var k = 0; k < 4; k++) {
        let tunnel = k >= 2;
        let B = nightdrive_board(1 - (k & 1), tunnel);
        if B.fade <= 0.0 {
            continue;
        }
        let S = nightdrive_board_at(v.camh, dir, B, v.lens, 0.0018, tunnel, false);
        let a = S.a * under.a;
        c = vec4<f32>(mix(c.rgb, S.rgb, a), max(c.a * (1.0 - a), a));
    }
    return c;
}

// What stands beyond the glass at a screen point.
fn nightdrive_beyond(p: vec2<f32>) -> vec4<f32> {
    return nightdrive_boards(p, flow_at(uncentred(p)));
}

fn nightdrive_box(p: vec2<f32>, h: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - h + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_nightdrive(f: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let v = nightdrive_view();
    let p = centred(f.uv);
    let uv = f.uv;
    let asp = aspect();
    let beats = l.pace.y;
    let night = nightdrive_night();

    let cycle = beats - floor(beats / nightdrive_CYCLE) * nightdrive_CYCLE;
    var age = nightdrive_wiped(p, cycle);
    if beats < nightdrive_CYCLE && age > beats {
        age = 20.0;
    }

    // how near the letters are: the water keeps off them
    let veil = words_lod(uv, 4.5).a;
    let near = smoothstep(0.0, 0.22, words_lod(uv, 3.0).a + veil);

    // water on the glass
    let drift = vec2<f32>(0.0, l.travel * 0.0022);
    let g = (p - vec2<f32>(0.0, 0.05)) / v.glass;
    var drop = nightdrive_beads(g - drift, 0.05, 1, 0.42, 0.1, 0.34, age);
    drop = nightdrive_over(drop, nightdrive_beads(g - drift * 1.6 + vec2<f32>(0.37, 0.21), 0.125, 2, 0.3, 0.12, 0.3, age));
    let w = g;
    let t = l.time + l.travel * 0.35;
    drop = nightdrive_over(drop, nightdrive_runners(w, 0.13, 11, t, 0.019, age));
    drop = nightdrive_over(drop, nightdrive_runners(w + vec2<f32>(0.061, 0.0), 0.23, 23, t * 0.8, 0.031, age));
    let micro = nightdrive_beads(g - drift * 0.5, 0.0145, 5, 0.48, 0.16, 0.42, age * 1.6);

    // the view: a little soft through the wet glass, milky where the mist has gathered
    let mist = smoothstep(0.1, 3.0, age) * (1.0 - drop.clear);
    let sharp = nightdrive_beyond(p);
    let soft = dye_at(uv).rgb;
    let board = sharp.a;
    let fogged = mix(flow_at(uv).rgb, soft, 0.62) + night * 0.0035;
    // a lit billboard cuts through the mist better than small lamps do
    var col = mix(sharp.rgb, fogged, mist * (0.92 - 0.42 * board));

    // the fine droplets of the mist catch whatever light is behind them
    if micro.a > 0.0 && drop.a < 0.5 {
        let lit = dye_at(uncentred(p - micro.off * micro.r * v.glass * 9.0)).rgb;
        let m = length(micro.off);
        let k = micro.a * (1.0 - drop.clear) * (1.0 - 0.85 * near) * (1.0 - 0.45 * board) * 0.8;
        col = mix(col, lit * (1.45 - 0.9 * m * m) + night * 0.003, k);
    }

    // the drops: little lenses, the world upside down and sharp in them
    if drop.a > 0.0 {
        let off = drop.off * drop.r * v.glass;
        var o = off;
        // runners were measured in the turned frame: turn back
        let m = length(drop.off);
        let at = p - o * (3.6 + 2.6 * m * m) + vec2<f32>(0.0, 0.015);
        var seen = nightdrive_beyond(at).rgb * 1.55 + dye_at(uncentred(at)).rgb * 0.75 + night * 0.01;
        let wa = words_at(uncentred(at));
        seen = mix(seen, wa.rgb * 1.2, wa.a * 0.55);
        // dark rim, bright lower lip where the light gathers, one small glint
        seen *= 1.0 - 0.82 * smoothstep(0.55, 1.0, m);
        let lip = smoothstep(0.45, 0.8, m) * (1.0 - smoothstep(0.8, 0.97, m)) * smoothstep(0.1, -0.8, drop.off.y / max(m, 0.01));
        seen += (dye_at(uncentred(p + vec2<f32>(0.0, 0.14))).rgb * 2.2 + night * 0.035) * lip;
        let gl = length(drop.off - vec2<f32>(-0.3, 0.42));
        seen += (dye_at(uncentred(p + vec2<f32>(-0.1, 0.2))).rgb + vec3<f32>(0.04)) * (1.0 - smoothstep(0.06, 0.2, gl)) * 1.6;
        col = mix(col, seen, drop.a * (1.0 - 0.9 * near));
    }

    // the wiper: a dark soft blade on a thin arm
    let ang = nightdrive_wiper_angle(cycle);
    let d = p - nightdrive_PIVOT;
    let dir = vec2<f32>(cos(ang), sin(ang));
    let along = dot(d, dir);
    let across = d.x * dir.y - d.y * dir.x;
    if along > 0.0 && along < 1.36 {
        let blade = smoothstep(0.34, 0.4, along) * (1.0 - smoothstep(1.3, 1.36, along));
        let w1 = 0.017;
        let body = (1.0 - smoothstep(w1 * 0.6, w1 * 1.4, abs(across))) * blade;
        let bow = across + 0.034 * sin(sat((along - 0.05) / 0.95) * PI);
        let arm = (1.0 - smoothstep(0.006, 0.012, abs(bow))) * (1.0 - smoothstep(0.92, 1.0, along));
        let shadow = (1.0 - smoothstep(0.0, 0.07, abs(across))) * blade * 0.4;
        col *= 1.0 - shadow;
        col = mix(col, vec3<f32>(0.0022, 0.0025, 0.0032), max(body, arm));
        let lit = dye_at(uv + vec2<f32>(0.0, -0.08)).rgb;
        col += (lit * 0.35 + night * 0.004) * (1.0 - smoothstep(0.001, 0.004, abs(across + w1 * 0.25))) * blade;
        col += lit * 0.3 * (1.0 - smoothstep(0.001, 0.003, abs(bow - 0.004))) * arm;
        // a bead of water pushed along its edge
        col += soft * (1.0 - smoothstep(0.002, 0.005, abs(across - w1 * 1.2))) * blade * (1.4 + 1.2 * noise1(along * 60.0));
    }

    // the words, standing just beyond the glass: a calm dark behind, a halo in the mist, long reflections
    let cov = words_at(uv);
    col *= (1.0 - 0.8 * smoothstep(0.0, 0.28, veil)) * (1.0 - 0.5 * smoothstep(0.0, 0.16, words_lod(uv, 6.0).a));
    col += halo_at(uv) * 0.16 * (1.0 + 0.5 * mist) * (1.0 - cov.a);
    let road = v.hor - p.y;
    if road > 0.0 {
        let mirror = 1.0 - (v.hor + 0.5) - 0.03;
        let rip = noise2(vec2<f32>(p.x * 14.0, p.y * 90.0 + beats * 4.0)) - 0.5;
        let src = 0.5 - v.hor - (uv.y - 0.5 + v.hor) * 0.5 + 0.02;
        var refl = vec3<f32>(0.0);
        for (var i = 0; i < 7; i++) {
            let c = words_lod(vec2<f32>(uv.x + rip * 0.016, src + (f32(i) - 3.0) * 0.022), 3.0);
            refl += c.rgb * c.a;
        }
        col += refl * 0.09 * smoothstep(0.0, 0.08, road) * sat(0.5 + rip * 1.8);
    }
    col = mix(col, cov.rgb * 2.1, cov.a);

    // --- the cabin --- //
    let glow = mix(lamp(1), lamp(0), 0.3);
    let passing = dye_at(vec2<f32>(uv.x, 0.45)).rgb;
    // the dashboard: a soft dark swell over the wheel on the driver's side
    let wx = -0.27 * asp;
    let gx = p.x - wx;
    let dash = -0.385 + 0.05 * exp(-pow(gx / 0.24, 4.0)) - 0.03 * pow(p.x / asp * 2.0, 2.0);
    let inside = smoothstep(dash + 0.008, dash - 0.008, p.y);
    // the lamps outside lay a soft edge of light along its top
    col += passing * 0.1 * exp(-abs(p.y - dash - 0.006) * 260.0);
    if inside > 0.0 {
        let depth = dash - p.y;
        var c = vec3<f32>(0.0022, 0.0024, 0.0032);
        c += passing * 0.09 * exp(-depth * 30.0);
        // a strip of accent light along the trim
        c += lamp(2) * 0.16 * exp(-pow((depth - 0.045 - 0.02 * (p.x / asp)) / 0.0022, 2.0)) * smoothstep(-0.2, 0.3, p.x);
        col = mix(col, c, inside);
    }
    // the steering wheel: the top of its rim, lit from the road
    let wq = (p - vec2<f32>(wx, -0.775)) * vec2<f32>(0.82, 1.0);
    let wr = length(wq);
    let rim = 1.0 - smoothstep(0.026, 0.033, abs(wr - 0.335));
    if rim > 0.0 {
        let n = (wr - 0.335) / 0.03;
        var c = vec3<f32>(0.0016, 0.0018, 0.0024);
        c += (passing * 0.25 + glow * 0.004) * smoothstep(0.35, 1.0, n) + glow * 0.02 * smoothstep(-0.4, -1.0, n);
        col = mix(col, c, rim);
    }
    // the pillar on the left, and the door frame on the right
    let edge = -0.5 * asp + 0.035 + 0.11 * sat(0.5 - p.y);
    let pil = smoothstep(edge + 0.012, edge - 0.012, p.x);
    let past_ = vec3<f32>(0.0018, 0.002, 0.0028) + passing * 0.05 * exp((p.x - edge) * 30.0);
    col = mix(col, past_, pil);
    col += passing * 0.16 * exp(-pow((p.x - edge - 0.012) / 0.003, 2.0));
    let redge = 0.5 * asp - 0.02;
    let rp = smoothstep(redge - 0.012, redge + 0.012, p.x);
    col = mix(col, vec3<f32>(0.0018, 0.002, 0.0028), rp);
    // the mirror, top right: a little of the road behind in it
    let mc = vec2<f32>(0.5 * asp - 0.27, 0.425);
    let mq = turn(p - mc, 0.04);
    let md = nightdrive_box(mq, vec2<f32>(0.19, 0.06), 0.045);
    if md < 0.05 {
        let stem = (1.0 - smoothstep(0.008, 0.011, abs(mq.x - 0.02))) * step(0.03, mq.y);
        col = mix(col, vec3<f32>(0.0018), stem);
        var c = vec3<f32>(0.0022, 0.0024, 0.003) + passing * 0.12 * smoothstep(-0.02, 0.0, md);
        let gd = nightdrive_box(mq, vec2<f32>(0.176, 0.047), 0.033);
        if gd < 0.0 {
            // the cabin behind, dark, and the rear window with the road running away in it
            var back = vec3<f32>(0.004, 0.0045, 0.006);
            let win = nightdrive_box(mq - vec2<f32>(0.0, 0.004), vec2<f32>(0.14, 0.032), 0.028);
            if win < 0.004 {
                let y = mq.y + 0.004;
                var view = night * (0.006 + 0.05 * exp(-abs(y) * 70.0)) + nightdrive_amber() * 0.09 * exp(-abs(y) * 110.0);
                for (var k = 0; k < 4; k++) {
                    let z = fract(f32(k) / 4.0 - beats * 0.12);
                    let sx = select(-1.0, 1.0, (k & 1) == 0);
                    let d = length(mq - vec2<f32>(sx * (0.012 + 0.11 * (1.0 - z)), -0.002 + 0.024 * (1.0 - z)));
                    view += nightdrive_amber() * (nightdrive_disc(d, 0.0025 + 0.006 * (1.0 - z)) * 1.1 + exp(-d * 160.0) * 0.2) * (1.0 - z);
                }
                // somebody's headlights, following
                for (var k = -1; k <= 1; k += 2) {
                    let d = length(mq - vec2<f32>(-0.035 + sin(l.time * 0.2) * 0.012 + f32(k) * 0.016, -0.012));
                    view += vec3<f32>(1.5, 1.45, 1.35) * (nightdrive_disc(d, 0.007) + exp(-d * 140.0) * 0.25);
                }
                back = mix(back, view, 1.0 - smoothstep(-0.004, 0.004, win));
            }
            c = back * 2.2 + vec3<f32>(0.006) * smoothstep(0.0, 0.05, mq.y + mq.x * 0.3);
        }
        col = mix(col, c, 1.0 - smoothstep(-0.003, 0.003, md));
    }
    // letters are never covered by the cabin
    col = mix(col, cov.rgb * 2.1, cov.a * max(max(inside, rp), pil));
    return vec4<f32>(col, 1.0);
}
