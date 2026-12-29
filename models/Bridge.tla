---------------------------- MODULE Bridge ----------------------------
(***************************************************************************)
(* The bridge, protocol 3 (docs/specs/bridge.md): `strop --ui-stdio`       *)
(* (the server) and a client joined by two bounded pipes.                  *)
(*                                                                         *)
(* Modelled: the handshake (version range, capabilities, Bye(Mismatch)),   *)
(* byte-budgeted windowed frames (FRAME_CAP, BYTE_BUDGET, #1099) diffed    *)
(* against the LAST FRAME SENT, cumulative acknowledgements, resize,       *)
(* facts inside a frame (capability rule), the clipboard ticket with its   *)
(* timeout, Close / client Bye / end of input, one typed Bye per side, a   *)
(* client that vanishes, and writer backpressure (the server's loop parks  *)
(* while its output batch is unread, D-038).                               *)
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
    PrefixShapes,           \* TRUE: a grid is its size and how many leading rows are 1
    FrameCap,               \* max unacknowledged frames in flight when under ByteBudget (#1099)
    ByteBudget,             \* soft byte budget for unacknowledged frames in flight (#1099)
    FrameSizes,             \* set of wire byte sizes a sent frame may take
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
    \* Server loop: the windowed frame machine (#1099), clipboard ticket, editor
    quit, inFlight, pending, full, sseq, aseq, lastSent, sentGrids, unsentBase,
    ssize, paints, clip, deliv,
    \* Server writer
    outbox, sbyes, safter,
    \* Client
    cph, cagr, cgrid, cseq, cout, cpend, closeSent, inputs, resizes, bogus, cbyes, cafter, bad,
    \* The pipes
    c2s, s2c, c2sOpen, s2cOpen, srvGone, cliGone,
    \* The server-visible event of the last step (only with Tracing)
    last

serverV == <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending, full,
             sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv, outbox,
             sbyes, safter>>
clientV == <<ch, cph, cagr, cgrid, cseq, cout, cpend, closeSent, inputs, resizes, bogus,
             cbyes, cafter, bad>>
pipeV   == <<c2s, s2c, c2sOpen, s2cOpen, srvGone, cliGone>>
vars    == <<serverV, clientV, pipeV, last>>

(* ---------------------------------------------------------------- helpers *)
Min(a, b) == IF a < b THEN a ELSE b
Max(a, b) == IF a > b THEN a ELSE b
Range(s) == {s[i] : i \in 1..Len(s)}

RECURSIVE SumBytes(_)
SumBytes(q) == IF q = <<>> THEN 0 ELSE Head(q).bytes + SumBytes(Tail(q))

\* The client's messages before the first step and whether its output is closed: a trace
\* validation replaces them with what the server's log shows it received.
PreloadC2S == <<>>
InputEof == FALSE
FrameBytesFor(seq) == FrameSizes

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
    /\ quit = FALSE /\ inFlight = <<>> /\ pending = NoGrid /\ full = TRUE
    /\ sseq = 0 /\ aseq = 0 /\ lastSent = NoGrid /\ sentGrids = <<>> /\ unsentBase = NoGrid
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
SrvHello ==
    /\ sph = "start" /\ Len(s2c) < PipeCap
    /\ s2c' = Append(s2c, sh) /\ SendS(sh)
    /\ sph' = "await"
    /\ last' = Ev("send", "Hello", <<sh.lo, sh.hi, sh.caps>>)
    /\ UNCHANGED <<sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending, full, sseq,
                   aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv, outbox,
                   sh, clientV, c2s, c2sOpen, s2cOpen, srvGone, cliGone>>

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
    /\ UNCHANGED <<sh, rst, rerr, inq, ackSlot, quit, inFlight, pending, full, sseq, aseq,
                   lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv, outbox, sbyes,
                   safter, clientV, s2c, c2sOpen, s2cOpen, srvGone, cliGone>>

SrvRefuse ==
    /\ sph = "refuse" /\ Len(s2c) < PipeCap /\ ~cliGone
    /\ s2c' = Append(s2c, Bye(rkind)) /\ SendS(Bye(rkind))
    /\ sph' = "exit"
    /\ last' = Ev("send", "Bye", rkind)
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending, full,
                   sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv, outbox,
                   clientV, c2s, c2sOpen, s2cOpen, srvGone, cliGone>>

SrvRefuseBroken ==
    /\ sph = "refuse" /\ cliGone
    /\ sph' = "exit"
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending, full,
                   sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv, outbox,
                   sbyes, safter, clientV, pipeV>>

SrvExit ==
    /\ sph = "exit"
    /\ sph' = "done" /\ srvGone' = TRUE /\ s2cOpen' = FALSE
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending, full,
                   sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv, outbox,
                   sbyes, safter, clientV, c2s, s2c, c2sOpen, cliGone>>

(* ---------------------------------------------- the server's reader thread *)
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
                /\ \/ Tracing /\ UNCHANGED inq
                   \/ ~Tracing /\ Len(inq) < InCap /\ inq' = Append(inq, [e |-> "Input", size |-> 0])
                /\ UNCHANGED <<rst, rerr, ackSlot, clip, deliv>>
             \/ /\ m.k = "Open"
                /\ last' = Ev("recv", "Open", 0)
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
                      /\ UNCHANGED <<clip, deliv>>
                /\ UNCHANGED <<rst, rerr, ackSlot, inq>>
             \/ /\ m.k = "Close"
                /\ last' = Ev("recv", "Close", 0)
                /\ Len(inq) < InCap
                /\ inq' = Append(inq, [e |-> "Close", size |-> 0])
                /\ UNCHANGED <<rst, rerr, ackSlot, clip, deliv>>
             \/ /\ m.k = "Detach"
                /\ last' = Ev("recv", "Detach", 0)
                /\ IF "detach" \in sagr.caps
                      THEN /\ rst' = "push" /\ UNCHANGED <<rerr, ackSlot, inq, clip, deliv>>
                      ELSE RdFail /\ UNCHANGED <<ackSlot, inq, clip, deliv>>
             \/ /\ m.k = "Bye"
                /\ last' = Ev("recv", "Bye", m.bk)
                /\ rst' = "push"
                /\ UNCHANGED <<rerr, inq, ackSlot, clip, deliv>>
             \/ /\ m.k = "Hello"
                /\ last' = Ev("recv", "Hello", <<m.lo, m.hi, m.caps>>)
                /\ RdFail
                /\ UNCHANGED <<inq, ackSlot, clip, deliv>>
       \/ /\ c2s = <<>> /\ ~c2sOpen
          /\ last' = Ev("recv", "Eof", 0)
          /\ rst' = "push"
          /\ UNCHANGED <<c2s, rerr, inq, ackSlot, clip, deliv>>
    /\ UNCHANGED <<sh, sph, sagr, rkind, quit, inFlight, pending, full, sseq, aseq, lastSent,
                   sentGrids, unsentBase, ssize, paints, outbox, sbyes, safter, clientV,
                   c2sOpen, s2c, s2cOpen, srvGone, cliGone>>

SrvReadEofLate ==
    /\ sph \in {"closing", "draining", "exit"} /\ rst = "read"
    /\ c2s = <<>> /\ ~c2sOpen
    /\ last' = Ev("recv", "Eof", 0)
    /\ rst' = "stopped"
    /\ UNCHANGED <<sh, sph, sagr, rkind, rerr, inq, ackSlot, quit, inFlight, pending, full,
                   sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv, outbox,
                   sbyes, safter, clientV, pipeV, c2s, c2sOpen, s2c, s2cOpen, srvGone, cliGone>>

SrvReadPushQuit ==
    /\ sph = "run" /\ rst = "push" /\ Len(inq) < InCap
    /\ inq' = Append(inq, [e |-> "Quit", size |-> 0]) /\ rst' = "stopped"
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sph, sagr, rkind, rerr, ackSlot, quit, inFlight, pending, full, sseq,
                   aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv, outbox,
                   sbyes, safter, clientV, pipeV>>

(* ---------------------------------------------------- the server's loop *)
Running == IF Mut = "FrameBeforeHello" THEN sph \in {"await", "run"} ELSE sph = "run"
LoopGo == Running /\ ~quit /\ Len(outbox) < OutCap

\* Frames.acknowledge: cumulative release of all in-flight frames with seq <= ackSlot.
SrvAck ==
    /\ LoopGo /\ ackSlot # 0
    /\ ackSlot' = 0
    /\ \/ /\ ackSlot > sseq /\ Mut # "UnsentAckAccepted"
          /\ rerr' = TRUE /\ quit' = TRUE /\ sph' = "closing"
          /\ UNCHANGED <<inFlight, aseq>>
       \/ /\ ackSlot > sseq /\ Mut = "UnsentAckAccepted"
          /\ aseq' = ackSlot /\ inFlight' = <<>>
          /\ UNCHANGED <<rerr, quit, sph>>
       \/ /\ ackSlot <= sseq
          /\ aseq' = Max(aseq, ackSlot)
          /\ inFlight' = IF Mut = "ReleaseOneOnly"
                         THEN SelectSeq(inFlight, LAMBDA x : x.seq # ackSlot)
                         ELSE SelectSeq(inFlight, LAMBDA x : x.seq > ackSlot)
          /\ UNCHANGED <<rerr, quit, sph>>
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, inq, pending, full, sseq, lastSent, sentGrids,
                   unsentBase, ssize, paints, clip, deliv, outbox, sbyes, safter, clientV, pipeV>>

SrvAnnounce ==
    /\ LoopGo /\ clip.announce
    /\ outbox' = Append(outbox, [k |-> "ClipboardRead", id |-> clip.out])
    /\ SendS([k |-> "ClipboardRead"])
    /\ clip' = [clip EXCEPT !.announce = FALSE]
    /\ last' = Ev("send", "ClipboardRead", clip.out)
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending,
                   full, sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, deliv,
                   clientV, pipeV>>

\* The editor changes the picture on its own: a newer paint replaces the waiting one.
\* Under `DiffAgainstUnacked`, remember a replaced-before-send grid to diff against wrongly.
SrvPaint ==
    /\ LoopGo /\ paints < MaxPaints
    /\ \E g \in GridsOf(ssize, FVals) :
          /\ pending' = g
          /\ unsentBase' = IF Mut = "DiffAgainstUnacked" /\ pending.size # 0
                           THEN pending ELSE unsentBase
    /\ paints' = paints + 1
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, full, sseq,
                   aseq, lastSent, sentGrids, ssize, clip, deliv, outbox, sbyes, safter, clientV,
                   pipeV>>

SrvPop ==
    /\ LoopGo /\ inq # <<>>
    /\ inq' = Tail(inq)
    /\ LET e == Head(inq) IN
       \/ /\ e.e = "Input"
          /\ UNCHANGED <<quit, sph, ssize, full, pending, unsentBase>>
       \/ /\ e.e = "Input"
          /\ quit' = TRUE /\ sph' = "closing"
          /\ UNCHANGED <<ssize, full, pending, unsentBase>>
       \/ /\ e.e = "Resize"
          /\ ssize' = e.size /\ full' = (Mut # "ResizeNotFull")
          /\ \E g \in GridsOf(e.size, FVals) :
                /\ pending' = g
                /\ unsentBase' = IF Mut = "DiffAgainstUnacked" /\ pending.size # 0
                                 THEN pending ELSE unsentBase
          /\ UNCHANGED <<quit, sph>>
       \/ /\ e.e \in {"Quit", "Close"}
          /\ quit' = TRUE /\ sph' = "closing"
          /\ UNCHANGED <<ssize, full, pending, unsentBase>>
       \/ /\ e.e = "Close" /\ CloseMayBeRefused
          /\ UNCHANGED <<quit, sph, ssize, full, pending, unsentBase>>
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, ackSlot, inFlight, sseq, aseq, lastSent, sentGrids,
                   paints, clip, deliv, outbox, sbyes, safter, clientV, pipeV>>

SrvEditorQuit ==
    /\ Tracing /\ LoopGo
    /\ quit' = TRUE /\ sph' = "closing"
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, inFlight, sseq, aseq, lastSent,
                   sentGrids, unsentBase, paints, clip, deliv, outbox, sbyes, safter, clientV,
                   pipeV, ssize, full, pending>>

\* Frames::send_next (#1099): byte-budgeted window; diffed against the LAST FRAME SENT.
CanSend ==
    \/ inFlight = <<>>
    \/ /\ IF Mut = "PastCap" THEN Len(inFlight) <= FrameCap ELSE Len(inFlight) < FrameCap
       /\ (Mut = "IgnoreBudget" \/ SumBytes(inFlight) < ByteBudget)

FrameFrom(g, base, caps, fbytes) ==
    LET usebase == base.size # 0 /\ ~full /\ (base.size = g.size \/ Mut = "ResizeNotFull")
        differs(r) == ~usebase \/ r > base.size \/ base.cells[r] # g.cells[r]
        D == {r \in 1..g.size : differs(r)}
        withFacts == caps # {} /\ (~usebase \/ base.fv # g.fv)
    IN [k |-> "Frame", seq |-> sseq + 1, size |-> g.size, bytes |-> fbytes,
        rows |-> [r \in D |-> g.cells[r]],
        ff |-> withFacts, facts |-> [c \in IF withFacts THEN caps ELSE {} |-> g.fv]]

SrvSendFrame ==
    /\ LoopGo
    /\ pending.size # 0 /\ CanSend
    /\ \E fbytes \in FrameBytesFor(sseq + 1) :
       LET base == IF Mut = "DiffAgainstUnacked" /\ unsentBase.size # 0
                   THEN unsentBase ELSE lastSent
           caps == IF sagr.st # "ok" THEN {}
                   ELSE IF Mut = "FactUnagreed" THEN sh.caps \cap Caps ELSE sagr.caps \cap Caps
           f == FrameFrom(pending, base, caps, fbytes)
       IN /\ outbox' = Append(outbox, f) /\ SendS(f)
          /\ inFlight' = Append(inFlight, [seq |-> f.seq, bytes |-> fbytes])
          /\ last' = Ev("send", "Frame",
                        <<f.seq, f.size, Cardinality(DOMAIN f.rows) = f.size, f.ff, fbytes>>)
    /\ sseq' = sseq + 1 /\ lastSent' = pending /\ pending' = NoGrid /\ full' = FALSE
    /\ sentGrids' = IF Tracing THEN <<>> ELSE Append(sentGrids, pending)
    /\ unsentBase' = NoGrid
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, aseq,
                   ssize, paints, clip, deliv, clientV, pipeV>>

(* ------------------------------------------------ the clipboard ticket *)
ClipRequest ==
    /\ sph = "run" /\ ~quit /\ clip.out = 0 /\ clip.last < MaxClip
    /\ clip' = [last |-> clip.last + 1, out |-> clip.last + 1, announce |-> TRUE]
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending,
                   full, sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, deliv, outbox,
                   sbyes, safter, clientV, pipeV>>

ClipTimeout ==
    /\ clip.out # 0
    /\ clip' = [clip EXCEPT !.out = 0, !.announce = FALSE]
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending,
                   full, sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, deliv, outbox,
                   sbyes, safter, clientV, pipeV>>

(* ------------------------------------------------- the end, on the server *)
SrvFinish ==
    /\ sph = "closing"
    /\ \E bk \in (IF rerr THEN {"Failed"}
                  ELSE IF Tracing /\ "detach" \in sh.caps THEN {"Quit", "Detached"}
                  ELSE {"Quit"}) :
       LET b == Bye(bk) IN
       /\ outbox' = Append(outbox, b) /\ SendS(b)
       /\ last' = Ev("send", "Bye", b.bk)
    /\ sph' = "draining"
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending, full,
                   sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv,
                   clientV, pipeV>>

SrvFinishAgain ==
    /\ Mut = "ByeTwice" /\ sph = "draining" /\ sbyes = 1
    /\ outbox' = Append(outbox, Bye("Failed")) /\ SendS(Bye("Failed"))
    /\ last' = Ev("send", "Bye", "Failed")
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending, full,
                   sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv,
                   clientV, pipeV>>

SrvWrite ==
    /\ outbox # <<>> /\ ~srvGone /\ ~cliGone /\ Len(s2c) < PipeCap
    /\ s2c' = Append(s2c, Head(outbox)) /\ outbox' = Tail(outbox)
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending,
                   full, sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv,
                   sbyes, safter, clientV, c2s, c2sOpen, s2cOpen, srvGone, cliGone>>

SrvWriteBroken ==
    /\ cliGone /\ sph \in {"run", "closing", "draining"}
    /\ sph' = "done" /\ srvGone' = TRUE /\ s2cOpen' = FALSE /\ outbox' = <<>>
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending, full,
                   sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv,
                   sbyes, safter, clientV, c2s, s2c, c2sOpen, cliGone>>

SrvDrained ==
    /\ sph = "draining" /\ outbox = <<>> /\ ~(Mut = "ByeTwice" /\ sbyes = 1)
    /\ sph' = "done" /\ srvGone' = TRUE /\ s2cOpen' = FALSE
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending, full,
                   sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv,
                   outbox, sbyes, safter, clientV, c2s, s2c, c2sOpen, cliGone>>

SrvDrainTimeout ==
    /\ sph = "draining" /\ outbox # <<>> /\ Len(s2c) = PipeCap
    /\ sph' = "done" /\ srvGone' = TRUE /\ s2cOpen' = FALSE /\ outbox' = <<>>
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sagr, rkind, rst, rerr, inq, ackSlot, quit, inFlight, pending, full,
                   sseq, aseq, lastSent, sentGrids, unsentBase, ssize, paints, clip, deliv,
                   sbyes, safter, clientV, c2s, s2c, c2sOpen, cliGone>>

(* ---------------------------------------------------------------- client *)
CliHello ==
    /\ cph = "start"
    /\ cout' = Append(cout, ch) /\ SendC(ch)
    /\ cph' = "await"
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cagr, cgrid, cseq, cpend, closeSent, inputs, resizes, bogus, bad, serverV,
                   pipeV>>

CliWrite ==
    /\ cout # <<>> /\ ~cliGone /\ (srvGone \/ Len(c2s) < PipeCap)
    /\ c2s' = IF srvGone THEN c2s ELSE Append(c2s, Head(cout))
    /\ cout' = Tail(cout)
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cph, cagr, cgrid, cseq, cpend, closeSent, inputs, resizes, bogus, cbyes,
                   cafter, bad, serverV, s2c, c2sOpen, s2cOpen, srvGone, cliGone>>

CliReads == /\ ~cliGone /\ cph \in {"await", "run"} /\ (ConcurrentClient \/ cout = <<>>)

CliRecv ==
    /\ CliReads
    /\ \/ /\ s2c = <<>> /\ ~s2cOpen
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
             \/ /\ cph = "run" /\ m.k = "Hello"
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
                              /\ IF cbyes >= 1
                                    THEN UNCHANGED <<cout, cbyes, cafter>>
                                    ELSE /\ cout' = Append(cout, [k |-> "FrameAck", seq |-> m.seq])
                                         /\ SendC([k |-> "FrameAck"])
                              /\ UNCHANGED <<cph, bad>>
                         ELSE /\ bad' = bad \cup {"frame"}
                              /\ IF cbyes >= 1
                                    THEN UNCHANGED <<cout, cbyes, cafter>>
                                    ELSE /\ cout' = Append(cout, Bye("Failed"))
                                         /\ SendC(Bye("Failed"))
                              /\ cph' = "done" /\ UNCHANGED <<cgrid, cseq>>
                /\ UNCHANGED <<cagr, cpend>>
    /\ last' = NoEv
    /\ UNCHANGED <<ch, closeSent, inputs, resizes, bogus, serverV, c2s, c2sOpen, s2cOpen, srvGone,
                   cliGone>>

CliAnswer ==
    /\ cbyes = 0 /\ cph = "run" /\ ~cliGone
    /\ \E id \in cpend :
          (/\ cout' = Append(cout, [k |-> "ClipboardReply", id |-> id])
           /\ cpend' = cpend \ {id})
    /\ SendC([k |-> "ClipboardReply"])
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cph, cagr, cgrid, cseq, closeSent, inputs, resizes, bogus, bad, serverV,
                   pipeV>>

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

CliClose ==
    /\ cbyes = 0 /\ cph = "run" /\ ~cliGone /\ ~closeSent
    /\ \E kind \in CloseKinds :
          (LET m == IF kind = "Close" THEN [k |-> "Close"] ELSE Bye("Quit")
           IN /\ cout' = Append(cout, m) /\ SendC(m))
    /\ closeSent' = TRUE
    /\ last' = NoEv
    /\ UNCHANGED <<ch, cph, cagr, cgrid, cseq, cpend, inputs, resizes, bogus, bad, serverV, pipeV>>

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

CliExit ==
    /\ cph = "done" /\ cout = <<>> /\ ~cliGone
    /\ cliGone' = TRUE /\ c2sOpen' = FALSE
    /\ last' = NoEv
    /\ UNCHANGED <<clientV, serverV, c2s, s2c, s2cOpen, srvGone>>

(* ------------------------------------------------------------------- spec *)
Quiet == /\ \/ /\ c2s = <<>> /\ s2c = <<>> /\ outbox = <<>> /\ cout = <<>> /\ inq = <<>>
            \/ sph = "done" /\ cliGone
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

\* BRIDGE-5 (#1099): at most FrameCap frames unacknowledged, and every prefix before the
\* last sent frame had fewer than ByteBudget bytes in flight; cumulative acks release all <= aseq.
InFlightCountBound == Len(inFlight) <= FrameCap
InFlightBytesBound ==
    Len(inFlight) <= 1 \/ SumBytes(SubSeq(inFlight, 1, Len(inFlight) - 1)) < ByteBudget
CumulativeAckReleases == \A i \in 1..Len(inFlight) : inFlight[i].seq > aseq

\* BRIDGE-6 + BRIDGE-7: after the client applies frame k its grid equals sentGrids[k].
ClientGridMatches ==
    cseq = 0 \/ (cseq <= Len(sentGrids) /\ cgrid = sentGrids[cseq])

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
AckedEventually == [](inFlight # <<>> => <>(inFlight = <<>> \/ sph = "done"))
PaintShown == [](pending.size # 0 => <>(pending.size = 0 \/ sph = "done"))
CloseEnds == [](closeSent => <>(sph = "done"))

=======================================================================
