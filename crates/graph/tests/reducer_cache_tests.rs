//! Tests for `ReducerCache` — type-erased typed storage for reducers.

use filescope_graph::reducer::cache::ReducerCache;

#[test]
fn reducer_cache_new_is_empty() {
    let cache = ReducerCache::new();
    assert_eq!(cache.get::<u32>(), None);
}

#[test]
fn reducer_cache_default_is_empty() {
    let cache = ReducerCache::default();
    assert_eq!(cache.get::<u32>(), None);
}

#[test]
fn reducer_cache_insert_then_get_returns_value() {
    let mut cache = ReducerCache::new();
    cache.insert(42u32);
    assert_eq!(cache.get::<u32>(), Some(&42u32));
}

#[test]
fn reducer_cache_insert_overwrites_previous_value() {
    let mut cache = ReducerCache::new();
    cache.insert(1u32);
    cache.insert(2u32);
    assert_eq!(cache.get::<u32>(), Some(&2u32));
}

#[test]
fn reducer_cache_different_types_are_isolated() {
    let mut cache = ReducerCache::new();
    cache.insert(10u32);
    cache.insert(20u64);
    assert_eq!(cache.get::<u32>(), Some(&10u32));
    assert_eq!(cache.get::<u64>(), Some(&20u64));
}

#[test]
fn reducer_cache_get_missing_type_returns_none() {
    let mut cache = ReducerCache::new();
    cache.insert(10u32);
    assert_eq!(cache.get::<u64>(), None);
}

#[test]
fn reducer_cache_works_with_struct_values() {
    #[derive(Debug, PartialEq)]
    struct MyState {
        count: usize,
    }

    let mut cache = ReducerCache::new();
    cache.insert(MyState { count: 7 });
    assert_eq!(cache.get::<MyState>(), Some(&MyState { count: 7 }));
}

#[test]
fn reducer_cache_works_with_string_values() {
    let mut cache = ReducerCache::new();
    cache.insert(String::from("hello"));
    assert_eq!(cache.get::<String>(), Some(&String::from("hello")));
}
