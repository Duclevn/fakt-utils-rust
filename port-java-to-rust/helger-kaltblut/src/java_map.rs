//! The iteration order of a `java.util.HashMap<String, V>`, which Kaltblut's attachment list
//! follows: findings about attachments come in that order.

/// `String.hashCode` over UTF-16 code units.
pub fn java_string_hash(s: &str) -> i32 {
    let mut h: i32 = 0;
    for u in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(i32::from(u));
    }
    h
}

fn spread(h: i32) -> u32 {
    let h = h as u32;
    h ^ (h >> 16)
}

fn table_size_for(cap: u32) -> u32 {
    cap.max(1).next_power_of_two().min(1 << 30)
}

/// Simulates a `new HashMap<>()` that receives `putAll` of each batch in turn (keys in the
/// batch's own order) and returns the keys in the map's iteration order: by bucket, then in
/// insertion order within a bucket. Later duplicates keep the first key's place.
pub fn hashmap_order(batches: &[Vec<String>]) -> Vec<String> {
    let mut cap: u32 = 0;
    let mut threshold: u32 = 0;
    let mut keys: Vec<String> = Vec::new();
    for batch in batches {
        let s = batch.len() as u32;
        if s > 0 {
            if cap == 0 {
                let ft = s as f32 / 0.75 + 1.0;
                let t = if ft < (1u32 << 30) as f32 { ft as u32 } else { 1 << 30 };
                if t > threshold {
                    threshold = table_size_for(t);
                }
            } else {
                while s > threshold && cap < (1 << 30) {
                    cap *= 2;
                    threshold *= 2;
                }
            }
        }
        for k in batch {
            if cap == 0 {
                cap = if threshold > 0 { threshold } else { 16 };
                threshold = (cap as f32 * 0.75) as u32;
            }
            if keys.contains(k) {
                continue;
            }
            keys.push(k.clone());
            if keys.len() as u32 > threshold {
                cap *= 2;
                threshold *= 2;
            }
        }
    }
    let mask = cap.saturating_sub(1);
    let mut indexed: Vec<(u32, usize, String)> =
        keys.into_iter().enumerate().map(|(i, k)| (spread(java_string_hash(&k)) & mask, i, k)).collect();
    indexed.sort_by_key(|(b, i, _)| (*b, *i));
    indexed.into_iter().map(|(_, _, k)| k).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_like_java() {
        assert_eq!(java_string_hash("factur-x.xml"), "factur-x.xml".encode_utf16().fold(0i32, |h, u| h.wrapping_mul(31).wrapping_add(u as i32)));
        assert_eq!(java_string_hash("a"), 97);
        assert_eq!(java_string_hash("ab"), 97 * 31 + 98);
    }

    #[test]
    fn orders_by_bucket() {
        // In a 16-slot table "b" (98 -> 2) comes before "a" (97 -> 1)? No: 97 & 15 = 1, 98 & 15 = 2.
        assert_eq!(hashmap_order(&[vec!["b".into(), "a".into()]]), ["a", "b"]);
    }
}
