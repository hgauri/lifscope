//! Colour tables. The scientific maps come from matplotlib (assets/luts.bin, 256 RGB entries each).
use crate::math::wl_rgb;

pub const NAMES: [&str; 22] = [
    "Green", "Gray", "Red", "Blue", "Cyan", "Magenta", "Yellow", "Orange", "Inverted gray", "Fire", "Viridis", "Inferno", "Magma", "Plasma", "Turbo", "Jet", "Ice", "Cool-warm", "Wavelength",
    "Photo red", "Photo green", "Photo blue",
];
pub const GRAY: usize = 1;
pub const INVERTED: usize = 8;
pub const TURBO: usize = 14;
pub const WAVELENGTH: usize = 18;
/// From here on the three primaries of the screen, for colour photographs.
pub const PHOTO: usize = 19;
/// Maps that make sense for coding depth.
pub const MAPS: std::ops::Range<usize> = 9..18;

const PLAIN: [[f32; 3]; 8] = [[0.20, 0.95, 0.40], [1.0, 1.0, 1.0], [1.0, 0.25, 0.20], [0.25, 0.45, 1.0], [0.0, 0.9, 1.0], [1.0, 0.2, 0.9], [1.0, 0.92, 0.1], [1.0, 0.55, 0.05]];
static MAP_DATA: &[u8] = include_bytes!("../assets/luts.bin");

/// The table a Leica LUT name stands for.
pub fn from_leica(name: &str) -> usize {
    match NAMES.iter().position(|n| n.eq_ignore_ascii_case(name)) {
        Some(i) => i,
        None if name.eq_ignore_ascii_case("grey") => GRAY,
        None => 0,
    }
}

pub fn table(lut: usize, nm: f64) -> [[u8; 3]; 256] {
    if MAPS.contains(&lut) {
        let at = (lut - MAPS.start) * 768;
        return std::array::from_fn(|i| std::array::from_fn(|c| MAP_DATA[at + i * 3 + c]));
    }
    let c = match lut {
        WAVELENGTH => wl_rgb(nm),
        PHOTO.. => std::array::from_fn(|i| if i == lut - PHOTO { 1.0 } else { 0.0 }),
        _ => PLAIN[if lut < 8 { lut } else { GRAY }],
    };
    std::array::from_fn(|i| {
        let v = if lut == INVERTED { 255 - i } else { i } as f32;
        c.map(|c| (v * c + 0.5) as u8)
    })
}

/// The colour that stands for the table in lists, outlines and 3-D overlays.
pub fn colour(lut: usize, nm: f64) -> [f32; 3] {
    let t = table(lut, nm);
    let c = if MAPS.contains(&lut) { t[180] } else if lut == INVERTED { [200; 3] } else { t[255] };
    c.map(|v| v as f32 / 255.0)
}
