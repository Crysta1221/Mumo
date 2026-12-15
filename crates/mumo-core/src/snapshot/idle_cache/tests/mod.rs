use super::*;

const TIMEOUT: Duration = Duration::from_secs(60);

#[test]
fn injected_timestamps_expire_at_the_last_use_deadline() {
    let start = Instant::now();
    let used = start + Duration::from_secs(20);
    let current = Arc::new("current");
    let stale = Arc::new("stale");
    let mut slot = Slot {
        loaded: Some(Loaded {
            value: current.clone(),
            last_used: start,
        }),
        generation: 0,
        watching: false,
    };

    assert!(slot.touch_at(&current, used));
    assert!(!slot.touch_at(&stale, used + Duration::from_secs(10)));
    drop(current);

    let expiry = used + TIMEOUT;
    assert_eq!(
        slot.check_idle_at(expiry - Duration::from_secs(1), TIMEOUT),
        Some(expiry)
    );
    assert_eq!(slot.check_idle_at(expiry, TIMEOUT), None);
    assert!(slot.loaded.is_none());
}

#[test]
fn an_active_model_lease_survives_the_idle_deadline() {
    let start = Instant::now();
    let active = Arc::new("model");
    let mut slot = Slot {
        loaded: Some(Loaded {
            value: active.clone(),
            last_used: start,
        }),
        generation: 0,
        watching: false,
    };
    let first_check = start + TIMEOUT;
    assert_eq!(
        slot.check_idle_at(first_check, TIMEOUT),
        Some(first_check + TIMEOUT)
    );
    assert!(slot.loaded.is_some());
    assert!(slot.touch_at(&active, first_check));
    drop(active);
    assert_eq!(slot.check_idle_at(first_check + TIMEOUT, TIMEOUT), None);
}

#[test]
fn unload_invalidates_in_flight_loads_and_does_not_break_a_lease() {
    let cache = IdleCache::new(TIMEOUT);
    let in_flight = cache
        .get_or_load(
            |_| false,
            || {
                cache.unload();
                Ok::<_, ()>("old")
            },
        )
        .unwrap();
    assert_eq!(*in_flight, "old");
    assert!(!cache.is_loaded());

    let replacement = cache.get_or_load(|_| false, || Ok::<_, ()>("new")).unwrap();
    assert!(cache.is_loaded());
    cache.unload();
    assert!(!cache.is_loaded());
    assert_eq!(*replacement, "new");
}

#[tokio::test]
async fn the_watcher_actually_releases_an_idle_entry() {
    let cache = IdleCache::new(Duration::from_millis(30));
    let loaded = cache
        .get_or_load(|_| false, || Ok::<_, ()>("engine"))
        .unwrap();
    assert!(cache.is_loaded());
    drop(loaded);

    tokio::time::timeout(Duration::from_secs(2), async {
        while cache.is_loaded() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}
