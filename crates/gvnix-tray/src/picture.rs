//! The icon, drawn at the size the system asks for: the page's own (`>_` on a rounded square).

const BLUE: [f32; 3] = [47.0, 111.0, 219.0];
const GREY: [f32; 3] = [128.0, 128.0, 128.0];

/// `size` x `size` pixels from the top left, `0xAARRGGBB`; grey when the server is stopped.
pub fn draw(size: usize, running: bool) -> Vec<u32> {
    let back = if running { BLUE } else { GREY };
    // one pixel, in the drawing's units: 16 to a side
    let px = 16.0 / size as f32;
    let at = |i: usize| (i as f32 + 0.5) * px;
    // how much of a pixel is inside a shape whose edge is `d` away (inside is negative)
    let cover = |d: f32| (0.5 - d / px).clamp(0.0, 1.0);
    let mut out = Vec::with_capacity(size * size);
    for y in 0..size {
        for x in 0..size {
            let p = (at(x), at(y));
            let stroke = line(p, (4.0, 5.0), (7.0, 8.0))
                .min(line(p, (7.0, 8.0), (4.0, 11.0)))
                .min(line(p, (8.5, 11.0), (12.0, 11.0)));
            let white = cover(stroke - 0.8);
            let c = back.map(|b| (b + (255.0 - b) * white).round() as u32);
            let a = (cover(square(p)) * 255.0).round() as u32;
            out.push(a << 24 | c[0] << 16 | c[1] << 8 | c[2]);
        }
    }
    out
}

/// The distance to the line from `a` to `b`.
fn line(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let t = ((p.0 - a.0) * vx + (p.1 - a.1) * vy) / (vx * vx + vy * vy);
    let t = t.clamp(0.0, 1.0);
    (p.0 - a.0 - t * vx).hypot(p.1 - a.1 - t * vy)
}

/// The distance to the edge of the square with round corners (radius 4), negative inside.
fn square(p: (f32, f32)) -> f32 {
    let (x, y) = ((p.0 - 8.0).abs() - 4.0, (p.1 - 8.0).abs() - 4.0);
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - 4.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_has_clear_corners_a_white_prompt_and_two_colours() {
        for size in [16, 20, 24, 32, 48, 256] {
            let on = draw(size, true);
            assert_eq!(on.len(), size * size);
            let at = |v: &[u32], x: f32, y: f32| {
                let i = |u: f32| (u / 16.0 * size as f32) as usize;
                v[i(y) * size + i(x)]
            };
            assert_eq!(at(&on, 0.0, 0.0) >> 24, 0, "{size}: the corner is clear");
            assert_eq!(at(&on, 8.0, 2.5), 0xFF2F_6FDB, "{size}: blue");
            assert_eq!(
                at(&draw(size, false), 8.0, 2.5),
                0xFF80_8080,
                "{size}: grey"
            );
            let white = at(&on, 10.0, 11.0) & 0xFF_FFFF;
            assert!(white >> 16 > 0x90, "{size}: the line shows: {white:06x}");
        }
    }
}
