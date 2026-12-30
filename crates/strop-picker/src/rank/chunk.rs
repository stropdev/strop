//! One ranking pass in chunks (D5 as amended, #313): the catalog is cut
//! into consecutive chunks, each scored on its own (in any order, on any
//! thread), and the chunks are put back together in catalog order.
//!
//! Score order is the proved `strop_kernel::rank` order: each chunk lists
//! its rows in `rank::before` order and the chunks are folded together by
//! `rank::merge`, which `merge_is_sort` proves lists exactly what ordering
//! all rows at once lists. The key's `item` is the row's place among the
//! admitted rows, which follows catalog order — the tie-break the
//! single-pass sort used.

use super::{terms, FilterRequest, MatchMode, Ranking, Row};
use nucleo_matcher::pattern::CaseMatching;
use std::cmp::Ordering;
use std::ops::Range;
use strop_kernel::rank::{before, merge, Key};

/// How a pass orders its rows once they are scored.
#[derive(Clone, Copy)]
enum Order {
    /// Catalog order: an unordered listing.
    Catalog,
    /// Content hits in tree order (0093 §4.2).
    Tree,
    /// Best score first, then (for paths) the shorter, then catalog order.
    Score,
}

/// What every chunk of one pass shares: the query compiled once.
pub(super) struct Pass {
    exact: Option<regex::Regex>,
    case: CaseMatching,
    admission: Option<crate::query::Admission>,
    pinned_from: usize,
    reached: bool,
    order: Order,
}

/// One chunk's admitted rows in catalog order, their match columns, and
/// (for a score order) their keys in `rank::before` order, `item` counted
/// from the chunk's first admitted row.
///
/// A chunk also keeps the scorer's scratch between passes: nucleo's
/// matcher zero-allocates a 230 KB slab, and one per chunk per pass was
/// fresh memory on every thread on every key.
#[derive(Default)]
pub(super) struct Chunk {
    rows: Vec<Row>,
    columns: Vec<u32>,
    keys: Vec<Key>,
    matcher: Option<nucleo_matcher::Matcher>,
    matched: Vec<u32>,
}

/// The actor's buffers for putting chunks together, kept from pass to
/// pass with their chunk buffers: a pass over 100,000 rows then touches
/// no fresh memory but the ranking it hands over. Page faults on fresh
/// memory are what stalled passes (#313 tail), and a stall in any one
/// thread holds the whole pass.
#[derive(Default)]
pub(super) struct Scratch {
    /// Each chunk's first row, first column and end row in the whole pass.
    starts: Vec<(usize, usize, usize)>,
    keys: Vec<Key>,
    merged: Vec<Key>,
}

/// Whether the content expression hits `text`; the matched characters.
fn exact_score(regex: &regex::Regex, text: &str, matched: &mut Vec<u32>) -> Option<u32> {
    let mut found = false;
    for hit in regex.find_iter(text) {
        found = true;
        let first = text[..hit.start()].chars().count();
        let length = text[hit.start()..hit.end()].chars().count();
        matched.extend((first..first + length).map(|column| column as u32));
    }
    found.then_some(1)
}

fn fuzzy_score(
    request: &FilterRequest,
    item: &crate::Item,
    terms: &mut terms::Terms,
    matcher: &mut nucleo_matcher::Matcher,
    matched: &mut Vec<u32>,
) -> Option<u32> {
    if !request.paths {
        return terms.score_text(&item.text, matcher, matched);
    }
    terms
        .score_path(&item.text, matcher, matched)
        .map(|score| score + request.priors.bonus(item))
}

/// `rank::before` as a total order: on keys with distinct `item` no two
/// compare equal.
fn by_rank(a: &Key, b: &Key) -> Ordering {
    if before(*a, *b) {
        Ordering::Less
    } else if before(*b, *a) {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

impl Pass {
    pub(super) fn new(request: &FilterRequest) -> Result<Self, crate::query::QueryDiagnostic> {
        let exact = match &request.mode {
            MatchMode::Exact(expression, case) => Some(
                crate::query::ContentPlan::compile_expression(expression, *case)?,
            ),
            _ => None,
        };
        let case = match request.mode {
            MatchMode::Fuzzy(crate::query::CaseMode::Sensitive) => CaseMatching::Respect,
            MatchMode::Fuzzy(crate::query::CaseMode::Ignore) => CaseMatching::Ignore,
            MatchMode::Fuzzy(crate::query::CaseMode::Smart) => CaseMatching::Smart,
            MatchMode::Exact(_, _) => CaseMatching::Ignore,
        };
        let admission = match &request.filter {
            Some(query) => crate::query::Admission::compile(query)?,
            None => None,
        };
        let listing = request.upstream_filtered || request.query.is_empty();
        let reached = request.paths && !request.priors.is_empty();
        let order = if request.upstream_filtered {
            Order::Tree
        } else if !listing || reached {
            Order::Score
        } else {
            Order::Catalog
        };
        Ok(Self {
            exact,
            case,
            admission,
            pinned_from: request.catalog.len().saturating_sub(request.pinned_tail),
            reached,
            order,
        })
    }

    /// Score the catalog items in `range` into `chunk`, replacing what it
    /// held and keeping its buffers. `false`: cancelled.
    pub(super) fn score(
        &self,
        request: &FilterRequest,
        range: Range<usize>,
        cancelled: &dyn Fn() -> bool,
        chunk: &mut Chunk,
    ) -> bool {
        let evidence = crate::query::Evidence::default();
        let mut terms = None;
        let Chunk {
            rows,
            columns,
            keys,
            matcher,
            matched,
        } = chunk;
        rows.clear();
        columns.clear();
        keys.clear();
        // at most one row per item: one allocation, never a regrowth
        rows.reserve(range.len());
        if let Order::Score = self.order {
            keys.reserve(range.len());
        }
        let first = range.start;
        for (offset, item) in request.catalog.range(range).enumerate() {
            let index = first + offset;
            if index.is_multiple_of(128) && cancelled() {
                return false;
            }
            let pinned_head = index < request.pinned_head;
            let pinned_tail = !pinned_head && index >= self.pinned_from;
            let pinned = pinned_head || pinned_tail;
            if !pinned
                && self
                    .admission
                    .as_ref()
                    .is_some_and(|admission| !admission.admits(&item.facts(), &evidence))
            {
                continue;
            }
            let start = columns.len();
            matched.clear();
            let score = if pinned_head {
                Some(u32::MAX)
            } else if pinned_tail || request.upstream_filtered {
                Some(0)
            } else if request.query.is_empty() {
                Some(if self.reached {
                    request.priors.standing(item)
                } else {
                    0
                })
            } else if let Some(regex) = &self.exact {
                exact_score(regex, &item.text, matched)
            } else {
                let terms =
                    terms.get_or_insert_with(|| terms::Terms::new(&request.query, self.case));
                let matcher = matcher.get_or_insert_with(|| {
                    nucleo_matcher::Matcher::new(nucleo_matcher::Config::DEFAULT)
                });
                fuzzy_score(request, item, terms, matcher, matched)
            };
            let Some(score) = score else {
                continue;
            };
            // Terms report their columns one after another; the renderer
            // wants each matched cell once, left to right.
            matched.sort_unstable();
            matched.dedup();
            columns.extend_from_slice(matched);
            if let Order::Score = self.order {
                keys.push(Key {
                    score,
                    // the shorter path breaks a tie; other texts do not
                    length: if request.paths && !request.query.is_empty() {
                        item.text.len() as u32
                    } else {
                        0
                    },
                    item: rows.len() as u32,
                });
            }
            rows.push(Row {
                item: index,
                score,
                matches: start..columns.len(),
            });
        }
        if cancelled() {
            return false;
        }
        // The keys are sorted on their own — no row or item is touched
        // until the order is known — because the first keystrokes match
        // everything.
        keys.sort_unstable_by(by_rank);
        true
    }

    /// The chunks of `request.catalog`, consecutive and in catalog order,
    /// as one ranking. Rows are read straight out of the chunks; only the
    /// ranking's own rows and columns are fresh memory, each allocated
    /// once at its final size.
    pub(super) fn assemble(
        &self,
        request: &FilterRequest,
        chunks: &mut [Chunk],
        scratch: &mut Scratch,
    ) -> Ranking {
        // where each chunk's rows and columns start in the whole pass
        let starts = &mut scratch.starts;
        starts.clear();
        let mut total_rows = 0;
        let mut total_columns = 0;
        for chunk in chunks.iter() {
            starts.push((total_rows, total_columns, total_rows + chunk.rows.len()));
            total_rows += chunk.rows.len();
            total_columns += chunk.columns.len();
        }
        let mut columns = Vec::with_capacity(total_columns);
        for chunk in chunks.iter() {
            columns.extend_from_slice(&chunk.columns);
        }
        let shifted = |row: &Row, first_column: usize| Row {
            matches: row.matches.start + first_column..row.matches.end + first_column,
            ..row.clone()
        };
        let mut rows = Vec::with_capacity(total_rows);
        match self.order {
            Order::Catalog | Order::Tree => {
                for (chunk, &(_, first_column, _)) in chunks.iter().zip(starts.iter()) {
                    rows.extend(chunk.rows.iter().map(|row| shifted(row, first_column)));
                }
                if let Order::Tree = self.order {
                    // Hits arrive as workers finish files; the list reads in
                    // tree order whatever order that was. One flat borrow of
                    // the snapshot: the comparator indexes it many times.
                    let catalog: Vec<&crate::Item> = request.catalog.iter().collect();
                    let in_order = |a: &Row, b: &Row| {
                        super::order::hit_order(catalog[a.item], catalog[b.item])
                    };
                    if !rows.is_sorted_by(|a, b| in_order(a, b).is_le()) {
                        rows.sort_by(in_order);
                    }
                }
            }
            Order::Score => {
                let keys = &mut scratch.keys;
                let merged = &mut scratch.merged;
                keys.clear();
                keys.reserve(total_rows);
                merged.reserve(total_rows);
                for (chunk, &(first_row, _, _)) in chunks.iter_mut().zip(starts.iter()) {
                    // a constant shift keeps the chunk in `before` order
                    for key in &mut chunk.keys {
                        key.item += first_row as u32;
                    }
                    merged.clear();
                    merge(keys, &chunk.keys, merged);
                    std::mem::swap(keys, merged);
                }
                debug_assert_eq!(keys.len(), total_rows, "one key per row");
                for key in keys.iter() {
                    let item = key.item as usize;
                    // the first chunk ending after this row: it holds it
                    let at = starts.partition_point(|&(_, _, end)| end <= item);
                    let (first_row, first_column, _) = starts[at];
                    rows.push(shifted(&chunks[at].rows[item - first_row], first_column));
                }
            }
        }
        Ranking {
            rows,
            columns,
            item_count: request.catalog.len(),
        }
    }
}

/// Chunk `index` of `chunks` over `len` items: consecutive, covering
/// every item once, sizes differing by at most one.
pub(super) fn bounds(len: usize, chunks: usize, index: usize) -> Range<usize> {
    let chunks = chunks.max(1);
    let cut = |k: usize| len / chunks * k + (len % chunks).min(k);
    cut(index)..cut(index + 1)
}

/// One pass on the calling thread, in `chunks` chunks.
pub(super) fn rank_in(
    request: &FilterRequest,
    cancelled: &dyn Fn() -> bool,
    chunks: usize,
) -> Result<Option<Ranking>, crate::query::QueryDiagnostic> {
    if cancelled() {
        return Ok(None);
    }
    let pass = Pass::new(request)?;
    let chunks = chunks.max(1);
    let mut scored: Vec<Chunk> = (0..chunks).map(|_| Chunk::default()).collect();
    for (index, chunk) in scored.iter_mut().enumerate() {
        let range = bounds(request.catalog.len(), chunks, index);
        if !pass.score(request, range, cancelled, chunk) {
            return Ok(None);
        }
    }
    let ranking = pass.assemble(request, &mut scored, &mut Scratch::default());
    Ok((!cancelled()).then_some(ranking))
}
