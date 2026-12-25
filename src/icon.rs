/// In a box of 100 × 100 around the middle: half the width, the height, and how far it swings.
pub const WAVES: [[f32; 3]; 3] = [[42.0, -19.5, 10.0], [35.0, 6.5, 4.5], [27.0, 29.5, 0.0]];
pub const THICK: f32 = 11.0;
/// How far all of them lean to the right, in degrees.
const LEAN: f32 = 6.3;
const STEPS: usize = 32;
/// The colour of rust, like the language. It stands out on dark and on light.
const DISC: [u8; 3] = [0xb7, 0x41, 0x0e];

/// One of the waves as a line.
pub fn points([half, y, swing]: [f32; 3]) -> [[f32; 2]; STEPS + 1] {
    let (sin, cos) = LEAN.to_radians().sin_cos();
    std::array::from_fn(|step| {
        let along = step as f32 / STEPS as f32;
        let (x, y) = (half * (2.0 * along - 1.0), y - swing * (along * std::f32::consts::TAU).sin());
        [x * cos - y * sin, x * sin + y * cos]
    })
}

/// The app icon as RGBA: a wave, a smaller one and a flat line, like sound going quiet. White on a
/// disc. Drawn here, so there is no image file to keep. `build.rs` includes this file too, for the
/// icon of the Windows program.
pub fn rgba(size: u32) -> Vec<u8> {
    // A small icon needs more of the disc to stay readable.
    let share = match size {
        ..20 => 0.74,
        20..40 => 0.68,
        _ => 0.62,
    };
    let unit = 100.0 / (size as f32 * share);
    let middle = size as f32 / 2.0;
    let waves = WAVES.map(points);
    // How much of a pixel is inside, from the distance of its centre to the edge.
    let cover = |edge: f32| (0.5 - edge / unit).clamp(0.0, 1.0);
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for row in 0..size {
        for column in 0..size {
            let (x, y) = ((column as f32 + 0.5 - middle) * unit, (row as f32 + 0.5 - middle) * unit);
            let mut ink = 0f32;
            for pair in waves.iter().flat_map(|points| points.windows(2)) {
                let ([ax, ay], [bx, by]) = (pair[0], pair[1]);
                let (dx, dy) = (bx - ax, by - ay);
                let along = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                ink = ink.max(cover((x - ax - dx * along).hypot(y - ay - dy * along) - THICK / 2.0));
            }
            let shade = DISC.map(|c| (f32::from(c) + (255.0 - f32::from(c)) * ink).round() as u8);
            let disc = cover(x.hypot(y) - middle * 0.975 * unit);
            out.extend(shade);
            out.push((disc * 255.0).round() as u8);
        }
    }
    out
}
