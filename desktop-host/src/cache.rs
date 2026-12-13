//! Fixed capacity LRU for the small visible icon sets.
pub struct Cache<K, V> {
    items: std::collections::HashMap<K, (u64, V)>,
    tick: u64,
    limit: usize,
}
impl<K: std::hash::Hash + Eq + Clone, V> Cache<K, V> {
    pub fn new(limit: usize) -> Self {
        Self {
            items: Default::default(),
            tick: 0,
            limit,
        }
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn get(&mut self, k: &K) -> Option<&V> {
        let (last, v) = self.items.get_mut(k)?;
        self.tick += 1;
        *last = self.tick;
        Some(v)
    }
    pub fn insert(&mut self, k: K, v: V) {
        self.tick += 1;
        self.items.insert(k, (self.tick, v));
        if self.items.len() > self.limit
            && let Some(old) = self
                .items
                .iter()
                .min_by_key(|(_, v)| v.0)
                .map(|(k, _)| k.clone())
        {
            self.items.remove(&old);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lru() {
        let mut c = Cache::new(2);
        c.insert(1, 1);
        c.insert(2, 2);
        c.get(&1);
        c.insert(3, 3);
        assert!(c.get(&2).is_none());
        assert_eq!(c.get(&1), Some(&1));
    }
}
