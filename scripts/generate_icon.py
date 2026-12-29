#!/usr/bin/env python3
"""Generate original Xiaomi Earbuds-style icon assets for MiBuds Control.

Renders at 1024x1024 supersampled resolution and downsamples with Lanczos to:
- assets/app-icon.png       (256x256 RGBA PNG)
- assets/app-icon.ico       (multi-size Windows ICO: 16..256 RGBA)
- assets/app-icon-128.rgba  (128x128 raw unpremultiplied RGBA bytes)
- assets/tray-base-32.rgba  (32x32 raw unpremultiplied RGBA bytes with subtle rim)
"""

from __future__ import annotations

import math
import struct
from pathlib import Path
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
SIZE = 1024


def clamp(x: float, lo: float = 0.0, hi: float = 1.0) -> float:
    if x < lo:
        return lo
    if x > hi:
        return hi
    return x


def smoothstep(edge0: float, edge1: float, x: float) -> float:
    t = clamp((x - edge0) / (edge1 - edge0))
    return t * t * (3.0 - 2.0 * t)


def lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def squircle_alpha(u: float, v: float, r: float = 0.488, n: float = 4.6) -> tuple[float, float]:
    """Return (alpha, norm_dist) for a continuous superellipse centered at (0.5, 0.5)."""
    dx = abs((u - 0.5) / r)
    dy = abs((v - 0.5) / r)
    d = (dx ** n + dy ** n) ** (1.0 / n)
    # Soft ~1.25 px anti-aliasing at 1024x1024
    aa = 1.25 / (SIZE * r)
    alpha = clamp((1.0 + aa * 0.5 - d) / aa)
    return alpha, d


def make_background(size: int, rim_strength: float = 0.0) -> Image.Image:
    """Glossy obsidian squircle with a crisp diagonal glass reflection split."""
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    px = img.load()

    # Diagonal line from (0.15, 1.00) to (0.81, 0.00):
    # x_line(v) = 0.81 - 0.66 * v
    # signed > 0 means right/below the line; < 0 means left/above.
    inv_len = 1.0 / math.hypot(1.0, 0.66)
    aa_line = 1.6 / size

    for y in range(size):
        v = (y + 0.5) / size
        x_line = 0.81 - 0.66 * v
        # Vertical fade factors for glossy reflection lobes
        top_lobe = (1.0 - smoothstep(0.02, 0.62, v)) ** 1.15
        bot_lobe = (smoothstep(0.42, 0.98, v)) ** 1.20
        for x in range(size):
            u = (x + 0.5) / size
            alpha, d = squircle_alpha(u, v)
            if alpha <= 0.0:
                continue

            # Signed perpendicular distance to the diagonal glass seam
            signed = (u - x_line) * inv_len
            side_right = smoothstep(-aa_line, aa_line, signed)

            # Upper-right glass highlight (below/right of diagonal near top)
            ur_fade_x = 1.0 - smoothstep(0.0, 0.34, max(0.0, signed))
            ur_sheen = 54.0 * side_right * top_lobe * (0.58 + 0.42 * ur_fade_x)

            # Lower-left subtle reflection (above/left of diagonal near bottom)
            ll_fade_x = 1.0 - smoothstep(0.0, 0.34, max(0.0, -signed))
            ll_sheen = 42.0 * (1.0 - side_right) * bot_lobe * (0.52 + 0.48 * ll_fade_x)

            # Very faint ambient curvature near outer edges
            edge_glow = 6.0 * smoothstep(0.75, 0.99, d)

            # Base obsidian
            val = 2.0 + ur_sheen + ll_sheen + edge_glow
            r = val * 0.97
            g = val * 0.99
            b = val * 1.04

            # Subtle dark-taskbar rim (used on tray base so icon stays crisp on #000000)
            if rim_strength > 0.0:
                rim = smoothstep(0.90, 0.955, d) * (1.0 - smoothstep(0.995, 1.008, d))
                rim_t = rim * rim_strength
                r = lerp(r, 98.0, rim_t)
                g = lerp(g, 108.0, rim_t)
                b = lerp(b, 128.0, rim_t)

            px[x, y] = (
                int(clamp(r, 0, 255) + 0.5),
                int(clamp(g, 0, 255) + 0.5),
                int(clamp(b, 0, 255) + 0.5),
                int(clamp(alpha * 255.0, 0, 255) + 0.5),
            )

    return img


def sdf_rounded_box(px: float, py: float, cx: float, cy: float, hx: float, hy: float, r: float) -> float:
    qx = abs(px - cx) - (hx - r)
    qy = abs(py - cy) - (hy - r)
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - r


def composite_pixel(dst: tuple[int, int, int, int], r: float, g: float, b: float, a: float) -> tuple[int, int, int, int]:
    """Alpha-composite unpremultiplied foreground (r,g,b,a in 0..1/0..255) over unpremultiplied dst."""
    if a <= 0.0:
        return dst
    dr, dg, db, da_i = dst
    da = da_i / 255.0
    out_a = a + da * (1.0 - a)
    if out_a <= 1e-6:
        return (0, 0, 0, 0)
    out_r = (r * a + dr * da * (1.0 - a)) / out_a
    out_g = (g * a + dg * da * (1.0 - a)) / out_a
    out_b = (b * a + db * da * (1.0 - a)) / out_a
    return (
        int(clamp(out_r, 0, 255) + 0.5),
        int(clamp(out_g, 0, 255) + 0.5),
        int(clamp(out_b, 0, 255) + 0.5),
        int(clamp(out_a * 255.0, 0, 255) + 0.5),
    )


def render_bud_head(
    img: Image.Image,
    u0: float,
    u1: float,
    v0: float,
    v1: float,
    mirrored: bool,
) -> None:
    """Render rounded D-shaped ear-tip piece (Piece 1 normal, Piece 4 rotated 180 deg)."""
    s = img.width
    px = img.load()
    aa = 1.35 / s

    w = u1 - u0
    h = v1 - v0
    vc = 0.5 * (v0 + v1)

    # Bounding box with padding for anti-aliasing
    x_min = max(0, int((u0 - 0.01) * s))
    x_max = min(s - 1, int((u1 + 0.01) * s))
    y_min = max(0, int((v0 - 0.01) * s))
    y_max = min(s - 1, int((v1 + 0.01) * s))

    # Flat vertical outer side (left for Piece 1, right for Piece 4) with rounded corners,
    # and a sleek rounded inner dome swelling into a half-oval.
    corner_r = 0.024
    # Horizontal ellipse radius for the bulging dome side (slightly fuller vertical span)
    rx_dome = w
    ry_dome = 0.5 * h

    for y in range(y_min, y_max + 1):
        v = (y + 0.5) / s
        # Local vertical coordinate (-1..1, +1 = bottom for Piece 1, inverted if mirrored)
        lv = (v - v0) / h
        if mirrored:
            lv = 1.0 - lv

        for x in range(x_min, x_max + 1):
            u = (x + 0.5) / s
            # Local horizontal coordinate lu in [0..1]: 0 = straight outer edge, 1 = curved inner tip
            lu = (u - u0) / w
            if mirrored:
                lu = 1.0 - lu

            # Slight vertical taper near the outer flat edge like Xiaomi's sculpted ear-tip
            # Compute signed distance to intersection of rounded outer box & sculpted dome
            dx_from_flat = u - u0 if not mirrored else u1 - u
            dy_from_mid = (v - vc) if not mirrored else (vc - v)

            # Outer straight edge with soft corner rounding on top-left/bottom-left
            # Map into half-space with rounded corners
            flat_half_h = ry_dome * 0.995
            d_box = sdf_rounded_box(
                dx_from_flat,
                dy_from_mid,
                0.55 * w,
                0.0,
                0.55 * w,
                flat_half_h,
                corner_r,
            )

            # Inner curved dome profile: wide vertical shoulder + curved top/bottom sweep
            # Use superellipse (power 2.35) so it feels taut and sleek rather than circular
            ex = max(0.0, dx_from_flat / rx_dome)
            ey = abs(dy_from_mid) / ry_dome
            p = 2.35
            d_dome_norm = (ex ** p + ey ** p) ** (1.0 / p)
            d_dome = (d_dome_norm - 1.0) * min(rx_dome, ry_dome)

            # Smooth intersection: preserve crisp flat edge on left & curved dome on right
            if d_box < d_dome:
                d = d_dome
            else:
                d = d_box

            # Small smooth rounding at transition where dome meets top/bottom flat corners
            if abs(d_box - d_dome) < 0.008:
                k = 0.008
                hh = clamp(0.5 - 0.5 * (d_dome - d_box) / k)
                d = lerp(d_dome, d_box, hh) + k * hh * (1.0 - hh)

            cov = clamp(0.5 - d / aa)
            if cov <= 0.0:
                continue

            # Pearl-white / silver shading inspired by sculpted ceramic/metallic buds:
            # Bright highlight along the flat outer flank transitioning gently to cool silver
            # near the curved bottom-right shoulder.
            # Notice in the Xiaomi Earbuds mark: bright white left-center, cooler metallic sheen
            # toward bottom & right curve (Piece 1), rotated nicely on Piece 4.
            shade = 0.0
            if not mirrored:
                # Piece 1: brighter at left/upper-right, soft silver near bottom and right-lower edge
                bottom_shade = smoothstep(0.45, 1.0, lv) * 0.62
                right_shade = smoothstep(0.35, 1.0, lu) * 0.55
                top_rim = (1.0 - smoothstep(0.0, 0.22, lv)) * smoothstep(0.2, 0.9, lu) * 0.14
                band = math.exp(-((lu - 0.30) / 0.26) ** 2) * (-0.16)
                shade = clamp(0.06 + bottom_shade * 0.48 + right_shade * 0.42 + top_rim + band, 0.0, 1.0)
            else:
                # Piece 4: bright dome on right/top, cool metallic vertical sheen along inner-left & lower edge
                left_crease = (1.0 - smoothstep(0.0, 0.58, lu)) * 0.68
                mid_gloss = math.exp(-((lu - 0.52) / 0.24) ** 2) * (-0.18)
                lower_shade = smoothstep(0.30, 1.0, 1.0 - lv) * 0.45
                shade = clamp(0.04 + left_crease * 0.52 + lower_shade * 0.42 + mid_gloss, 0.0, 1.0)

            # Map shade (0 = pure white, 1 = cool silver #B2BAC4)
            r = lerp(255.0, 180.0, shade)
            g = lerp(255.0, 186.0, shade)
            b = lerp(255.0, 196.0, shade)
            px[x, y] = composite_pixel(px[x, y], r, g, b, cov)


def stem_sdf_exact(dx: float, dy: float, w: float, h: float, rx: float, ry: float, tip_round: float) -> float:
    """Exact signed distance to the symmetric curved earbud stem blade.

    Local coordinates (dx, dy) in [0..w] x [0..h], with rx == w:
    - Left boundary: vertical segment (0, 0)..(0, h-ry), then quarter-ellipse to (w, h).
    - Right boundary: quarter-ellipse from (0, 0) to (w, ry), then vertical segment to (w, h).
    """
    y_bot_start = h - ry

    # Inside test (strictly bounded to [0..h] vertically and [x_l..x_r] horizontally)
    inside = False
    if 0.0 <= dy <= h:
        if dy <= y_bot_start:
            x_l = 0.0
        else:
            t = clamp((dy - y_bot_start) / ry)
            x_l = rx * (1.0 - math.sqrt(max(0.0, 1.0 - t * t)))

        if dy >= ry:
            x_r = w
        else:
            t = clamp((ry - dy) / ry)
            x_r = w - rx * (1.0 - math.sqrt(max(0.0, 1.0 - t * t)))

        inside = x_l <= dx <= x_r

    # Distance to left straight segment (0, 0)..(0, y_bot_start)
    d_l_straight = math.hypot(dx, max(0.0, -dy, dy - y_bot_start))
    # Distance to right straight segment (w, ry)..(w, h)
    d_r_straight = math.hypot(dx - w, max(0.0, ry - dy, dy - h))

    def ellipse_dist(px: float, py: float, cx: float, cy: float, sign_y: float) -> float:
        ex = px - cx
        ey = py - cy
        ax = -ex if sign_y > 0 else ex
        ay = ey if sign_y > 0 else -ey
        th = math.atan2(max(0.0, ay) * rx, max(1e-6, ax) * ry)
        th = clamp(th, 0.0, math.pi * 0.5)
        for _ in range(4):
            ct = math.cos(th)
            st = math.sin(th)
            fx = rx * ct - ax
            fy = ry * st - ay
            dfx = -rx * st
            dfy = ry * ct
            d2x = -rx * ct
            d2y = -ry * st
            g1 = fx * dfx + fy * dfy
            g2 = dfx * dfx + dfy * dfy + fx * d2x + fy * d2y
            if abs(g2) > 1e-8:
                th = clamp(th - g1 / g2, 0.0, math.pi * 0.5)
        qx = rx * math.cos(th)
        qy = ry * math.sin(th)
        return math.hypot(ax - qx, ay - qy)

    # Lower-left quarter-ellipse centered at (rx, y_bot_start) -> passes through (0, y_bot_start) and (rx, h)
    d_l_arc = ellipse_dist(dx, dy, rx, y_bot_start, +1.0)
    # Upper-right quarter-ellipse centered at (w - rx, ry) -> passes through (w - rx, 0) and (w, ry)
    d_r_arc = ellipse_dist(dx, dy, w - rx, ry, -1.0)

    dist = min(d_l_straight, d_l_arc, d_r_straight, d_r_arc)
    signed = -dist if inside else dist
    return signed - tip_round


def render_stem(
    img: Image.Image,
    u0: float,
    u1: float,
    v0: float,
    v1: float,
    rotated: bool,
) -> None:
    """Render curved stem blade (Piece 2 normal, Piece 3 rotated 180 deg)."""
    s = img.width
    px = img.load()
    aa = 1.35 / s

    w = u1 - u0
    h = v1 - v0
    ry = 0.155
    tip_round = 0.003

    x_min = max(0, int((u0 - 0.015) * s))
    x_max = min(s - 1, int((u1 + 0.015) * s))
    y_min = max(0, int((v0 - 0.015) * s))
    y_max = min(s - 1, int((v1 + 0.015) * s))

    # Keep rx_in == w_in so both quarter-ellipses meet the vertical edges tangentially at x=0 and x=w_in
    w_in = w - 2.0 * tip_round
    h_in = h - 2.0 * tip_round
    rx_in = w_in
    ry_in = ry - tip_round

    for y in range(y_min, y_max + 1):
        v = (y + 0.5) / s
        for x in range(x_min, x_max + 1):
            u = (x + 0.5) / s
            if not rotated:
                dx = u - (u0 + tip_round)
                dy = v - (v0 + tip_round)
                lu = clamp((u - u0) / w)
                lv = clamp((v - v0) / h)
            else:
                # 180-degree rotation around box center
                dx = (u1 - tip_round) - u
                dy = (v1 - tip_round) - v
                lu = clamp((u1 - u) / w)
                lv = clamp((v1 - v) / h)

            d = stem_sdf_exact(dx, dy, w_in, h_in, rx_in, ry_in, tip_round)
            cov = clamp(0.5 - d / aa)
            if cov <= 0.0:
                continue

            # Soft pearl-white to metallic silver crease tucked cleanly near the tip curve
            crease_v = smoothstep(0.0, 0.18, lv) * (1.0 - smoothstep(0.22, 0.50, lv))
            crease_u = (1.0 - smoothstep(0.0, 0.65, lu)) ** 1.45
            fold_shadow = crease_v * crease_u

            inner_edge = (1.0 - smoothstep(0.0, 0.35, lu)) * (1.0 - smoothstep(0.0, 0.45, lv))
            spine_glint = math.exp(-((lu - (0.38 + 0.42 * lv)) / 0.28) ** 2)

            if not rotated:
                shade = clamp(
                    0.68 * fold_shadow + 0.16 * inner_edge - 0.12 * spine_glint,
                    0.0,
                    1.0,
                )
            else:
                shade = clamp(
                    0.72 * fold_shadow + 0.18 * inner_edge - 0.12 * spine_glint,
                    0.0,
                    1.0,
                )

            r = lerp(255.0, 168.0, shade)
            g = lerp(255.0, 175.0, shade)
            b = lerp(255.0, 185.0, shade)
            px[x, y] = composite_pixel(px[x, y], r, g, b, cov)


def render_master(size: int, rim_strength: float = 0.0) -> Image.Image:
    canvas = make_background(size, rim_strength=rim_strength)

    # Exact 180-degree rotational symmetry around (0.500, 0.533)
    # Piece 1 (left bud head):  u=[0.232, 0.346], v=[0.376, 0.602]
    # Piece 2 (left stem):      u=[0.372, 0.473], v=[0.376, 0.830]
    # Piece 3 (right stem):     u=[0.527, 0.628], v=[0.236, 0.690]
    # Piece 4 (right bud head): u=[0.654, 0.768], v=[0.236, 0.462]
    render_bud_head(canvas, 0.232, 0.346, 0.376, 0.602, mirrored=False)
    render_stem(canvas, 0.372, 0.473, 0.376, 0.830, rotated=False)
    render_stem(canvas, 0.527, 0.628, 0.236, 0.690, rotated=True)
    render_bud_head(canvas, 0.654, 0.768, 0.236, 0.462, mirrored=True)
    return canvas


def main() -> None:
    ASSETS.mkdir(parents=True, exist_ok=True)

    print("Rendering 1024x1024 master icon...")
    master = render_master(SIZE, rim_strength=0.0)

    png_256 = master.resize((256, 256), Image.Resampling.LANCZOS)
    png_256.save(ASSETS / "app-icon.png", format="PNG", optimize=True)
    print(f"Wrote {ASSETS / 'app-icon.png'}")

    ico_sizes = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
    master.save(ASSETS / "app-icon.ico", format="ICO", sizes=ico_sizes)
    print(f"Wrote {ASSETS / 'app-icon.ico'} with sizes {ico_sizes}")

    rgba_128 = master.resize((128, 128), Image.Resampling.LANCZOS).convert("RGBA")
    raw_128 = rgba_128.tobytes()
    (ASSETS / "app-icon-128.rgba").write_bytes(raw_128)
    print(f"Wrote {ASSETS / 'app-icon-128.rgba'} ({len(raw_128)} bytes)")

    print("Rendering 1024x1024 rimmed tray base...")
    tray_master = render_master(SIZE, rim_strength=0.78)
    tray_32 = tray_master.resize((32, 32), Image.Resampling.LANCZOS).convert("RGBA")
    raw_32 = tray_32.tobytes()
    (ASSETS / "tray-base-32.rgba").write_bytes(raw_32)
    print(f"Wrote {ASSETS / 'tray-base-32.rgba'} ({len(raw_32)} bytes)")

    # Verify ICO header entries
    ico_bytes = (ASSETS / "app-icon.ico").read_bytes()
    reserved, img_type, count = struct.unpack_from("<HHH", ico_bytes, 0)
    dims = []
    for i in range(count):
        w, h = struct.unpack_from("<BB", ico_bytes, 6 + i * 16)
        dims.append((256 if w == 0 else w, 256 if h == 0 else h))
    print(f"ICO verified: type={img_type}, count={count}, dims={dims}")


if __name__ == "__main__":
    main()
