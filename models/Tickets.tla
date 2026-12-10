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
EXTENDS Naturals, FiniteSets

CONSTANTS
    Docs,                   \* document ids
    MaxRev,                 \* revisions are 0..MaxRev
    MaxTickets,             \* tickets that may be issued (identifiers are never reused)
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
    phase                   \* "run", "begun" (finish was called), "done"

vars == <<live, rev, next, tscope, tclass, inTable, cancelled, running, inbox, produced,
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

Init ==
    /\ live = [d \in Docs |-> TRUE] /\ rev = [d \in Docs |-> 0]
    /\ next = 1
    /\ tscope = [i \in Ids |-> SessionScope] /\ tclass = [i \in Ids |-> "Read"]
    /\ inTable = {} /\ cancelled = {} /\ running = {} /\ inbox = {}
    /\ produced = [i \in Ids |-> "none"]
    /\ endcount = [i \in Ids |-> 0] /\ endkind = [i \in Ids |-> "none"]
    /\ held = [i \in Ids |-> FALSE]
    /\ phase = "run"

(* ------------------------------------------------------------ the reducer *)
\* Issue: the scope is what holds now. After finish only a Write is issued.
Issue(sc, cl) ==
    /\ phase # "done" /\ next <= MaxTickets
    /\ cl = "Write" \/ phase = "run"
    /\ Holds(sc)
    /\ tscope' = [tscope EXCEPT ![next] = sc] /\ tclass' = [tclass EXCEPT ![next] = cl]
    /\ inTable' = inTable \cup {next} /\ running' = running \cup {next}
    /\ next' = next + 1
    /\ UNCHANGED <<live, rev, cancelled, inbox, produced, endcount, endkind, held, phase>>

RecordEnd(id, kind) ==
    /\ endcount' = [endcount EXCEPT ![id] = @ + 1]
    /\ endkind' = [endkind EXCEPT ![id] = kind]
    /\ held' = [held EXCEPT ![id] = Holds(tscope[id])]

\* The reducer cancels a ticket (a family that keeps one request per slot does this when it
\* issues the new one). The cancel is delivered to the job; the end is the outcome's.
Cancel(id) ==
    /\ id \in inTable /\ id \notin cancelled
    /\ cancelled' = cancelled \cup {id}
    /\ IF Mut = "CancelEnds"      \* mutant: the cancel itself ends the ticket
       THEN /\ inTable' = inTable \ {id} /\ RecordEnd(id, "cancelled")
       ELSE UNCHANGED <<inTable, endcount, endkind, held>>
    /\ UNCHANGED <<live, rev, next, tscope, tclass, running, inbox, produced, phase>>

Edit(d) ==
    /\ live[d] /\ rev[d] < MaxRev
    /\ rev' = [rev EXCEPT ![d] = @ + 1]
    /\ UNCHANGED <<live, next, tscope, tclass, inTable, cancelled, running, inbox, produced,
                   endcount, endkind, held, phase>>

Close(d) ==
    /\ live[d]
    /\ live' = [live EXCEPT ![d] = FALSE]
    /\ UNCHANGED <<rev, next, tscope, tclass, inTable, cancelled, running, inbox, produced,
                   endcount, endkind, held, phase>>

\* Finish: every Read ticket is cancelled (Shutdown), every Write is left running.
Finish ==
    /\ phase = "run"
    /\ phase' = "begun"
    /\ cancelled' = cancelled \cup {i \in inTable : tclass[i] = "Read" \/ Mut = "FinishCancelsWrite"}
    /\ UNCHANGED <<live, rev, next, tscope, tclass, inTable, running, inbox, produced, endcount,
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
    /\ UNCHANGED <<live, rev, next, tscope, tclass, inTable, cancelled, endcount, endkind, held, phase>>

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

Apply(id, o) ==
    /\ <<id, o>> \in inbox
    /\ id \in inTable \/ Mut = "CancelEnds"     \* a completion for a ticket not in the table is dropped
    /\ inbox' = inbox \ {<<id, o>>}
    /\ IF Mut = "DropCancelledOutcome" /\ o = "Cancelled"
       THEN UNCHANGED <<inTable, endcount, endkind, held>>     \* mutant: the end is never applied
       ELSE /\ inTable' = inTable \ {id} /\ RecordEnd(id, EndKind(id, o))
    /\ UNCHANGED <<live, rev, next, tscope, tclass, cancelled, running, produced, phase>>

\* Shutdown ends when the table is empty.
Done ==
    /\ phase = "begun" /\ inTable = {}
    /\ phase' = "done"
    /\ UNCHANGED <<live, rev, next, tscope, tclass, inTable, cancelled, running, inbox, produced,
                   endcount, endkind, held>>

Quiet == phase = "done" /\ UNCHANGED vars

Next ==
    \/ \E sc \in Scopes, cl \in Classes : Issue(sc, cl)
    \/ \E id \in Ids : Cancel(id)
    \/ \E d \in Docs : Edit(d) \/ Close(d)
    \/ Finish
    \/ \E id \in Ids, o \in Outcomes : Produce(id, o) \/ Apply(id, o)
    \/ Done
    \/ Quiet

\* Fairness: jobs run to their outcome and outcomes are applied. The environment (issue,
\* cancel, edit, close, finish) is not fair.
Fair ==
    /\ \A id \in Ids : WF_vars(\E o \in Outcomes : Produce(id, o))
    /\ \A id \in Ids : WF_vars(\E o \in Outcomes : Apply(id, o))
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
=======================================================================
