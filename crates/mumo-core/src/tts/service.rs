use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

use tokio::sync::Notify;

#[derive(Default)]
pub struct Service {
    jobs: Mutex<Jobs>,
    #[cfg(windows)]
    pub(super) output: Mutex<Option<rodio::MixerDeviceSink>>,
}

#[derive(Default)]
struct Jobs {
    active: Option<Arc<Job>>,
    stopped: VecDeque<String>,
}

pub(super) struct Job {
    pub(super) id: String,
    pub(super) cancelled: AtomicBool,
    cancel_notice: Notify,
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Job {
    pub(super) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.cancel_notice.notify_one();
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub(super) async fn cancellation(&self) {
        if !self.is_cancelled() {
            self.cancel_notice.notified().await;
        }
    }
}

impl Service {
    pub(super) fn begin(&self, id: String) -> Option<Arc<Job>> {
        let mut jobs = lock(&self.jobs);
        if jobs.stopped.contains(&id) || jobs.active.as_ref().is_some_and(|job| job.id == id) {
            return None;
        }
        let job = Arc::new(Job {
            id,
            cancelled: AtomicBool::new(false),
            cancel_notice: Notify::new(),
        });
        if let Some(old) = jobs.active.replace(job.clone()) {
            old.cancel();
        }
        Some(job)
    }

    pub(super) fn stop(&self, id: String) {
        let mut jobs = lock(&self.jobs);
        if jobs.active.as_ref().is_some_and(|job| job.id == id) {
            jobs.active.take().expect("matched active job").cancel();
        }
        // A stop can reach Rust before the pending invoke starts on the async runtime.
        if !jobs.stopped.contains(&id) {
            if jobs.stopped.len() == 64 {
                jobs.stopped.pop_front();
            }
            jobs.stopped.push_back(id);
        }
    }

    pub(super) fn finish(&self, job: &Arc<Job>) {
        let mut jobs = lock(&self.jobs);
        if jobs
            .active
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(job, active))
        {
            jobs.active = None;
        }
    }
}
