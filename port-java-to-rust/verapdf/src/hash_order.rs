//! The order a `java.util.HashMap` hands its keys out in. veraPDF walks many of them, and the walk decides which of
//! two findings about one object comes first and which hundred of a rule are shown.

/// The iteration order of a `HashMap` after `put` of each key in turn (`hashes`, no key twice): by bucket, and in the
/// order they came within one. `copied` is a map made from another, as `new HashMap<>(map)` does, whose table is
/// sized for the keys at once.
pub fn hash_order(hashes: &[i32], copied: bool) -> Vec<usize> {
    let n = hashes.len();
    hash_order_in(hashes, if copied { (n as f32 / 0.75 + 1.0) as usize } else { 16 })
}

/// The same for `new HashMap<>(size)`.
pub fn hash_order_in(hashes: &[i32], size: usize) -> Vec<usize> {
    let n = hashes.len();
    let mut cap = size.max(1).next_power_of_two();
    while n as f64 > cap as f64 * 0.75 {
        cap *= 2;
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| {
        let h = hashes[i] as u32;
        (h ^ (h >> 16)) as usize & (cap - 1)
    });
    order
}

/// `String.hashCode`.
pub fn string_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0i32, |h, u| h.wrapping_mul(31).wrapping_add(i32::from(u)))
}
