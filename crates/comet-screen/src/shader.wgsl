struct Frame {
    // The view's size, and the picture's place in it: all in pixels.
    size: vec2f,
    radius: f32,
    dark: f32,
    picture: vec4f,
    pointer: vec4f,
    // The picture is brightness and color; and the view wants light, not
    // what is stored.
    film: f32,
    linear: f32,
    // So much of the texture is the picture, from its upper left corner.
    crop: vec2f,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var smooth_one: sampler;
@group(0) @binding(2) var picture: texture_2d<f32>;
@group(0) @binding(3) var pointer: texture_2d<f32>;
@group(0) @binding(4) var glow: texture_2d<f32>;
@group(0) @binding(5) var tint: texture_2d<f32>;

// BT.709, all of the range.
fn seen(uv: vec2f) -> vec3f {
    let first = textureSampleLevel(picture, smooth_one, uv, 0.0);
    if frame.film == 0.0 {
        return first.rgb;
    }
    let c = textureSampleLevel(tint, smooth_one, uv, 0.0).rg - 128.0 / 255.0;
    let color = clamp(
        vec3f(first.r + 1.5748 * c.y, first.r - 0.1873 * c.x - 0.4681 * c.y, first.r + 1.8556 * c.x),
        vec3f(0.0),
        vec3f(1.0),
    );
    let light = select(pow((color + 0.055) / 1.055, vec3f(2.4)), color / 12.92, color <= vec3f(0.04045));
    return mix(color, light, frame.linear);
}

struct Corner {
    @builtin(position) at: vec4f,
    @location(0) uv: vec2f,
};

fn corner(i: u32, rect: vec4f) -> Corner {
    let uv = vec2f(f32(i & 1u), f32(i >> 1u));
    let p = (rect.xy + uv * rect.zw) / frame.size * 2.0 - 1.0;
    return Corner(vec4f(p.x, -p.y, 0.0, 1.0), uv);
}

@vertex fn back(@builtin(vertex_index) i: u32) -> Corner {
    return corner(i, vec4f(0.0, 0.0, frame.size));
}
@vertex fn desk(@builtin(vertex_index) i: u32) -> Corner {
    return corner(i, frame.picture);
}
@vertex fn arrow(@builtin(vertex_index) i: u32) -> Corner {
    return corner(i, frame.pointer);
}

// The colors of the screen, far out of focus, behind it.
@fragment fn paint_back(c: Corner) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(glow));
    let at = c.uv * (size - 1.0);
    let uv = (floor(at) + smoothstep(vec2f(0.0), vec2f(1.0), fract(at)) + 0.5) / size;
    let color = textureSample(glow, smooth_one, uv).rgb;
    let grain = fract(sin(dot(c.at.xy, vec2f(12.9898, 78.233))) * 43758.5453) / 255.0;
    return vec4f(color * frame.dark + 0.012 + grain, 1.0);
}

// Reads every pixel that a smaller picture leaves out, so text stays whole.
@fragment fn paint_desk(c: Corner) -> @location(0) vec4f {
    let texel = 1.0 / vec2f(textureDimensions(picture));
    let step = fwidth(c.uv) * frame.crop;
    // What is beyond it does not shine in.
    let last = frame.crop - texel * 0.5;
    let n = i32(clamp(ceil(step.x / texel.x), 1.0, 4.0));
    var sum = vec3f(0.0);
    for (var y = 0; y < n; y++) {
        for (var x = 0; x < n; x++) {
            let off = (vec2f(f32(x), f32(y)) + 0.5) / f32(n) - 0.5;
            sum += seen(min(c.uv * frame.crop + off * step, last));
        }
    }
    let half_size = frame.picture.zw * 0.5;
    let q = abs((c.uv - 0.5) * frame.picture.zw) - half_size + frame.radius;
    // How far it is from here to the edge, less than nothing inside.
    let edge = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - frame.radius;
    let cover = clamp(0.5 - edge, 0.0, 1.0);
    return vec4f(sum / f32(n * n) * cover, cover);
}

@fragment fn paint_arrow(c: Corner) -> @location(0) vec4f {
    let color = textureSample(pointer, smooth_one, c.uv);
    return vec4f(color.rgb * color.a, color.a);
}
