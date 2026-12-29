//! Compares two pictures of the same view, so that a change nobody meant is seen before anybody gets it.

/// How far a colour may be off. The software renderer is exact, but not to the last bit on every processor.
const SAME: u8 = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Difference {
    /// Pixels that look different.
    pub pixels: usize,
    /// Of all pixels, 0–1.
    pub part: f32,
    /// Where: left, top, right, bottom.
    pub at: (u32, u32, u32, u32),
}

/// `None` when they look the same. Pictures of another size are different everywhere. Four bytes for each pixel.
pub fn compare(a: (u32, u32, &[u8]), b: (u32, u32, &[u8])) -> Option<Difference> {
    let (w, h) = (a.0, a.1);
    let all = w as usize * h as usize;
    if (w, h) != (b.0, b.1) || a.2.len() != b.2.len() {
        let (w, h) = (w.max(b.0), h.max(b.1));
        return Some(Difference { pixels: w as usize * h as usize, part: 1.0, at: (0, 0, w, h) });
    }
    let (mut pixels, mut at) = (0, (u32::MAX, u32::MAX, 0, 0));
    for (n, (p, q)) in a.2.as_chunks::<4>().0.iter().zip(b.2.as_chunks::<4>().0).enumerate() {
        if differ(p, q) {
            let (x, y) = (n as u32 % w, n as u32 / w);
            pixels += 1;
            at = (at.0.min(x), at.1.min(y), at.2.max(x + 1), at.3.max(y + 1));
        }
    }
    (pixels > 0).then(|| Difference { pixels, part: pixels as f32 / all.max(1) as f32, at })
}
fn differ(p: &[u8; 4], q: &[u8; 4]) -> bool {
    p.iter().zip(q).any(|(x, y)| x.abs_diff(*y) > SAME)
}
/// The second picture in grey, with what is different in red.
pub fn mark(a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    for (n, q) in b.as_chunks::<4>().0.iter().enumerate() {
        let p = a.as_chunks::<4>().0.get(n);
        let grey = ((q[0] as u32 + q[1] as u32 * 2 + q[2] as u32) / 4 * 2 / 5) as u8;
        out.extend_from_slice(&if p.is_some_and(|p| !differ(p, q)) { [grey, grey, grey, 255] } else { [60, 60, 255, 255] });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_noise_is_the_same_and_a_moved_line_is_not() {
        let a = vec![100u8; 10 * 8 * 4];
        let mut b = a.clone();
        b[7] = 106;
        assert_eq!(compare((10, 8, &a), (10, 8, &b)), None);
        for x in 2..6 {
            b[(3 * 10 + x) * 4] = 200;
        }
        let d = compare((10, 8, &a), (10, 8, &b)).unwrap();
        assert_eq!((d.pixels, d.at), (4, (2, 3, 6, 4)));
        assert!((d.part - 0.05).abs() < 1e-6);
        let m = mark(&a, &b);
        assert_eq!(m.len(), b.len());
        assert_eq!(&m[(3 * 10 + 2) * 4..][..4], [60, 60, 255, 255]);
        assert_eq!(m[0], m[1]);
        assert_eq!(compare((10, 8, &a), (8, 10, &b)).unwrap().part, 1.0);
        assert_eq!(compare((0, 0, &[]), (0, 0, &[])), None);
    }
}
