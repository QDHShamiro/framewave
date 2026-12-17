//! A small cache that drops what was used longest ago, for images that
//! take time to draw.

use std::collections::HashMap;

/// Values by key, up to `max_len` of them and `max_bytes` bytes in all.
/// When full, the value used longest ago goes first.
pub struct Lru<V> {
    items: HashMap<u64, Entry<V>>,
    max_len: usize,
    max_bytes: u64,
    bytes: u64,
    /// Counts every use, so a smaller stamp means used longer ago.
    clock: u64,
}

struct Entry<V> {
    value: V,
    bytes: u64,
    used: u64,
}

impl<V: Clone> Lru<V> {
    pub fn new(max_len: usize, max_bytes: u64) -> Lru<V> {
        Lru {
            items: HashMap::new(),
            max_len: max_len.max(1),
            max_bytes,
            bytes: 0,
            clock: 0,
        }
    }

    /// The value under `key`, now counted as just used.
    pub fn get(&mut self, key: u64) -> Option<V> {
        self.clock += 1;
        let e = self.items.get_mut(&key)?;
        e.used = self.clock;
        Some(e.value.clone())
    }

    /// Keeps `value`, `bytes` big, under `key`, first dropping the values
    /// used longest ago until it fits. A value bigger than the whole cache
    /// is still kept, alone.
    pub fn insert(&mut self, key: u64, value: V, bytes: u64) {
        self.remove(key);
        while self.items.len() >= self.max_len || self.bytes + bytes > self.max_bytes {
            let Some(oldest) = self.items.iter().min_by_key(|(_, e)| e.used) else {
                break;
            };
            let oldest = *oldest.0;
            self.remove(oldest);
        }
        self.clock += 1;
        self.bytes += bytes;
        let used = self.clock;
        self.items.insert(key, Entry { value, bytes, used });
    }

    fn remove(&mut self, key: u64) {
        if let Some(e) = self.items.remove(&key) {
            self.bytes -= e.bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_what_was_used_longest_ago() {
        let mut c = Lru::new(3, 1000);
        for k in 1..=3 {
            c.insert(k, k * 10, 1);
        }
        // 1 is used again, so 2 is now the oldest.
        assert_eq!(c.get(1), Some(10));
        c.insert(4, 40, 1);
        assert_eq!(c.get(2), None);
        assert_eq!([1, 3, 4].map(|k| c.get(k)), [Some(10), Some(30), Some(40)]);
    }

    #[test]
    fn keeps_within_its_bytes() {
        let mut c = Lru::new(100, 10);
        c.insert(1, "a", 4);
        c.insert(2, "b", 4);
        c.insert(3, "c", 4);
        assert_eq!(c.get(1), None, "the oldest made room");
        assert_eq!(c.get(2), Some("b"));
        c.insert(4, "big", 50);
        assert_eq!([2, 3].map(|k| c.get(k)), [None, None]);
        assert_eq!(c.get(4), Some("big"), "too big still stays, alone");
        c.insert(4, "small", 1);
        c.insert(5, "e", 9);
        assert_eq!([4, 5].map(|k| c.get(k)), [Some("small"), Some("e")]);
    }
}
