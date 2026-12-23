//! Which pixels of an image the file really holds. Between the tiles of a scan, and where a block is damaged, the image is
//! black, but that black is no measurement.

/// Marks of a pixel: recorded, never recorded, or lost to damage.
pub const RECORDED: u8 = 0;
pub const GAP: u8 = 1;
pub const DAMAGED: u8 = 2;

/// A part of an image: left, top, width, height.
pub type Rect = [usize; 4];

/// Whether the parts leave nothing of a `w` by `h` image open.
pub fn full(parts: &[Rect], (w, h): (usize, usize)) -> bool {
    if parts.iter().any(|p| p[0] == 0 && p[1] == 0 && p[2] >= w && p[3] >= h) {
        return true;
    }
    // the edges of all parts make a coarse grid; every cell of it lies inside a part or outside
    let cuts = |from: usize, len: usize, end: usize| {
        let mut v: Vec<usize> = parts.iter().flat_map(|p| [p[from], p[from] + p[len]]).map(|v| v.min(end)).chain([0, end]).collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let (xs, ys) = (cuts(0, 2, w), cuts(1, 3, h));
    let nx = xs.len() - 1;
    let mut there = vec![false; nx * (ys.len() - 1)];
    let at = |v: &[usize], x: usize| v.partition_point(|c| *c < x);
    for p in parts {
        let (a, b) = (at(&xs, p[0].min(w)), at(&xs, (p[0] + p[2]).min(w)));
        for y in at(&ys, p[1].min(h))..at(&ys, (p[1] + p[3]).min(h)) {
            there[y * nx + a..y * nx + b].fill(true);
        }
    }
    !there.contains(&false)
}

/// Sets the mark of every pixel of a part.
pub fn paint(marks: &mut [u8], (w, h): (usize, usize), p: Rect, mark: u8) {
    let (a, b) = (p[0].min(w), (p[0] + p[2]).min(w));
    for y in p[1].min(h)..(p[1] + p[3]).min(h) {
        marks[y * w + a..y * w + b].fill(mark);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaps_between_parts_are_found() {
        assert!(full(&[[0, 0, 5, 9], [4, 0, 6, 9]], (10, 9)));
        assert!(!full(&[[0, 0, 5, 9], [6, 0, 4, 9]], (10, 9)));
        assert!(!full(&[], (1, 1)));
        // four parts around an open middle
        let ring = [[0, 0, 9, 3], [0, 3, 3, 3], [6, 3, 3, 3], [0, 6, 9, 3]];
        assert!(!full(&ring, (9, 9)));
        assert!(full(&[&ring[..], &[[3, 3, 3, 3]]].concat(), (9, 9)));
        let mut m = vec![GAP; 81];
        ring.iter().for_each(|p| paint(&mut m, (9, 9), *p, RECORDED));
        assert_eq!(m.iter().filter(|v| **v == GAP).count(), 9);
    }
}
