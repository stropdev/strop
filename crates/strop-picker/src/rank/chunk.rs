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
pub(super) struct Chunk {
    rows: Vec<Row>,
    columns: Vec<u32>,
    keys: Vec<Key>,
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

    /// Score the catalog items in `range`. `None`: cancelled.
    pub(super) fn score(
        &self,
        request: &FilterRequest,
        range: Range<usize>,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Chunk> {
        let evidence = crate::query::Evidence::default();
        let mut fuzzy = None;
        let mut matched = Vec::new();
        let mut chunk = Chunk {
            rows: Vec::new(),
            columns: Vec::new(),
            keys: Vec::new(),
        };
        let first = range.start;
        for (offset, item) in request.catalog.range(range).enumerate() {
            let index = first + offset;
            if index.is_multiple_of(128) && cancelled() {
                return None;
            }
            let pinned = index >= self.pinned_from;
            if !pinned
                && self
                    .admission
                    .as_ref()
                    .is_some_and(|admission| !admission.admits(&item.facts(), &evidence))
            {
                continue;
            }
            let start = chunk.columns.len();
            matched.clear();
            let score = if pinned || request.upstream_filtered {
                Some(0)
            } else if request.query.is_empty() {
                Some(if self.reached {
                    request.priors.standing(&item.text)
                } else {
                    0
                })
            } else if let Some(regex) = &self.exact {
                let mut found = false;
                for hit in regex.find_iter(&item.text) {
                    found = true;
                    let first = item.text[..hit.start()].chars().count();
                    let length = item.text[hit.start()..hit.end()].chars().count();
                    matched.extend((first..first + length).map(|column| column as u32));
                }
                found.then_some(1)
            } else {
                let (terms, matcher) = fuzzy.get_or_insert_with(|| {
                    (
                        terms::Terms::new(&request.query, self.case),
                        nucleo_matcher::Matcher::new(nucleo_matcher::Config::DEFAULT),
                    )
                });
                if request.paths {
                    terms
                        .score_path(&item.text, matcher, &mut matched)
                        .map(|score| score + request.priors.bonus(&item.text))
                } else {
                    terms.score_text(&item.text, matcher, &mut matched)
                }
            };
            if let Some(score) = score {
                // Terms report their columns one after another; the renderer
                // wants each matched cell once, left to right.
                matched.sort_unstable();
                matched.dedup();
                chunk.columns.extend_from_slice(&matched);
                if let Order::Score = self.order {
                    chunk.keys.push(Key {
                        score,
                        // the shorter path breaks a tie; other texts do not
                        length: if request.paths && !request.query.is_empty() {
                            item.text.len() as u32
                        } else {
                            0
                        },
                        item: chunk.rows.len() as u32,
                    });
                }
                chunk.rows.push(Row {
                    item: index,
                    score,
                    matches: start..chunk.columns.len(),
                });
            }
        }
        if cancelled() {
            return None;
        }
        // The keys are sorted on their own — no row or item is touched
        // until the order is known — because the first keystrokes match
        // everything.
        chunk.keys.sort_unstable_by(by_rank);
        Some(chunk)
    }

    /// The chunks of `request.catalog`, consecutive and in catalog order,
    /// as one ranking.
    pub(super) fn assemble(&self, request: &FilterRequest, chunks: Vec<Chunk>) -> Ranking {
        let mut ranking = Ranking {
            item_count: request.catalog.len(),
            ..Ranking::default()
        };
        let mut keys: Vec<Key> = Vec::new();
        let mut merged: Vec<Key> = Vec::new();
        for mut chunk in chunks {
            let rows = ranking.rows.len() as u32;
            let columns = ranking.columns.len();
            ranking.columns.append(&mut chunk.columns);
            ranking.rows.extend(chunk.rows.into_iter().map(|mut row| {
                row.matches = row.matches.start + columns..row.matches.end + columns;
                row
            }));
            // a constant shift keeps the chunk in `before` order
            for key in &mut chunk.keys {
                key.item += rows;
            }
            merged.clear();
            merge(&keys, &chunk.keys, &mut merged);
            std::mem::swap(&mut keys, &mut merged);
        }
        match self.order {
            Order::Catalog => {}
            Order::Tree => {
                // Hits arrive as workers finish files; the list reads in
                // tree order whatever order that was. One flat borrow of
                // the snapshot: the comparator indexes it many times.
                let catalog: Vec<&crate::Item> = request.catalog.iter().collect();
                let in_order =
                    |a: &Row, b: &Row| super::order::hit_order(catalog[a.item], catalog[b.item]);
                if !ranking.rows.is_sorted_by(|a, b| in_order(a, b).is_le()) {
                    ranking.rows.sort_by(in_order);
                }
            }
            Order::Score => {
                debug_assert_eq!(keys.len(), ranking.rows.len(), "one key per row");
                ranking.rows = keys
                    .iter()
                    .map(|key| ranking.rows[key.item as usize].clone())
                    .collect();
            }
        }
        ranking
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
    let mut scored = Vec::with_capacity(chunks);
    for index in 0..chunks.max(1) {
        match pass.score(
            request,
            bounds(request.catalog.len(), chunks, index),
            cancelled,
        ) {
            Some(chunk) => scored.push(chunk),
            None => return Ok(None),
        }
    }
    let ranking = pass.assemble(request, scored);
    Ok((!cancelled()).then_some(ranking))
}
