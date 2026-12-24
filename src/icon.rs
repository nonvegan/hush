/// In a box of 100 × 100 around the middle: half the width, the height, and how far it swings.
pub const WAVES: [[f32; 3]; 3] = [[42.0, -19.5, 10.0], [35.0, 6.5, 4.5], [27.0, 29.5, 0.0]];
pub const THICK: f32 = 11.0;
const STEPS: usize = 32;
/// The disc for a dark theme and for a light one. Not quite black and white, or it could not be told
/// from a taskbar or a page of the same colour.
const DISC: [f32; 2] = [56.0, 220.0];

/// One of the waves as a line.
pub fn points([half, y, swing]: [f32; 3]) -> [[f32; 2]; STEPS + 1] {
    std::array::from_fn(|step| {
        let along = step as f32 / STEPS as f32;
        [half * (2.0 * along - 1.0), y - swing * (along * std::f32::consts::TAU).sin()]
    })
}

/// The app icon as RGBA: a wave, a smaller one and a flat line, like sound going quiet. White on a
/// dark disc for a dark theme, black on a light one for a light theme. Drawn here, so there is no
/// image file to keep. `build.rs` includes this file too, for the icon of the Windows program.
pub fn rgba(size: u32, dark: bool) -> Vec<u8> {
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
            let (disc, line) = if dark { (DISC[0], 255.0) } else { (DISC[1], 0.0) };
            let shade = (disc + (line - disc) * ink).round() as u8;
            let disc = cover(x.hypot(y) - middle * 0.975 * unit);
            out.extend([shade, shade, shade, (disc * 255.0).round() as u8]);
        }
    }
    out
}
