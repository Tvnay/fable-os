float box(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}
vec4 glass(vec2 p, vec2 b, float radius, float rim, float shade) {
    float r = min(radius, min(b.x, b.y));
    float d = box(p, b, r);
    float cover = clamp(0.5 - d, 0.0, 1.0);
    vec2 e = vec2(0.75, 0.0);
    vec2 n = vec2(box(p + e.xy, b, r) - box(p - e.xy, b, r), box(p + e.yx, b, r) - box(p - e.yx, b, r));
    n /= max(length(n), 1e-4);
    vec2 u = clamp(1.0 - (b - abs(p)) / rim, 0.0, 1.0);
    vec2 u3 = u * u * u;
    float h = min(1.0, sqrt(sqrt(dot(u3, u))));                 // squircle dome: no creases along the diagonals
    float slope = 1.0 - sqrt(1.0 - h * h);                      // quarter-circle edge profile
    vec2 m = sign(p) * u3 / max(length(u3), 1e-4);              // which way the dome leans
    vec2 q = p * (1.0 - min(0.26, 48.0 / max(b.x, b.y))) - m * slope * rim * 1.7;   // the middle magnifies, the curve folds the image back
    vec2 split = m * (slope * rim * 0.22 + 0.5);                // dispersion
    vec3 c = vec3(backdrop(q + split).r, backdrop(q).g, backdrop(q - split).b);
    float facing = dot(n, vec2(-0.6, -0.8));                    // light from the top left
    c = c * 0.95 + 0.045;                                       // clear glass: only a faint sheen
    c *= 1.0 - shade * (1.0 - slope) * (1.0 - min(1.0, 0.46 / max(dot(c, vec3(0.2126, 0.7152, 0.0722)), 1e-3)));   // frosted panes over bright scenes only: keeps white text readable
    c += slope * 0.16 * dot(m, vec2(-0.6, -0.8));                                 // lit and shaded sides of the rim
    c += smoothstep(2.2, 0.3, -d) * (0.14 + 0.62 * facing * facing);   // specular line
    c += smoothstep(9.0, 0.0, -d) * 0.10 * facing * facing;     // its glow
    return vec4(clamp(c, 0.0, 1.0), 1.0) * cover;
}
