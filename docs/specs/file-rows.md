# Files: ordering and row identity

The empty Files list should open a different file when one is available. The previous open file leads, labelled `open · last`, followed by the other open files in most-recent order, the project's frequent and recent files, then walk order. The file on screen comes after alternatives, including when the walk delivers it first. If it is the only result it remains usable. Typing uses normal match scoring and the existing familiarity bonus. A matching current file is not hidden.

`Editor::file_priors` captures the open files and their dirty state at list creation. `strop_picker::rank::Priors` indexes native paths relative to the captured root, on the same filesystem only. Only local roots use local visit history. Rankings and labels use the same identity, never the basename or lossy display spelling. A prior does not add a result or bypass a filter.

A file row borrows its name and folder from the portable match text. The name column is the widest name in the bounded sample of the first 256 ranked rows plus two cells of gap, capped at 30 display cells including the gap. Leave a cell between marks and the scrollbar. The folder yields before the name. Marks align right, `open` only for open files, `●` for unsaved changes; `last` distinguishes the previous open file on an empty query. If there is not enough room to show marks without cutting the name, keep the name. The path to open is always the native payload.

| Invariant | Check |
|---|---|
| Empty order, including a walk that delivers the active file first; a typed exact name still finds it | `strop-engine` picker `find_tests` |
| A frecent or equally named file is not labelled open; a duplicate prior cannot replace an open identity | `strop-picker` rank `order::tests` |
| Columns fit, marks align and matched characters follow the name and folder | `strop-view` picker `rows::file::tests` |
