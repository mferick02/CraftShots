//! The darkest or the lightest value of the square around each pixel of an image.
//!
//! A window is made of two halves, each half of two quarters, and so on: the extreme of two
//! windows a certain distance apart is that of a window as wide as both. Every step is a plain
//! loop over bytes, which the processor does dozens of pixels at a time.

/// `size` is odd. At the edges the square is cut.
pub(crate) fn darkest(data: &[u8], w: usize, h: usize, size: usize) -> Vec<u8> {
    around(data, w, h, size, u8::MAX, |a, b| a.min(b))
}

pub(crate) fn lightest(data: &[u8], w: usize, h: usize, size: usize) -> Vec<u8> {
    around(data, w, h, size, 0, |a, b| a.max(b))
}

fn around(data: &[u8], w: usize, h: usize, size: usize, neutral: u8, pick: impl Fn(u8, u8) -> u8 + Copy) -> Vec<u8> {
    let r = size / 2;
    // With `r` neutral values around, the window that starts at each pixel is centred on it.
    let (mut plane, mut spare) = (vec![neutral; (h + 2 * r) * w], vec![neutral; (h + 2 * r) * w]);
    let (mut row, mut other) = (vec![neutral; w + 2 * r], vec![neutral; w + 2 * r]);
    for (source, target) in data.chunks_exact(w).zip(plane[r * w..].chunks_exact_mut(w)) {
        row[..r].fill(neutral);
        row[r..r + w].copy_from_slice(source);
        row[r + w..].fill(neutral);
        windows(&mut row, &mut other, size, 1, pick);
        target.copy_from_slice(&row[..w]);
    }
    // From top to bottom it is the same with whole rows.
    windows(&mut plane, &mut spare, size, w, pick);
    plane.truncate(w * h);
    plane
}

/// Leaves in `a` the extreme of the `size` values that start at each position, `step` apart.
fn windows(a: &mut Vec<u8>, b: &mut Vec<u8>, size: usize, step: usize, pick: impl Fn(u8, u8) -> u8 + Copy) {
    let mut widen = |distance: usize| {
        let n = a.len().saturating_sub(distance * step);
        for ((to, here), ahead) in b[..n].iter_mut().zip(&a[..n]).zip(&a[a.len() - n..]) {
            *to = pick(*here, *ahead);
        }
        b[n..].copy_from_slice(&a[n..]);
        std::mem::swap(a, b);
    };
    let mut covered = 1;
    while covered * 2 <= size {
        widen(covered);
        covered *= 2;
    }
    if covered < size {
        widen(size - covered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extremes_of_each_square_are_right() {
        let (w, h) = (23, 17);
        let data: Vec<u8> = (0..w * h).map(|i| (i * 7919 % 101) as u8).collect();
        for size in [1, 3, 5, 9, 11, 19] {
            let (low, high) = (darkest(&data, w, h, size), lightest(&data, w, h, size));
            let r = size / 2;
            for i in 0..w * h {
                let (x, y) = (i % w, i / w);
                let rows = y.saturating_sub(r)..=(y + r).min(h - 1);
                let columns = x.saturating_sub(r)..=(x + r).min(w - 1);
                let square: Vec<u8> = rows.flat_map(|y| data[y * w..][columns.clone()].to_vec()).collect();
                assert_eq!(low[i], *square.iter().min().unwrap(), "darkest of {size} at {x}, {y}");
                assert_eq!(high[i], *square.iter().max().unwrap(), "lightest of {size} at {x}, {y}");
            }
        }
    }
}
