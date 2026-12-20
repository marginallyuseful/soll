use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::sleep;
use std::time::Duration;

use soll_cli::diagnose::{par_map_in_chunks, MAX_CONCURRENT_PLUGIN_BUILDS};

struct Peak {
    running: AtomicUsize,
    peak: AtomicUsize,
}

impl Peak {
    fn new() -> Self {
        Self {
            running: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        }
    }

    fn visit(&self) {
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        sleep(Duration::from_millis(40));
        self.running.fetch_sub(1, Ordering::SeqCst);
    }

    fn peak(&self) -> usize {
        self.peak.load(Ordering::SeqCst)
    }
}

fn wide_pool() -> rayon::ThreadPool {
    rayon::ThreadPoolBuilder::new()
        .num_threads(8)
        .build()
        .expect("the pool builds")
}

#[test]
fn the_plugin_build_width_is_three() {
    assert_eq!(MAX_CONCURRENT_PLUGIN_BUILDS, 3);
}

#[test]
fn par_map_in_chunks_runs_at_most_width_items_at_the_same_time() {
    let items: Vec<usize> = (0..10).collect();
    let probe = Peak::new();

    wide_pool().install(|| {
        par_map_in_chunks(&items, 3, |_| probe.visit());
    });

    assert_eq!(probe.peak(), 3);
}

#[test]
fn par_map_in_chunks_returns_the_results_in_item_order() {
    let items: Vec<usize> = (0..10).collect();

    let doubled = wide_pool().install(|| par_map_in_chunks(&items, 3, |item| item * 2));

    assert_eq!(doubled, vec![0, 2, 4, 6, 8, 10, 12, 14, 16, 18]);
}

#[test]
fn par_map_in_chunks_of_an_empty_list_is_empty() {
    let items: Vec<usize> = Vec::new();

    assert_eq!(
        par_map_in_chunks(&items, 3, |item| *item),
        Vec::<usize>::new()
    );
}
