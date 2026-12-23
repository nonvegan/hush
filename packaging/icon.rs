//! Draws the icon of the Mac app. Needs nothing but the compiler:
//! `rustc -O packaging/icon.rs -o icon && ./icon some-folder.iconset`

#[allow(dead_code)]
#[path = "../src/icon.rs"]
mod icon;

use std::path::Path;

fn main() -> std::io::Result<()> {
    let folder = std::env::args().nth(1).expect("the name of a folder");
    std::fs::create_dir_all(&folder)?;
    for points in [16, 32, 128, 256, 512] {
        for scale in [1, 2] {
            let end = if scale == 2 { "@2x" } else { "" };
            let name = format!("icon_{points}x{points}{end}.png");
            std::fs::write(Path::new(&folder).join(name), png(points * scale))?;
        }
    }
    Ok(())
}

/// Icons on a Mac have some air around them.
fn framed(size: u32) -> Vec<u8> {
    let inner = (size as f32 * 0.82 / 2.0).round() as u32 * 2;
    let edge = ((size - inner) / 2) as usize;
    let mut out = vec![0; (size * size * 4) as usize];
    let (long, short) = (size as usize * 4, inner as usize * 4);
    for (row, line) in icon::rgba(inner, true).chunks(short).enumerate() {
        let start = (row + edge) * long + edge * 4;
        out[start..start + short].copy_from_slice(line);
    }
    out
}

/// Not compressed. The tools that come with macOS do that.
fn png(size: u32) -> Vec<u8> {
    let mut rows = Vec::new();
    for row in framed(size).chunks(size as usize * 4) {
        rows.push(0);
        rows.extend(row);
    }
    let mut data = vec![0x78, 0x01];
    let last = rows.len().div_ceil(0xffff) - 1;
    for (at, block) in rows.chunks(0xffff).enumerate() {
        let len = block.len() as u16;
        data.push(u8::from(at == last));
        data.extend(len.to_le_bytes());
        data.extend((!len).to_le_bytes());
        data.extend(block);
    }
    let (a, b) = rows.iter().fold((1u32, 0u32), |(a, b), byte| {
        let a = (a + u32::from(*byte)) % 65521;
        (a, (b + a) % 65521)
    });
    data.extend((b << 16 | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let head = [&size.to_be_bytes()[..], &size.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    for (kind, body) in [(b"IHDR", head), (b"IDAT", data), (b"IEND", Vec::new())] {
        out.extend((body.len() as u32).to_be_bytes());
        let part = [&kind[..], &body].concat();
        out.extend(&part);
        out.extend(sum(&part).to_be_bytes());
    }
    out
}

fn sum(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |mut sum, byte| {
        sum ^= u32::from(*byte);
        for _ in 0..8 {
            sum = sum >> 1 ^ if sum & 1 == 1 { 0xedb8_8320 } else { 0 };
        }
        sum
    })
}
