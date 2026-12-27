//! The equivalence gate for chunked ranking (#313): whatever the chunk
//! count and whichever thread scores a chunk, a pass lists exactly the
//! rows and columns one pass over the whole catalog lists — over seeded
//! random catalogs and queries, a catalog that grows between keys, a
//! cancelled pass, and the Linux tree. The kernel's `merge_is_sort` is
//! the proof of the order; this is the outer-ring check that the picker
//! keys, rebases and folds the chunks the way the theorem assumes.

use super::chunk::rank_in;
use super::pool::{Pool, Ranked};
use super::*;
use crate::{Item, Payload};
use std::sync::atomic::AtomicUsize;

const CHUNKS: [usize; 4] = [2, 3, 8, 32];

/// xorshift64*: deterministic, no dependency.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

const WORDS: [&str; 14] = [
    "src", "lib", "sched", "core", "kernel", "drivers", "net", "fs", "mm", "include", "linux",
    "Test", "rank", "a",
];
const EXTENSIONS: [&str; 5] = [".c", ".h", ".rs", "", ".txt"];

fn item(text: String) -> Item {
    Item {
        badge: None,
        payload: Payload::File(text.clone().into()),
        text,
        facts: Default::default(),
    }
}

/// Paths with many shared names and equal lengths: ties are common, so
/// every tie-break is exercised.
fn catalog(random: &mut Seeded, len: usize) -> Vec<Item> {
    (0..len)
        .map(|_| {
            let depth = 1 + random.below(4);
            let mut path = String::new();
            for _ in 0..depth {
                path.push_str(random.pick(&WORDS));
                path.push('/');
            }
            path.push_str(random.pick(&WORDS));
            path.push_str(random.pick(&EXTENSIONS));
            item(path)
        })
        .collect()
}

fn query(random: &mut Seeded) -> String {
    let terms = random.below(4);
    let mut query = Vec::new();
    for _ in 0..terms {
        let word = random.pick(&WORDS);
        let cut = 1 + random.below(word.len());
        let term = match random.below(4) {
            0 => format!("{}/", &word[..cut]),
            1 => word.to_uppercase(),
            _ => word[..cut].to_string(),
        };
        query.push(term);
    }
    query.join(" ")
}

fn request(items: Catalog, query: String, random: &mut Seeded) -> FilterRequest {
    let paths = random.below(4) != 0;
    let priors = if random.below(3) == 0 {
        let known = items
            .iter()
            .take(40)
            .filter(|_| random.below(2) == 0)
            .map(|item| std::path::PathBuf::from(&item.text));
        Priors::new(None, [], known)
    } else {
        Priors::default()
    };
    let case = match random.below(3) {
        0 => crate::query::CaseMode::Sensitive,
        1 => crate::query::CaseMode::Ignore,
        _ => crate::query::CaseMode::Smart,
    };
    FilterRequest {
        pinned_head: random.below(2).min(items.len()),
        pinned_tail: random.below(3).min(items.len()),
        catalog: items,
        query,
        upstream_filtered: random.below(8) == 0,
        mode: MatchMode::Fuzzy(case),
        filter: None,
        paths,
        priors,
    }
}

/// Rows, columns and item count, as the picker receives them.
fn listed(ranking: &Ranking) -> String {
    serde_json::to_string(ranking).unwrap()
}

fn one_pass(request: &FilterRequest) -> String {
    listed(&rank(request, || false).unwrap().unwrap())
}

fn pooled(pool: &mut Pool, request: &FilterRequest, chunks: usize) -> String {
    match pool
        .rank(request.clone(), Arc::new(|| false), chunks)
        .unwrap()
    {
        Ranked::Done(ranking) => listed(&ranking),
        Ranked::Cancelled => panic!("an uncancelled pass was cancelled"),
        Ranked::Panicked => panic!("a chunk panicked"),
    }
}

/// Every chunk count, on this thread and across the pool, lists what one
/// pass lists.
fn assert_equivalent(pool: &mut Pool, request: &FilterRequest) {
    let expected = one_pass(request);
    for chunks in CHUNKS {
        let here = listed(&rank_in(request, &|| false, chunks).unwrap().unwrap());
        assert_eq!(here, expected, "{chunks} chunks: {:?}", request.query);
        assert_eq!(
            pooled(pool, request, chunks),
            expected,
            "{chunks} chunks on the pool: {:?}",
            request.query
        );
    }
}

#[test]
fn chunked_passes_list_what_one_pass_lists() {
    let mut pool = Pool::with_helpers(3);
    for seed in 1..=60u64 {
        let mut random = Seeded(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let len = random.below(2500);
        let items = Catalog::from(catalog(&mut random, len));
        for _ in 0..4 {
            let query = query(&mut random);
            let request = request(items.clone(), query, &mut random);
            assert_equivalent(&mut pool, &request);
        }
    }
}

/// The single pass keeps the order it had before chunking: best score,
/// then (typed path queries) the shorter path, then catalog order.
#[test]
fn one_pass_orders_by_score_then_length_then_catalog() {
    for seed in 1..=20u64 {
        let mut random = Seeded(seed);
        let items = Catalog::from(catalog(&mut random, 1500));
        let mut request = request(items, String::new(), &mut random);
        request.upstream_filtered = false;
        while request.query.is_empty() {
            request.query = query(&mut random);
        }
        let ranking = rank(&request, || false).unwrap().unwrap();
        let key = |row: &Row| {
            let length = if request.paths {
                request.catalog[row.item].text.len()
            } else {
                0
            };
            (std::cmp::Reverse(row.score), length, row.item)
        };
        assert!(
            ranking
                .rows
                .windows(2)
                .all(|pair| key(&pair[0]) < key(&pair[1])),
            "{:?}",
            request.query
        );
    }
}

#[test]
fn a_catalog_that_grows_between_keys_stays_equivalent() {
    let mut pool = Pool::with_helpers(3);
    let mut random = Seeded(7);
    let mut items = Catalog::from(catalog(&mut random, 900));
    let mut typed = String::new();
    for key in "sch/core".chars() {
        typed.push(key);
        items.append(catalog(&mut random, 250));
        let request = FilterRequest {
            catalog: items.clone(),
            query: typed.clone(),
            upstream_filtered: false,
            pinned_head: 0,
            pinned_tail: 0,
            mode: MatchMode::default(),
            filter: None,
            paths: true,
            priors: Priors::default(),
        };
        assert_equivalent(&mut pool, &request);
    }
}

#[test]
fn a_cancelled_pass_lists_nothing_and_the_next_pass_is_whole() {
    let mut pool = Pool::with_helpers(3);
    let mut random = Seeded(11);
    let items = Catalog::from(catalog(&mut random, 20_000));
    let request = FilterRequest {
        catalog: items,
        query: "core".into(),
        upstream_filtered: false,
        pinned_head: 0,
        pinned_tail: 0,
        mode: MatchMode::default(),
        filter: None,
        paths: true,
        priors: Priors::default(),
    };
    // cancelled partway: after a few checks, on whichever thread
    let checks = Arc::new(AtomicUsize::new(0));
    let counted = checks.clone();
    let cancelled: pool::Cancelled = Arc::new(move || counted.fetch_add(1, Ordering::AcqRel) > 20);
    assert!(matches!(
        pool.rank(request.clone(), cancelled, 8).unwrap(),
        Ranked::Cancelled
    ));
    assert!(rank_in(&request, &|| checks.load(Ordering::Acquire) > 0, 8)
        .unwrap()
        .is_none());
    assert_eq!(pooled(&mut pool, &request, 8), one_pass(&request));
}

#[test]
fn the_linux_tree_ranks_the_same_in_chunks() {
    let mut pool = Pool::with_helpers(7);
    let items = Catalog::from(super::corpus_tests::corpus());
    for query in [
        "s",
        "sched",
        "schedcore",
        "kernel/sched core.c",
        "sched.h",
        "Makefile",
    ] {
        let request = FilterRequest {
            catalog: items.clone(),
            query: query.into(),
            upstream_filtered: false,
            pinned_head: 0,
            pinned_tail: 0,
            mode: MatchMode::default(),
            filter: None,
            paths: true,
            priors: Priors::new(None, [], ["include/linux/sched.h".into()]),
        };
        let expected = one_pass(&request);
        for chunks in [3, 8] {
            assert_eq!(pooled(&mut pool, &request, chunks), expected, "{query}");
        }
    }
}
