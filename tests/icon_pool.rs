//! Platform-agnostic integration tests for `launcher::icon_pool`.
//!
//! Verifies bounded concurrency (4 local + 2 HTTP), local/HTTP isolation, persistent per-worker
//! initialization, view-aware queue cancellation + `pending_icons` synchronization, `WM_ICON_DONE`
//! handle lifetime (`CTX_CHANGE_ICON` + stale/failed-post destruction), and graceful shutdown.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use launcher::icon_pool::{
    HTTP_ICON_WORKERS, IconKey, IconPoolKind, IconWorkerPool, LOCAL_ICON_WORKERS, apply_icon_done,
    destroy_hicon_if_undelivered, icon_request_key,
};

#[test]
fn local_and_http_pools_cap_concurrency_and_isolate_slow_http() {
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

    // Enqueue 20 slow HTTP jobs first, then 100 local jobs.
    for i in 0..20 {
        assert!(pool.enqueue(
            IconPoolKind::Http,
            (format!("favicon://slow{i}.example"), false),
            i
        ));
    }
    for i in 0..100 {
        assert!(pool.enqueue(
            IconPoolKind::Local,
            (format!("c:\\apps\\item{i}.exe"), true),
            i
        ));
    }

    // All 100 local jobs must complete while HTTP jobs are still blocked.
    {
        let (lock, cv) = &*local_all_done;
        let mut done = lock.lock().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !*done {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "local jobs stalled behind slow HTTP jobs");
            let (g, _) = cv.wait_timeout(done, rem).unwrap();
            done = g;
        }
    }

    assert_eq!(local_done.load(Ordering::SeqCst), 100);
    assert_eq!(http_done.load(Ordering::SeqCst), 0);
    assert!(local_peak.load(Ordering::SeqCst) <= LOCAL_ICON_WORKERS);
    assert!(http_peak.load(Ordering::SeqCst) <= HTTP_ICON_WORKERS);
    assert_eq!(local_init_count.load(Ordering::SeqCst), LOCAL_ICON_WORKERS);

    // Release slow HTTP jobs and wait for all 20 to complete.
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
fn scroll_cancellation_prunes_offscreen_retains_visible_and_allows_rerequest() {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let first_started = Arc::new((Mutex::new(false), Condvar::new()));
    let executed = Arc::new(Mutex::new(Vec::<String>::new()));

    let g_run = Arc::clone(&gate);
    let fs_run = Arc::clone(&first_started);
    let ex_run = Arc::clone(&executed);

    let mut pool = IconWorkerPool::new(
        1,
        1,
        || (),
        move |_, key: String, _sig| {
            {
                let (lock, cv) = &*fs_run;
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
    for i in 0..8 {
        let k = (format!("local_{i}"), false);
        pending.insert(k.clone(), (i + 1) as u64);
        assert!(pool.enqueue(IconPoolKind::Local, k.clone(), k.0));
    }

    // Wait until `local_0` is popped and running.
    {
        let (lock, cv) = &*first_started;
        let mut started = lock.lock().unwrap();
        while !*started {
            started = cv.wait(started).unwrap();
        }
    }

    // Scroll so only `local_2` and `local_5` remain visible.
    let visible: HashSet<IconKey> = [
        ("local_2".to_string(), false),
        ("local_5".to_string(), false),
    ]
    .into_iter()
    .collect();
    let stats = pool.sync_pending_and_prune(&visible, &mut pending);
    assert_eq!(stats.view_gen, 1);
    assert_eq!(stats.pruned_local, 5);
    assert_eq!(stats.pruned_http, 0);

    // Off-screen keys must be removed from `pending`, still-visible keys preserved.
    assert_eq!(pending.len(), 2);
    assert!(pending.contains_key(&("local_2".to_string(), false)));
    assert!(pending.contains_key(&("local_5".to_string(), false)));

    // Unblock worker and verify only in-flight `local_0` + retained `local_2`, `local_5` execute.
    {
        let (lock, cv) = &*gate;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while executed.lock().unwrap().len() < 3 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }

    // Scroll back to `local_4`: since it was removed from `pending`, re-request succeeds.
    let back_key = ("local_4".to_string(), false);
    assert!(!pending.contains_key(&back_key));
    pending.insert(back_key.clone(), 42);
    assert!(pool.enqueue(IconPoolKind::Local, back_key.clone(), back_key.0));

    let deadline = Instant::now() + Duration::from_secs(3);
    while executed.lock().unwrap().len() < 4 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }

    pool.shutdown_and_join();
    assert_eq!(
        *executed.lock().unwrap(),
        vec!["local_0", "local_2", "local_5", "local_4"]
    );
}

#[test]
fn wm_icon_done_destroys_stale_and_failed_post_handles_and_supports_ctx_change_icon() {
    let mut pending: HashMap<IconKey, u64> = HashMap::new();
    let mut icons_large: HashMap<String, isize> = HashMap::new();
    let mut icons_small: HashMap<String, isize> = HashMap::new();
    let mut destroyed = Vec::new();

    destroy_hicon_if_undelivered(9001, false, |h| destroyed.push(h));
    destroy_hicon_if_undelivered(9002, true, |h| destroyed.push(h));
    destroy_hicon_if_undelivered(0, false, |h| destroyed.push(h));
    assert_eq!(destroyed, vec![9001]);

    // Normal icon load.
    let key = "c:\\tools\\editor.exe".to_string();
    pending.insert((key.clone(), true), 10);
    assert!(apply_icon_done(
        &mut pending,
        &mut icons_large,
        &mut icons_small,
        key.clone(),
        true,
        500,
        10,
        |h| destroyed.push(h),
    ));
    assert_eq!(icons_large.get(&key), Some(&500));

    // CTX_CHANGE_ICON: clear cached icon, clear pending, advance icon_gen to 12.
    if let Some(old) = icons_large.remove(&key) {
        destroyed.push(old);
    }
    pending.remove(&(key.clone(), true));
    pending.insert((key.clone(), true), 12);

    // Late reply from gen=11 must be discarded and destroyed.
    assert!(!apply_icon_done(
        &mut pending,
        &mut icons_large,
        &mut icons_small,
        key.clone(),
        true,
        501,
        11,
        |h| destroyed.push(h),
    ));
    assert!(!icons_large.contains_key(&key));

    // Current reply from gen=12 is accepted.
    assert!(apply_icon_done(
        &mut pending,
        &mut icons_large,
        &mut icons_small,
        key.clone(),
        true,
        502,
        12,
        |h| destroyed.push(h),
    ));
    assert_eq!(icons_large.get(&key), Some(&502));
    assert_eq!(destroyed, vec![9001, 500, 501]);
}

#[test]
fn icon_request_key_routing_matches_existing_rules() {
    assert!(icon_request_key("ms-settings:network", true).is_none());
    assert!(icon_request_key("calc:1+1", false).is_none());
    assert!(icon_request_key("cmd:echo hi", false).is_none());
    assert!(icon_request_key("https://127.0.0.1/app", false).is_none());
    assert_eq!(
        icon_request_key("HTTPS://Docs.Rust-Lang.org/std", false),
        Some((("favicon://docs.rust-lang.org".to_string(), false), true))
    );
    assert_eq!(
        icon_request_key("C:\\Windows\\Notepad.exe", true),
        Some((("c:\\windows\\notepad.exe".to_string(), true), false))
    );
}

#[test]
fn graceful_shutdown_rejects_new_enqueues_and_exits_cleanly() {
    let mut pool = IconWorkerPool::new(
        LOCAL_ICON_WORKERS,
        HTTP_ICON_WORKERS,
        || (),
        |_, _job: usize, _sig| {},
        |_job: usize, _sig| {},
    );
    assert!(!pool.is_shutdown());
    pool.shutdown_and_join();
    assert!(pool.is_shutdown());
    assert!(!pool.enqueue(IconPoolKind::Local, ("k".to_string(), true), 1));
    assert!(!pool.enqueue(
        IconPoolKind::Http,
        ("favicon://a.com".to_string(), false),
        2
    ));
}
