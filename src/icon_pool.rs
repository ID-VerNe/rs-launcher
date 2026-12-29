//! Split bounded icon worker pools with persistent worker context and view-aware cancellation.
//!
//! Uses only `std::sync` primitives (`Mutex`, `Condvar`, `VecDeque`, `AtomicU64`, `AtomicBool`)
//! so there are zero extra crate dependencies and the scheduling/cancellation core stays
//! platform-agnostic for unit tests and benchmarks without a Win32 message loop.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

/// Fixed worker count for local disk-cache reads and `SHGetFileInfoW` shell icon extraction.
pub const LOCAL_ICON_WORKERS: usize = 4;

/// Fixed worker count for remote HTTP favicon fetches (`curl.exe`), isolated from local icons.
pub const HTTP_ICON_WORKERS: usize = 2;

/// Unique icon cache/pending key: `(normalized_target_or_favicon_key, large)`.
pub type IconKey = (String, bool);

/// Target worker pool for an icon request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconPoolKind {
    Local,
    Http,
}

/// Shared shutdown flag observed by worker threads before posting results to the UI thread.
#[derive(Clone, Debug)]
pub struct ShutdownSignal(Arc<AtomicBool>);

impl ShutdownSignal {
    /// Returns `true` once graceful pool shutdown has been signaled.
    pub fn is_shutdown(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Summary returned by [`IconWorkerPool::retain_visible`] and
/// [`IconWorkerPool::sync_pending_and_prune`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetainStats {
    pub view_gen: u64,
    pub pruned_local: usize,
    pub pruned_http: usize,
}

struct QueuedJob<J> {
    key: IconKey,
    view_gen: u64,
    job: J,
}

struct QueueState<J> {
    queue: VecDeque<QueuedJob<J>>,
    queued_keys: HashSet<IconKey>,
    waiting_workers: usize,
    shutdown: bool,
}

struct WorkerQueue<J> {
    state: Mutex<QueueState<J>>,
    cv: Condvar,
}

impl<J> WorkerQueue<J> {
    fn new() -> Self {
        Self {
            state: Mutex::new(QueueState {
                queue: VecDeque::new(),
                queued_keys: HashSet::new(),
                waiting_workers: 0,
                shutdown: false,
            }),
            cv: Condvar::new(),
        }
    }

    fn enqueue(&self, key: IconKey, view_gen: u64, job: J) -> bool {
        let should_notify = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if guard.shutdown {
                return false;
            }
            // Fast O(1) path for distinct keys; only scan to replace a stale duplicate (e.g.
            // after CTX_CHANGE_ICON) if this `(key, large)` is already sitting in the queue.
            if !guard.queued_keys.insert(key.clone()) {
                guard.queue.retain(|existing| existing.key != key);
            }
            guard.queue.push_back(QueuedJob { key, view_gen, job });
            guard.waiting_workers > 0
        };
        if should_notify {
            self.cv.notify_one();
        }
        true
    }

    fn pop(&self) -> Option<QueuedJob<J>> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if guard.shutdown {
                return None;
            }
            if let Some(item) = guard.queue.pop_front() {
                guard.queued_keys.remove(&item.key);
                return Some(item);
            }
            guard.waiting_workers += 1;
            guard = self.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
            guard.waiting_workers -= 1;
        }
    }

    fn retain_visible(&self, visible: &HashSet<IconKey>, new_view_gen: u64) -> usize {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.queue.len();
        guard.queue.retain_mut(|item| {
            if visible.contains(&item.key) {
                item.view_gen = new_view_gen;
                true
            } else {
                false
            }
        });
        guard.queued_keys.retain(|k| visible.contains(k));
        before - guard.queue.len()
    }

    fn shutdown(&self) {
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.shutdown = true;
            guard.queue.clear();
            guard.queued_keys.clear();
        }
        self.cv.notify_all();
    }
}

/// Split bounded worker pool with separate fixed-size local and HTTP queues.
pub struct IconWorkerPool<J: Send + 'static> {
    local: Arc<WorkerQueue<J>>,
    http: Arc<WorkerQueue<J>>,
    view_gen: AtomicU64,
    shutdown: Arc<AtomicBool>,
    handles: Vec<JoinHandle<()>>,
}

impl<J: Send + 'static> IconWorkerPool<J> {
    /// Spawns `local_workers` persistent local threads (each initialized once with `init_local`,
    /// e.g. COM STA) and `http_workers` persistent HTTP favicon threads.
    pub fn new<LC, FLInit, FLRun, FHRun>(
        local_workers: usize,
        http_workers: usize,
        init_local: FLInit,
        run_local: FLRun,
        run_http: FHRun,
    ) -> Self
    where
        LC: 'static,
        FLInit: Fn() -> LC + Send + Sync + 'static,
        FLRun: Fn(&LC, J, &ShutdownSignal) + Send + Sync + 'static,
        FHRun: Fn(J, &ShutdownSignal) + Send + Sync + 'static,
    {
        let local = Arc::new(WorkerQueue::new());
        let http = Arc::new(WorkerQueue::new());
        let shutdown = Arc::new(AtomicBool::new(false));
        let init_local = Arc::new(init_local);
        let run_local = Arc::new(run_local);
        let run_http = Arc::new(run_http);

        let mut handles = Vec::with_capacity(local_workers + http_workers);

        for _ in 0..local_workers {
            let q = Arc::clone(&local);
            let init = Arc::clone(&init_local);
            let run = Arc::clone(&run_local);
            let sig = ShutdownSignal(Arc::clone(&shutdown));
            handles.push(std::thread::spawn(move || {
                // Initialized once per worker thread and dropped when the thread exits.
                let ctx = init();
                while let Some(queued) = q.pop() {
                    if sig.is_shutdown() {
                        break;
                    }
                    let _ = queued.view_gen;
                    run(&ctx, queued.job, &sig);
                }
            }));
        }

        for _ in 0..http_workers {
            let q = Arc::clone(&http);
            let run = Arc::clone(&run_http);
            let sig = ShutdownSignal(Arc::clone(&shutdown));
            handles.push(std::thread::spawn(move || {
                while let Some(queued) = q.pop() {
                    if sig.is_shutdown() {
                        break;
                    }
                    let _ = queued.view_gen;
                    run(queued.job, &sig);
                }
            }));
        }

        Self {
            local,
            http,
            view_gen: AtomicU64::new(0),
            shutdown,
            handles,
        }
    }

    /// Enqueues an icon job into the local or HTTP bounded worker pool.
    /// Returns `false` if graceful shutdown has already been signaled.
    pub fn enqueue(&self, kind: IconPoolKind, key: IconKey, job: J) -> bool {
        if self.is_shutdown() {
            return false;
        }
        let view_gen = self.view_gen();
        match kind {
            IconPoolKind::Local => self.local.enqueue(key, view_gen, job),
            IconPoolKind::Http => self.http.enqueue(key, view_gen, job),
        }
    }

    /// Advances the view generation counter and prunes queued jobs whose `(key, large)` is no
    /// longer in `visible`. Still-visible queued jobs remain in their queue.
    pub fn retain_visible(&self, visible: &HashSet<IconKey>) -> RetainStats {
        let view_gen = self.view_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let pruned_local = self.local.retain_visible(visible, view_gen);
        let pruned_http = self.http.retain_visible(visible, view_gen);
        RetainStats {
            view_gen,
            pruned_local,
            pruned_http,
        }
    }

    /// Advances the view generation, prunes non-visible queued jobs from both pools, and removes
    /// non-visible keys from `pending` so scrolled-back items can be re-requested cleanly while
    /// still-visible queued and in-flight entries remain intact.
    pub fn sync_pending_and_prune(
        &self,
        visible: &HashSet<IconKey>,
        pending: &mut HashMap<IconKey, u64>,
    ) -> RetainStats {
        let stats = self.retain_visible(visible);
        pending.retain(|k, _| visible.contains(k));
        stats
    }

    /// Current monotonically increasing view generation counter.
    pub fn view_gen(&self) -> u64 {
        self.view_gen.load(Ordering::Acquire)
    }

    /// Returns `true` if [`Self::shutdown`] has been called.
    pub fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }

    /// Signals all workers to stop, clears queued unstarted jobs, and wakes waiting threads.
    /// Non-blocking so UI teardown never stalls on an in-flight `curl.exe` subprocess.
    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
        self.local.shutdown();
        self.http.shutdown();
    }

    /// Signals shutdown and joins all worker threads (intended for deterministic tests).
    pub fn shutdown_and_join(&mut self) {
        self.shutdown();
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

impl<J: Send + 'static> Drop for IconWorkerPool<J> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Resolves the canonical `(IconKey, is_http)` for a launcher target.
///
/// Returns `None` for virtual targets (`ms-settings:`, `calc:`, `cmd:`, `sys:`, `win:`) and
/// invalid HTTP URLs that should be skipped without enqueueing an icon job.
pub fn icon_request_key(target: &str, large: bool) -> Option<(IconKey, bool)> {
    if target.starts_with("ms-settings:")
        || target.starts_with("calc:")
        || target.starts_with("cmd:")
        || target.starts_with("sys:")
        || target.starts_with("win:")
    {
        return None;
    }
    let lower = target.to_ascii_lowercase();
    let is_http = lower.starts_with("http://") || lower.starts_with("https://");
    if is_http {
        let key = crate::favicon::favicon_cache_target(target)?;
        Some(((key, large), true))
    } else {
        let key = crate::model::normalize_target_key(target);
        Some(((key, large), false))
    }
}

/// Releases `hicon` if posting to the UI thread failed (or was skipped during shutdown).
pub fn destroy_hicon_if_undelivered(
    hicon: isize,
    delivered: bool,
    mut destroy_hicon: impl FnMut(isize),
) {
    if !delivered && hicon != 0 {
        destroy_hicon(hicon);
    }
}

/// Applies a completed `WM_ICON_DONE` reply against `pending_icons` and the in-memory icon maps.
///
/// Returns `true` if a non-zero `hicon` was stored in the cache (signaling that the UI should
/// invalidate/repaint). Always destroys stale, mismatched, or replaced `HICON` handles via
/// `destroy_hicon`.
#[allow(clippy::too_many_arguments)]
pub fn apply_icon_done(
    pending_icons: &mut HashMap<IconKey, u64>,
    icons_large: &mut HashMap<String, isize>,
    icons_small: &mut HashMap<String, isize>,
    key: String,
    large: bool,
    hicon: isize,
    icon_gen: u64,
    mut destroy_hicon: impl FnMut(isize),
) -> bool {
    let lookup_key = (key.clone(), large);
    let matches = pending_icons.get(&lookup_key) == Some(&icon_gen);
    if matches {
        pending_icons.remove(&lookup_key);
        if hicon != 0 {
            let cache = if large { icons_large } else { icons_small };
            if let Some(old) = cache.insert(key, hicon)
                && old != 0
            {
                destroy_hicon(old);
            }
            return true;
        }
    } else if hicon != 0 {
        destroy_hicon(hicon);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    #[test]
    fn split_pools_bound_concurrency_reuse_local_ctx_and_isolate_slow_http() {
        let local_init_count = Arc::new(AtomicUsize::new(0));
        let local_drop_count = Arc::new(AtomicUsize::new(0));
        let local_active = Arc::new(AtomicUsize::new(0));
        let local_peak = Arc::new(AtomicUsize::new(0));
        let local_done = Arc::new(AtomicUsize::new(0));

        let http_active = Arc::new(AtomicUsize::new(0));
        let http_peak = Arc::new(AtomicUsize::new(0));
        let http_done = Arc::new(AtomicUsize::new(0));

        let http_release = Arc::new((Mutex::new(false), Condvar::new()));
        let local_all_done = Arc::new((Mutex::new(false), Condvar::new()));

        struct FakeComGuard {
            drops: Arc<AtomicUsize>,
        }
        impl Drop for FakeComGuard {
            fn drop(&mut self) {
                self.drops.fetch_add(1, Ordering::SeqCst);
            }
        }

        let init_c = Arc::clone(&local_init_count);
        let drop_c = Arc::clone(&local_drop_count);
        let l_active = Arc::clone(&local_active);
        let l_peak = Arc::clone(&local_peak);
        let l_done = Arc::clone(&local_done);
        let l_all_done = Arc::clone(&local_all_done);

        let h_active = Arc::clone(&http_active);
        let h_peak = Arc::clone(&http_peak);
        let h_done = Arc::clone(&http_done);
        let h_release = Arc::clone(&http_release);

        let mut pool = IconWorkerPool::new(
            LOCAL_ICON_WORKERS,
            HTTP_ICON_WORKERS,
            move || {
                init_c.fetch_add(1, Ordering::SeqCst);
                FakeComGuard {
                    drops: Arc::clone(&drop_c),
                }
            },
            move |_com, _job: usize, _sig| {
                let cur = l_active.fetch_add(1, Ordering::SeqCst) + 1;
                l_peak.fetch_max(cur, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(2));
                l_active.fetch_sub(1, Ordering::SeqCst);
                if l_done.fetch_add(1, Ordering::SeqCst) + 1 == 100 {
                    let (lock, cv) = &*l_all_done;
                    *lock.lock().unwrap() = true;
                    cv.notify_all();
                }
            },
            move |_job: usize, sig| {
                let cur = h_active.fetch_add(1, Ordering::SeqCst) + 1;
                h_peak.fetch_max(cur, Ordering::SeqCst);
                let (lock, cv) = &*h_release;
                let mut released = lock.lock().unwrap();
                while !*released && !sig.is_shutdown() {
                    let (g, _) = cv
                        .wait_timeout(released, Duration::from_millis(20))
                        .unwrap();
                    released = g;
                }
                drop(released);
                h_active.fetch_sub(1, Ordering::SeqCst);
                h_done.fetch_add(1, Ordering::SeqCst);
            },
        );

        // Submit 20 slow HTTP jobs first, then 100 local jobs.
        for i in 0..20 {
            assert!(pool.enqueue(
                IconPoolKind::Http,
                (format!("favicon://host{i}.test"), false),
                i
            ));
        }
        for i in 0..100 {
            assert!(pool.enqueue(
                IconPoolKind::Local,
                (format!("c:\\app\\file{i}.exe"), true),
                i
            ));
        }

        // Wait for all 100 local jobs to finish while HTTP jobs are still blocked.
        {
            let (lock, cv) = &*local_all_done;
            let mut done = lock.lock().unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !*done {
                let rem = deadline.saturating_duration_since(Instant::now());
                assert!(
                    !rem.is_zero(),
                    "local jobs timed out waiting behind HTTP jobs"
                );
                let (g, _) = cv.wait_timeout(done, rem).unwrap();
                done = g;
            }
        }

        assert_eq!(local_done.load(Ordering::SeqCst), 100);
        assert_eq!(
            http_done.load(Ordering::SeqCst),
            0,
            "local jobs must finish while HTTP is blocked"
        );
        assert!(local_peak.load(Ordering::SeqCst) <= LOCAL_ICON_WORKERS);
        assert!(http_peak.load(Ordering::SeqCst) <= HTTP_ICON_WORKERS);
        assert_eq!(local_init_count.load(Ordering::SeqCst), LOCAL_ICON_WORKERS);

        // Release HTTP jobs and wait for all 20 to complete.
        {
            let (lock, cv) = &*http_release;
            *lock.lock().unwrap() = true;
            cv.notify_all();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while http_done.load(Ordering::SeqCst) < 20 {
            assert!(Instant::now() < deadline, "HTTP jobs did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(http_peak.load(Ordering::SeqCst) <= HTTP_ICON_WORKERS);

        pool.shutdown_and_join();
        assert_eq!(local_drop_count.load(Ordering::SeqCst), LOCAL_ICON_WORKERS);
    }

    #[test]
    fn view_cancellation_prunes_offscreen_retains_visible_and_clears_pending() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let started_first = Arc::new((Mutex::new(false), Condvar::new()));
        let executed = Arc::new(Mutex::new(Vec::<String>::new()));

        let g_run = Arc::clone(&gate);
        let sf_run = Arc::clone(&started_first);
        let ex_run = Arc::clone(&executed);

        // Single local worker makes queue ordering deterministic for cancellation testing.
        let mut pool = IconWorkerPool::new(
            1,
            1,
            || (),
            move |_, key: String, _sig| {
                {
                    let (lock, cv) = &*sf_run;
                    let mut started = lock.lock().unwrap();
                    if !*started {
                        *started = true;
                        cv.notify_all();
                    }
                }
                {
                    let (lock, cv) = &*g_run;
                    let mut open = lock.lock().unwrap();
                    while !*open {
                        open = cv.wait(open).unwrap();
                    }
                }
                ex_run.lock().unwrap().push(key);
            },
            |_key: String, _sig| {},
        );

        let mut pending: HashMap<IconKey, u64> = HashMap::new();
        for i in 0..6 {
            let k = (format!("item_{i}"), true);
            pending.insert(k.clone(), (i + 1) as u64);
            assert!(pool.enqueue(IconPoolKind::Local, k.clone(), k.0));
        }

        // Wait until worker has popped `item_0` and is blocked on `gate`.
        {
            let (lock, cv) = &*started_first;
            let mut started = lock.lock().unwrap();
            while !*started {
                started = cv.wait(started).unwrap();
            }
        }

        // Scroll: `item_2` and `item_4` remain visible; `item_1`, `item_3`, `item_5` leave viewport.
        let visible: HashSet<IconKey> =
            [("item_2".to_string(), true), ("item_4".to_string(), true)]
                .into_iter()
                .collect();
        let stats = pool.sync_pending_and_prune(&visible, &mut pending);
        assert_eq!(stats.view_gen, 1);
        assert_eq!(stats.pruned_local, 3);
        assert_eq!(stats.pruned_http, 0);

        // Pruned keys must be removed from `pending_icons`, still-visible keys preserved.
        assert!(!pending.contains_key(&("item_1".to_string(), true)));
        assert!(!pending.contains_key(&("item_3".to_string(), true)));
        assert!(!pending.contains_key(&("item_5".to_string(), true)));
        assert!(pending.contains_key(&("item_2".to_string(), true)));
        assert!(pending.contains_key(&("item_4".to_string(), true)));

        // Unblock worker and wait for `item_0` (in-flight), `item_2`, `item_4` to finish.
        {
            let (lock, cv) = &*gate;
            *lock.lock().unwrap() = true;
            cv.notify_all();
        }

        let deadline = Instant::now() + Duration::from_secs(3);
        while executed.lock().unwrap().len() < 3 {
            assert!(Instant::now() < deadline, "retained jobs did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }

        // Re-requesting a previously pruned key (`item_3`) must succeed because it is not orphaned.
        let re_key = ("item_3".to_string(), true);
        assert!(!pending.contains_key(&re_key));
        pending.insert(re_key.clone(), 99);
        assert!(pool.enqueue(IconPoolKind::Local, re_key.clone(), re_key.0));

        let deadline = Instant::now() + Duration::from_secs(3);
        while executed.lock().unwrap().len() < 4 {
            assert!(Instant::now() < deadline, "re-requested job did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }

        pool.shutdown_and_join();

        let ran = executed.lock().unwrap().clone();
        assert_eq!(ran, vec!["item_0", "item_2", "item_4", "item_3"]);
    }

    #[test]
    fn wm_icon_done_handle_lifetime_and_ctx_change_icon() {
        let mut pending: HashMap<IconKey, u64> = HashMap::new();
        let mut icons_large: HashMap<String, isize> = HashMap::new();
        let mut icons_small: HashMap<String, isize> = HashMap::new();
        let mut destroyed = Vec::new();

        // Failed post destroys handle immediately.
        destroy_hicon_if_undelivered(101, false, |h| destroyed.push(h));
        destroy_hicon_if_undelivered(102, true, |h| destroyed.push(h));
        assert_eq!(destroyed, vec![101]);

        // Initial load succeeds.
        pending.insert(("c:\\app\\a.exe".to_string(), true), 1);
        let cached = apply_icon_done(
            &mut pending,
            &mut icons_large,
            &mut icons_small,
            "c:\\app\\a.exe".to_string(),
            true,
            201,
            1,
            |h| destroyed.push(h),
        );
        assert!(cached);
        assert_eq!(icons_large.get("c:\\app\\a.exe"), Some(&201));
        assert!(pending.is_empty());

        // Simulate CTX_CHANGE_ICON: clear old cache, remove pending, bump icon_gen, enqueue gen=3.
        if let Some(old) = icons_large.remove("c:\\app\\a.exe") {
            destroyed.push(old);
        }
        pending.insert(("c:\\app\\a.exe".to_string(), true), 3);

        // Stale reply (gen=2) must NOT overwrite and MUST destroy its handle (202).
        let stale = apply_icon_done(
            &mut pending,
            &mut icons_large,
            &mut icons_small,
            "c:\\app\\a.exe".to_string(),
            true,
            202,
            2,
            |h| destroyed.push(h),
        );
        assert!(!stale);
        assert!(!icons_large.contains_key("c:\\app\\a.exe"));
        assert_eq!(pending.get(&("c:\\app\\a.exe".to_string(), true)), Some(&3));

        // Fresh reply (gen=3) caches handle 203.
        let fresh = apply_icon_done(
            &mut pending,
            &mut icons_large,
            &mut icons_small,
            "c:\\app\\a.exe".to_string(),
            true,
            203,
            3,
            |h| destroyed.push(h),
        );
        assert!(fresh);
        assert_eq!(icons_large.get("c:\\app\\a.exe"), Some(&203));
        assert!(pending.is_empty());
        assert_eq!(destroyed, vec![101, 201, 202]);
    }

    #[test]
    fn icon_request_key_skips_virtual_schemes_and_normalizes_http_and_local() {
        assert!(icon_request_key("ms-settings:display", false).is_none());
        assert!(icon_request_key("calc:42", false).is_none());
        assert!(icon_request_key("cmd:dir", false).is_none());
        assert!(icon_request_key("sys:lock", false).is_none());
        assert!(icon_request_key("win:12345", false).is_none());
        assert!(icon_request_key("http://localhost:8080", false).is_none());

        assert_eq!(
            icon_request_key("https://Example.COM/path", false),
            Some((("favicon://example.com".to_string(), false), true))
        );
        assert_eq!(
            icon_request_key("C:\\Program Files\\App.exe", true),
            Some((("c:\\program files\\app.exe".to_string(), true), false))
        );
        assert_eq!(
            icon_request_key(
                r"shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
                true
            ),
            Some((
                (
                    r"shell:appsfolder\microsoft.windowsterminal_8wekyb3d8bbwe!app".to_string(),
                    true
                ),
                false
            ))
        );
    }
}
