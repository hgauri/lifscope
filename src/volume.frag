#version 330 core
uniform sampler3D vol;      // up to four channels, as stored (0..1 of full scale)
uniform sampler2D lut;      // colours of a single-channel volume
uniform sampler2D cmap;     // colours of the depth coding
uniform vec2 res;
uniform float scale;        // pixels per micron on the centre plane
uniform vec3 R0, R1, R2;    // rows of the camera -> world rotation
uniform vec3 ext;           // half extents (um)
uniform vec3 sp;            // voxel size (um)
uniform vec2 pan;
uniform float D;            // eye distance for perspective (0: orthographic)
uniform float Rr;           // half diagonal
uniform vec2 clipf;         // near / far clip fractions
uniform int mode, steps, nch, depth;
uniform float density, thr;
uniform vec4 chmin, chmax, chon;
uniform vec3 col0, col1, col2, col3;
out vec4 frag;

float hash(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }
vec3 toWorld(vec3 c) { return vec3(dot(R0, c), dot(R1, c), dot(R2, c)); }
vec4 samp(vec3 p) { return texture(vol, p / (2.0 * ext) + 0.5); }
vec4 norm4(vec4 v) { return clamp((v - chmin) / max(chmax - chmin, vec4(1e-6)), 0.0, 1.0) * chon; }
vec3 ramp(sampler2D s, float v) { return texture(s, vec2((clamp(v, 0.0, 1.0) * 255.0 + 0.5) / 256.0, 0.5)).rgb; }
vec3 tint(vec4 v) { return nch == 1 ? ramp(lut, v.x) : col0 * v.x + col1 * v.y + col2 * v.z + col3 * v.w; }
float depthOf(vec3 p) { return p.z / (2.0 * ext.z) + 0.5; }

void main() {
    vec2 px = (gl_FragCoord.xy - 0.5 * res) / scale;               // the picture is stored top row first: v runs down
    vec3 oc, dc;
    float ez = 0.0;
    if (D > 0.0) { oc = vec3(pan, -D); dc = normalize(vec3(px, D)); ez = -D; }
    else { oc = vec3(px + pan, 0.0); dc = vec3(0.0, 0.0, 1.0); }
    vec3 o = toWorld(oc), d = toWorld(dc);
    vec3 dd = mix(d, vec3(1e-9), lessThan(abs(d), vec3(1e-9)));
    vec3 ta = (-ext - o) / dd, tb = (ext - o) / dd;
    vec3 t1 = min(ta, tb), t2 = max(ta, tb);
    float tmin = max(max(t1.x, t1.y), t1.z), tmax = min(min(t2.x, t2.y), t2.z);
    if (D > 0.0) tmin = max(tmin, 0.0);
    tmin = max(tmin, (-Rr + clipf.x * 2.0 * Rr - ez) / dc.z);
    tmax = min(tmax, (-Rr + clipf.y * 2.0 * Rr - ez) / dc.z);
    if (!(tmax > tmin)) { frag = vec4(0.0, 0.0, 0.0, 1.0); return; }
    float dt = (tmax - tmin) / float(steps);
    float off = 0.1 + 0.8 * hash(gl_FragCoord.xy);                 // jitter hides slicing
    float dens = density * dt / (2.0 * Rr);
    vec4 acc = vec4(0.0), trans = vec4(1.0), at = vec4(0.0), wsum = vec4(0.0), dsum = vec4(0.0), shade = vec4(0.0);
    vec3 rgb = vec3(0.0);
    bvec4 found = bvec4(false);
    for (int k = 0; k < steps; k++) {
        float t = tmin + (float(k) + off) * dt;
        vec3 p = o + d * t;
        vec4 v = norm4(samp(p));
        if (mode == 0) {                                            // brightest
            vec4 up = vec4(greaterThan(v, acc));
            acc = max(acc, v);
            at = mix(at, vec4(depthOf(p)), up);
        } else if (mode == 1) {                                     // mean
            acc += v; dsum += v * depthOf(p); wsum += v;
        } else if (mode == 2) {                                     // see-through
            vec4 a = 1.0 - exp(-v * dens);
            vec4 c = trans * a * v;
            acc += c;
            if (depth == 1) rgb += ramp(cmap, depthOf(p)) * (c.x + c.y + c.z + c.w);
            trans *= 1.0 - a;
            if (all(lessThan(trans * chon, vec4(0.01)))) break;
        } else {                                                    // surface: the first crossing of every channel
            for (int c = 0; c < 4; c++) {
                if (found[c] || chon[c] < 0.5 || v[c] < thr) continue;
                float a = max(t - dt, tmin), b = t;                 // halve the gap so the surface is smooth between samples
                for (int i = 0; i < 5; i++) { float m = 0.5 * (a + b); if (norm4(samp(o + d * m))[c] >= thr) b = m; else a = m; }
                vec3 q = o + d * b;
                vec3 g = vec3(samp(q + vec3(sp.x, 0, 0))[c] - samp(q - vec3(sp.x, 0, 0))[c],
                              samp(q + vec3(0, sp.y, 0))[c] - samp(q - vec3(0, sp.y, 0))[c],
                              samp(q + vec3(0, 0, sp.z))[c] - samp(q - vec3(0, 0, sp.z))[c]) / sp;
                float l = clamp(dot(g / max(length(g), 1e-9), d), 0.0, 1.0);
                shade[c] = 0.15 + 0.75 * l + 0.3 * pow(l, 40.0);
                at[c] = depthOf(q);
                found[c] = true;
            }
            if (all(greaterThan(vec4(found) + (1.0 - chon), vec4(0.5)))) break;
        }
    }
    vec4 val = clamp(mode == 1 ? acc / float(steps) : mode == 3 ? shade : acc, 0.0, 1.0);
    if (depth == 1 && mode != 2) {
        if (mode == 1) at = dsum / max(wsum, vec4(1e-6));
        for (int c = 0; c < 4; c++) rgb += ramp(cmap, at[c]) * val[c];
    } else if (depth == 0) rgb = tint(val);
    frag = vec4(clamp(rgb, 0.0, 1.0), 1.0);
}
