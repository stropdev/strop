---------------------------- MODULE BridgeTrace ----------------------------
(***************************************************************************)
(* Trace validation (docs/rfcs/2026-12-09-..., V5): is a real server's     *)
(* wire log (--bridge-log) a behaviour of Bridge.tla?                      *)
(*                                                                         *)
(* The model runs with Tracing: every step that the server's log shows     *)
(* sets `last` to its event. This module lets such a step happen only when *)
(* the event is the next line of `Log`, and every other step (the client,  *)
(* the writer, the editor's paints, timeouts) freely. The log is accepted  *)
(* when `pos` reaches the end: TLC "violates" NotDone with the witness.    *)
(* models/validate_trace.py writes the log as `LogEvents` and runs this.   *)
(*                                                                         *)
(* Validation is testing, not refinement: it fails a change whose          *)
(* behaviour the model forbids and proves nothing about unrecorded runs.   *)
(***************************************************************************)
EXTENDS Bridge

CONSTANT Log           \* a sequence of [d, k, a, w]: w = TRUE accepts any attribute
VARIABLE pos

tvars == <<vars, pos>>

Matches(e, l) == /\ e.d = l.d /\ e.k = l.k /\ (l.w \/ e.a = l.a)

\* The client is the log: what the server received is already in the pipe, in order, and the
\* server takes it when the log says it did (PreloadC2S, InputEof). Nothing the client wrote
\* and the server never saw, and nothing the server wrote, is kept: the writer drops it.
TInit == Init /\ pos = 1

TSrvWrite ==
    /\ outbox # <<>>
    /\ outbox' = Tail(outbox)
    /\ last' = NoEv
    /\ UNCHANGED <<sh, sph, sagr, rkind, rst, rerr, inq, ackSlot, quit, acked, flight, pending,
                   full, sseq, aseq, lastSent, prevSent, lastPainted, ssize, paints, clip, deliv,
                   sbyes, safter, clientV, pipeV>>

TServer ==
    \/ SrvHello \/ SrvHandshake \/ SrvRefuse \/ SrvExit
    \/ SrvRead \/ SrvReadPushQuit \/ SrvReadEofLate
    \/ SrvAck \/ SrvAnnounce \/ SrvPaint \/ SrvPop \/ SrvEditorQuit \/ SrvSendFrame
    \/ ClipRequest \/ ClipTimeout
    \/ SrvFinish \/ TSrvWrite \/ SrvDrained

TNext ==
    /\ TServer
    /\ \/ /\ last' = NoEv /\ pos' = pos
       \/ /\ last' # NoEv /\ pos <= Len(Log) /\ Matches(last', Log[pos]) /\ pos' = pos + 1

TraceSpec == TInit /\ [][TNext]_tvars

NotDone == pos <= Len(Log)

=======================================================================
