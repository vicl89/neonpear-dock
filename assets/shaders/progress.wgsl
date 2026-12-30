struct ProgressGlobals {
    resolution: vec2<f32>,
    is_dark: f32,
    scale_factor: f32,
};

@group(0) @binding(0)
var<uniform> g: ProgressGlobals;

struct ProgressInstance {
    @location(0) rect: vec4<f32>, // x, y, ancho, alto en píxeles físicos
    @location(1) progress: f32,   // [0.0, 1.0]
    @location(2) opacity: f32,    // [0.0, 1.0]
};

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) rect: vec4<f32>,
    @location(1) progress: f32,
    @location(2) opacity: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32, inst: ProgressInstance) -> VertexOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0)
    );

    let pad = max(2.0, g.scale_factor * 2.5);
    let min_pt = inst.rect.xy - vec2<f32>(pad);
    let size = inst.rect.zw + vec2<f32>(pad * 2.0);
    let px = min_pt + corners[idx] * size;

    let ndc = vec2<f32>(
        (px.x / max(g.resolution.x, 1.0)) * 2.0 - 1.0,
        1.0 - (px.y / max(g.resolution.y, 1.0)) * 2.0
    );

    var out: VertexOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.rect = inst.rect;
    out.progress = inst.progress;
    out.opacity = inst.opacity;
    return out;
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0))) - r;
}

fn blend_over(dst_pm: vec4<f32>, src_straight: vec4<f32>) -> vec4<f32> {
    let sa = src_straight.a;
    let inv = 1.0 - sa;
    return vec4<f32>(
        src_straight.rgb * sa + dst_pm.rgb * inv,
        sa + dst_pm.a * inv
    );
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    if in.opacity <= 0.001 {
        discard;
    }

    let p = in.pos.xy;
    let center = in.rect.xy + in.rect.zw * 0.5;
    let half_size = in.rect.zw * 0.5;
    let radius = min(half_size.x, half_size.y);
    let aa = max(0.75, g.scale_factor * 0.75);

    // 1. Sombra suave de contraste para legibilidad sobre íconos claros u oscuros
    let shadow_shift = vec2<f32>(0.0, max(0.6, g.scale_factor * 0.75));
    let shadow_spread = max(1.5, g.scale_factor * 1.8);
    let ds = sd_rounded_box(p - (center + shadow_shift), half_size, radius);
    let shadow_alpha = (1.0 - smoothstep(0.0, shadow_spread, max(ds, 0.0)))
        * mix(0.24, 0.36, g.is_dark);
    var out_pm = blend_over(vec4<f32>(0.0), vec4<f32>(0.0, 0.0, 0.0, shadow_alpha));

    // 2. Pista (cápsula translúcida)
    let dist = sd_rounded_box(p - center, half_size, radius);
    let track_mask = 1.0 - smoothstep(-aa, aa, dist);
    if track_mask > 0.001 {
        let track_light = vec4<f32>(0.08, 0.10, 0.14, 0.56);
        let track_dark = vec4<f32>(0.05, 0.06, 0.09, 0.70);
        let track_col = mix(track_light, track_dark, g.is_dark);
        out_pm = blend_over(out_pm, vec4<f32>(track_col.rgb, track_col.a * track_mask));

        // 3. Relleno de progreso recortado limpiamente dentro de la pista
        let prog = clamp(in.progress, 0.0, 1.0);
        if prog > 0.001 {
            let inset = min(max(0.6, g.scale_factor * 0.65), half_size.y * 0.25);
            let inner_w = max(in.rect.z - inset * 2.0, 1.0);
            let inner_h = max(in.rect.w - inset * 2.0, 1.0);
            let fill_w = max(inner_h, inner_w * prog);
            let fill_half = vec2<f32>(fill_w * 0.5, inner_h * 0.5);
            let fill_center = vec2<f32>(in.rect.x + inset + fill_w * 0.5, center.y);
            let fill_r = min(fill_half.x, fill_half.y);
            let df = sd_rounded_box(p - fill_center, fill_half, fill_r);
            let fill_mask = (1.0 - smoothstep(-aa, aa, df)) * track_mask;

            if fill_mask > 0.001 {
                let t = clamp((p.x - (in.rect.x + inset)) / max(inner_w, 1.0), 0.0, 1.0);
                let light_fill = mix(vec3<f32>(0.10, 0.50, 0.95), vec3<f32>(0.22, 0.64, 1.00), t);
                let dark_fill = mix(vec3<f32>(0.22, 0.66, 0.98), vec3<f32>(0.42, 0.82, 1.00), t);
                let fill_rgb = mix(light_fill, dark_fill, g.is_dark);
                out_pm = blend_over(out_pm, vec4<f32>(fill_rgb, 0.98 * fill_mask));
            }
        }

        // 4. Borde interior sutil estilo vidrio
        let border_w = max(0.75, g.scale_factor * 0.75);
        let rim_mask = smoothstep(-border_w - aa, -border_w + aa, dist) * track_mask;
        if rim_mask > 0.001 {
            let rim_alpha = mix(0.32, 0.22, g.is_dark) * rim_mask;
            out_pm = blend_over(out_pm, vec4<f32>(1.0, 1.0, 1.0, rim_alpha));
        }
    }

    let final_pm = out_pm * in.opacity;
    if final_pm.a <= 0.001 {
        discard;
    }
    return final_pm;
}
