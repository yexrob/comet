struct Now {
    scale: f32,
    time: f32,
    dense: f32,  // from 0 at the first step to 1 at the last
    edge: f32,   // the middle of the knob: what is filled ends there
    last: f32,   // how much it is the last step
    out: f32,    // how much further than the row the view goes
    wide: f32,   // the row
    _pad: f32,
}
@group(0) @binding(0) var<uniform> now: Now;

@vertex
fn corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1), 0.0, 1.0);
}

fn hash(p: vec2f) -> f32 {
    var q = fract(p * vec2f(0.1031, 0.1030));
    q += dot(q, q.yx + 33.33);
    return fract((q.x + q.y) * q.x);
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = mix(hash(i), hash(i + vec2f(1.0, 0.0)), u.x);
    let b = mix(hash(i + vec2f(0.0, 1.0)), hash(i + vec2f(1.0, 1.0)), u.x);
    return mix(a, b, u.y);
}

fn cloud(at: vec2f) -> f32 {
    var p = at;
    var sum = 0.0;
    var part = 0.5;
    for (var i = 0; i < 4; i++) {
        sum += part * noise(p);
        p = vec2f(1.6 * p.x - 1.2 * p.y, 1.2 * p.x + 1.6 * p.y) + 7.3;
        part *= 0.5;
    }
    return sum / 0.9375;
}

// Blue as the fill of the track, or as violet as it gets.
fn tint(v: f32) -> vec3f {
    var blue = mix(vec3f(0.03, 0.27, 0.92), vec3f(0.05, 0.45, 1.0), smoothstep(0.0, 0.35, v));
    blue = mix(blue, vec3f(0.25, 0.76, 1.0), smoothstep(0.35, 0.7, v));
    var most = mix(vec3f(0.17, 0.07, 0.40), vec3f(0.45, 0.17, 0.88), smoothstep(0.0, 0.36, v));
    most = mix(most, vec3f(0.98, 0.30, 0.62), smoothstep(0.34, 0.62, v));
    return mix(blue, most, now.last);
}

// Two layers of stars go by, the nearer one faster.
fn stars(p: vec2f, many: f32, drift: f32, size: f32) -> f32 {
    var sum = 0.0;
    for (var layer = 0; layer < 2; layer++) {
        let k = f32(layer);
        let grid = select(8.5, 13.0, layer == 0);
        let q = p + vec2f(now.time * drift * select(0.55, 1.0, layer == 0), sin(now.time * 0.3 + k) * 1.5);
        let i = floor(q / grid);
        let any = hash(i + k * 31.0);
        if any < many {
            let place = vec2f(hash(i + 3.1), hash(i + 9.7)) * 0.7 + 0.15;
            let big = size * mix(0.5, 1.25, hash(i + 5.5));
            let blink = 0.55 + 0.45 * sin(now.time * mix(1.2, 3.0, hash(i + 1.9)) + any * 40.0);
            sum += (1.0 - smoothstep(big - 0.3, big + 0.7, length(q - (i + place) * grid))) * blink;
        }
    }
    return min(sum, 1.0);
}

// How far the mist goes over one side of the track, in points.
fn reach(x: f32, side: f32) -> f32 {
    let t = now.time;
    let wide = cloud(vec2f(x * 0.020 + t * 0.16, side + t * 0.10));
    let fine = cloud(vec2f(x * 0.050 + t * 0.30, side + 19.0 + t * 0.17));
    return 21.0 * smoothstep(0.30, 0.78, wide) * mix(0.45, 1.0, fine) + 2.5;
}

@fragment
fn drift(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let r = 17.0;
    let p = at.xy / now.scale - now.out - vec2f(0.0, 5.0);
    let t = now.time;
    let dense = now.dense;
    let last = now.last;
    let soft = 0.7 / now.scale;

    // At the last step the track goes on under the knob to its end.
    let end = mix(max(now.edge, r), now.wide - r, last);
    let d = distance(p, vec2f(clamp(p.x, r, end), r)) - r;
    let filled = (1.0 - smoothstep(-soft, soft, d)) * select(1.0, last, p.x > now.edge);
    let o = max(d, 0.0);

    let q = p * vec2f(0.013, 0.03) + vec2f(t * 0.10, t * 0.03);
    let a = cloud(q + cloud(q * 1.7 + t * 0.06) * 1.5);
    let g = cloud(q * 2.3 - vec2f(t * 0.14, 0.0) + 3.0);
    let glow = exp(-pow((p.x / max(now.edge, 1.0) - 0.5 - 0.3 * sin(t * 0.45)) * 2.2, 2.0));
    let calm = mix(0.10, 0.20, dense) + (smoothstep(0.36, 0.78, a) * 0.42 + g * 0.14) * mix(0.35, 1.0, dense) + glow * 0.14 * dense;
    let most = 0.02 + 0.40 * smoothstep(0.3, 0.8, a) * (0.35 + 0.65 * glow) + 0.10 * g + 0.10 * glow;
    let v = mix(calm, most, last);

    let shine = stars(p, mix(0.05, 0.62, dense), mix(3.0, 11.0, dense), mix(0.75, 1.05, dense));
    let white = mix(vec3f(0.86, 0.96, 1.0), vec3f(1.0, 0.93, 0.98), last);
    var color = mix(tint(v), white, shine * 0.92);
    // A little light at the rim, as of glass.
    color += 0.10 * dense * smoothstep(-3.5, -0.5, d) * smoothstep(0.2, -1.0, (p.y - r) / r) * (1.0 - last);

    // Around it a glow, and at the last step mist that drifts out, on both
    // sides, and round the end without a seam.
    let ends = smoothstep(now.edge + 10.0, now.edge - 10.0, p.x);
    let halo = exp(-o / mix(2.0, 6.0, dense)) * smoothstep(0.45, 1.0, dense) * 0.36 * ends;
    var around = vec4f(mix(vec3f(0.10, 0.45, 1.0), vec3f(0.55, 0.22, 0.98), last) * halo, halo);
    let far = mix(reach(p.x + o * 0.8, 0.0), reach(p.x + o * 0.8, 37.0), smoothstep(r - 9.0, r + 9.0, p.y)) * last * ends;
    let mist = clamp(1.0 - o / max(far, 0.05), 0.0, 1.0);
    // It goes on where the inside ends, thinner and thinner.
    let thick = smoothstep(0.0, 0.85, mist) * mix(0.80, 1.0, g) * smoothstep(now.out + 5.0, now.out - 4.0, o);
    around = vec4f(tint(mix(v, max(v, 0.26), smoothstep(0.0, 9.0, o))) * thick, thick) + around * (1.0 - thick);
    let lost = shine * smoothstep(0.10, 0.55, mist) * last;
    around = vec4f(white * lost, lost) + around * (1.0 - lost);
    return vec4f(min(color, vec3f(1.0)) * filled, filled) + around * (1.0 - filled);
}
