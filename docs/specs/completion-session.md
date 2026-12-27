# Insert completion sessions (#1042)

## Purpose

A server trigger can open a menu before the user types a word. Continuing that word keeps the menu open without treating a previous revision's reply as a current edit. Both providers contribute to one ordered list.

## Code

`crates/strop-engine/src/editor/completion/`: `interaction` captures intent, `admission` checks growth against the edit journal, `delivery` installs provider snapshots, and `session` owns the visible row order and selection. `worker/work` refilters reusable lists. See the [completion card](../rfcs/2026-12-25-next-release-design/cards-round-one.md#1042-completion), [state ownership](state.md) and [tape rules](tape.md).

## Interface

`Editor::completion_after_action(&mut self)` admits the post-edit query. `Session::trigger_pending(&self) -> bool` distinguishes an open trigger waiting for results from an empty automatic menu. `Session::count`, `candidate(index)` and `selected()` address the same visible order used for painting, cycling and acceptance.

## Rules

- Automatic completion needs two keyword characters, counted as characters, not bytes. A server-declared trigger starts an exception. Only a proven insertion into the same live prefix extends it. A new trigger starts again; dismissal, leaving the context or shrinking the prefix ends the exception. Manual requests do not need the exception.
- Trigger lineage is not a wire trigger. Send the character once. As the prefix grows, re-request an incomplete list with `Incomplete`, including when superseding a pending retrigger. A cold request or an unsafe list needs a fresh query. Only previously eligible complete plain insertions may be refiltered, with the current prefix and suffix checked by the worker.
- While a trigger query is waiting, show current rows as they arrive, or a pending menu with no acceptable row. Never carry old edits forward just to keep a row visible. Once both providers settle empty, hide an automatic menu. A late delivery cannot reopen a closed query.
- Keep the server's bounded order and every overload. Append the bounded word window in rank order, omitting exact, case-sensitive server names. A call label such as `push(…)` offers `push`, not `push_str` or `Push`. A matching prefix or search alias alone does not make two names equal. Do not refill a truncated window or discard its coverage flags.
- Index rows when a provider changes, not when painting. Track a choice by word spelling or by server request and original ordinal. If a late server row displaces a chosen word, clear the choice; never substitute the server's edit. An applied preview still owns its original choice until it is reverted or accepted.

## Invariants

Tests below are in `editor/completion/tests/continuation.rs`.

| ID | Statement | Held by |
|---|---|---|
| COMP-1 | Only live trigger growth bypasses the automatic minimum; dismissal revokes the query. | `test`: `cold_trigger_growth_is_local_to_the_live_prefix`, `mirrored_trigger_growth_asks_for_a_fresh_list` |
| COMP-2 | Incomplete replies are re-requested; a reusable choice becomes available only after a current refilter. | `test`: `incomplete_trigger_requeries_through_pending_growth`, `a_safe_refilter_restores_the_chosen_ordinal_only_on_current_delivery` |
| COMP-3 | Provider order cannot change the merged rows, bounds or overload identities. | `test`: `both_delivery_orders_keep_overloads_and_distinct_words` |
| COMP-4 | A provider joining cannot silently retarget a choice or its pending edit. | `test`: `late_language_preserves_or_clears_the_exact_word_choice`, `a_late_duplicate_cannot_disown_an_applied_word_preview` |
