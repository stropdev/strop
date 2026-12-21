---------------------------- MODULE Bridge ----------------------------
(***************************************************************************)
(* The bridge, protocol 2 (docs/specs/bridge.md): `strop --ui-stdio`       *)
(* (the server) and a window (the client) joined by two bounded pipes.     *)
(*                                                                         *)
(* Modelled: the handshake (version range, capabilities, Bye(Mismatch)),   *)
(* one frame in flight with diffs against the ACKNOWLEDGED grid, resize,   *)
(* facts inside a frame (capability rule), the clipboard ticket with its   *)
(* timeout, Close / client Bye / end of input, one typed Bye per side, a   *)
(* client that vanishes, and writer backpressure (the server's loop parks  *)
(* while its output batch is unread, D-038).                               *)
(*                                                                         *)
(* Abstractions: a message is one pipe slot; a grid is a size (its row     *)
(* count) and one value per row; a diff carries the rows that differ.      *)
(* Keys, text and the editor are an opaque `Input` event; an `Open` (#409) *)
(* is one too, sent only when `open` was agreed, and a reader that gets    *)
(* one unagreed ends the connection. Detach and reattach (Detach.tla,      *)
(* #405) and the engine behind the session are out of scope.               *)
(*                                                                         *)
(* Mutants: a configuration under models/mutants sets `Mut` to switch one  *)
(* transition to a plausible bug; TLC must reject it (models/check.sh).    *)
(*                                                                         *)
(* Trace validation (models/validate_trace.py): with `Tracing`, every      *)
(* action that the server's wire log shows sets `last` to its event.       *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets, TLC

CONSTANTS
    SLows, SHighs,          \* the lowest and highest protocol a side may speak; Init picks
    CLows, CHighs,          \*   a pair with lowest <= highest
    SCaps, CCaps,           \* the capabilities a side may name
    CapsFixed,              \* TRUE: it names exactly those; FALSE: Init picks any subset
    Sizes,                  \* window sizes (a size is its row count)
    CellVals,               \* the value a row can hold
    PrefixShapes,           \* TRUE: a grid is its size and how many leading rows are 1 (a trace
                            \*   validation needs diffs of every size, not every content)
    PipeCap,                \* messages a pipe holds
    OutCap,                 \* messages the server's writer queue holds before the loop parks
    InCap,                  \* events the server's input channel holds before its reader blocks
    MaxPaints,              \* repaints the editor may cause on its own
    MaxInputs, MaxResizes, MaxClip,
    CloseKinds,             \* how the client ends: {"Close"}, {"Bye"}, both, or {}
    ConcurrentClient,       \* the client reads on a thread that never waits for a write
    FaultyClient,           \* the client may send a bad ack, a second Hello, Resize 0
    ClientMayVanish,
    CloseMayBeRefused,      \* the editor may refuse a Close (a buffer is modified)
    Tracing,                \* record the server-visible event in `last`
    Mut                     \* "None", or the mutant's name

NoGrid == [size |-> 0, cells |-> [r \in {} |-> 0], fv |-> 0]
NoNeg == [st |-> "none", p |-> 0, caps |-> {}]
Refused == [st |-> "refused", p |-> 0, caps |-> {}]
\* The capabilities that carry a fact in a frame. `open` is a message, not a fact.
Caps == {"title", "theme", "mouse_capture"}

VARIABLES
    \* The two sides' own Hello (fixed after Init)
    sh, ch,
    \* Server: phase and handshake
    sph, sagr, rkind,
    \* Server reader thread and the input channel
    rst, rerr, inq, ackSlot,
    \* Server loop: the frame machine, the clipboard ticket, the editor
    quit, acked, flight, pending, full, sseq, aseq, lastSent, prevSent, lastPainted,
    ssize, paints, clip, deliv,
    \* Server writer
    outbox, sbyes, safter,
    \* Client
    cph, cagr, cgrid, cseq, cout, cpend, closeSent, inputs, resizes, bogus, cbyes, cafter, bad,
    \* The pipes
    c2s, s2c, c2sOpen, s2cOpen, srvGone, cliGone,
    \* The server-visible event of the last step (only with Tracing)
    last

serverV == <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending, full,
             sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv, outbox,
             sbyes, safter>>
clientV == <<ch, cph, cagr, cgrid, cseq, cout, cpend, closeSent, inputs, resizes, bogus,
             cbyes, cafter, bad>>
pipeV   == <<c2s, s2c, c2sOpen, s2cOpen, srvGone, cliGone>>
vars    == <<serverV, clientV, pipeV, last>>

(* ---------------------------------------------------------------- helpers *)
Min(a, b) == IF a < b THEN a ELSE b
Max(a, b) == IF a > b THEN a ELSE b
Range(s) == {s[i] : i \in 1..Len(s)}

\* The client's messages before the first step and whether its output is closed: a trace
\* validation replaces them with what the server's log shows it received.
PreloadC2S == <<>>
InputEof == FALSE

Hello(r, c) == [k |-> "Hello", lo |-> r[1], hi |-> r[2], caps |-> c]
CapChoices(cs) == IF CapsFixed THEN {cs} ELSE SUBSET cs
HelloChoices(los, his, cs) ==
    {h \in {Hello(<<lo, hi>>, c) : lo \in los, hi \in his, c \in CapChoices(cs)} : h.lo <= h.hi}
Bye(kind) == [k |-> "Bye", bk |-> kind]

\* negotiate: the same function on both sides (BRIDGE-3). The mutant breaks one side.
Negotiate(me, peer, side) ==
    LET p == IF Mut = "NegotiateAsymmetric" /\ side = "client"
                 THEN Max(me.hi, peer.hi) ELSE Min(me.hi, peer.hi)
    IN IF p >= me.lo /\ p >= peer.lo
          THEN [st |-> "ok", p |-> p,
                caps |-> IF Mut = "NegotiateCapsUnion" /\ side = "client"
                         THEN me.caps \cup peer.caps ELSE me.caps \cap peer.caps]
          ELSE Refused

NoEv == [d |-> "", k |-> "", a |-> 0]
Ev(d, k, a) == IF Tracing THEN [d |-> d, k |-> k, a |-> a] ELSE NoEv

GridsOf(sz, fvs) ==
    [size : {sz},
     cells : IF PrefixShapes
                THEN {[r \in 1..sz |-> IF r <= k THEN 1 ELSE 0] : k \in 0..sz}
                ELSE [1..sz -> CellVals],
     fv : fvs]
Negotiated == sagr.st = "ok"
FVals == IF Negotiated /\ sagr.caps \cap Caps # {} THEN {0, 1} ELSE {0}

\* The server's output and the client's input are counted so that BRIDGE-10 is a state predicate.
SendS(m) == /\ sbyes' = sbyes + (IF m.k = "Bye" THEN 1 ELSE 0)
            /\ safter' = (safter \/ sbyes >= 1)
SendC(m) == /\ cbyes' = cbyes + (IF m.k = "Bye" THEN 1 ELSE 0)
            /\ cafter' = (cafter \/ cbyes >= 1)

(* ------------------------------------------------------------------- init *)
Init ==
    /\ sh \in HelloChoices(SLows, SHighs, SCaps)
    /\ ch \in HelloChoices(CLows, CHighs, CCaps)
    /\ sph = "start" /\ sagr = NoNeg /\ rkind = "Failed"
    /\ rst = "read" /\ rerr = FALSE /\ inq = <<>> /\ ackSlot = 0
    /\ quit = FALSE /\ acked = NoGrid /\ flight = NoGrid /\ pending = NoGrid /\ full = TRUE
    /\ sseq = 0 /\ aseq = 0 /\ lastSent = NoGrid /\ prevSent = NoGrid /\ lastPainted = NoGrid
    /\ ssize \in Sizes /\ paints = 0
    /\ clip = [last |-> 0, out |-> 0, announce |-> FALSE] /\ deliv = {}
    /\ outbox = <<>> /\ sbyes = 0 /\ safter = FALSE
    /\ cph = "start" /\ cagr = NoNeg /\ cgrid = NoGrid /\ cseq = 0 /\ cout = <<>> /\ cpend = {}
    /\ closeSent = FALSE /\ inputs = 0 /\ resizes = 0 /\ bogus = 0
    /\ cbyes = 0 /\ cafter = FALSE /\ bad = {}
    /\ c2s = PreloadC2S /\ s2c = <<>> /\ c2sOpen = ~InputEof /\ s2cOpen = TRUE
    /\ srvGone = FALSE /\ cliGone = FALSE
    /\ last = NoEv

(* ----------------------------------------------------------- the handshake *)
\* Each side sends its Hello first, without waiting (the server before it opens a file).
SrvHello ==
    /\ sph = "start" /\ Len(s2c) < PipeCap
    /\ s2c' = Append(s2c, sh) /\ SendS(sh)
    /\ sph' = "await"
    /\ last' = Ev("send", "Hello", <<sh.lo, sh.hi, sh.caps>>)
    /\ UNCHANGED <<sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending, full, sseq,
                   aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv, outbox,
                   sh, clientV, c2s, c2sOpen, s2cOpen, srvGone, cliGone>>

\* The first thing the server reads is the client's Hello; a side that refuses sends one
\* Bye(Mismatch) and stops, without waiting for the peer's Bye.
SrvHandshake ==
    /\ sph = "await"
    /\ \/ /\ c2s # <<>>
          /\ c2s' = Tail(c2s)
          /\ LET m == Head(c2s) IN
             \/ /\ m.k = "Hello"
                /\ LET r == Negotiate(sh, m, "server") IN
                   /\ sagr' = r
                   /\ sph' = IF r.st = "refused" THEN "refuse" ELSE "run"
                   /\ rkind' = "Mismatch"
                /\ last' = Ev("recv", "Hello", <<m.lo, m.hi, m.caps>>)
             \/ /\ m.k = "Bye"
                /\ sph' = "exit" /\ UNCHANGED <<sagr, rkind>>
                /\ last' = Ev("recv", "Bye", m.bk)
             \/ /\ m.k \notin {"Hello", "Bye"}
                /\ sph' = "refuse" /\ rkind' = "Failed" /\ UNCHANGED sagr
                /\ last' = Ev("recv", m.k, 0)
       \/ /\ c2s = <<>> /\ ~c2sOpen
          /\ sph' = "exit" /\ UNCHANGED <<c2s, sagr, rkind>>
          /\ last' = Ev("recv", "Eof", 0)
    /\ UNCHANGED <<sh, rst, rerr, inq, ackSlot, quit, acked, flight, pending, full, sseq, aseq,
                   lastSent, prevSent, lastPainted, ssize, paints, clip, deliv, outbox, sbyes,
                   safter, clientV, s2c, c2sOpen, s2cOpen, srvGone, cliGone>>

SrvRefuse ==
    /\ sph = "refuse" /\ Len(s2c) < PipeCap /\ ~cliGone
    /\ s2c' = Append(s2c, Bye(rkind)) /\ SendS(Bye(rkind))
    /\ sph' = "exit"
    /\ last' = Ev("send", "Bye", rkind)
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending, full,
                   sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv, outbox,
                   clientV, c2s, c2sOpen, s2cOpen, srvGone, cliGone>>

\* A refusing server with a gone client cannot write its Bye: it just exits.
SrvRefuseBroken ==
    /\ sph = "refuse" /\ cliGone
    /\ sph' = "exit"
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending, full,
                   sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv, outbox,
                   sbyes, safter, clientV, pipeV>>

SrvExit ==
    /\ sph = "exit"
    /\ sph' = "done" /\ srvGone' = TRUE /\ s2cOpen' = FALSE
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending, full,
                   sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv, outbox,
                   sbyes, safter, clientV, c2s, s2c, c2sOpen, cliGone>>

(* ---------------------------------------------- the server's reader thread *)
\* It never waits for a write. An acknowledgement bypasses the input channel (a slot);
\* a clipboard reply bypasses it too. Input, Resize and the end wait for room in it.
RdFail == /\ rerr' = TRUE /\ rst' = "push"

SrvRead ==
    /\ sph = "run" /\ rst = "read"
    /\ \/ /\ c2s # <<>>
          /\ c2s' = Tail(c2s)
          /\ LET m == Head(c2s) IN
             \/ /\ m.k = "FrameAck"
                /\ last' = Ev("recv", "FrameAck", m.seq)
                /\ IF m.seq = 0 THEN RdFail /\ UNCHANGED <<ackSlot, inq, clip, deliv>>
                   ELSE /\ ackSlot' = IF Mut = "AckIgnored" THEN ackSlot ELSE Max(ackSlot, m.seq)
                        /\ UNCHANGED <<rst, rerr, inq, clip, deliv>>
             \/ /\ m.k = "Resize"
                /\ last' = Ev("recv", "Resize", m.size)
                /\ IF m.size = 0 THEN RdFail /\ UNCHANGED <<ackSlot, inq, clip, deliv>>
                   ELSE /\ Len(inq) < InCap
                        /\ inq' = Append(inq, [e |-> "Resize", size |-> m.size])
                        /\ UNCHANGED <<rst, rerr, ackSlot, clip, deliv>>
             \/ /\ m.k = "Input"
                /\ last' = Ev("recv", "Input", 0)
                /\ \/ Tracing /\ UNCHANGED inq     \* an input has no effect the log shows
                   \/ ~Tracing /\ Len(inq) < InCap /\ inq' = Append(inq, [e |-> "Input", size |-> 0])
                /\ UNCHANGED <<rst, rerr, ackSlot, clip, deliv>>
             \/ /\ m.k = "Open"          \* a request for the editor, only when `open` was agreed;
                /\ last' = Ev("recv", "Open", 0)      \* otherwise the reader ends the connection
                /\ IF "open" \in sagr.caps
                      THEN /\ \/ Tracing /\ UNCHANGED inq
                              \/ ~Tracing /\ Len(inq) < InCap
                                          /\ inq' = Append(inq, [e |-> "Input", size |-> 0])
                           /\ UNCHANGED <<rst, rerr, ackSlot, clip, deliv>>
                      ELSE RdFail /\ UNCHANGED <<ackSlot, inq, clip, deliv>>
             \/ /\ m.k = "ClipboardReply"
                /\ last' = Ev("recv", "ClipboardReply", m.id)
                /\ \/ /\ clip.out # 0 /\ (m.id = clip.out \/ Mut = "StaleClipId")
                      /\ deliv' = IF Tracing THEN deliv ELSE deliv \cup {<<clip.out, m.id>>}
                      /\ clip' = [clip EXCEPT !.out = 0]
                   \/ /\ ~(clip.out # 0 /\ (m.id = clip.out \/ Mut = "StaleClipId"))
                      /\ UNCHANGED <<clip, deliv>>      \* a reply for another id is ignored
                /\ UNCHANGED <<rst, rerr, ackSlot, inq>>
             \/ /\ m.k = "Close"         \* a request, not an end: the reader goes on
                /\ last' = Ev("recv", "Close", 0)
                /\ Len(inq) < InCap
                /\ inq' = Append(inq, [e |-> "Close", size |-> 0])
                /\ UNCHANGED <<rst, rerr, ackSlot, clip, deliv>>
             \/ /\ m.k = "Bye"           \* the client's last message: as for end of input
                /\ last' = Ev("recv", "Bye", m.bk)
                /\ rst' = "push"
                /\ UNCHANGED <<rerr, inq, ackSlot, clip, deliv>>
             \/ /\ m.k = "Hello"           \* a second Hello ends the session
                /\ last' = Ev("recv", "Hello", <<m.lo, m.hi, m.caps>>)
                /\ RdFail
                /\ UNCHANGED <<inq, ackSlot, clip, deliv>>
       \/ /\ c2s = <<>> /\ ~c2sOpen          \* end of input without Close: shut down
          /\ last' = Ev("recv", "Eof", 0)
          /\ rst' = "push"
          /\ UNCHANGED <<c2s, rerr, inq, ackSlot, clip, deliv>>
    /\ UNCHANGED <<sh, sph, sagr, rkind, quit, acked, flight, pending, full, sseq, aseq, lastSent,
                   prevSent, lastPainted, ssize, paints, outbox, sbyes, safter, clientV,
                   c2sOpen, s2c, s2cOpen, srvGone, cliGone>>

\* The reader is not joined: while the loop closes it still sees the client end its input,
\* which the log shows after the server's Bye (the client closes its pipe once it has read it).
SrvReadEofLate ==
    /\ sph \in {"closing", "draining", "exit"} /\ rst = "read"
    /\ c2s = <<>> /\ ~c2sOpen
    /\ last' = Ev("recv", "Eof", 0)
    /\ rst' = "stopped"
    /\ UNCHANGED <<sh, sph, sagr, rkind, rerr, inq, ackSlot, quit, acked, flight, pending, full,
                   sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv, outbox,
                   sbyes, safter, clientV, pipeV, c2s, c2sOpen, s2c, s2cOpen, srvGone, cliGone>>

\* After the end of the client's input the reader tells the loop to quit, behind accepted input.
SrvReadPushQuit ==
    /\ sph = "run" /\ rst = "push" /\ Len(inq) < InCap
    /\ inq' = Append(inq, [e |-> "Quit", size |-> 0]) /\ rst' = "stopped"
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sph, sagr, rkind, rerr, ackSlot, quit, acked, flight, pending, full, sseq,
                   aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv, outbox,
                   sbyes, safter, clientV, pipeV>>

(* ---------------------------------------------------- the server's loop *)
\* The loop does nothing while its output queue is full: it is parked (D-038).
Running == IF Mut = "FrameBeforeHello" THEN sph \in {"await", "run"} ELSE sph = "run"
LoopGo == Running /\ ~quit /\ Len(outbox) < OutCap

\* Frames.acknowledge: 0 or a frame never sent ends the session; an old ack changes nothing.
SrvAck ==
    /\ LoopGo /\ ackSlot # 0
    /\ ackSlot' = 0
    /\ \/ /\ ackSlot > sseq /\ Mut # "UnsentAckAccepted"
          /\ rerr' = TRUE /\ quit' = TRUE /\ sph' = "closing"
          /\ UNCHANGED <<acked, flight, aseq>>
       \/ /\ ackSlot > sseq /\ Mut = "UnsentAckAccepted"
          /\ aseq' = ackSlot /\ flight' = NoGrid
          /\ UNCHANGED <<rerr, quit, sph, acked>>
       \/ /\ ackSlot <= sseq /\ ackSlot = sseq /\ flight.size # 0
          /\ acked' = flight /\ flight' = NoGrid /\ aseq' = sseq
          /\ UNCHANGED <<rerr, quit, sph>>
       \/ /\ ackSlot <= sseq /\ ~(ackSlot = sseq /\ flight.size # 0)
          /\ UNCHANGED <<rerr, quit, sph, acked, flight, aseq>>
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, inq, pending, full, sseq, lastSent, prevSent, lastPainted,
                   ssize, paints, clip, deliv, outbox, sbyes, safter, clientV, pipeV>>

SrvAnnounce ==
    /\ LoopGo /\ clip.announce
    /\ outbox' = Append(outbox, [k |-> "ClipboardRead", id |-> clip.out])
    /\ SendS([k |-> "ClipboardRead"])
    /\ clip' = [clip EXCEPT !.announce = FALSE]
    /\ last' = Ev("send", "ClipboardRead", clip.out)
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending,
                   full, sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, deliv,
                   clientV, pipeV>>

Painted(g) == IF Mut = "DiffAgainstUnacked" THEN g ELSE NoGrid

\* The editor changes the picture on its own: a newer paint replaces the waiting one.
SrvPaint ==
    /\ LoopGo /\ paints < MaxPaints
    /\ \E g \in GridsOf(ssize, FVals) :
          /\ pending' = g /\ lastPainted' = Painted(g)
    /\ paints' = paints + 1
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, full, sseq,
                   aseq, lastSent, prevSent, ssize, clip, deliv, outbox, sbyes, safter, clientV,
                   pipeV>>

\* One event from the input channel. A Resize asks for a full repaint at the new size.
SrvPop ==
    /\ LoopGo /\ inq # <<>>
    /\ inq' = Tail(inq)
    /\ LET e == Head(inq) IN
       \/ /\ e.e = "Input"
          /\ UNCHANGED <<quit, sph, ssize, full, pending, lastPainted>>
       \/ /\ e.e = "Input"                 \* a typed command quits the editor (:q!)
          /\ quit' = TRUE /\ sph' = "closing"
          /\ UNCHANGED <<ssize, full, pending, lastPainted>>
       \/ /\ e.e = "Resize"
          /\ ssize' = e.size /\ full' = (Mut # "ResizeNotFull")
          /\ \E g \in GridsOf(e.size, FVals) : pending' = g /\ lastPainted' = Painted(g)
          /\ UNCHANGED <<quit, sph>>
       \/ /\ e.e \in {"Quit", "Close"}      \* Close asks the editor to quit, as :qa would
          /\ quit' = TRUE /\ sph' = "closing"
          /\ UNCHANGED <<ssize, full, pending, lastPainted>>
       \/ /\ e.e = "Close" /\ CloseMayBeRefused    \* a modified buffer: the session goes on
          /\ UNCHANGED <<quit, sph, ssize, full, pending, lastPainted>>
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, ackSlot, acked, flight, sseq, aseq, lastSent,
                   prevSent, paints, clip, deliv, outbox, sbyes, safter, clientV, pipeV>>

\* Trace validation only: the log does not show what an Input did, so the editor may quit on
\* its own after one (the Input branch of SrvPop does this when the model reads inputs).
SrvEditorQuit ==
    /\ Tracing /\ LoopGo
    /\ quit' = TRUE /\ sph' = "closing"
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, acked, flight, sseq, aseq, lastSent,
                   prevSent, paints, clip, deliv, outbox, sbyes, safter, clientV, pipeV, ssize,
                   full, pending, lastPainted>>

\* Frames::next_frame: at most one in flight; the base is the ACKNOWLEDGED grid.
FrameFrom(g, base, caps) ==
    LET usebase == base.size # 0 /\ ~full /\ (base.size = g.size \/ Mut = "ResizeNotFull")
        differs(r) == ~usebase \/ r > base.size \/ base.cells[r] # g.cells[r]
        D == {r \in 1..g.size : differs(r)}
        withFacts == caps # {} /\ (~usebase \/ base.fv # g.fv)
    IN [k |-> "Frame", seq |-> sseq + 1, size |-> g.size,
        rows |-> [r \in D |-> g.cells[r]],
        ff |-> withFacts, facts |-> [c \in IF withFacts THEN caps ELSE {} |-> g.fv]]

SrvSendFrame ==
    /\ LoopGo
    /\ pending.size # 0 /\ flight.size = 0
    /\ LET base == IF Mut = "DiffAgainstUnacked" THEN lastPainted ELSE acked
           caps == IF sagr.st # "ok" THEN {}
                   ELSE IF Mut = "FactUnagreed" THEN sh.caps \cap Caps ELSE sagr.caps \cap Caps
           f == FrameFrom(pending, base, caps)
       IN /\ outbox' = Append(outbox, f) /\ SendS(f)
          /\ last' = Ev("send", "Frame",
                        <<f.seq, f.size, Cardinality(DOMAIN f.rows) = f.size, f.ff>>)
    /\ flight' = pending /\ sseq' = sseq + 1 /\ pending' = NoGrid /\ full' = FALSE
    /\ prevSent' = IF Tracing THEN NoGrid ELSE lastSent
    /\ lastSent' = IF Tracing THEN NoGrid ELSE pending
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, aseq, lastPainted,
                   ssize, paints, clip, deliv, clientV, pipeV>>

(* ------------------------------------------------ the clipboard ticket *)
\* A worker asks for the client's clipboard: one outstanding, ids increase.
ClipRequest ==
    /\ sph = "run" /\ ~quit /\ clip.out = 0 /\ clip.last < MaxClip
    /\ clip' = [last |-> clip.last + 1, out |-> clip.last + 1, announce |-> TRUE]
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending,
                   full, sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, deliv, outbox,
                   sbyes, safter, clientV, pipeV>>

\* No reply within 2 s fails that paste and nothing else.
ClipTimeout ==
    /\ clip.out # 0
    /\ clip' = [clip EXCEPT !.out = 0, !.announce = FALSE]
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending,
                   full, sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, deliv, outbox,
                   sbyes, safter, clientV, pipeV>>

(* ------------------------------------------------- the end, on the server *)
\* Close, the client's Bye, end of input or a failure: settle, then send exactly one Bye.
SrvFinish ==
    /\ sph = "closing"
    /\ LET b == Bye(IF rerr THEN "Failed" ELSE "Quit") IN
       /\ outbox' = Append(outbox, b) /\ SendS(b)
       /\ last' = Ev("send", "Bye", b.bk)
    /\ sph' = "draining"
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending, full,
                   sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv,
                   clientV, pipeV>>

SrvFinishAgain ==       \* mutant: a second path also reports the end
    /\ Mut = "ByeTwice" /\ sph = "draining" /\ sbyes = 1
    /\ outbox' = Append(outbox, Bye("Failed")) /\ SendS(Bye("Failed"))
    /\ last' = Ev("send", "Bye", "Failed")
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending,
                   full, sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv,
                   clientV, pipeV>>

\* The writer thread: the only one that blocks on the pipe.
SrvWrite ==
    /\ outbox # <<>> /\ ~srvGone /\ ~cliGone /\ Len(s2c) < PipeCap
    /\ s2c' = Append(s2c, Head(outbox)) /\ outbox' = Tail(outbox)
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending,
                   full, sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv,
                   sbyes, safter, clientV, c2s, c2sOpen, s2cOpen, srvGone, cliGone>>

\* The client has exited: the write breaks the pipe and the session ends.
SrvWriteBroken ==
    /\ cliGone /\ sph \in {"run", "closing", "draining"}
    /\ sph' = "done" /\ srvGone' = TRUE /\ s2cOpen' = FALSE /\ outbox' = <<>>
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending, full,
                   sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv,
                   sbyes, safter, clientV, c2s, s2c, c2sOpen, cliGone>>

\* Everything written: close the output. (The server waits up to 2 s for the queue to drain.)
SrvDrained ==
    /\ sph = "draining" /\ outbox = <<>> /\ ~(Mut = "ByeTwice" /\ sbyes = 1)
    /\ sph' = "done" /\ srvGone' = TRUE /\ s2cOpen' = FALSE
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending, full,
                   sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv,
                   outbox, sbyes, safter, clientV, c2s, s2c, c2sOpen, cliGone>>

\* "bridge output did not drain": only when the client has stopped reading.
SrvDrainTimeout ==
    /\ sph = "draining" /\ outbox # <<>> /\ Len(s2c) = PipeCap
    /\ sph' = "done" /\ srvGone' = TRUE /\ s2cOpen' = FALSE /\ outbox' = <<>>
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending, full,
                   sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv,
                   sbyes, safter, clientV, c2s, s2c, c2sOpen, cliGone>>

(* ---------------------------------------------------------------- client *)
CliHello ==
    /\ cph = "start"
    /\ cout' = Append(cout, ch) /\ SendC(ch)
    /\ cph' = "await"
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cagr, cgrid, cseq, cpend, closeSent, inputs, resizes, bogus, bad, serverV,
                   pipeV>>

\* The client's writer thread; a write to a gone server is dropped.
CliWrite ==
    /\ cout # <<>> /\ ~cliGone /\ (srvGone \/ Len(c2s) < PipeCap)
    /\ c2s' = IF srvGone THEN c2s ELSE Append(c2s, Head(cout))
    /\ cout' = Tail(cout)
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cph, cagr, cgrid, cseq, cpend, closeSent, inputs, resizes, bogus, cbyes,
                   cafter, bad, serverV, s2c, c2sOpen, s2cOpen, srvGone, cliGone>>

\* The client's reader. A client that does not read concurrently does not read
\* while it still has something to write: it is blocked in the write (BRIDGE-12).
CliReads == /\ ~cliGone /\ cph \in {"await", "run"} /\ (ConcurrentClient \/ cout = <<>>)

CliRecv ==
    /\ CliReads
    /\ \/ \* the server's output ended
          /\ s2c = <<>> /\ ~s2cOpen
          /\ cph' = "done"
          /\ UNCHANGED <<s2c, cagr, cgrid, cseq, cout, cpend, bad, cbyes, cafter>>
       \/ /\ s2c # <<>>
          /\ s2c' = Tail(s2c)
          /\ LET m == Head(s2c) IN
             \/ /\ cph = "await" /\ m.k = "Hello"
                /\ LET r == Negotiate(ch, m, "client") IN
                   /\ cagr' = r
                   /\ IF r.st = "refused"
                         THEN /\ cout' = Append(cout, Bye("Mismatch")) /\ SendC(Bye("Mismatch"))
                              /\ cph' = "done"
                         ELSE /\ cph' = "run" /\ UNCHANGED <<cout, cbyes, cafter>>
                /\ UNCHANGED <<cgrid, cseq, cpend, bad>>
             \/ /\ cph = "await" /\ m.k # "Hello"
                /\ cph' = "done"
                /\ UNCHANGED <<cagr, cgrid, cseq, cout, cpend, bad, cbyes, cafter>>
             \/ /\ cph = "run" /\ m.k = "Bye"
                /\ cph' = "done"
                /\ UNCHANGED <<cagr, cgrid, cseq, cout, cpend, bad, cbyes, cafter>>
             \/ /\ cph = "run" /\ m.k = "ClipboardRead"
                /\ cpend' = cpend \cup {m.id}
                /\ UNCHANGED <<cph, cagr, cgrid, cseq, cout, bad, cbyes, cafter>>
             \/ /\ cph = "run" /\ m.k = "Hello"      \* a second Hello ends the session
                /\ cph' = "done"
                /\ UNCHANGED <<cagr, cgrid, cseq, cout, cpend, bad, cbyes, cafter>>
             \/ /\ cph = "run" /\ m.k = "Frame"
                /\ LET resized == cgrid.size = 0 \/ cgrid.size # m.size
                       complete == DOMAIN m.rows = 1..m.size
                       valid == m.seq = cseq + 1 /\ (resized => complete)
                       newcells == [r \in 1..m.size |->
                                      IF Tracing THEN 0
                                      ELSE IF r \in DOMAIN m.rows THEN m.rows[r] ELSE cgrid.cells[r]]
                       newfv == IF m.ff
                                   THEN m.facts[CHOOSE c \in DOMAIN m.facts : TRUE]
                                   ELSE cgrid.fv
                   IN IF valid
                         THEN /\ cgrid' = [size |-> m.size, cells |-> newcells, fv |-> newfv]
                              /\ cseq' = m.seq
                              /\ IF cbyes >= 1     \* nothing follows a Bye
                                    THEN UNCHANGED <<cout, cbyes, cafter>>
                                    ELSE /\ cout' = Append(cout, [k |-> "FrameAck", seq |-> m.seq])
                                         /\ SendC([k |-> "FrameAck"])
                              /\ UNCHANGED <<cph, bad>>
                         ELSE /\ bad' = bad \cup {"frame"}      \* the client's checks refuse it
                              /\ IF cbyes >= 1
                                    THEN UNCHANGED <<cout, cbyes, cafter>>
                                    ELSE /\ cout' = Append(cout, Bye("Failed"))
                                         /\ SendC(Bye("Failed"))
                              /\ cph' = "done" /\ UNCHANGED <<cgrid, cseq>>
                /\ UNCHANGED <<cagr, cpend>>
    /\ last' = NoEv
    /\ UNCHANGED <<ch, closeSent, inputs, resizes, bogus, serverV, c2s, c2sOpen, s2cOpen, srvGone,
                   cliGone>>

CliAnswer ==        \* the client answers a clipboard read, whenever it likes
    /\ cbyes = 0 /\ cph = "run" /\ ~cliGone
    /\ \E id \in cpend :
          (/\ cout' = Append(cout, [k |-> "ClipboardReply", id |-> id])
           /\ cpend' = cpend \ {id})
    /\ SendC([k |-> "ClipboardReply"])
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cph, cagr, cgrid, cseq, closeSent, inputs, resizes, bogus, bad, serverV,
                   pipeV>>

\* A window sends `Open` only when `open` was agreed (BRIDGE-4); the mutant names it unagreed.
OpenMsgs == IF "open" \in (IF Mut = "OpenUnagreed" THEN ch.caps ELSE cagr.caps)
                THEN {[k |-> "Open"]} ELSE {}

CliInput ==
    /\ cbyes = 0 /\ cph = "run" /\ ~cliGone /\ ~closeSent /\ inputs < MaxInputs
    /\ \E m \in {[k |-> "Input"]} \cup OpenMsgs : cout' = Append(cout, m)
    /\ inputs' = inputs + 1
    /\ SendC([k |-> "Input"])
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cph, cagr, cgrid, cseq, cpend, closeSent, resizes, bogus, bad, serverV,
                   pipeV>>

CliResize ==
    /\ cbyes = 0 /\ cph = "run" /\ ~cliGone /\ ~closeSent /\ resizes < MaxResizes
    /\ \E s \in Sizes : (cout' = Append(cout, [k |-> "Resize", size |-> s]))
    /\ resizes' = resizes + 1
    /\ SendC([k |-> "Resize"])
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cph, cagr, cgrid, cseq, cpend, closeSent, inputs, bogus, bad, serverV,
                   pipeV>>

\* The window is closed (a request, not an end), or the client says Bye (its last message).
CliClose ==
    /\ cbyes = 0 /\ cph = "run" /\ ~cliGone /\ ~closeSent
    /\ \E kind \in CloseKinds :
          (LET m == IF kind = "Close" THEN [k |-> "Close"] ELSE Bye("Quit")
           IN /\ cout' = Append(cout, m) /\ SendC(m))
    /\ closeSent' = TRUE
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cph, cagr, cgrid, cseq, cpend, inputs, resizes, bogus, bad, serverV, pipeV>>

\* A faulty client: an acknowledgement of nothing or of a frame never sent, a second Hello, Resize 0.
CliBogus ==
    /\ FaultyClient /\ cbyes = 0 /\ cph = "run" /\ ~cliGone /\ bogus < 1
    /\ \E m \in {[k |-> "FrameAck", seq |-> 0], [k |-> "FrameAck", seq |-> 9],
                 [k |-> "Resize", size |-> 0], ch} :
          (/\ cout' = Append(cout, m) /\ SendC(m))
    /\ bogus' = bogus + 1
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cph, cagr, cgrid, cseq, cpend, closeSent, inputs, resizes, bad, serverV,
                   pipeV>>

CliVanish ==
    /\ ClientMayVanish /\ cph = "run" /\ ~cliGone
    /\ cliGone' = TRUE /\ c2sOpen' = FALSE /\ cph' = "done" /\ cout' = <<>>
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cagr, cgrid, cseq, cpend, closeSent, inputs, resizes, bogus, cbyes, cafter,
                   bad, serverV, c2s, s2c, s2cOpen, srvGone>>

\* The client process ends once it has written what it had.
CliExit ==
    /\ cph = "done" /\ cout = <<>> /\ ~cliGone
    /\ cliGone' = TRUE /\ c2sOpen' = FALSE
    /\ last' = NoEv
    /\ UNCHANGED <<clientV, serverV, c2s, s2c, s2cOpen, srvGone>>

(* ------------------------------------------------------------------- spec *)
\* Both sides finished, or nothing is in flight anywhere: not a deadlock.
Quiet == /\ \/ /\ c2s = <<>> /\ s2c = <<>> /\ outbox = <<>> /\ cout = <<>> /\ inq = <<>>
            \/ sph = "done" /\ cliGone       \* both processes have exited
         /\ last' = NoEv /\ UNCHANGED <<serverV, clientV, pipeV>>

Next ==
    \/ SrvHello \/ SrvHandshake \/ SrvRefuse \/ SrvRefuseBroken \/ SrvExit
    \/ SrvRead \/ SrvReadPushQuit \/ SrvReadEofLate
    \/ SrvAck \/ SrvAnnounce \/ SrvPaint \/ SrvPop \/ SrvEditorQuit \/ SrvSendFrame
    \/ ClipRequest \/ ClipTimeout
    \/ SrvFinish \/ SrvFinishAgain \/ SrvWrite \/ SrvWriteBroken \/ SrvDrained \/ SrvDrainTimeout
    \/ CliHello \/ CliWrite \/ CliRecv \/ CliAnswer \/ CliInput \/ CliResize \/ CliClose
    \/ CliBogus \/ CliVanish \/ CliExit
    \/ Quiet

\* Fairness: every thread runs when it can. The environment (the editor's paints, the
\* window's input and close, a clipboard worker, timeouts, a faulty or vanishing client,
\* and the client's answers) is not fair.
Fair ==
    /\ WF_vars(SrvHello) /\ WF_vars(SrvHandshake) /\ WF_vars(SrvRefuse) /\ WF_vars(SrvRefuseBroken)
    /\ WF_vars(SrvExit) /\ WF_vars(SrvRead) /\ WF_vars(SrvReadPushQuit)
    /\ WF_vars(SrvAck) /\ WF_vars(SrvAnnounce) /\ WF_vars(SrvPop) /\ WF_vars(SrvSendFrame)
    /\ WF_vars(SrvFinish) /\ WF_vars(SrvFinishAgain) /\ WF_vars(SrvWrite)
    /\ WF_vars(SrvWriteBroken) /\ WF_vars(SrvDrained)
    /\ WF_vars(CliHello) /\ WF_vars(CliWrite) /\ WF_vars(CliRecv) /\ WF_vars(CliExit)

Spec == Init /\ [][Next]_vars /\ Fair
SafetySpec == Init /\ [][Next]_vars

(* ------------------------------------------------------------ invariants *)
OutQ == s2c \o outbox
InQ == c2s \o cout
FromServer == Range(s2c) \cup Range(outbox)
FromClient == Range(c2s) \cup Range(cout)
AgreedAll == IF sh.hi >= ch.lo /\ ch.hi >= sh.lo THEN sh.caps \cap ch.caps ELSE {}
Agreed == AgreedAll \cap Caps

\* BRIDGE-2: no message but Hello or Bye before both Hellos.
NoMessageBeforeHello ==
    /\ \A m \in FromServer : m.k \in {"Hello", "Bye"} \/ sph \in {"run", "closing", "draining", "done"}
    /\ \A m \in FromClient : m.k \in {"Hello", "Bye"} \/ cph \in {"run", "done"}

\* BRIDGE-3: both sides compute the same protocol and capabilities, or both refuse.
NegotiationAgrees ==
    /\ (sagr.st # "none" /\ cagr.st # "none") => (sagr = cagr)
    /\ (sagr.st = "refused") => (cagr.st \in {"refused", "none"})
    /\ (cagr.st = "refused") => (sagr.st \in {"refused", "none"})

\* BRIDGE-4: a field is present exactly when its capability was agreed; nothing else is sent.
CapabilityRule ==
    \A m \in FromServer : m.k = "Frame" => (~m.ff \/ DOMAIN m.facts = Agreed)

\* BRIDGE-4, for the message: an `Open` is sent only when `open` was agreed (#409).
OpenRule == \A m \in FromClient : m.k = "Open" => "open" \in AgreedAll

\* BRIDGE-5: at most one frame is unacknowledged.
AtMostOneInFlight == sseq - aseq <= 1 /\ (flight.size # 0 => sseq = aseq + 1)

\* BRIDGE-6 (and, through the diff base, BRIDGE-7): after the client applies frame k its grid
\* equals the grid the server painted for frame k.
ClientGridMatches ==
    \/ cseq = 0
    \/ cseq = sseq /\ cgrid = lastSent
    \/ cseq = sseq - 1 /\ cgrid = prevSent

\* The client's own checks never refuse a frame the server sent.
ClientAcceptsEveryFrame == "frame" \notin bad

\* BRIDGE-8: an acknowledgement never gets ahead of what was sent.
AckSound == aseq <= sseq

\* BRIDGE-9: a clipboard reply is used only for the read it answers.
StaleClipboardNeverUsed == \A p \in deliv : p[1] = p[2]

\* BRIDGE-10: each side sends at most one Bye, and nothing after it.
OneByeEach == sbyes <= 1 /\ cbyes <= 1 /\ ~safter /\ ~cafter

TypeOK ==
    /\ sph \in {"start", "await", "refuse", "exit", "run", "closing", "draining", "done"}
    /\ cph \in {"start", "await", "run", "done"}
    /\ Len(c2s) <= PipeCap /\ Len(s2c) <= PipeCap
    /\ Len(inq) <= InCap /\ Len(outbox) <= OutCap + 2

(* ------------------------------------------------------------ properties *)
\* BRIDGE-12, with both sides reading concurrently:
AckedEventually == [](flight.size # 0 => <>(flight.size = 0 \/ sph = "done"))
PaintShown == [](pending.size # 0 => <>(pending.size = 0 \/ sph = "done"))
CloseEnds == [](closeSent => <>(sph = "done"))

=======================================================================
