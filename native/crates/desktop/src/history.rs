use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) fn next_order() -> u64 {
    static ORDER: AtomicU64 = AtomicU64::new(1);
    ORDER.fetch_add(1, Ordering::Relaxed)
}
