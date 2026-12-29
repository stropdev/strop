# Files and Buffers: ordering and row identity

`Space f` and `Space b` share a snapshot of open documents. Buffers stops there. It lists the previous buffer first (even a terminal), the rest in most-recent order and the current one last, marked `here`. Files adds the selected local project's inventory. Previous open files lead in most-recent order, including ignored and outside files, then the other open buffers, then recent/frequent and tree-order files. On an empty query the current file yields to alternatives. If there is no previous open file, an available file still takes precedence over a terminal. A typed query uses normal scores and familiarity, never hides the current file and matches a non-file only by name. An empty Buffers result with a valid nonempty query offers Enter to search Files with that query. It does not accept an unseen file.

Open rows carry a document ID, not a path to open again. Deduplicate streamed inventory by native path relative to the captured root, on the same filesystem only; display spellings and basenames do not determine identity. Use the same worker-side query admission for the open rows as for other kept lists. No local fallback for a remote Files root. A visit-history prior does not add a result or bypass a filter.

The row borrows its name and folder from the portable match text. Non-file detail, line, dirty mark and `last`/`here` are separate, never part of matching. Show the active pane's landing line (its remembered place before the document fallback), not the cursor of another pane. File columns sample the 85th-percentile name width across the first 256 ranked rows; the name and two-cell gap cap at 22 cells in Files and 18 in Buffers (outlier names place their folder two cells past the name when space allows). Leave a cell before the scrollbar. The folder yields before the name. Show `open` on Files' open rows and `●` on unsaved work.

`Ctrl-X` on an open row uses non-forced `:bd` safeguards and names the document. On refusal retain the list and document; on success refresh the same scope and query, and keep the selection index (clamped to the remaining results). Closing the final document here leaves a new scratch, not a session exit. Never pass a close on to another ranking, a different document, or a disk-only result.

| Invariant | Check |
|---|---|
| Empty order, current last, typed match, previous file vs previous buffer, outside and ignored targets | `strop-engine` picker `find_tests`, `query_tests::selected_roots` |
| Open identity is independent of visit frequency and display spelling | `strop-picker` rank `order::tests` |
| Columns, marks and match offsets | `strop-view` picker `rows::file::tests` and open-list grids |
| Switch, close, refusal and fall-through in the presented editor | `open-*` conformance journeys |
