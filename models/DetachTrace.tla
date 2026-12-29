---------------------------- MODULE DetachTrace ----------------------------
(***************************************************************************)
(* Session-level trace validation (#999): are the per-connection wire logs *)
(* (`BASE.1`, `BASE.2`, ...) of a real `strop session serve` run a         *)
(* behaviour of `models/Detach.tla`?                                       *)
(*                                                                         *)
(* Each connection `c \in 1..MaxConns` carries its observed sequence of    *)
(* session-level events `ConnEvs[c]`, its compatibility `ConnOk[c]` and    *)
(* its advertised capability set `ConnCap[c]`. TLC searches for an         *)
(* interleaving of `Detach.tla` actions that consumes every event of every *)
(* connection while obeying every DETACH invariant.                        *)
(*                                                                         *)
(* The trace is accepted when `pos[c] > Len(ConnEvs[c])` for every `c`:    *)
(* TLC "violates" `NotDone` with the matching execution as its witness.    *)
(***************************************************************************)
EXTENDS Detach

CONSTANTS
    ConnOk,     \* <<ok_1, ..., ok_n>>: whether connection c's Hello was compatible
    ConnCap,    \* <<cap_1, ..., cap_n>>: capabilities connection c named (subset of SrvCaps)
    ConnEvs     \* <<evs_1, ..., evs_n>>: observed events per connection

VARIABLE pos,       \* [Conns -> Nat]: next unconsumed event index per connection
         byeSeen,   \* [Conns -> BOOLEAN]: whether K[c].bye was observed in ConnEvs[c]
         maxAcc     \* Nat: highest connection number accepted so far (accept order matches BASE.1, BASE.2, ...)

tvars == <<vars, pos, byeSeen, maxAcc>>

HasEv(c, ev) == pos[c] <= Len(ConnEvs[c]) /\ ConnEvs[c][pos[c]] = ev
StepPos(c) == pos' = [pos EXCEPT ![c] = pos[c] + 1]

TInit ==
    /\ Init
    /\ pos = [c \in Conns |-> 1]
    /\ byeSeen = [c \in Conns |-> FALSE]
    /\ maxAcc = 0

\* Connections arrive in their log-file order (BASE.1, BASE.2, ...).
TConnect ==
    /\ Running /\ nc < MaxConns
    /\ LET c == nc + 1 IN
       K' = [K EXCEPT ![c].st = "pending", ![c].ok = ConnOk[c], ![c].cap = ConnCap[c]]
    /\ nc' = nc + 1
    /\ UNCHANGED <<sess, endedBy, att, need, hadGrid, fdet, stale, ver, made, dirty, bg, applied,
                   inputs, pos, byeSeen, maxAcc>>

\* Incompatible peer refused with Bye(Mismatch); attached client untouched (DETACH-5).
TSrvAcceptRefuse ==
    /\ Running
    /\ \E c \in Conns :
          /\ K[c].st = "pending" /\ ~K[c].ok /\ HasEv(c, "Refuse")
          /\ K' = [K EXCEPT ![c].bye = "Mismatch", ![c].closed = TRUE, ![c].st = "closed"]
          /\ StepPos(c)
          /\ byeSeen' = [byeSeen EXCEPT ![c] = TRUE]
    /\ UNCHANGED <<nc, sess, endedBy, att, need, hadGrid, fdet, stale, ver, made, dirty, bg,
                   applied, inputs, maxAcc>>

\* Compatible peer accepted in connection order; any attached client is displaced with
\* Bye(Detached) (DETACH-1/3).
TSrvAcceptOk ==
    /\ Running
    /\ \E c \in Conns :
          /\ c > maxAcc /\ K[c].st = "pending" /\ K[c].ok /\ HasEv(c, "Accept")
          /\ LET K1 == [K EXCEPT ![c].neg = TRUE, ![c].agreed = K[c].cap \cap SrvCaps,
                                 ![c].st = "open", ![c].fullP = TRUE]
             IN K' = IF att # 0 THEN TakeOver(K1, att, c) ELSE K1
          /\ att' = c /\ maxAcc' = c
          /\ StepPos(c)
    /\ need' = TRUE
    /\ UNCHANGED <<nc, sess, endedBy, hadGrid, fdet, stale, ver, made, dirty, bg, applied,
                   inputs, byeSeen>>

\* Client input (edit, save, open, resize) applied only while attached (DETACH-6).
TClientInput ==
    /\ Running /\ att # 0 /\ HasEv(att, "Input")
    /\ \E d \in {TRUE, FALSE} :
          /\ dirty' = d
          /\ ver' = ver + 1 /\ made' = made + 1 /\ need' = TRUE
    /\ StepPos(att)
    /\ UNCHANGED <<K, nc, sess, endedBy, att, hadGrid, fdet, stale, bg, applied, inputs, byeSeen,
                   maxAcc>>

\* Client Close: either refused while dirty (DETACH-9) or ends the session with Bye(Quit).
TClientClose ==
    /\ Running /\ att # 0 /\ HasEv(att, "Close")
    /\ \/ /\ dirty /\ K' = K /\ UNCHANGED <<sess, endedBy, att>>
       \/ /\ ~dirty /\ End(K, "qa")
    /\ StepPos(att)
    /\ UNCHANGED <<nc, need, hadGrid, fdet, stale, ver, made, dirty, bg, applied, inputs, byeSeen,
                   maxAcc>>

\* Client Detach: requires agreed `detach` capability (DETACH-4); server sends Bye(Detached)
\* and detaches (DETACH-3). If unagreed, server fails the connection with Bye(Failed) and
\* detaches without ending the session.
TClientDetach ==
    /\ Running /\ att # 0 /\ HasEv(att, "Detach")
    /\ IF "detach" \in K[att].agreed
          THEN /\ K' = [K EXCEPT ![att].sentD = TRUE, ![att].bye = "Detached",
                                 ![att].closed = TRUE, ![att].fin = TRUE]
               /\ att' = 0
               /\ StepPos(att)
          ELSE /\ K' = [K EXCEPT ![att].bye = "Failed", ![att].closed = TRUE, ![att].fin = TRUE]
               /\ att' = 0
               /\ StepPos(att)
    /\ UNCHANGED <<nc, sess, endedBy, need, hadGrid, fdet, stale, ver, made, dirty, bg, applied,
                   inputs, byeSeen, maxAcc>>

\* Client vanished (EOF without server Bye): detaches silently, session keeps running (DETACH-8).
TClientVanish ==
    /\ Running /\ att # 0 /\ HasEv(att, "Eof")
    /\ K' = [K EXCEPT ![att].gone = TRUE, ![att].closed = TRUE, ![att].fin = TRUE,
                      ![att].st = "closed"]
    /\ att' = 0
    /\ StepPos(att)
    /\ UNCHANGED <<nc, sess, endedBy, need, hadGrid, fdet, stale, ver, made, dirty, bg, applied,
                   inputs, byeSeen, maxAcc>>

\* Server sends a frame to an attached (or concurrently detaching, pre-Bye) connection:
\* first frame MUST be full (DETACH-10), and no frame is ever sent after Bye.
TSrvFrame ==
    /\ \E c \in Conns :
          /\ (c = att /\ Running) \/ (K[c].neg /\ ~byeSeen[c])
          /\ \/ /\ HasEv(c, "FrameFull") /\ K[c].fullP
             \/ /\ HasEv(c, "FrameFull") /\ ~K[c].fullP
             \/ /\ HasEv(c, "FrameDiff") /\ ~K[c].fullP
          /\ K' = [K EXCEPT ![c].fr = Append(K[c].fr, K[c].fullP), ![c].fullP = FALSE]
          /\ StepPos(c)
    /\ need' = FALSE /\ hadGrid' = TRUE
    /\ UNCHANGED <<nc, sess, endedBy, att, fdet, stale, ver, made, dirty, bg, applied, inputs,
                   byeSeen, maxAcc>>

\* Session ended via :qa or `strop session stop [--force]`: tells attached client Bye(Quit).
TEndSession ==
    /\ Running /\ att # 0 /\ HasEv(att, "ByeQuit")
    /\ End(K, "stop")
    /\ UNCHANGED <<nc, need, hadGrid, fdet, stale, ver, made, dirty, bg, applied, inputs, pos,
                   byeSeen, maxAcc>>

\* Observe the server's Bye on connection c matching the model's `K[c].bye` (DETACH-3/4/5).
TConsumeBye ==
    /\ \E c \in Conns :
          /\ ~byeSeen[c]
          /\ \/ /\ HasEv(c, "ByeDetached") /\ K[c].bye = "Detached"
             \/ /\ HasEv(c, "ByeQuit")     /\ K[c].bye = "Quit"
             \/ /\ HasEv(c, "ByeFailed")   /\ K[c].bye = "Failed"
          /\ StepPos(c)
          /\ byeSeen' = [byeSeen EXCEPT ![c] = TRUE]
    /\ UNCHANGED <<vars, maxAcc>>

TNext ==
    \/ TConnect \/ TSrvAcceptRefuse \/ TSrvAcceptOk
    \/ TClientInput \/ TClientClose \/ TClientDetach \/ TClientVanish
    \/ TSrvFrame \/ TEndSession \/ TConsumeBye

TraceSpec == TInit /\ [][TNext]_tvars

Done ==
    /\ \A c \in Conns : pos[c] > Len(ConnEvs[c])
    /\ \A c \in Conns : K[c].bye # "none" => byeSeen[c]
NotDone == ~Done

=======================================================================
