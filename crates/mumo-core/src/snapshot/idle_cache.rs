//! Shared lifetime management for the Snapshot OCR and inpaint models.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) const MODEL_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

struct Loaded<T> {
    value: Arc<T>,
    last_used: Instant,
}

struct Slot<T> {
    loaded: Option<Loaded<T>>,
    generation: u64,
    watching: bool,
}

impl<T> Slot<T> {
    fn touch_at(&mut self, value: &Arc<T>, now: Instant) -> bool {
        let Some(loaded) = self.loaded.as_mut() else {
            return false;
        };
        if !Arc::ptr_eq(value, &loaded.value) {
            return false;
        }
        loaded.last_used = now;
        true
    }

    fn check_idle_at(&mut self, now: Instant, timeout: Duration) -> Option<Instant> {
        let loaded = self.loaded.as_ref()?;
        let deadline = loaded.last_used + timeout;
        if now < deadline {
            return Some(deadline);
        }
        // A model still held by an inference job is not idle.
        if Arc::strong_count(&loaded.value) > 1 {
            return Some(now + timeout);
        }
        self.loaded = None;
        None
    }
}

/// Keeps the current model warm without holding the slot lock during a load or inference.
pub(super) struct IdleCache<T> {
    slot: Arc<Mutex<Slot<T>>>,
    timeout: Duration,
}

impl<T: Send + Sync + 'static> IdleCache<T> {
    pub(super) fn new(timeout: Duration) -> Self {
        Self {
            slot: Arc::new(Mutex::new(Slot {
                loaded: None,
                generation: 0,
                watching: false,
            })),
            timeout,
        }
    }

    pub(super) fn is_loaded(&self) -> bool {
        self.slot.lock().expect("model cache lock").loaded.is_some()
    }

    pub(super) fn unload(&self) {
        let previous = {
            let mut slot = self.slot.lock().expect("model cache lock");
            slot.generation = slot.generation.wrapping_add(1);
            slot.loaded.take()
        };
        drop(previous);
    }

    #[cfg(windows)]
    pub(super) fn unload_if_idle(&self) {
        self.slot
            .lock()
            .expect("model cache lock")
            .check_idle_at(Instant::now(), self.timeout);
    }

    /// The caller serializes model loads against file updates with the OCR file lock.
    pub(super) fn get_or_load<E>(
        &self,
        matches: impl FnOnce(&T) -> bool,
        load: impl FnOnce() -> Result<T, E>,
    ) -> Result<Arc<T>, E> {
        let generation = {
            let mut slot = self.slot.lock().expect("model cache lock");
            if let Some(loaded) = slot.loaded.as_mut()
                && matches(&loaded.value)
            {
                loaded.last_used = Instant::now();
                let value = loaded.value.clone();
                self.ensure_watcher(&mut slot);
                return Ok(value);
            }
            slot.generation
        };

        let value = Arc::new(load()?);
        let mut slot = self.slot.lock().expect("model cache lock");
        // Explicit unload during a load must not put that model back in the cache.
        if slot.generation == generation {
            slot.loaded = Some(Loaded {
                value: value.clone(),
                last_used: Instant::now(),
            });
            self.ensure_watcher(&mut slot);
        }
        Ok(value)
    }

    pub(super) fn touch(&self, value: &Arc<T>) {
        let mut slot = self.slot.lock().expect("model cache lock");
        if slot.touch_at(value, Instant::now()) {
            self.ensure_watcher(&mut slot);
        }
    }

    fn ensure_watcher(&self, slot: &mut Slot<T>) {
        if slot.watching {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        slot.watching = true;
        let cache = Arc::downgrade(&self.slot);
        let timeout = self.timeout;
        runtime.spawn(async move {
            loop {
                let deadline = {
                    let Some(cache) = cache.upgrade() else {
                        return;
                    };
                    let mut slot = cache.lock().expect("model cache lock");
                    let Some(deadline) = slot.check_idle_at(Instant::now(), timeout) else {
                        slot.watching = false;
                        return;
                    };
                    deadline
                };
                tokio::time::sleep_until(deadline.into()).await;
            }
        });
    }
}

#[cfg(test)]
mod tests;
