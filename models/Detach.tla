------------------------------ MODULE Detach ------------------------------
(***************************************************************************)
(* Detach and reattach (#405, docs/specs/bridge.md "Detach and reattach"   *)
(* and docs/specs/session.md SESS-12): a session server that outlives its  *)
(* clients, one client at a time.                                          *)
(*                                                                         *)
(* Modelled: connections that arrive one after another and may speak an   *)
(* incompatible protocol or lack the `detach` capability; a take-over      *)
(* (the new client displaces the attached one, which is told              *)
(* Bye(Detached)); the client's Detach, Close and vanishing; `:qa` and     *)
(* `strop session stop [--force]` as the only ways the session ends; an    *)
(* editor with unsaved changes, background completions, and one painted    *)
(* frame at a time that is full for a new client.                          *)
(*                                                                         *)
(* Abstractions: Bridge.tla owns the wire (Hello, frames in flight, pipes, *)
(* backpressure), so here a message is delivered whole and in order, a     *)
(* connection is its own inbox, and the editor is a few counters. A frame  *)
(* is the one fact "full or a diff". Crash and reboot (the session is      *)
(* gone, nothing is promised) and stale sockets are in the spec, not here. *)
(*                                                                         *)
(* Mutants: a configuration under models/mutants sets `Mut` to switch one  *)
(* transition to a plausible bug; TLC must reject it (models/check.sh).    *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    MaxConns,       \* connections that may arrive, in order
    MaxInputs,      \* edits, saves and :qa a client may type, over all connections
    MaxBg,          \* background completions (language server, terminal output)
    OkChoices,      \* a connection's Hello is compatible: a subset of {TRUE, FALSE}
    CapChoices,     \* the capability sets a client may name, e.g. {{}, {"detach"}}
    Mut             \* "None", or the mutant's name

Conns == 1..MaxConns
SrvCaps == {"detach"}

VARIABLES
    K,              \* per connection (below)
    nc,             \* connections created so far
    sess,           \* "running" | "ended"
    endedBy,        \* "none" | "qa" | "stop" | "force" | "disconnect"
    att,            \* the attached connection, 0 when detached
    need,           \* the picture changed since the last frame
    hadGrid,        \* some frame was ever sent (the server remembers a grid)
    fdet,           \* frames produced while detached
    stale,          \* an input of a connection that was not the attached one reached the editor
    ver, made,      \* edits in the buffer; edits ever made
    dirty,          \* unsaved changes
    bg, applied,    \* completions produced; completions applied
    inputs

vars == <<K, nc, sess, endedBy, att, need, hadGrid, fdet, stale, ver, made, dirty, bg, applied,
          inputs>>

NoConn == [st |-> "none",      \* client's view: none, pending (connected), open, closed
           ok |-> TRUE,        \* its Hello is compatible
           cap |-> {},         \* the capabilities it names
           neg |-> FALSE,      \* the server accepted it (negotiated)
           agreed |-> {},
           closed |-> FALSE,   \* the server closed its socket
           bye |-> "none",     \* the one Bye the server sent it
           inbox |-> <<>>,     \* what the client wrote, unread by the server
           by |-> 0,           \* the connection that took it over
           sentD |-> FALSE,    \* the client sent Detach
           gone |-> FALSE,     \* the client vanished
           fin |-> FALSE,      \* the client wrote its last message
           fr |-> <<>>,        \* frames sent to it: TRUE when full
           fullP |-> FALSE]    \* its first frame is still to come

Init ==
    /\ K = [c \in Conns |-> NoConn] /\ nc = 0
    /\ sess = "running" /\ endedBy = "none" /\ att = 0 /\ need = TRUE /\ hadGrid = FALSE
    /\ fdet = 0 /\ stale = FALSE
    /\ ver = 0 /\ made = 0 /\ dirty = FALSE /\ bg = 0 /\ applied = 0 /\ inputs = 0

Running == sess = "running"

(* --------------------------------------------------------- the end of a session *)
\* :qa, `session stop` and nothing else. Every client that is still attached is told Bye(Quit);
\* a connection that has not been accepted is closed.
EndK(Kin) ==
    [c \in Conns |-> LET k == Kin[c] IN
        [k EXCEPT !.st = IF k.st = "pending" THEN "closed" ELSE k.st,
                  !.bye = IF k.neg /\ ~k.closed /\ k.bye = "none" THEN "Quit" ELSE k.bye,
                  !.closed = k.closed \/ k.neg \/ k.st = "pending",
                  !.inbox = <<>>]]

End(Kin, by) ==
    /\ sess' = "ended" /\ endedBy' = by /\ att' = 0 /\ K' = EndK(Kin)

(* ------------------------------------------------------------ connections *)
Connect ==
    /\ Running /\ nc < MaxConns
    /\ \E okv \in OkChoices, cp \in CapChoices :
          K' = [K EXCEPT ![nc + 1].st = "pending", ![nc + 1].ok = okv, ![nc + 1].cap = cp]
    /\ nc' = nc + 1
    /\ UNCHANGED <<sess, endedBy, att, need, hadGrid, fdet, stale, ver, made, dirty, bg, applied,
                   inputs>>

\* The server displaces the attached connection `o` for `c`: Bye(Detached), then it closes it.
TakeOver(Kin, o, c) ==
    IF Mut = "TakeoverKeepsOld" THEN Kin
    ELSE [Kin EXCEPT
            ![o].bye = IF Mut = "TakeoverNoBye" THEN Kin[o].bye
                       ELSE IF Mut = "TakeoverWrongKind" THEN "Quit" ELSE "Detached",
            ![o].closed = TRUE,
            ![o].inbox = IF Mut = "StaleInput" THEN Kin[o].inbox ELSE <<>>,
            ![o].by = c]

\* An incompatible client is refused with Bye(Mismatch) and the attached client is left alone.
SrvAcceptRefuse ==
    /\ Running
    /\ \E c \in Conns :
          /\ K[c].st = "pending" /\ ~K[c].ok
          /\ LET K1 == [K EXCEPT ![c].bye = "Mismatch", ![c].closed = TRUE, ![c].st = "closed"]
             IN IF Mut = "RefusedTakesOver" /\ att # 0
                   THEN /\ K' = TakeOver(K1, att, c) /\ att' = 0
                   ELSE /\ K' = K1 /\ att' = att
    /\ UNCHANGED <<nc, sess, endedBy, need, hadGrid, fdet, stale, ver, made, dirty, bg, applied,
                   inputs>>

\* A compatible client is attached; the one attached before it is displaced (D: take over).
\* The editor sees a Resize and a Focus: it keeps its buffers, and the picture is stale.
SrvAcceptOk ==
    /\ Running
    /\ \E c \in Conns :
          /\ K[c].st = "pending" /\ K[c].ok
          /\ LET K1 == [K EXCEPT ![c].neg = TRUE, ![c].agreed = K[c].cap \cap SrvCaps,
                                 ![c].st = "open", ![c].fullP = TRUE]
             IN K' = IF att # 0 THEN TakeOver(K1, att, c) ELSE K1
          /\ att' = c
    /\ need' = IF Mut = "ReattachNoRepaint" THEN need ELSE TRUE
    /\ ver' = IF Mut = "AttachResetsEditor" THEN 0 ELSE ver
    /\ UNCHANGED <<nc, sess, endedBy, hadGrid, fdet, stale, made, dirty, bg, applied, inputs>>

(* ----------------------------------------------------------------- client *)
CliActive(c) == K[c].st = "open" /\ ~K[c].fin /\ ~K[c].gone

Send(c, m) == [K EXCEPT ![c].inbox = Append(K[c].inbox, m)]

CliInput ==
    /\ inputs < MaxInputs
    /\ \E c \in Conns, m \in {"Edit", "Save", "Qa"} : CliActive(c) /\ K' = Send(c, m)
    /\ inputs' = inputs + 1
    /\ UNCHANGED <<nc, sess, endedBy, att, need, hadGrid, fdet, stale, ver, made, dirty, bg,
                   applied>>

\* "Close window, keep session": only when the capability was agreed.
CliDetach ==
    /\ \E c \in Conns :
          /\ CliActive(c) /\ ("detach" \in K[c].agreed \/ Mut = "DetachUnagreed")
          /\ K' = [Send(c, "Detach") EXCEPT ![c].fin = TRUE, ![c].sentD = TRUE]
    /\ UNCHANGED <<nc, sess, endedBy, att, need, hadGrid, fdet, stale, ver, made, dirty, bg,
                   applied, inputs>>

\* Close keeps its meaning from --ui-stdio: a request to quit, as :qa would.
CliClose ==
    /\ \E c \in Conns : CliActive(c) /\ K' = [Send(c, "Close") EXCEPT ![c].fin = TRUE]
    /\ UNCHANGED <<nc, sess, endedBy, att, need, hadGrid, fdet, stale, ver, made, dirty, bg,
                   applied, inputs>>

\* The client's socket closes without a word (the window was killed, the pipe broke).
CliVanish ==
    /\ \E c \in Conns :
          /\ CliActive(c)
          /\ K' = [Send(c, "EOF") EXCEPT ![c].fin = TRUE, ![c].gone = TRUE, ![c].st = "closed"]
    /\ UNCHANGED <<nc, sess, endedBy, att, need, hadGrid, fdet, stale, ver, made, dirty, bg,
                   applied, inputs>>

CliRecvBye ==
    /\ \E c \in Conns :
          /\ K[c].st = "open" /\ K[c].bye # "none"
          /\ K' = [K EXCEPT ![c].st = "closed"]
    /\ UNCHANGED <<nc, sess, endedBy, att, need, hadGrid, fdet, stale, ver, made, dirty, bg,
                   applied, inputs>>

(* ---------------------------------------------------------- the server's loop *)
\* The reader takes one message of an accepted connection. After a take-over its unread
\* messages are dropped with the socket.
SrvRead ==
    /\ Running
    /\ \E c \in Conns :
          /\ K[c].neg /\ K[c].inbox # <<>> /\ (~K[c].closed \/ Mut = "StaleInput")
          /\ LET m == Head(K[c].inbox)
                 K0 == [K EXCEPT ![c].inbox = Tail(K[c].inbox)]
                 mine == c = att \/ Mut = "StaleInput"
             IN
             \/ /\ m \in {"Edit", "Save"} /\ mine
                /\ K' = K0
                /\ ver' = IF m = "Edit" THEN ver + 1 ELSE ver
                /\ made' = IF m = "Edit" THEN made + 1 ELSE made
                /\ dirty' = (m = "Edit")
                /\ need' = TRUE /\ stale' = (stale \/ c # att)
                /\ UNCHANGED <<sess, endedBy, att>>
             \/ /\ m \in {"Qa", "Close"} /\ mine      \* refused while a buffer is modified
                /\ \/ /\ ~dirty /\ End(K0, "qa")
                   \/ /\ dirty /\ K' = K0 /\ UNCHANGED <<sess, endedBy, att>>
                /\ UNCHANGED <<ver, made, dirty, need, stale>>
             \/ /\ m = "Detach" /\ c = att
                /\ IF Mut = "DetachQuits"
                      THEN End(K0, "disconnect")
                      ELSE /\ K' = [K0 EXCEPT ![c].bye = "Detached", ![c].closed = TRUE,
                                              ![c].inbox = <<>>]
                           /\ att' = 0 /\ UNCHANGED <<sess, endedBy>>
                /\ UNCHANGED <<ver, made, dirty, need, stale>>
             \/ /\ m = "EOF" /\ ~K[c].closed        \* the end of the client's output: detach
                /\ IF Mut = "DetachQuits" /\ c = att
                      THEN End(K0, "disconnect")
                      ELSE /\ K' = [K0 EXCEPT ![c].closed = TRUE, ![c].inbox = <<>>]
                           /\ att' = IF att = c THEN 0 ELSE att
                           /\ UNCHANGED <<sess, endedBy>>
                /\ UNCHANGED <<ver, made, dirty, need, stale>>
    /\ UNCHANGED <<nc, hadGrid, fdet, bg, applied, inputs>>

\* The environment of the editor: a language server or a terminal produces output.
Produce ==
    /\ Running /\ bg < MaxBg
    /\ bg' = bg + 1
    /\ UNCHANGED <<K, nc, sess, endedBy, att, need, hadGrid, fdet, stale, ver, made, dirty, applied,
                   inputs>>

\* The loop applies completions whether or not a client is attached.
Apply ==
    /\ Running /\ applied < bg /\ (att # 0 \/ Mut # "ParkedWhileDetached")
    /\ applied' = applied + 1 /\ need' = TRUE
    /\ UNCHANGED <<K, nc, sess, endedBy, att, hadGrid, fdet, stale, ver, made, dirty, bg, inputs>>

\* One frame for the attached client: full when it is the client's first. None while detached.
SrvFrame ==
    /\ Running /\ need
    /\ \/ /\ att # 0
          /\ K' = [K EXCEPT ![att].fr = Append(K[att].fr, IF Mut = "ReattachDiff" THEN ~hadGrid
                                                           ELSE K[att].fullP),
                            ![att].fullP = FALSE]
          /\ fdet' = fdet
       \/ /\ att = 0 /\ Mut = "FrameWhileDetached"
          /\ fdet' = fdet + 1 /\ K' = K
    /\ need' = FALSE /\ hadGrid' = TRUE
    /\ UNCHANGED <<nc, sess, endedBy, att, stale, ver, made, dirty, bg, applied, inputs>>

\* `strop session stop`: refused with unsaved buffers unless --force.
Stop ==
    /\ Running
    /\ \E force \in BOOLEAN :
          /\ force \/ ~dirty \/ Mut = "StopIgnoresDirty"
          /\ End(K, IF force THEN "force" ELSE "stop")
    /\ UNCHANGED <<nc, need, hadGrid, fdet, stale, ver, made, dirty, bg, applied, inputs>>

Idle == UNCHANGED vars

Next ==
    \/ Connect \/ SrvAcceptOk \/ SrvAcceptRefuse
    \/ CliInput \/ CliDetach \/ CliClose \/ CliVanish \/ CliRecvBye
    \/ SrvRead \/ Produce \/ Apply \/ SrvFrame \/ Stop
    \/ Idle

\* Fairness: the server's threads run when they can. The window's input, close and exit,
\* the services' output, and `session stop` are the environment and not fair.
Fair ==
    /\ WF_vars(SrvAcceptOk) /\ WF_vars(SrvAcceptRefuse) /\ WF_vars(SrvRead)
    /\ WF_vars(Apply) /\ WF_vars(SrvFrame) /\ WF_vars(CliRecvBye)

Spec == Init /\ [][Next]_vars /\ Fair
SafetySpec == Init /\ [][Next]_vars

(* ------------------------------------------------------------ invariants *)
OpenConns == {c \in Conns : K[c].neg /\ ~K[c].closed}

\* DETACH-1 (one client at a time): at most one accepted connection is open.
AtMostOneAttached == Cardinality(OpenConns) <= 1

\* DETACH-2: a connection that the server closed was told why first, unless it had vanished.
ByeBeforeClose == \A c \in Conns : (K[c].neg /\ K[c].closed /\ ~K[c].gone) => K[c].bye # "none"

\* DETACH-3: Quit means the session ended; Detached means the client left or was displaced.
ByeKindMatches ==
    \A c \in Conns :
       /\ K[c].bye = "Quit" => sess = "ended"
       /\ K[c].bye = "Detached" => (K[c].by # 0 \/ K[c].sentD)

\* DETACH-4: a client that did not agree on `detach` never sends Detach.
DetachNeedsCapability == \A c \in Conns : K[c].sentD => "detach" \in K[c].agreed

\* DETACH-5: a refused connection displaces no one.
RefusedNeverDisplaces == \A c \in Conns : K[c].by # 0 => K[K[c].by].ok

\* DETACH-6: a message of a connection that is not the attached one never reaches the editor.
StaleInputNeverApplied == ~stale

\* DETACH-7: attaching and detaching change nothing in the editor.
EditorSurvives == ver = made

\* DETACH-8: the session ends by :qa or `session stop` only; losing the client is not one.
SessionEndsOnlyOnRequest == endedBy \in {"none", "qa", "stop", "force"}

\* DETACH-9: neither :qa nor `session stop` without --force ends a session with unsaved changes.
NoSilentLoss == endedBy \in {"qa", "stop"} => ~dirty

\* DETACH-10 (SESS-12): the first frame of every connection is full.
AttachFullFrame == \A c \in Conns : K[c].fr # <<>> => Head(K[c].fr)

\* DETACH-11 (SESS-12): no frame is produced while detached.
NoFrameWhileDetached == fdet = 0

TypeOK ==
    /\ att \in 0..MaxConns /\ nc \in 0..MaxConns
    /\ att # 0 => K[att].neg /\ ~K[att].closed
    /\ sess = "ended" => att = 0

(* ------------------------------------------------------------ properties *)
\* DETACH-12 (SESS-12): while no client is attached, completions are still applied.
CompletionsApplied == [](bg > applied => <>(applied = bg \/ sess = "ended"))

\* DETACH-13 (SESS-12): an attached client is shown its first frame.
AttachShowsFrame ==
    \A c \in Conns : [](K[c].fullP => <>(~K[c].fullP \/ att # c \/ sess = "ended"))

=======================================================================
