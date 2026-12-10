---------------------------- MODULE Tickets ----------------------------
(***************************************************************************)
(* The scheduler's ticket table (docs/specs/scheduler.md, "The life of a   *)
(* ticket"; SCHED-1 to SCHED-4): the reducer issues tickets, jobs run and  *)
(* produce one outcome each, the outcomes are applied one at a time, and   *)
(* meanwhile documents are edited (the revision moves) and closed, and the *)
(* session shuts down.                                                     *)
(*                                                                         *)
(* A ticket has a scope (Session, Document d, Revision d r) and a class    *)
(* (Read, Write). It is in the table from its issue until its end is       *)
(* applied, and ends exactly once as finished, rejected or cancelled.      *)
(*                                                                         *)
(* Abstractions: a job's payload and a handler's work are nothing; a       *)
(* document is its liveness and its revision (a reopened file is another   *)
(* document, so a closed one stays closed); the 30 s shutdown deadline is  *)
(* not modelled (the property is that shutdown ends when every job ends);  *)
(* outcomes wait in an unordered set, which includes every order the real  *)
(* channel can deliver. SCHED-5 (a queued request before any completion)   *)
(* only delays Apply, so it is not modelled.                               *)
(*                                                                         *)
(* Mutants: a configuration under models/mutants sets `Mut` to switch one  *)
(* rule to a plausible bug; TLC must reject it (models/check.sh).          *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, Sequences

CONSTANTS
    Docs,                   \* document ids
    MaxRev,                 \* revisions are 0..MaxRev
    MaxTickets,             \* tickets that may be issued (identifiers are never reused)
    Targets,                \* analysis targets (empty: no admission; then plain tickets are issued)
    MaxWin,                 \* the windows a target's view can ask for: 1..MaxWin
    MaxMoves,               \* how often the view moves
    Streams,                \* whether stream tickets are issued (a job that emits chunks, then finishes)
    MaxChunks,              \* chunks a stream job may emit
    Ranks,                  \* whether a picker's rank actor runs (#499 2c: submit, cancel_pending, retire)
    Mut                     \* "None", or the mutant's name

Ids == 1..MaxTickets
Classes == {"Read", "Write"}
SessionScope == [k |-> "S", d |-> 0, r |-> 0]
Scopes == {SessionScope} \cup {[k |-> "D", d |-> d, r |-> 0] : d \in Docs}
          \cup {[k |-> "R", d |-> d, r |-> r] : d \in Docs, r \in 0..MaxRev}
Outcomes == {"Success", "Failed", "Cancelled"}

VARIABLES
    live, rev,              \* the documents
    next,                   \* the next ticket identifier
    tscope, tclass,         \* what each issued ticket asked for
    inTable,                \* tickets whose end is not yet applied
    cancelled,              \* tickets the reducer cancelled (Cancel, or Finish for a Read)
    running,                \* tickets whose job has not produced its outcome
    inbox,                  \* outcomes produced and not yet applied: <<id, outcome>>
    produced,               \* the outcome each job produced
    endcount, endkind,      \* how often and how each ticket ended
    held,                   \* whether the scope held when the end was applied
    phase,                  \* "run", "begun" (finish was called), "done"
    want, shown,            \* per target: the window the view needs, the window last answered
    dirty,                  \* per target: a preparation is owed (the view stamp changed)
    deferred,               \* per target: a preparation found its slot busy with another window
    slot, twin,             \* per target: the ticket in flight (0 if none); per ticket: its window
    moves,                  \* how often the view has moved
    tstream,                \* tickets that are streams
    emitted,                \* chunks a stream's job has emitted
    chunkbox,               \* chunks emitted and not yet applied or dropped: <<id, n>>
    badChunk,               \* a chunk was applied to a ticket that was cancelled
    trank,                  \* tickets that are rank requests
    rcur,                   \* the rank ticket the reducer is waiting on (0 none)
    rqueue,                 \* the actor's mailbox: a request id, or 0 for Retire
    rrun,                   \* the request the actor is ranking (0 none)
    rlatest,                \* the request whose pass is not revoked (0 none)
    ractor,                 \* "live", "retired" (Retire sent), "stopped"
    rinbox,                 \* Completed events not yet applied: <<id, outcome>>
    rsup,                   \* requests the reducer superseded (newer submit, cancel_pending) or orphaned (retire)
    rinst,                  \* requests whose result the picker installed
    rdrop                   \* late Completed events dropped

av == <<want, shown, dirty, deferred, slot, twin, moves>>
sv == <<tstream, emitted, chunkbox, badChunk>>
rv == <<trank, rcur, rqueue, rrun, rlatest, ractor, rinbox, rsup, rinst, rdrop>>

vars == <<av, sv, rv, rv, live, rev, next, tscope, tclass, inTable, cancelled, running, inbox, produced,
          endcount, endkind, held, phase>>

Holds(s) ==
    CASE s.k = "S" -> TRUE
      [] s.k = "D" -> live[s.d]
      [] s.k = "R" -> live[s.d] /\ rev[s.d] = s.r

TypeOK ==
    /\ live \in [Docs -> BOOLEAN] /\ rev \in [Docs -> 0..MaxRev]
    /\ next \in 1..(MaxTickets + 1)
    /\ inTable \subseteq Ids /\ cancelled \subseteq Ids /\ running \subseteq Ids
    /\ inbox \subseteq Ids \times Outcomes
    /\ phase \in {"run", "begun", "done"}
    /\ want \in [Targets -> 1..MaxWin] /\ shown \in [Targets -> 0..MaxWin]
    /\ slot \in [Targets -> 0..MaxTickets]
    /\ tstream \subseteq Ids /\ chunkbox \subseteq Ids \times (1..MaxChunks)
    /\ trank \subseteq Ids /\ rcur \in 0..MaxTickets /\ rrun \in 0..MaxTickets
    /\ rqueue \in Seq(0..MaxTickets) /\ Len(rqueue) <= MaxTickets + 1
    /\ ractor \in {"live", "retired", "stopped"} /\ rinbox \subseteq Ids \times {"Success", "Cancelled"}

Init ==
    /\ live = [d \in Docs |-> TRUE] /\ rev = [d \in Docs |-> 0]
    /\ next = 1
    /\ tscope = [i \in Ids |-> SessionScope] /\ tclass = [i \in Ids |-> "Read"]
    /\ inTable = {} /\ cancelled = {} /\ running = {} /\ inbox = {}
    /\ produced = [i \in Ids |-> "none"]
    /\ endcount = [i \in Ids |-> 0] /\ endkind = [i \in Ids |-> "none"]
    /\ held = [i \in Ids |-> FALSE]
    /\ phase = "run"
    /\ want = [t \in Targets |-> 1] /\ shown = [t \in Targets |-> 0]
    /\ dirty = [t \in Targets |-> TRUE] /\ deferred = [t \in Targets |-> FALSE]
    /\ slot = [t \in Targets |-> 0] /\ twin = [i \in Ids |-> 0] /\ moves = 0
    /\ tstream = {} /\ emitted = [i \in Ids |-> 0] /\ chunkbox = {} /\ badChunk = FALSE
    /\ trank = {} /\ rcur = 0 /\ rqueue = <<>> /\ rrun = 0 /\ rlatest = 0 /\ ractor = "live"
    /\ rinbox = {} /\ rsup = {} /\ rinst = {} /\ rdrop = 0

(* ------------------------------------------------------------ the reducer *)
\* Issue: the scope is what holds now. After finish only a Write is issued.
Issue(sc, cl) ==
    /\ Targets = {}          \* with targets, tickets come from admission
    /\ phase # "done" /\ next <= MaxTickets
    /\ cl = "Write" \/ phase = "run"
    /\ Holds(sc)
    /\ tscope' = [tscope EXCEPT ![next] = sc] /\ tclass' = [tclass EXCEPT ![next] = cl]
    /\ inTable' = inTable \cup {next} /\ running' = running \cup {next}
    /\ next' = next + 1
    /\ UNCHANGED <<av, sv, rv, live, rev, cancelled, inbox, produced, endcount, endkind, held, phase>>

RecordEnd(id, kind) ==
    /\ endcount' = [endcount EXCEPT ![id] = @ + 1]
    /\ endkind' = [endkind EXCEPT ![id] = kind]
    /\ held' = [held EXCEPT ![id] = Holds(tscope[id])]

\* The reducer cancels a ticket (a family that keeps one request per slot does this when it
\* issues the new one). The cancel is delivered to the job; the end is the outcome's.
Cancel(id) ==
    /\ id \in inTable /\ id \notin cancelled /\ id \notin trank
    /\ \A t \in Targets : slot[t] # id     \* an analysis ticket is replaced by admission, never cancelled
    /\ cancelled' = cancelled \cup {id}
    /\ IF Mut = "CancelEnds"      \* mutant: the cancel itself ends the ticket
       THEN /\ inTable' = inTable \ {id} /\ RecordEnd(id, "cancelled")
       ELSE UNCHANGED <<av, sv, rv, inTable, endcount, endkind, held>>
    /\ UNCHANGED <<av, sv, rv, live, rev, next, tscope, tclass, running, inbox, produced, phase>>

Edit(d) ==
    /\ live[d] /\ rev[d] < MaxRev
    /\ rev' = [rev EXCEPT ![d] = @ + 1]
    /\ UNCHANGED <<av, sv, rv, live, next, tscope, tclass, inTable, cancelled, running, inbox, produced,
                   endcount, endkind, held, phase>>

Close(d) ==
    /\ live[d]
    /\ live' = [live EXCEPT ![d] = FALSE]
    /\ UNCHANGED <<av, sv, rv, rev, next, tscope, tclass, inTable, cancelled, running, inbox, produced,
                   endcount, endkind, held, phase>>

\* Finish: every Read ticket is cancelled (Shutdown), every Write is left running.
Finish ==
    /\ phase = "run"
    /\ phase' = "begun"
    /\ cancelled' = cancelled \cup {i \in inTable : tclass[i] = "Read" \/ Mut = "FinishCancelsWrite"}
    /\ UNCHANGED <<av, sv, rv, live, rev, next, tscope, tclass, inTable, running, inbox, produced, endcount,
                   endkind, held>>

(* ------------------------------------------------------------- the jobs *)
\* A job ends with one outcome. Cancelled only when its handle was cancelled; a cancelled job
\* may still finish first.
Produce(id, o) ==
    /\ id \in running
    /\ o \in {"Success", "Failed"} \cup (IF id \in cancelled THEN {"Cancelled"} ELSE {})
    /\ running' = running \ {id}
    /\ inbox' = inbox \cup {<<id, o>>}
    /\ produced' = [produced EXCEPT ![id] = o]
    /\ UNCHANGED <<av, sv, rv, live, rev, next, tscope, tclass, inTable, cancelled, endcount, endkind, held, phase>>

(* -------------------------------------------------- applying an outcome *)
EndKind(id, o) ==
    LET read == tclass[id] = "Read"
        sc == tscope[id]
        scopeHolds == IF Mut = "ReadIgnoresRevision" /\ sc.k = "R" THEN live[sc.d] ELSE Holds(sc)
    IN IF o = "Cancelled" THEN "cancelled"
       ELSE IF read /\ id \in cancelled THEN "cancelled"
       ELSE IF read THEN (IF scopeHolds THEN "finished" ELSE "rejected")
       ELSE IF Mut = "RejectWriteOnClose" /\ ~Holds(sc) THEN "rejected"
       ELSE IF Mut = "FinishCancelsWrite" /\ id \in cancelled THEN "cancelled"
       ELSE "finished"

\* The slot's ticket ended: the slot is free, the answered window is the ticket's (a cancelled
\* ticket answers nothing), and a preparation that had to wait is owed again (the stamp reset).
Landed(id, o) ==
    IF \E t \in Targets : slot[t] = id
    THEN LET t == CHOOSE u \in Targets : slot[u] = id IN
         /\ slot' = [slot EXCEPT ![t] = 0]
         /\ shown' = [shown EXCEPT ![t] = IF o = "Cancelled" THEN @ ELSE twin[id]]
         /\ dirty' = [dirty EXCEPT ![t] = @ \/ deferred[t]]
         /\ deferred' = [deferred EXCEPT ![t] = FALSE]
         /\ want' = want
    ELSE UNCHANGED <<want, shown, dirty, deferred, slot>>

Apply(id, o) ==
    /\ <<id, o>> \in inbox
    /\ id \in inTable \/ Mut = "CancelEnds"     \* a completion for a ticket not in the table is dropped
    /\ inbox' = inbox \ {<<id, o>>}
    /\ IF Mut = "DropCancelledOutcome" /\ o = "Cancelled"
       THEN UNCHANGED <<inTable, endcount, endkind, held>>     \* mutant: the end is never applied
       ELSE /\ inTable' = inTable \ {id} /\ RecordEnd(id, EndKind(id, o))
    /\ Landed(id, o)
    /\ UNCHANGED <<sv, rv, live, rev, next, tscope, tclass, cancelled, running, produced, phase, twin, moves>>

\* Shutdown ends when the table is empty.
Done ==
    /\ phase = "begun" /\ inTable = {}
    /\ phase' = "done"
    /\ UNCHANGED <<av, sv, rv, live, rev, next, tscope, tclass, inTable, cancelled, running, inbox, produced,
                   endcount, endkind, held>>

(* ------------------------------------------------------------ admission *)
\* The view moves to another window: the view stamp changes, so a preparation is owed.
View(t, w) ==
    /\ phase = "run" /\ moves < MaxMoves /\ w # want[t]
    /\ want' = [want EXCEPT ![t] = w] /\ dirty' = [dirty EXCEPT ![t] = TRUE]
    /\ moves' = moves + 1
    /\ UNCHANGED <<sv, rv, live, rev, next, tscope, tclass, inTable, cancelled, running, inbox, produced,
                   endcount, endkind, held, phase, shown, deferred, slot, twin>>

\* The preparation (it runs only when the stamp changed): an idle slot is asked for the window
\* wanted; a busy slot with another window defers it, to be asked again when the pending result
\* lands. Mutant DropDeferral forgets it: the stamp is already taken, so it is never asked.
Prepare(t) ==
    /\ phase = "run" /\ dirty[t]
    /\ dirty' = [dirty EXCEPT ![t] = FALSE]
    /\ IF slot[t] = 0
       THEN IF want[t] # shown[t] /\ next <= MaxTickets
            THEN /\ tscope' = [tscope EXCEPT ![next] = SessionScope]
                 /\ tclass' = [tclass EXCEPT ![next] = "Read"]
                 /\ inTable' = inTable \cup {next} /\ running' = running \cup {next}
                 /\ slot' = [slot EXCEPT ![t] = next] /\ twin' = [twin EXCEPT ![next] = want[t]]
                 /\ next' = next + 1
            ELSE UNCHANGED <<tscope, tclass, inTable, running, slot, twin, next>>
       ELSE /\ deferred' = [deferred EXCEPT ![t] = @ \/ (twin[slot[t]] # want[t] /\ Mut # "DropDeferral")]
            /\ UNCHANGED <<tscope, tclass, inTable, running, slot, twin, next>>
    /\ IF slot[t] = 0 THEN UNCHANGED deferred ELSE TRUE
    /\ UNCHANGED <<sv, rv, live, rev, cancelled, inbox, produced, endcount, endkind, held, phase, want,
                   shown, moves>>

(* --------------------------------------------------------------- streams *)
\* A stream ticket (a search, a rank, a reclaim): its job emits chunks, then one Finished
\* (the outcome). The ticket ends only on Finished; a chunk of a ticket that is not open, or
\* that was cancelled, is dropped.
IssueStream ==
    /\ Streams /\ Targets = {}
    /\ phase = "run" /\ next <= MaxTickets
    /\ tscope' = [tscope EXCEPT ![next] = SessionScope] /\ tclass' = [tclass EXCEPT ![next] = "Read"]
    /\ inTable' = inTable \cup {next} /\ running' = running \cup {next}
    /\ tstream' = tstream \cup {next}
    /\ next' = next + 1
    /\ UNCHANGED <<av, rv, live, rev, cancelled, inbox, produced, endcount, endkind, held, phase,
                   emitted, chunkbox, badChunk>>

Emit(id) ==
    /\ id \in tstream /\ id \in running /\ emitted[id] < MaxChunks
    /\ emitted' = [emitted EXCEPT ![id] = @ + 1]
    /\ chunkbox' = chunkbox \cup {<<id, emitted[id] + 1>>}
    /\ UNCHANGED <<av, rv, live, rev, next, tscope, tclass, inTable, cancelled, running, inbox,
                   produced, endcount, endkind, held, phase, tstream, badChunk>>

\* The reducer takes a chunk: applied only to an open, uncancelled ticket. Mutant
\* ChunkAfterCancel applies it to a cancelled one; EndOnFirstChunk ends the ticket on it.
ApplyChunk(id, n) ==
    /\ <<id, n>> \in chunkbox
    /\ chunkbox' = chunkbox \ {<<id, n>>}
    /\ LET applies == IF Mut = "ChunkAfterCancel" THEN id \in inTable
                       ELSE id \in inTable /\ id \notin cancelled
       IN /\ badChunk' = (badChunk \/ (applies /\ id \in cancelled))
          /\ IF Mut = "EndOnFirstChunk" /\ applies
             THEN /\ inTable' = inTable \ {id} /\ RecordEnd(id, "finished")
             ELSE UNCHANGED <<inTable, endcount, endkind, held>>
    /\ UNCHANGED <<av, rv, live, rev, next, tscope, tclass, cancelled, running, inbox, produced,
                   phase, tstream, emitted>>


(* ------------------------------------------------------------ rank lane *)
\* A picker's rank actor (#499 2c part 2). The reducer submits rank requests; a newer submit or
\* cancel_pending revokes the pass in flight and retire orphans the pending request, but none of
\* them ends a ticket: the actor posts exactly one Completed for every request it accepted, and
\* the table ends the ticket on it. The actor takes its mailbox head: a request with another
\* behind it is emitted Cancelled, a request alone is ranked (Success, or Cancelled if it noticed
\* a revocation), Retire stops the actor, which then holds nothing. The picker installs a result
\* only for the request it is still waiting on and has not superseded.
RankOthers ==
    UNCHANGED <<av, sv, live, rev, cancelled, running, inbox, produced, phase>>

RankSubmit ==
    /\ Ranks /\ phase = "run" /\ ractor = "live" /\ next <= MaxTickets
    /\ tscope' = [tscope EXCEPT ![next] = SessionScope] /\ tclass' = [tclass EXCEPT ![next] = "Read"]
    /\ inTable' = inTable \cup {next} /\ trank' = trank \cup {next}
    /\ rsup' = rsup \cup (IF rcur # 0 THEN {rcur} ELSE {})
    /\ rcur' = next /\ rlatest' = next
    /\ rqueue' = Append(rqueue, next) /\ next' = next + 1
    /\ RankOthers
    /\ UNCHANGED <<endcount, endkind, held, rrun, ractor, rinbox, rinst, rdrop>>

\* cancel_pending: the running pass is revoked; the pending request stays pending, superseded.
RankCancelPending ==
    /\ Ranks /\ ractor = "live" /\ rcur # 0
    /\ rlatest' = 0 /\ rsup' = rsup \cup {rcur}
    /\ RankOthers
    /\ UNCHANGED <<next, tscope, tclass, inTable, endcount, endkind, held, trank, rcur, rqueue, rrun,
                   ractor, rinbox, rinst, rdrop>>

\* retire: the picker is gone; its pending request is orphaned, the actor gets Retire.
RankRetire ==
    /\ Ranks /\ ractor = "live"
    /\ rsup' = rsup \cup (IF rcur # 0 THEN {rcur} ELSE {})
    /\ rcur' = 0 /\ ractor' = "retired" /\ rqueue' = Append(rqueue, 0)
    /\ RankOthers
    /\ UNCHANGED <<next, tscope, tclass, inTable, endcount, endkind, held, trank, rrun, rlatest, rinbox,
                   rinst, rdrop>>

\* The actor takes its mailbox head while it ranks nothing. Mutant RankDrainLoses drops a
\* superseded request without a Completed; RankRetireLosesWork does so when Retire is next.
RankTake ==
    /\ Ranks /\ ractor # "stopped" /\ rrun = 0 /\ rqueue # <<>>
    /\ LET h == Head(rqueue) t == Tail(rqueue) IN
       IF h = 0
       THEN /\ ractor' = "stopped" /\ rqueue' = t
            /\ UNCHANGED <<rrun, rinbox>>
       ELSE IF t # <<>>
            THEN /\ rinbox' = IF Mut = "RankDrainLoses" \/ (Mut = "RankRetireLosesWork" /\ Head(t) = 0)
                              THEN rinbox ELSE rinbox \cup {<<h, "Cancelled">>}
                 /\ rqueue' = t
                 /\ UNCHANGED <<rrun, ractor>>
            ELSE /\ rrun' = h /\ rqueue' = t
                 /\ UNCHANGED <<rinbox, ractor>>
    /\ RankOthers
    /\ UNCHANGED <<next, tscope, tclass, inTable, endcount, endkind, held, trank, rcur, rlatest, rsup,
                   rinst, rdrop>>

\* Mutant RankStopsMidPass: Retire is acted on while a pass runs, which is abandoned.
RankStopMidPass ==
    /\ Ranks /\ Mut = "RankStopsMidPass" /\ ractor = "retired" /\ rrun # 0
    /\ Head(rqueue) = 0
    /\ ractor' = "stopped" /\ rqueue' = Tail(rqueue)
    /\ RankOthers
    /\ UNCHANGED <<next, tscope, tclass, inTable, endcount, endkind, held, trank, rcur, rrun, rlatest, rinbox,
                   rsup, rinst, rdrop>>

\* The pass ends: Success, or Cancelled when it noticed the revocation (it may finish first).
RankDone(o) ==
    /\ Ranks /\ rrun # 0
    /\ o \in IF rlatest = rrun THEN {"Success"} ELSE {"Success", "Cancelled"}
    /\ rinbox' = rinbox \cup {<<rrun, o>>} /\ rrun' = 0
    /\ RankOthers
    /\ UNCHANGED <<next, tscope, tclass, inTable, endcount, endkind, held, trank, rcur, rqueue, rlatest, ractor,
                   rsup, rinst, rdrop>>

\* The table ends the ticket on its Completed; one not in the table is dropped and counted. The
\* picker installs a Success only for the request it still waits on, unless superseded (mutant
\* RankSupersedeInstalls installs it anyway).
RankApply(id, o) ==
    /\ <<id, o>> \in rinbox
    /\ rinbox' = rinbox \ {<<id, o>>}
    /\ IF id \in inTable
       THEN /\ inTable' = inTable \ {id}
            /\ RecordEnd(id, IF o = "Success" THEN "finished" ELSE "cancelled")
            /\ UNCHANGED rdrop
       ELSE /\ rdrop' = rdrop + 1
            /\ UNCHANGED <<inTable, endcount, endkind, held>>
    /\ rinst' = IF o = "Success" /\ id = rcur /\ (id \notin rsup \/ Mut = "RankSupersedeInstalls")
                THEN rinst \cup {id} ELSE rinst
    /\ rcur' = IF rcur = id THEN 0 ELSE rcur
    /\ RankOthers
    /\ UNCHANGED <<next, tscope, tclass, trank, rqueue, rrun, rlatest, ractor, rsup>>

Quiet == phase = "done" /\ UNCHANGED vars

Next ==
    \/ \E sc \in Scopes, cl \in Classes : Issue(sc, cl)
    \/ \E id \in Ids : Cancel(id)
    \/ \E d \in Docs : Edit(d) \/ Close(d)
    \/ \E t \in Targets : Prepare(t) \/ (\E w \in 1..MaxWin : View(t, w))
    \/ IssueStream
    \/ \E id \in Ids : Emit(id) \/ (\E n \in 1..MaxChunks : ApplyChunk(id, n))
    \/ RankSubmit \/ RankCancelPending \/ RankRetire \/ RankTake \/ RankStopMidPass
    \/ \E o \in {"Success", "Cancelled"} : RankDone(o)
    \/ \E id \in Ids, o \in {"Success", "Cancelled"} : RankApply(id, o)
    \/ Finish
    \/ \E id \in Ids, o \in Outcomes : Produce(id, o) \/ Apply(id, o)
    \/ Done
    \/ Quiet

\* Fairness: jobs run to their outcome and outcomes are applied. The environment (issue,
\* cancel, edit, close, finish) is not fair.
Fair ==
    /\ \A id \in Ids : WF_vars(\E o \in Outcomes : Produce(id, o))
    /\ \A id \in Ids : WF_vars(\E o \in Outcomes : Apply(id, o))
    /\ \A t \in Targets : WF_vars(Prepare(t))
    /\ WF_vars(RankTake)
    /\ WF_vars(\E o \in {"Success", "Cancelled"} : RankDone(o))
    /\ \A id \in Ids : WF_vars(\E o \in {"Success", "Cancelled"} : RankApply(id, o))
    /\ WF_vars(Done)

SafetySpec == Init /\ [][Next]_vars
Spec == SafetySpec /\ Fair

(* ------------------------------------------------------------ properties *)
\* SCHED-1: every ticket ends exactly once. A ticket in the table has not ended.
ExactlyOnce ==
    \A id \in Ids : endcount[id] <= 1 /\ (id \in inTable => endcount[id] = 0)

\* SCHED-2: a Read result is applied only if its scope still holds.
ReadScopeHolds ==
    \A id \in Ids : (tclass[id] = "Read" /\ endkind[id] = "finished") => held[id]

\* SCHED-3: a Write is never rejected, and the outcome of a write that ran is never dropped.
WritesNeverRejected == \A id \in Ids : tclass[id] = "Write" => endkind[id] # "rejected"
NoLostWrite ==
    \A id \in Ids : (tclass[id] = "Write" /\ produced[id] \in {"Success", "Failed"}
                     /\ endcount[id] > 0) => endkind[id] = "finished"

\* SCHED-4: shutdown is done only when nothing is left.
ShutdownIsComplete == phase = "done" => inTable = {} /\ running = {} /\ inbox = {}

\* SCHED-1 and SCHED-4 under fair jobs: every launched job ends, and shutdown ends.
EveryTicketEnds == \A id \in Ids : (id \in inTable) ~> (id \notin inTable)
ShutdownTerminates == (phase = "begun") ~> (phase = "done")

\* Admission (#672): an idle slot never keeps a window it was not asked for without a preparation
\* owed. (A slot with a ticket in flight keeps its deferral for when it lands.)
NoStrandedWant ==
    \A t \in Targets : (phase = "run" /\ slot[t] = 0 /\ want[t] # shown[t] /\ next <= MaxTickets)
                        => dirty[t]

\* Under fair preparation and jobs, the window wanted is eventually answered.
AdmissionConverges ==
    \A t \in Targets : (phase = "run" /\ want[t] # shown[t] /\ next <= MaxTickets)
        ~> (want[t] = shown[t] \/ phase # "run" \/ next > MaxTickets)

\* Streams (#499 step 2b): no chunk is applied to a ticket that was cancelled; a stream ends only
\* with its Finished outcome; a cancelled stream ends.
NoChunkAfterCancel == ~badChunk
StreamEndsOnFinished == \A id \in tstream : endcount[id] > 0 => produced[id] # "none"
CancelLeadsToFinished == \A id \in Ids : (id \in tstream /\ id \in cancelled) ~> (id \notin inTable)

\* Rank lane (#499 2c part 2): a request that was revoked, superseded or orphaned never has its result
\* installed (a late Completed for it ends its ticket and nothing else); Stopped leaves the actor
\* empty; every ticket ends (the actor posts one Completed per request) and, with no more
\* issuing, the table, the mailbox and the actor drain.
NoSupersededInstall == rinst \cap rsup = {}
StoppedIsEmpty == ractor = "stopped" => rqueue = <<>> /\ rrun = 0
RankDrains == <>[](inTable = {} /\ rinbox = {} /\ rqueue = <<>> /\ rrun = 0)

=============================================================================
