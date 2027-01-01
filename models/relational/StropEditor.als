/*
 * What strop does to a person's files while other programs work on the same files.
 *
 * Sources: docs/world-charter.md (O1 no silent loss, O2 faithfulness, decisions D2 to D5, D7), the
 * specs FS-6, FS-10, EXCERPT-1, EXCERPT-2 and GIT-2, and the code of v0.85.4. The charter is a draft
 * and nobody has signed it, so every link from an assert to an objective is provisional.
 * The key tables are in StropKeys.als. Run both with models/relational/calibrate.py.
 *
 * What a result means. `expect 0` on a check means: no counterexample was found in any history of
 * the scope written on its command: at most 3 files, 1 folder, 4 versions of content and 8 or 10
 * steps. It says something about this model and nothing about the Rust code. The code was read, not
 * proved; a later change of the code does not change this file.
 *
 * THE OUTSIDE ACTORS, each at any step, in any order, any number of times
 *   Write       another program, a formatter, an editor or a dotfiles manager writes or deletes a file
 *   GitRuns     a git command elsewhere, a hook, or the `git commit` and `git switch` that strop
 *               starts: index, HEAD and file of one path become anything
 *   ServerAsks  a language server asks for edits to any set of files (charter: language server)
 *   CallerAsks  a shell pipeline runs `strop ctl open` (charter, seams: shell, any caller)
 *   ReplyLost   the connection or the file system fails after a write began (charter: remote host)
 *   `clean`, `lookalike`   git's configured conversion, and an SFTP server's one-second times
 * No fact restricts them, except that git does not work on a file of another host.
 *
 * WHICH STEPS FOLLOW THE CODE. "read": compared with the code of v0.85.4 (crates/strop-engine/src
 * as eng, crates/strop-host/src as host). "run": also seen in the released binary.
 *   openFile, takeDisk, publish  read  eng/editor/notify/reconcile.rs, eng/editor/document/snapshot.rs
 *   save, lastLook, refuse, land read  eng/editor/io/save.rs, host/fs/local/{store,baseline}.rs
 *   the same with `!`            run   the message after an unseen change is "written" (#1281)
 *   replyLost, verify            read  eng/editor/io/save.rs; SSH: eng/editor/remote/save.rs
 *   serverAsks, group steps      read  eng/editor/excerpt/commit.rs (#1230)
 *   refresh, ask, confirm        run   eng/editor/git_work/{mod,keys}.rs: the question stays while
 *                                      the view is drawn again
 *   discardOne                   run   host/git/status.rs (#1282)
 *   discardFails                 read  eng/reducers/git/types.rs (#1282)
 *   dropHunk, stageFile, stageHunk  read  host/git/{status,repo}.rs
 *   commit                       read  eng/editor/git_work/porcelain.rs
 *   callerAsks                   read  eng/editor/api.rs, crates/strop-server/src/ctl.rs
 *   type, travel                 text  docs/specs/history.md; Lean covers the undo tree
 * For all of these the text is silent or says less; where text and code differ, the code is modelled:
 *   EXCERPT-1 says "zero partial disk writes on any conflict". The code looks at all targets first
 *   and then writes without looking, so the sentence holds for conflicts found by that look.
 *   EXCERPT-2 says that undo restores every file to its bytes before the commit. For a file with
 *   unsaved text it restores that text (Limit_GroupUndoKeepsUnsavedTextOnDisk).
 *
 * READINGS THAT ARE OPEN. The narrowest was taken; the owner decides.
 *   "Told about" (O1): the version was in the buffer, in a diff or on a row of the status view, in
 *   a review, or a notice said "changed on disk" while it was there. It does not mean that the
 *   person read the content. A folder row does not tell about the files inside it.
 *   "No shipped verb can bring back" (O1): the undo tree, the index, HEAD and the receipt of a group
 *   write count. Recovery drafts, the Trash and git's unreachable objects do not.
 *   D2, D3 and D4 are not assumed to be answered. The limits below show what each is about.
 *
 * ASSUMPTIONS, by name
 *   M1  a rename within one folder is atomic (charter).
 *   M2  times, identity and content tell two versions apart (charter). Not assumed for SSH.
 *   Receipt  a rename and the receipt of it are one step. A write of another program between them
 *       is not in the model; the watcher is held back in that moment by the code (read).
 *   Turn  a group write runs on the editor's own turn, so the person cannot act during it (read).
 *
 * LIMITS, each a run below: Limit_*. #1230 (4 runs with the undo of unsaved text), #1281 (2), #1282
 * (5), #1275 (1), and seven that have no issue: the moment between the last look and the rename,
 * the two for SSH, undone text at a reload, a hunk staged over another index, a commit of what
 * another git staged, and the answer to `strop ctl open`. NoSilentLoss and
 * FailureNamesEveryFileWritten are the objectives without exceptions; both are known to fail.
 *
 * NOT MODELLED
 *   Rendering, speed, text inside a file (a hunk is the whole file, so the code accepts some hunks
 *   that the model refuses), cursors and selections, the undo tree's shape.
 *   New files, `:w PATH` and `:w! PATH`; closing and quitting; recovery drafts; a crash.
 *   `:wa`, a collection's `:w` and project replace: each is a set of independent plain saves.
 *   Folder drafts (rename, copy, Trash). Unstage, amend, conflicts, branch lists. Links.
 *   `strop git`, the chooser, `collet.loc.v1` (#1238, #1263, #1240): not shipped. Exit codes other
 *   than that of `strop ctl open`.
 *   `Ctrl-R` on a review, and what a failed undo of a group leaves beyond the files it did not reach.
 *   The time between reading the index and writing it, and between comparing a hunk and writing the
 *   file: one step each.
 *   That a difference is noticed at all: the watcher may never run. O2 under D5(a) is not checked.
 */
module StropEditor

------------------------------------------------------------------------------------------
-- The world
------------------------------------------------------------------------------------------

-- The whole content of a file at one moment. Two texts are two versions.
sig Text {
  clean: one Text,        -- what git's configured conversion stores for it
  lookalike: set Text     -- texts of one length written in one second: SFTP cannot tell them apart
}

-- What one row of the git status view can name: a file, or a folder git does not track.
abstract sig Row {}
sig Folder extends Row {}

sig Path extends Row {
  folder: lone Folder,

  -- outside strop
  var disk:  lone Text,
  var index: lone Text,
  var head:  lone Text,

  -- the open buffer: its text, the version it believes is on disk, its undo tree
  var text: lone Text,
  var base: lone Text,
  var undo: set Text,

  -- a save under way: the text and the baseline it was asked with
  var plan:     lone Text,
  var planBase: lone Text,

  -- what the file watcher read and has not handed over yet
  var read: lone Text,

  -- a review of edits to several files: proposed text, the text it was made from, and the way back
  var edit:    lone Text,
  var pin:     lone Text,
  var receipt: lone Text,

  -- the diff on the status view: the file's side and the index's side
  var shown: lone Text,
  var old:   lone Text,

  -- history: every version of this path that the person was told about
  var told: set Text
}
sig Remote in Path {}

var sig Marked   in Path {}   -- "changed on disk"
var sig Saving   in Path {}   -- a save was asked for and has not ended
var sig Forced   in Path {}   -- ... with `!`
var sig Checked  in Path {}   -- ... and has passed its last look at the file
var sig Unsure   in Path {}   -- a write whose answer was lost
var sig Reading  in Path {}   -- the watcher read the file
var sig Outdated in Path {}   -- ... and strop has written or loaded it since
var sig InBuffer in Path {}   -- a target of the review that was open when the review was made
var sig Done     in Path {}   -- a target that the running group write has written
var sig Listed   in Row {}    -- rows on the status view
var sig Asked    in Row {}    -- rows that the question "discard?" names
var sig AskedNew in Row {}    -- ... and that were untracked when it was asked
var sig Doomed   in Row {}    -- confirmed, not yet discarded
var sig Promised in Path {}   -- an outside caller was told ok and the file is not open yet

abstract sig Phase {}
one sig NoReview, Review, Refused, Writing, Applied, Failed, Undoing, Undone extends Phase {}
one sig Group { var phase: one Phase }

abstract sig Act {}
-- outside actors
one sig Write, GitRuns, ServerAsks, CallerAsks extends Act {}
-- the person
one sig Open, OpenFails, Type, Travel, Save, ForceSave, Verify, TakeDisk, GroupSave, GroupUndo,
  Ask, Confirm, DropHunk, StageFile, StageHunk, Commit extends Act {}
-- strop's own jobs
one sig Check, Refuse, Land, ReplyLost, Observe, Publish, Refresh, WriteOne, WriteFails,
  DiscardOne, DiscardFails, Idle extends Act {}

-- The step that leads from this state to the next one, and the rows it is about.
one sig Now { var act: one Act, var on: set Row }

fun opened:  set Path { text.Text }
fun targets: set Path { pin.Text }
fun modified: set Path { { p: opened | p.text != p.base } }
-- The files below a row.
fun files[r: Row]: set Path { (r & Path) + folder.r }
-- A folder that git lists as one untracked row.
fun untracked: set Folder {
  { f: Folder | some folder.f & disk.Text and no folder.f & index.Text }
}
pred busy { Group.phase in Writing + Undoing }
pred does[a: Act, rs: set Row] { Now.act = a and Now.on = rs }

------------------------------------------------------------------------------------------
-- Outside actors. Their steps have no guard but what the world itself forces.
------------------------------------------------------------------------------------------

-- Another program, a formatter, an editor or a dotfiles manager writes or deletes a file.
pred write[p: Path] {
  does[Write, p]
  p.disk' != p.disk
}

-- A git command in another terminal, a hook, or strop's own commit and switch, which run it.
pred gitRuns[p: Path] {
  does[GitRuns, p]
  p not in Remote
}

-- A language server asks for edits to several files. strop shows them as one review.
pred serverAsks {
  Now.act = ServerAsks
  Group.phase in NoReview + Refused + Failed + Undone
  some Now.on
  Now.on in Path - Remote
  all p: Now.on & Path {
    some p.pin'
    p.pin' = (p in opened implies p.text else p.disk)
    some p.edit'
    p.edit' != p.pin'
  }
  no (Path - Now.on).pin'
  no (Path - Now.on).edit'
  no receipt'
  InBuffer' = Now.on & opened
  Group.phase' = Review
}

-- A shell pipeline runs `strop ctl open`. The answer comes before the file is opened.
pred callerAsks[p: Path] {
  does[CallerAsks, p]
  p not in opened
  Promised' = Promised + p
}

------------------------------------------------------------------------------------------
-- Buffers, saves and the file watcher
------------------------------------------------------------------------------------------

-- The buffer takes a version from disk: text, baseline and a new undo tree.
pred loads[p: Path, t: Text] {
  p.text' = t
  p.base' = t
  p.undo' = t
  Marked' = Marked - p
}

pred openFile[p: Path] {
  does[Open, p]
  p not in opened
  some p.disk
  loads[p, p.disk]
  Promised' = Promised - p
}

pred openFails[p: Path] {
  does[OpenFails, p]
  p in Promised
  no p.disk
  Promised' = Promised - p
}

pred type[p: Path] {
  does[Type, p]
  p in opened
  some p.text'
  p.text' != p.text
  p.undo' = p.undo + p.text'
}

-- `u`, `Ctrl-R` and jumps in the undo tree.
pred travel[p: Path] {
  does[Travel, p]
  p in opened
  some p.text'
  p.text' in p.undo - p.text
  p.undo' = p.undo
}

-- `:w` and `:w!`. After a write without an answer both verify first.
pred save[p: Path] {
  Now.act in Save + ForceSave
  Now.on = p
  p in opened - Saving - Unsure
  Saving' = Saving + p
  Forced' = (Now.act = ForceSave implies Forced + p else Forced - p)
  Checked' = Checked - p
  p.plan' = p.text
  p.planBase' = p.base
}

-- Is the file the version that the save was asked on?
pred unmoved[p: Path] {
  p.disk = p.planBase or
  (p in Remote and (no p.disk or p.disk in p.planBase.lookalike))
}

pred lastLook[p: Path] {
  does[Check, p]
  p in Saving - Forced - Checked
  unmoved[p]
  Checked' = Checked + p
}

pred refuse[p: Path] {
  does[Refuse, p]
  p in Saving - Forced - Checked
  not unmoved[p]
  Saving' = Saving - p
  Marked' = Marked + p
}

-- The rename, and the receipt that follows it.
pred land[p: Path] {
  does[Land, p]
  p in Saving & (Forced + Checked)
  p.disk' = p.plan
  p.base' = p.plan
  Saving' = Saving - p
  Marked' = (p.text = p.plan implies Marked - p else Marked)
}

-- The write may have happened or not. Over SSH strop calls it failed; locally it will look first.
pred replyLost[p: Path] {
  does[ReplyLost, p]
  p in Saving & (Forced + Checked)
  p.disk' = p.plan or p.disk' = p.disk
  Saving' = Saving - p
  Unsure' = Unsure + (p - Remote)
}

-- The next `:w` or `:w!` after that. It only looks; a third version on disk leaves it unsure.
pred verify[p: Path] {
  does[Verify, p]
  p in Unsure
  Unsure' = (some p.disk and p.disk in p.plan + p.planBase implies Unsure - p else Unsure)
  p.base' = (p.disk = p.plan implies p.plan else p.base)
  Marked' = (p.disk = p.plan and p.text = p.plan implies Marked - p else Marked)
}

-- `:e!`
pred takeDisk[p: Path] {
  does[TakeDisk, p]
  p in opened - Saving - Unsure
  some p.disk
  loads[p, p.disk]
}

-- The watcher reads the file ...
pred observe[p: Path] {
  does[Observe, p]
  p in opened - Remote - Reading
  Reading' = Reading + p
  p.read' = p.disk
  Outdated' = Outdated - p
}

-- ... and hands it over. Meanwhile the person may have typed or saved.
pred publish[p: Path] {
  does[Publish, p]
  p in Reading
  Reading' = Reading - p
  let fresh = p - Saving, same = (p.read = p.base implies p else none) |
    (some fresh - modified - Outdated - same and some p.read) implies loads[p, p.read]
    else {
      p.text' = p.text
      p.base' = p.base
      p.undo' = p.undo
      Marked' = Marked + (fresh - same - (Outdated - modified))
    }
}

------------------------------------------------------------------------------------------
-- A review of edits to several files, written as one act
------------------------------------------------------------------------------------------

-- `:w` in the review looks at every target before it writes the first.
pred groupSave {
  does[GroupSave, targets]
  Group.phase in Review + Refused
  Group.phase' = ((all p: targets | (p in InBuffer implies p.text else p.disk) = p.pin)
    implies Writing else Refused)
  no Done'
}

-- `u` in the review, which has the same loop.
pred groupUndo {
  does[GroupUndo, targets]
  Group.phase = Applied
  Group.phase' = ((all p: targets | (p in InBuffer implies p.text else p.disk) = p.edit)
    implies Undoing else Applied)
  no Done'
}

fun goal[p: Path]: lone Text { Group.phase = Writing implies p.edit else p.receipt }

-- One file of the group is written, whatever is on disk.
pred writeOne[p: Path] {
  does[WriteOne, p]
  busy
  p in targets - Done
  p.disk' = goal[p]
  p in InBuffer implies {
    p.text' = goal[p]
    p.base' = goal[p]
    p.undo' = p.undo + goal[p]
    Marked' = Marked - p
  } else {
    p.text' = p.text
    p.base' = p.base
    p.undo' = p.undo
    Marked' = Marked
  }
  Done' = Done + p
  targets in Done' implies {
    Group.phase' = (Group.phase = Writing implies Applied else Undone)
    receipt' = (Group.phase = Writing implies pin else none -> none)
  } else {
    Group.phase' = Group.phase
    receipt' = receipt
  }
}

-- One file cannot be written. The loop stops and the message names this file only.
pred writeFails[p: Path] {
  does[WriteFails, p]
  busy
  p in targets - Done
  p in InBuffer implies {
    p.text' = goal[p]
    p.undo' = p.undo + goal[p]
  } else {
    p.text' = p.text
    p.undo' = p.undo
  }
  Group.phase' = Failed
}

------------------------------------------------------------------------------------------
-- The git status view
------------------------------------------------------------------------------------------

-- The view is drawn again. What is inside an untracked folder is not on it.
pred refresh {
  does[Refresh, none]
  let rows = { p: Path - Remote | p.disk != p.index and no p.folder & untracked } | {
    Listed' = rows + untracked
    shown' = rows <: disk
    old' = rows <: index
  }
}

-- `X` on a file, a section or a folder: the question.
pred ask {
  Now.act = Ask
  no Doomed
  some Now.on
  Now.on in Listed
  no Now.on & old.Text or Now.on in old.Text
  Asked' = Now.on
  AskedNew' = Now.on - old.Text
}

-- `y`. The rows of the question are discarded, also if the view was drawn again since.
pred confirm {
  does[Confirm, Asked]
  some Asked
  no Doomed
  Doomed' = Asked
  no Asked'
}

pred discardOne[r: Row] {
  does[DiscardOne, r]
  r in Doomed
  Doomed' = Doomed - r
  all p: files[r] | p.disk' = (r not in AskedNew and some p.index implies p.index
    else (r in AskedNew implies none else p.disk))
}

-- The first failure stops the rest. What was discarded before stays discarded.
pred discardFails[r: Row] {
  does[DiscardFails, r]
  r in Doomed
  no Doomed'
}

-- `X`, `y` on one hunk: the file must still have the lines that the diff shows.
pred dropHunk[p: Path] {
  does[DropHunk, p]
  p in Listed
  some p.shown
  some p.old
  p.disk' = (p.disk = p.shown implies p.old else p.disk)
}

pred stageFile[p: Path] {
  does[StageFile, p]
  p in Listed
  p.index' = p.disk
}

-- The lines of the diff go into the index, whatever the index holds by now.
pred stageHunk[p: Path] {
  does[StageHunk, p]
  p in Listed
  some p.shown
  p.index' = p.shown
}

pred commit {
  does[Commit, index.Text + head.Text]
  index != head
  all p: Path | p.head' = p.index
}

------------------------------------------------------------------------------------------
-- Histories
------------------------------------------------------------------------------------------

fact Start {
  no text + base + undo + plan + planBase + read + edit + pin + receipt + shown + old + told
  no Marked + Saving + Forced + Checked + Unsure + Reading + Outdated + InBuffer + Done + Promised
  no Listed + Asked + AskedNew + Doomed
  no Remote.index + Remote.head
  Group.phase = NoReview
}

fact Steps {
  always {
    does[Idle, none]
    or (some p: Path {
      write[p] or gitRuns[p] or callerAsks[p] or openFile[p] or openFails[p] or type[p]
      or travel[p] or save[p] or lastLook[p] or refuse[p] or land[p] or replyLost[p] or verify[p]
      or takeDisk[p] or observe[p] or publish[p] or writeOne[p] or writeFails[p] or dropHunk[p]
      or stageFile[p] or stageHunk[p]
    })
    or serverAsks or groupSave or groupUndo or refresh or confirm or ask or commit
    or (some r: Row | discardOne[r] or discardFails[r])
  }
}

-- A group write runs on the editor's own turn: the person and the views wait, the others do not.
fact GroupWriteHoldsTheEditor {
  always (busy implies Now.act in Write + GitRuns + Check + Land + ReplyLost + WriteOne + WriteFails
    + DiscardOne + DiscardFails)
}

-- What a step does not mention stays as it is.
fact Frames {
  always {
    all p: Path {
      p.disk' = p.disk or (p in Now.on and Now.act in Write + GitRuns + Land + ReplyLost + WriteOne + DropHunk)
        or (p in files[Now.on] and Now.act = DiscardOne)
      p.index' = p.index or (p in Now.on and Now.act in GitRuns + StageFile + StageHunk)
      p.head' = p.head or (p in Now.on and Now.act in GitRuns + Commit)
      p.text' = p.text or (p in Now.on and Now.act in Open + Type + Travel + TakeDisk + Publish + WriteOne + WriteFails)
      p.base' = p.base or (p in Now.on and Now.act in Open + TakeDisk + Publish + Land + Verify + WriteOne)
      p.undo' = p.undo or (p in Now.on and Now.act in Open + Type + Travel + TakeDisk + Publish + WriteOne + WriteFails)
      p.plan' = p.plan or (p in Now.on and Now.act in Save + ForceSave)
      p.planBase' = p.planBase or (p in Now.on and Now.act in Save + ForceSave)
      p.read' = p.read or (p in Now.on and Now.act = Observe)
    }
    Now.act not in ServerAsks implies pin' = pin and edit' = edit and InBuffer' = InBuffer
    Now.act not in ServerAsks + WriteOne implies receipt' = receipt
    Now.act not in ServerAsks + GroupSave + GroupUndo + WriteOne + WriteFails implies Group.phase' = Group.phase
    Now.act not in GroupSave + GroupUndo + WriteOne implies Done' = Done
    Now.act != Refresh implies Listed' = Listed and shown' = shown and old' = old
    Now.act not in Ask + Confirm implies Asked' = Asked
    Now.act != Ask implies AskedNew' = AskedNew
    Now.act not in Confirm + DiscardOne + DiscardFails implies Doomed' = Doomed
    Now.act not in Open + TakeDisk + Refuse + Land + Verify + Publish + WriteOne implies Marked' = Marked
    Now.act not in Save + ForceSave + Refuse + Land + ReplyLost implies Saving' = Saving
    Now.act not in Save + ForceSave implies Forced' = Forced
    Now.act not in Save + ForceSave + Check implies Checked' = Checked
    Now.act not in ReplyLost + Verify implies Unsure' = Unsure
    Now.act not in Observe + Publish implies Reading' = Reading
    Now.act not in CallerAsks + Open + OpenFails implies Promised' = Promised
    -- a new baseline is a new stamp, also when the text is an old one
    Now.act != Observe implies
      Outdated' = Outdated + (Now.act in TakeDisk + Land + Verify + WriteOne implies Now.on & Path else none)
  }
}

-- What a message or a screen tells the person about one path in this step.
fun news[p: Path]: set Text {
  p.text' + p.pin' + p.edit' + p.shown'
  + (Now.act = Refuse and p in Now.on implies p.disk else none)          -- "changed on disk"
  + (Now.act = Publish and p in Marked' - Marked implies p.read else none) -- the same, said once
}

fact Told { always all p: Path | p.told' = p.told + news[p] }

------------------------------------------------------------------------------------------
-- Objectives
------------------------------------------------------------------------------------------

-- Where a shipped verb finds an earlier text of this path after the step: the undo tree, the index
-- (`X`), HEAD (unstage, then `X`) and the receipt of a group write (`u`).
fun kept[p: Path]: set Text { p.undo' + p.index' + p.head' + p.receipt' }

-- The step takes the content of p away, and nobody was told and nothing of strop's has it.
pred silentLoss[p: Path] { some p.disk - p.disk' - p.told' - kept[p] }

-- O1. A plain `:w` replaces only a version that the person was told about, except one that came
-- after the save's last look at the file, and except what SFTP cannot tell apart.
assert PlainSaveReplacesOnlyWhatWasKnown {
  always all p: Path - Forced, t: p.disk |
    (Now.act in Land + ReplyLost and p in Now.on and silentLoss[p]) implies
      ((p in Checked since (p in Checked and t not in p.disk))
        or (p in Remote and t in p.planBase.lookalike))
}

-- O1, D4. A group write takes a version of a closed file that nobody was told about only if it came
-- after the look at all targets. (For a file open in a buffer see
-- Limit_GroupOverOpenFileChangedOnDisk.)
assert GroupReplacesUnseenOnlyAfterItsLook {
  always all p: Path - InBuffer, t: p.disk |
    (Now.act = WriteOne and p in Now.on and silentLoss[p]) implies
      (busy since (busy and t not in p.disk))
}

-- O1. While a buffer is marked modified, no step but `:e!` takes a text that was typed into it and
-- never reached the file out of reach of `u` and `Ctrl-R`: not the disk, a reload, a review or git.
assert UnsavedTextStaysWhileModified {
  always all p: Path, t: Text |
    (((p in modified and t not in p.disk) since (p in modified and t not in p.disk and t in p.text))
      and not (Now.act = TakeDisk and p in Now.on))
      implies t in p.undo'
}

-- O1. A discard of files reaches only what a row of the last question covers, and only after `y`.
assert DiscardReachesOnlyWhatWasAsked {
  always all p: Path | (Now.act = DiscardOne and p.disk' != p.disk) implies some r: p + p.folder {
    Now.act != Ask since (Now.act = Ask and r in Now.on)
    Now.act != Ask since Now.act = Confirm
  }
}

-- O1. A discard of one hunk never takes a version that the person was not told about.
assert HunkDiscardTakesOnlyWhatWasShown {
  always all p: Path | (Now.act = DropHunk and p.disk' != p.disk) implies p.disk in p.told
}

-- O1, D4. Undoing a group write gives a closed file the content that the write took from it,
-- except when another program wrote between the look and the write.
assert GroupUndoGivesClosedFilesBack {
  always all p: Path - InBuffer, t: p.disk' |
    (Now.act = WriteOne and p in Now.on and Group.phase = Undoing) implies
      (Now.act != ServerAsks since (Now.act = WriteOne and p in Now.on and Group.phase = Writing
        and (t in p.disk or (busy since (busy and t in p.disk)))))
}

-- O2. "Applied" and "undid" mean that every file of the group held its new content.
assert GroupSuccessMeansEveryFile {
  always all p: targets, t: goal[p] | (busy and after Group.phase in Applied + Undone) implies
    (t in p.disk' or (busy since (busy and t in p.disk)))
}

-- O2. A buffer that is not marked modified shows a version that the file really had.
assert UnmodifiedBufferWasOnDisk {
  always all p: opened - modified, t: p.text | once p.disk = t
}

-- O2. A reload never shows a version older than strop's own last write of the file.
assert ReloadNeverGoesBehindASave {
  always all p: Path, t: p.text' | (Now.act = Publish and p in Now.on and p.text' != p.text) implies
    not (t not in p.disk since (t not in p.disk and before (Now.act = Land and p in Now.on)))
}

check PlainSaveReplacesOnlyWhatWasKnown for 3 Path, 1 Folder, 4 Text, 8 steps expect 0
check GroupReplacesUnseenOnlyAfterItsLook for 3 Path, 1 Folder, 4 Text, 8 steps expect 0
check UnsavedTextStaysWhileModified for 3 Path, 1 Folder, 4 Text, 8 steps expect 0
check DiscardReachesOnlyWhatWasAsked for 3 Path, 1 Folder, 4 Text, 8 steps expect 0
check HunkDiscardTakesOnlyWhatWasShown for 3 Path, 1 Folder, 4 Text, 8 steps expect 0
check GroupUndoGivesClosedFilesBack for 3 Path, 1 Folder, 4 Text, 10 steps expect 0
check GroupSuccessMeansEveryFile for 3 Path, 1 Folder, 4 Text, 10 steps expect 0
check UnmodifiedBufferWasOnDisk for 3 Path, 1 Folder, 4 Text, 8 steps expect 0
check ReloadNeverGoesBehindASave for 3 Path, 1 Folder, 4 Text, 10 steps expect 0

-- Known failures: the charter's O1 as it stands, and the half of O2 that #1230 is about.
assert NoSilentLoss { always all p: Path | silentLoss[p] implies Now.act in Write + GitRuns }
assert FailureNamesEveryFileWritten { always (Now.act = WriteFails implies no Done) }

check NoSilentLoss for 3 Path, 1 Folder, 4 Text, 8 steps expect 1
check FailureNamesEveryFileWritten for 3 Path, 1 Folder, 4 Text, 8 steps expect 1

------------------------------------------------------------------------------------------
-- Ordinary use is possible
------------------------------------------------------------------------------------------

run Show_SaveAndReload {
  some p: Path | eventually (Now.act = Land and p in Now.on and p.disk' != p.disk
    and after eventually (Now.act = Publish and p in Now.on and p.text' != p.text))
} for 2 Path, 1 Folder, 3 Text, 10 steps expect 1

run Show_GroupWrittenAndUndone {
  some disj p, q: Path {
    eventually (Group.phase = Applied and targets = p + q and p in InBuffer and q not in InBuffer)
    eventually (Group.phase' = Undone and Group.phase = Undoing)
  }
} for 2 Path, 1 Folder, 3 Text, 11 steps expect 1

run Show_StageDiscardCommit {
  some disj p, q: Path {
    eventually (Now.act = StageHunk and p in Now.on and p.index' != p.index)
    eventually (Now.act = DropHunk and q in Now.on and q.disk' != q.disk)
    eventually Now.act = Commit
  }
} for 2 Path, 1 Folder, 3 Text, 8 steps expect 1

------------------------------------------------------------------------------------------
-- Attacks: the outside actor acts at the worst moment, and the guard named here stops it
------------------------------------------------------------------------------------------

-- Another program writes between the load and the save. The save is refused and its text survives.
run Attack_WriteBeforeSave {
  some p: Path - Remote, t: Text | eventually (Now.act = Write and p in Now.on and t in p.disk'
    and p in Saving - Forced - Checked and t not in p.told
    and after eventually (Now.act = Refuse and p in Now.on and t in p.disk' and t in p.told'))
} for 2 Path, 1 Folder, 3 Text, 8 steps expect 1

-- The same save is tried again after the refusal, and is refused again.
run Attack_SaveRepeatedAfterRefusal {
  some p: Path - Remote | eventually (Now.act = Refuse and p in Now.on
    and after (Now.act not in Write + GitRuns until (Now.act = Refuse and p in Now.on)))
} for 1 Path, 1 Folder, 3 Text, 9 steps expect 1

-- The watcher read the file before strop's own save and hands it over after: it is dropped.
run Attack_ReadOvertakenBySave {
  some p: Path | eventually (Now.act = Publish and p in Now.on and p in Outdated - modified
    and some p.read and p.read != p.base and p.read not in p.disk and p.text' = p.text
    and once (Now.act = Land and p in Now.on))
} for 1 Path, 1 Folder, 3 Text, 9 steps expect 1

-- The person types while the watcher reads: the buffer keeps the text and is marked.
run Attack_ReloadWhileTyping {
  some p: Path | eventually (Now.act = Type and p in Now.on and p in Reading - modified
    and p.read != p.base
    and after (Now.act = Publish and p in Now.on and p.text' = p.text and p in Marked'))
} for 1 Path, 1 Folder, 3 Text, 8 steps expect 1

-- The answer of a write is lost, another program writes, and the person presses `:w` or `:w!`
-- again. strop looks, finds a third version, and writes nothing.
run Attack_WriteAfterLostAnswer {
  some p: Path, t: Text | eventually (p in Unsure and Now.act = Write and p in Now.on
    and t in p.disk' and t not in p.plan + p.planBase
    and after (Now.act = Verify and p in Now.on and p in Unsure' and t in p.disk'))
} for 1 Path, 1 Folder, 4 Text, 8 steps expect 1

-- A closed target of a review changes before the review is written. No file of the group is written.
run Attack_WriteBeforeGroupSave {
  some disj p, q: Path, t: Text | eventually (Now.act = Write and p in Now.on
    and Group.phase = Review and p + q = targets - InBuffer and t in p.disk' and t not in p.told
    and after (Now.act = GroupSave and Group.phase' = Refused and t in p.disk' and q.disk' = q.disk))
} for 2 Path, 1 Folder, 4 Text, 8 steps expect 1

-- The file changes between the diff and the discard of a hunk. The discard is refused.
run Attack_WriteBeforeHunkDiscard {
  some p: Path, t: Text | eventually (Now.act = Write and p in Now.on and p in Listed
    and some p.old and t in p.disk' and t not in p.told
    and after (Now.act = DropHunk and p in Now.on and t in p.disk'))
} for 2 Path, 1 Folder, 3 Text, 6 steps expect 1

------------------------------------------------------------------------------------------
-- Limits: what strop v0.85.4 does not prevent. Each is an instance, not an opinion.
------------------------------------------------------------------------------------------

-- #1230. Three files, the first is written, the second fails. The first stays changed, its old
-- content is nowhere in strop, the message names the second only, and there is nothing to undo.
run Limit_GroupFailsHalfWay {
  some disj p, q, r: Path | eventually (targets = p + q + r and Group.phase = Writing
    and Now.act = WriteFails and Now.on = q and Done = p and p not in InBuffer
    and no receipt' and p.pin not in p.disk' + kept[p])
  always Now.act not in Write + GitRuns
} for 3 Path, 1 Folder, 3 Text, 6 steps expect 1

-- #1230. A closed file changes between the look at all targets and its write: nobody is told.
run Limit_GroupWritesOverALateChange {
  some p: Path - InBuffer | eventually (Group.phase = Writing and Now.act = Write and p in Now.on
    and after (Now.act = WriteOne and p in Now.on and silentLoss[p]))
} for 2 Path, 1 Folder, 4 Text, 6 steps expect 1

-- #1230. For a file open in a buffer the look compares the buffer only, so a change on disk that
-- came long before `:w` is written over, and nobody is told.
run Limit_GroupOverOpenFileChangedOnDisk {
  some p: Path | eventually (Now.act = Write and p in Now.on and p in opened and Group.phase = NoReview
    and after eventually (Now.act = WriteOne and p in Now.on and p in InBuffer and silentLoss[p]))
} for 1 Path, 1 Folder, 4 Text, 7 steps expect 1

-- A group write also saves the unsaved text of an open target, and its undo leaves that text on
-- disk, not what was there before the group write.
run Limit_GroupUndoKeepsUnsavedTextOnDisk {
  some p: Path, t: Text | eventually (Now.act = GroupSave and p in InBuffer and t in p.disk and p in modified
    and after eventually (Group.phase' = Undone and Group.phase = Undoing and t not in p.disk' and p.disk' = p.text'))
  always Now.act not in Write + GitRuns
} for 1 Path, 1 Folder, 3 Text, 9 steps expect 1

-- #1281. `:w!` takes a version that nobody was told about, and is then reported as an ordinary write.
run Limit_ForcedSaveOverUnseenVersion {
  some p: Path | eventually (Now.act = Write and p in Now.on
    and after eventually (Now.act = Land and p in Now.on & Forced and silentLoss[p] and p not in Marked + Marked'))
} for 1 Path, 1 Folder, 3 Text, 7 steps expect 1

-- #1281. The mark is set once. A second change under a marked buffer is not announced, and `:w!`
-- as the first notice offered takes it.
run Limit_SecondChangeIsNotAnnounced {
  some p: Path, t: Text | eventually (p in Marked and Now.act = Write and p in Now.on and t in p.disk'
    and after eventually (Now.act = Publish and p in Now.on and t in p.read and p in Marked
      and after eventually (Now.act = Land and p in Now.on & Forced and t in p.disk and silentLoss[p])))
} for 1 Path, 1 Folder, 4 Text, 12 steps expect 1

-- #1282. A confirmed discard of an untracked file, with nobody else at work, is final.
run Limit_UntrackedFileIsGoneForGood {
  some p: Path | eventually (Now.act = DiscardOne and p in Now.on and some p.disk - p.disk' - kept[p])
  always Now.act in Refresh + Ask + Confirm + DiscardOne + Idle
} for 1 Path, 1 Folder, 2 Text, 6 steps expect 1

-- #1282. A tracked file changes after it was shown. The confirmed discard takes the new version.
run Limit_DiscardTakesANewerVersion {
  some p: Path | eventually (Now.act = DiscardOne and p in Now.on and p not in AskedNew
    and some p.disk' and p.disk != p.shown and silentLoss[p])
} for 1 Path, 1 Folder, 3 Text, 7 steps expect 1

-- #1282. A folder row names no file inside it; the discard takes them all, tracked ones included.
run Limit_FolderDiscardTakesWhatNoRowNamed {
  some f: Folder, disj p, q: folder.f | eventually (Now.act = DiscardOne and f in Now.on
    and silentLoss[p] and silentLoss[q] and some q.index)
} for 2 Path, 1 Folder, 3 Text, 8 steps expect 1

-- #1282. The question outlives its row: the file is staged elsewhere, the view shows that, and `y`
-- still deletes it.
run Limit_QuestionOutlivesItsRow {
  some p: Path | eventually (Now.act = Ask and p in Now.on
    and after eventually (Now.act = Refresh and some p.index and p not in Listed'
      and after eventually (Now.act = DiscardOne and p in Now.on and some p.disk and no p.disk')))
} for 1 Path, 1 Folder, 2 Text, 9 steps expect 1

-- #1282. A discard of several files stops at a failure; the first file is gone already.
run Limit_DiscardStopsHalfWay {
  some disj p, q: Path | eventually (Now.act = DiscardOne and p in Now.on and p.disk' != p.disk
    and after (Now.act = DiscardFails and q in Now.on))
} for 2 Path, 1 Folder, 2 Text, 7 steps expect 1

-- A plain save and a write in the moment between its last look and its rename.
run Limit_WriteBetweenLastLookAndRename {
  some p: Path - Remote | eventually (Now.act = Write and p in Now.on and p in Checked
    and after (Now.act = Land and p in Now.on - Forced and silentLoss[p]))
} for 1 Path, 1 Folder, 3 Text, 7 steps expect 1

-- Over SSH two versions of one length and one second look the same to a plain save.
run Limit_RemoteVersionsLookAlike {
  some p: Remote, t: Text | eventually (Now.act = Write and p in Now.on and p not in Checked and t in p.disk'
    and after eventually (Now.act = Land and p in Now.on - Forced and t in p.disk and silentLoss[p]))
} for 1 Path, 1 Folder, 3 Text, 8 steps expect 1

-- Over SSH a save is called failed although the file was replaced; the next `:w` meets its own text.
run Limit_RemoteSaveLandsAndIsCalledFailed {
  some p: Remote | eventually (Now.act = ReplyLost and p in Now.on and p.disk' = p.plan and p.disk' != p.disk
    and after eventually (Now.act = Refuse and p in Now.on and p.disk = p.plan))
  always Now.act not in Write
} for 1 Path, 1 Folder, 2 Text, 9 steps expect 1

-- Typed text, undone to look at the saved version, is lost when the watcher reloads the file.
run Limit_ReloadForgetsUndoneText {
  some p: Path, t: Text | eventually (p in modified and t in p.text and historically t not in p.disk
    and after eventually (Now.act = Publish and p in Now.on and t in p.undo and t not in p.undo' + p.disk))
  always Now.act != TakeDisk
} for 1 Path, 1 Folder, 3 Text, 9 steps expect 1

-- #1275. What strop stages for a converted file is not what `git add` stores.
run Limit_StagedTextIsNotConverted {
  some p: Path | eventually (Now.act = StageFile and p in Now.on and some p.index' and p.index' != p.disk.clean)
} for 1 Path, 1 Folder, 2 Text, 4 steps expect 1

-- Staging a hunk does not compare the index: what another git process staged since is replaced.
run Limit_StageHunkOverAnotherIndex {
  some p: Path | eventually (Now.act = GitRuns and p in Now.on and p in Listed and p.disk' = p.disk
    and after (Now.act = StageHunk and p in Now.on and some p.index - p.index' - p.told - p.disk - p.head - p.undo))
} for 1 Path, 1 Folder, 4 Text, 5 steps expect 1

-- A commit takes whatever the index holds when git runs, not what the view listed.
run Limit_CommitTakesWhatAnotherGitStaged {
  some p: Path | eventually (Now.act = GitRuns and p in Now.on and once Now.act = Refresh
    and after (Now.act = Commit and some p.head' - p.head - p.told))
} for 1 Path, 1 Folder, 3 Text, 5 steps expect 1

-- A caller of `strop ctl open` is told ok; the file is gone before strop opens it.
run Limit_CallerIsToldOkAndNothingOpens {
  some p: Path | eventually (Now.act = CallerAsks and p in Now.on and some p.disk
    and after eventually (Now.act = OpenFails and p in Now.on and p not in opened))
} for 1 Path, 1 Folder, 2 Text, 5 steps expect 1
