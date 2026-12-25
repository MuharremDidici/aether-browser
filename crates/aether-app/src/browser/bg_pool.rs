//! Shared bounded background worker pool and timer scheduler for blocking waits and delayed jobs.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Errors returned when a bounded background executor rejects work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BgPoolError {
    /// Worker queue reached its hard upper bound.
    Saturated,
    /// Spawning a backing OS thread failed.
    SpawnFailed(String),
}

impl std::fmt::Display for BgPoolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Saturated => f.write_str("background worker pool saturated"),
            Self::SpawnFailed(msg) => write!(f, "failed to spawn background worker: {msg}"),
        }
    }
}

impl std::error::Error for BgPoolError {}

type BgJob = Box<dyn FnOnce() + Send + 'static>;

struct WorkerCountGuard(Arc<(Mutex<PoolInner>, Condvar)>);

impl Drop for WorkerCountGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.0;
        let mut inner = lock.lock().unwrap_or_else(|e| e.into_inner());
        inner.active_workers = inner.active_workers.saturating_sub(1);
        cvar.notify_all();
    }
}

struct TimerRunningGuard(Arc<(Mutex<TimerState>, Condvar)>);

impl Drop for TimerRunningGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.0;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.thread_running = false;
        cvar.notify_all();
    }
}

struct PoolInner {
    queue: VecDeque<BgJob>,
    active_workers: usize,
}

/// Lazily spawned, bounded thread pool with a fixed queue cap.
///
/// Workers exit cleanly when idle beyond `idle_timeout` so bursts do not leave idle OS threads
/// pinned forever.
pub struct BoundedBgPool {
    name_prefix: &'static str,
    max_workers: usize,
    max_queue: usize,
    idle_timeout: Duration,
    state: Arc<(Mutex<PoolInner>, Condvar)>,
}

impl BoundedBgPool {
    /// Creates a bounded background pool.
    pub fn new(
        name_prefix: &'static str,
        max_workers: usize,
        max_queue: usize,
        idle_timeout: Duration,
    ) -> Self {
        Self {
            name_prefix,
            max_workers: max_workers.max(1),
            max_queue,
            idle_timeout,
            state: Arc::new((
                Mutex::new(PoolInner {
                    queue: VecDeque::new(),
                    active_workers: 0,
                }),
                Condvar::new(),
            )),
        }
    }

    /// Submits a one-shot job without spawning unbounded OS threads.
    ///
    /// Returns [`BgPoolError::Saturated`] if all workers are busy and the queue is full, or
    /// [`BgPoolError::SpawnFailed`] if no worker is running and thread creation fails.
    pub fn submit<F>(&self, job: F) -> Result<(), BgPoolError>
    where
        F: FnOnce() + Send + 'static,
    {
        let (lock, cvar) = &*self.state;
        let mut inner = lock.lock().unwrap_or_else(|e| e.into_inner());
        let need_spawn = inner.active_workers < self.max_workers;
        if !need_spawn && inner.queue.len() >= self.max_queue {
            return Err(BgPoolError::Saturated);
        }
        inner.queue.push_back(Box::new(job));
        if need_spawn {
            let worker_idx = inner.active_workers;
            inner.active_workers += 1;
            let state = Arc::clone(&self.state);
            let idle_timeout = self.idle_timeout;
            let thread_name = format!("{}-{worker_idx}", self.name_prefix);
            let spawn_res = std::thread::Builder::new()
                .name(thread_name.clone())
                .spawn(move || Self::worker_loop(state, idle_timeout));
            if let Err(err) = spawn_res {
                inner.active_workers = inner.active_workers.saturating_sub(1);
                let _ = inner.queue.pop_back();
                let msg = err.to_string();
                eprintln!("[aether] failed to spawn worker thread '{thread_name}': {msg}");
                return Err(BgPoolError::SpawnFailed(msg));
            }
        }
        cvar.notify_one();
        Ok(())
    }

    fn worker_loop(state: Arc<(Mutex<PoolInner>, Condvar)>, idle_timeout: Duration) {
        let _guard = WorkerCountGuard(Arc::clone(&state));
        let (lock, cvar) = &*state;
        loop {
            let job = {
                let mut inner = lock.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(next) = inner.queue.pop_front() {
                        break Some(next);
                    }
                    let (guard, timeout) = cvar
                        .wait_timeout(inner, idle_timeout)
                        .unwrap_or_else(|e| e.into_inner());
                    inner = guard;
                    if timeout.timed_out() && inner.queue.is_empty() {
                        break None;
                    }
                }
            };
            let Some(job) = job else {
                return;
            };
            job();
        }
    }

    #[cfg(test)]
    pub(crate) fn snapshot(&self) -> (usize, usize) {
        let (lock, _) = &*self.state;
        let inner = lock.lock().unwrap_or_else(|e| e.into_inner());
        (inner.active_workers, inner.queue.len())
    }
}

struct TimerEntry {
    deadline: Instant,
    seq: u64,
    job: BgJob,
}

impl PartialEq for TimerEntry {
    fn eq(&self, other: &Self) -> bool {
        self.deadline == other.deadline && self.seq == other.seq
    }
}

impl Eq for TimerEntry {}

impl PartialOrd for TimerEntry {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for TimerEntry {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.deadline
            .cmp(&other.deadline)
            .then_with(|| self.seq.cmp(&other.seq))
    }
}

struct TimerState {
    heap: BinaryHeap<Reverse<TimerEntry>>,
    next_seq: u64,
    thread_running: bool,
}

/// Shared single-thread timer scheduler backed by a bounded min-heap.
pub struct BoundedTimerScheduler {
    name: &'static str,
    max_pending: usize,
    state: Arc<(Mutex<TimerState>, Condvar)>,
}

impl BoundedTimerScheduler {
    pub fn new(name: &'static str, max_pending: usize) -> Self {
        Self {
            name,
            max_pending: max_pending.max(1),
            state: Arc::new((
                Mutex::new(TimerState {
                    heap: BinaryHeap::new(),
                    next_seq: 0,
                    thread_running: false,
                }),
                Condvar::new(),
            )),
        }
    }

    /// Schedules `job` to run after `delay` on the shared timer thread.
    pub fn schedule_after<F>(&self, delay: Duration, job: F) -> Result<(), BgPoolError>
    where
        F: FnOnce() + Send + 'static,
    {
        let (lock, cvar) = &*self.state;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if st.heap.len() >= self.max_pending {
            return Err(BgPoolError::Saturated);
        }
        let seq = st.next_seq;
        st.next_seq = st.next_seq.wrapping_add(1);
        st.heap.push(Reverse(TimerEntry {
            deadline: Instant::now() + delay,
            seq,
            job: Box::new(job),
        }));
        if !st.thread_running {
            st.thread_running = true;
            let state = Arc::clone(&self.state);
            let name = self.name.to_string();
            if let Err(err) = std::thread::Builder::new()
                .name(name.clone())
                .spawn(move || Self::timer_loop(state))
            {
                st.thread_running = false;
                st.heap.retain(|Reverse(entry)| entry.seq != seq);
                let msg = err.to_string();
                eprintln!("[aether] failed to spawn timer thread '{name}': {msg}");
                return Err(BgPoolError::SpawnFailed(msg));
            }
        }
        cvar.notify_one();
        Ok(())
    }

    fn timer_loop(state: Arc<(Mutex<TimerState>, Condvar)>) {
        let _guard = TimerRunningGuard(Arc::clone(&state));
        let (lock, cvar) = &*state;
        loop {
            let ready_job = {
                let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    let Some(Reverse(top)) = st.heap.peek() else {
                        let (guard, timeout) = cvar
                            .wait_timeout(st, Duration::from_secs(30))
                            .unwrap_or_else(|e| e.into_inner());
                        st = guard;
                        if timeout.timed_out() && st.heap.is_empty() {
                            return;
                        }
                        continue;
                    };
                    let now = Instant::now();
                    if top.deadline <= now {
                        break st.heap.pop().map(|Reverse(entry)| entry.job);
                    }
                    let wait_for = top.deadline.saturating_duration_since(now);
                    let (guard, _) = cvar
                        .wait_timeout(st, wait_for)
                        .unwrap_or_else(|e| e.into_inner());
                    st = guard;
                }
            };
            if let Some(job) = ready_job {
                job();
            }
        }
    }
}

/// Shared bounded worker pool for blocking MCP bridge response waits (max 16 active, 16 queued).
pub fn shared_mcp_waiter_pool() -> &'static BoundedBgPool {
    static POOL: LazyLock<BoundedBgPool> =
        LazyLock::new(|| BoundedBgPool::new("aether-mcp-resp", 16, 16, Duration::from_secs(60)));
    &POOL
}

/// Shared bounded worker pool for general background I/O tasks (max 4 active, 64 queued).
pub fn shared_bg_io_pool() -> &'static BoundedBgPool {
    static POOL: LazyLock<BoundedBgPool> =
        LazyLock::new(|| BoundedBgPool::new("aether-bg-io", 4, 64, Duration::from_secs(60)));
    &POOL
}

/// Shared bounded worker pool for blocking pairing join operations (max 2 active, 16 queued).
///
/// Kept separate from [`shared_bg_io_pool`] so concurrent 20-second pairing polls cannot starve
/// general background I/O tasks.
pub fn shared_pairing_pool() -> &'static BoundedBgPool {
    static POOL: LazyLock<BoundedBgPool> =
        LazyLock::new(|| BoundedBgPool::new("aether-pairing", 2, 16, Duration::from_secs(60)));
    &POOL
}

/// Shared bounded timer scheduler for delayed one-shot background callbacks.
pub fn shared_timer_scheduler() -> &'static BoundedTimerScheduler {
    static SCHED: LazyLock<BoundedTimerScheduler> =
        LazyLock::new(|| BoundedTimerScheduler::new("aether-bg-timer", 128));
    &SCHED
}

#[cfg(test)]
mod tests {
    use super::{BgPoolError, BoundedBgPool, BoundedTimerScheduler};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::{Duration, Instant};

    #[test]
    fn bounded_pool_runs_jobs_and_rejects_when_saturated() {
        let pool = BoundedBgPool::new("test-pool", 1, 1, Duration::from_millis(200));
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let completed = Arc::new(AtomicUsize::new(0));

        let c1 = Arc::clone(&completed);
        pool.submit(move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(2));
            c1.fetch_add(1, Ordering::AcqRel);
        })
        .expect("first job accepted");
        started_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("first job started");

        let c2 = Arc::clone(&completed);
        pool.submit(move || {
            c2.fetch_add(1, Ordering::AcqRel);
        })
        .expect("second job queued");

        assert_eq!(pool.submit(|| {}), Err(BgPoolError::Saturated));

        let _ = release_tx.send(());
        let deadline = Instant::now() + Duration::from_secs(2);
        while completed.load(Ordering::Acquire) < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(completed.load(Ordering::Acquire), 2);
        assert_eq!(pool.snapshot().1, 0);
    }

    #[test]
    fn timer_scheduler_fires_in_deadline_order_and_enforces_cap() {
        let sched = BoundedTimerScheduler::new("test-timer", 2);
        let fired = Arc::new(MutexOrder::default());
        let f1 = Arc::clone(&fired);
        let f2 = Arc::clone(&fired);
        let done = Arc::new(AtomicBool::new(false));
        let d_flag = Arc::clone(&done);

        sched
            .schedule_after(Duration::from_millis(60), move || {
                f1.push(2);
                d_flag.store(true, Ordering::Release);
            })
            .expect("slot 1");
        sched
            .schedule_after(Duration::from_millis(15), move || {
                f2.push(1);
            })
            .expect("slot 2");
        assert_eq!(
            sched.schedule_after(Duration::from_millis(10), || {}),
            Err(BgPoolError::Saturated)
        );

        let deadline = Instant::now() + Duration::from_secs(2);
        while !done.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(fired.take(), vec![1, 2]);
    }

    #[derive(Default)]
    struct MutexOrder(std::sync::Mutex<Vec<u8>>);

    impl MutexOrder {
        fn push(&self, v: u8) {
            self.0.lock().unwrap().push(v);
        }

        fn take(&self) -> Vec<u8> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }
    }
}
