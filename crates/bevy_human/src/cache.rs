//! Workers share immutable products. Weak entries let a live actor or a pending upload
//! supply the product even after it leaves the bounded list of recent products.
use human_core::HumanResult;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, Weak},
};

pub(crate) struct Cache<K, V> {
    limit: usize,
    state: Mutex<State<K, V>>,
}

struct State<K, V> {
    live: BTreeMap<K, Weak<V>>,
    recent: VecDeque<Arc<V>>,
    building: BTreeMap<K, Weak<Mutex<()>>>,
}

impl<K: Ord + Clone, V> Cache<K, V> {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            state: Mutex::new(State {
                live: BTreeMap::new(),
                recent: VecDeque::new(),
                building: BTreeMap::new(),
            }),
        }
    }

    pub fn empty(&self) -> Self {
        Self::new(self.limit)
    }

    fn lock(&self) -> MutexGuard<'_, State<K, V>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the value is here. Does not wait for a worker that builds it.
    pub fn contains(&self, key: &K) -> bool {
        let state = self.lock();
        let value = state.live.get(key);
        value.is_some_and(|value| value.strong_count() != 0)
    }

    pub fn best<S: Ord>(&self, score: impl Fn(&V) -> S) -> Option<Arc<V>> {
        self.lock()
            .live
            .values()
            .filter_map(Weak::upgrade)
            .max_by_key(|value| score(value))
    }

    pub fn get_or_build(
        &self,
        key: K,
        build: impl FnOnce() -> HumanResult<V>,
    ) -> HumanResult<Arc<V>> {
        // Only workers building this exact key wait for each other. Never hold the
        // directory lock while loading, fitting, painting or waiting for another key.
        let gate = {
            let mut state = self.lock();
            state.building.retain(|_, gate| gate.strong_count() != 0);
            let slot = state.building.entry(key.clone()).or_default();
            slot.upgrade().unwrap_or_else(|| {
                let gate = Arc::new(Mutex::new(()));
                *slot = Arc::downgrade(&gate);
                gate
            })
        };
        let _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
        let hit = self.lock().live.get(&key).and_then(Weak::upgrade);
        let value = match hit {
            Some(value) => value,
            None => {
                let value = Arc::new(build()?);
                let mut state = self.lock();
                state.live.retain(|_, old| old.strong_count() != 0);
                state.live.insert(key, Arc::downgrade(&value));
                value
            }
        };
        if self.limit > 0 {
            let mut state = self.lock();
            state.recent.retain(|old| !Arc::ptr_eq(old, &value));
            state.recent.push_back(value.clone());
            if state.recent.len() > self.limit {
                state.recent.pop_front();
            }
        }
        Ok(value)
    }
}
