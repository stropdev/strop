# World charter: strop

Status:    accepted by the owner on 1 January 2027, as proposed (section 6). Sections 2 and 3 are provisional on D1.
Brief:     [decision-brief.md](decision-brief.md), **unsigned**; task ids are the draft's
Inventory: [world-inventory.md](https://github.com/stropdev/strop/blob/f8e60c32069fc15367f5fa413a09d16eb849fde7/docs/world-inventory.md) at `f8e60c32069fc15367f5fa413a09d16eb849fde7` on branch `charter/world-inventory-2027-01-01`; a dated snapshot, not kept on main (AGENTS.md, the survival rule)
Code read: `523fa8ff3` (v0.85.4). Nothing was run.

## 1. The world

### Entities
| Entity | What it is | Inventory |
|---|---|---|
| Buffer | text being edited, with its undo history | N2, N13 |
| File on disk | bytes, identity, times | N4 |
| Baseline | what strop last saw on disk; a mark says it changed | N5, N7 |
| Excerpt set | edits to several files in one buffer | N27 |
| Location | path, line, column | N30 |
| Remote destination | a file on a host | N31 |
| Index, work tree, hunk | git's states of a file, and what its verbs act on | N41-N44 |
| Folder draft | names edited, not yet applied | N56, N57 |
| Trash | where deleted files wait | N59 |

46 more: inventory A.

### Outside actors
| Actor | What it changes without strop | Inventory |
|---|---|---|
| Another program | files, names | A1, A2 |
| Another git process | index, refs, work tree | A8 |
| Git, its hooks, signing, configuration | whether and what git writes | A3-A5, A7 |
| Language server | asks for edits to several files | A10 |
| Remote host | bytes, connection | A11 |

7 more: inventory B.

### Verbs
C: save (V1, V3, V4), force `:w!` (V2), group writes and their undo (V5-V8), stage (V17, V18), discard (V19, V20), commit, switch (V21, V22), folder apply (V10).
O: status, gutter, log, blame, folder listing, disk notices. Rest: inventory C1.
Not wholly shipped: 13 of 20 git rows, 12 of 16 folder rows.

### Seams: Collet (RFC-0015 §5, collet#65)
| Sibling | strop needs | strop provides | Source | State |
|---|---|---|---|---|
| `seam`, `stride pick` | they only read | all changes to repository and tree | §5.1, L1 | agrees |
| `stride` | line and column | `path:line:col` at start (#1215) | §5.2, L2 | not yet shipped |
| `reel`, `seam` | the unit of a column (strop: bytes) | lists in, places out (#1240) | §5.2, L4-L6 | provider silent |
| `stride` | a function that enters the reported folder | the folder on exit (#1264) | L9 | provider silent |
| shell, any caller | – | `strop git` (#1238), chooser (#1263) | §5.4, L7, L8 | not yet shipped |
| design data | palettes, roles, version | the same roles | RFC-0016, L10 | not yet shipped |
| git engine | – | `git` where configuration matters | §5.7, L11 | agrees; code differs (#1275) |

### Assumptions
M1. A rename within one directory is atomic.
M2. Times, identity and content tell two versions of a file apart.
M3. For git, the `git` binary is right.

## 2. Objectives

### O1. Safety: no silent loss
Statement:  No write, forced write, group write or discard destroys or overwrites content that the user was not told about and that no shipped verb can bring back.
Protects:   T1, T3, T4.
Parameter:  D2, D3, D4.
Status:     proposed (in force as proposed, provisional)
Evidence today: example tests for refused saves and early conflicts; none for the rest (inventory G).
Check to write: interleaving: another program writes between view and verb; replay on the binary.

### O2. Faithfulness: what strop says is what is there
Statement:  Every difference between buffer, disk, index and work tree that matters to a verb is visible on some surface before that verb acts, and its message reports what happened.
Protects:   T1, T3, T4.
Parameter:  D5; default Q1.
Status:     proposed (in force as proposed, provisional)
Evidence today: example tests for reload and refresh; none comparing two states (inventory G).
Check to write: two worlds: pairs of differing states and what each surface shows; tests against `git`.

### O3. Coverage: the git and folder lists
Statement:  Every row of the two accepted task lists is handled by a shipped verb.
Protects:   T3, T4.
Parameter:  D6; default Q3.
Status:     proposed (in force as proposed, provisional)
Evidence today: none by row; the RFCs ran some (inventory G).
Check to write: generated cases per row, driven through the keys.

### 2b. Why each objective is here (not given to the writer of its check)
O1: `:w!` over a file that changed unseen reports "written" and nothing else `[read]`, V2. Not filed. Five more open.
O2: staging a hunk of a converted file records something other than `git add` does, and status compares unconverted content `[doc]`, #1275, open. Four more open.
O3: nothing fetches or pushes `[doc]`, #1251, #1252, open. 24 more rows. Lists: inventory G.

## 3. Decisions

### 3a. Asked now
All contested: answer each by id.

| id | Question | Options | Proposed | Against the proposal | Answer |
|---|---|---|---|---|---|
| D1 (contested) | Is section 1 the world? | (a) yes. (b) name what is missing, wrong or unwanted. | a | Recovery drafts hold unsaved text, and `:recover discard` deletes it (V11, V12); left out here. | |
| D2 (contested) | `:w!` or a confirmed discard meets content that changed since you last saw it. Then? | (a) go on. (b) go on, and say a newer version was replaced. (c) stop once and say so; repeating goes on. | c | `FS-6` and the manual define `:w!` as overwriting. Vim has no such stop `[inferred]`; "deviations are bugs" (vision §2). | |
| D3 (contested) | After `y`, may a discard delete for good? | (a) yes, asking is enough. (b) yes, if the prompt says so. (c) no: the Trash or a shipped verb can bring it back. | c | The accepted git RFC (D3) takes asking first, "as `X` does today", as the guard. Over SSH there is no Trash. | |
| D4 (contested) | A group write fails midway. What is acceptable? | (a) all files or none. (b) each file whole, the message names both kinds, and the written can be undone. | b | README and `EXCERPT-1` promise (a), and #1230 asks for rollback first. Under (b) a language server hears "not applied" about a half-applied edit. | |
| D5 (contested) | When must view and disk agree? | (a) whenever on screen. (b) when a verb acts, and in its message. (c) in its message only. | b | `docs/git.md` promises (a): "The list keeps itself up to date". Under (b), blame on the wrong line (#238) is no failure. | |
| D6 (contested) | What shows that a list row is handled? | (a) a verb exists. (b) a test drives the keys and compares with `git` or the file system. (c) as (b), for missing and partial rows only. | b | The git RFC asks (c), the folder RFC nothing. Some "present" rows may fall. Display rows have nothing to compare with. | |
| D7 (contested) | SFTP editing is to be removed (#1224). Does that stand? | (a) yes; checks skip it. (b) no: keep it where strop cannot run on the host; checks cover it. | b | The newest accepted RFC says the cut "stands" (first-party loops, D1). SFTP is a second write path with one-second times and permanent deletes. | |

For D7 (b): on 28 December two accepted RFCs kept it, one "by maintainer directive"; removal ends editing on hosts other than x86_64 Linux (C2).

### 3b. Stated defaults
| id | Choice | Default | Why this default |
|---|---|---|---|
| Q1 | O2: which differences count | git: as `git status` and `git diff` report; files: bytes | git RFC D2; #1275 |
| Q2 | O1: which actors | other programs and git processes of the same user | narrowest holding O1's failure |
| Q3 | O3: the class | the 36 rows; images and archives out | both RFCs; #1266 |

### 3c. Deferred
| id | Question | Decided when | Until then, checks assume |
|---|---|---|---|
| Q5 | Do the cuts of the query compiler (#1227), `update` and `export` (#1228) stand? | a pull request removes one | both ship; not checked |
| Q6 | The unit of a column | work on #1215 or #1240 starts | bytes |

## 4. Menu entries not chosen
Ingredient present:
Closure with Collet: L1-L11.
Agreement with `git`: A3-A7, X4; partly in O2.
Controllability: R1-R30.
Determinism of formatting and undo: C1-C12.

## 5. Pointers
Prose against code: 16 disagreements (inventory C3), 4 not filed.
Open failures with no issue: 7 (G).
Strong statements: 17, 3 contradicted by code (I). Other concerns: H.
Earlier claims, not evidence: `models/relational/`, `docs/basis/`.
Facts in the snapshot that matter after sign-off live on as issues and tests; the snapshot is not updated.

## 6. Acceptance record
| id | Answer | The owner's words | Date | Where said |
|---|---|---|---|---|
| 3b | not struck | the quotation below | 1 January 2027 | in the working session |

Accepted by the owner on 1 January 2027, as proposed. The owner's words:

> "for the charters mark them as accepted please and if I find anything missing while going through them I'll come back here to brainstorm"

Every option marked as proposed is in force. The owner may reopen any row. A change to an accepted charter is an amendment proposed to the owner, never made by an agent.

**Contested rows, left for the owner: D1, D2, D3, D4, D5, D6 and D7.** A general acceptance does not answer a contested row; only the owner's answer by row id does. Until then each stays open, its proposed option is in force provisionally under the general acceptance, and a check written on it is marked `provisional`. One message can answer them all.

The deferred rows (3c) stay deferred until their deciding events.

## 7. Amendment log
| # | Date | What changed | Why (evidence) | Signed |
|---|---|---|---|---|
