---------------------------- MODULE Clipboard ----------------------------
(* The chunked clipboard transfer of docs/specs/bridge.md (#408), one direction: a    *)
(* sender, a receiver, and the pipe between them. A copy (editor to window) and a     *)
(* paste (window to editor) have this shape, so one model holds both.                 *)
(*                                                                                    *)
(* A text is a transfer id and a total; its chunks are <<id, i>> for i in 1..total,   *)
(* so that "byte for byte" is "exactly these chunks, in order". The receiver publishes *)
(* only a complete transfer. The sender may begin a transfer whose total the receiver  *)
(* refuses (0, or over MaxTotal), begin a new one over an unfinished one (supersede),  *)
(* cancel at any time, and simply stop (the connection ended: nothing more arrives).   *)
(* The receiver refuses by a cancel on the way back.                                   *)
(*                                                                                    *)
(* Frames, input and the rest of the protocol do not appear: they neither cancel nor   *)
(* complete a transfer (spec rule 6) and are held by tests, not by this model.         *)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxTotal,       \* the limit: a transfer over it is refused
          MaxWire,        \* messages in flight
          Mut

\* Totals[t]: the total of the transfer with id t. 3 and 0 are refused (MaxTotal is 2).
Totals == <<2, 2, 3, 0>>

VARIABLES wire,           \* sender to receiver, in order
          back,           \* receiver to sender: refusals
          sid, sent,      \* the sender's current transfer and how many chunks it has sent
          nextId,
          rt, rtotal, content,   \* the receiver's current transfer and what it holds
          pub             \* what the receiver published

vars == <<wire, back, sid, sent, nextId, rt, rtotal, content, pub>>
Ids == DOMAIN Totals

Init == /\ wire = <<>> /\ back = <<>> /\ sid = 0 /\ sent = 0 /\ nextId = 1
        /\ rt = 0 /\ rtotal = 0 /\ content = <<>> /\ pub = {}

\* ---- the sender
SBegin ==
    /\ nextId \in Ids /\ Len(wire) < MaxWire
    /\ wire' = Append(wire, [k |-> "Begin", t |-> nextId, total |-> Totals[nextId]])
    /\ sid' = IF Totals[nextId] = 0 THEN 0 ELSE nextId
    /\ sent' = 0 /\ nextId' = nextId + 1
    /\ UNCHANGED <<back, rt, rtotal, content, pub>>
SChunk ==
    /\ sid # 0 /\ sent < Totals[sid] /\ Len(wire) < MaxWire
    /\ wire' = Append(wire, [k |-> "Chunk", t |-> sid, i |-> sent + 1])
    /\ sent' = sent + 1
    /\ sid' = IF sent + 1 = Totals[sid] THEN 0 ELSE sid
    /\ UNCHANGED <<back, nextId, rt, rtotal, content, pub>>
SCancel ==
    /\ sid # 0 /\ Len(wire) < MaxWire
    /\ wire' = Append(wire, [k |-> "Cancel", t |-> sid])
    /\ sid' = 0
    /\ UNCHANGED <<back, sent, nextId, rt, rtotal, content, pub>>
SRefused ==
    /\ back # <<>>
    /\ sid' = IF Head(back).t = sid THEN 0 ELSE sid
    /\ back' = Tail(back)
    /\ UNCHANGED <<wire, sent, nextId, rt, rtotal, content, pub>>

\* ---- the receiver
Refuse(t) == /\ rt' = 0 /\ rtotal' = 0 /\ content' = <<>>
             /\ back' = Append(back, [t |-> t])
Take ==
    /\ wire # <<>>
    /\ wire' = Tail(wire)
    /\ LET m == Head(wire) IN
       \/ /\ m.k = "Begin"                       \* a Begin supersedes an unfinished transfer
          /\ IF m.total = 0 \/ (m.total > MaxTotal /\ Mut # "OverTotal")
               THEN /\ Refuse(m.t) /\ UNCHANGED pub
               ELSE /\ rt' = m.t /\ rtotal' = m.total
                    /\ content' = IF Mut = "BeginKeepsPartial" THEN content ELSE <<>>
                    /\ UNCHANGED <<back, pub>>
       \/ /\ m.k = "Chunk"
          \* the mutant starts a transfer of its own from a chunk nobody began (after a refusal)
          /\ LET adopt == Mut = "StaleChunkTaken" /\ m.t # rt
                 t0 == IF adopt THEN m.t ELSE rt
                 n0 == IF adopt THEN Totals[m.t] ELSE rtotal
                 c0 == IF adopt THEN <<>> ELSE content
             IN IF m.t # t0                                   \* stale: ignored
                  THEN UNCHANGED <<back, rt, rtotal, content, pub>>
                  ELSE IF Len(c0) + 1 > n0                \* the receiver counts bytes: FIFO is the order
                  THEN /\ Refuse(m.t) /\ UNCHANGED pub
                  ELSE LET next == Append(c0, <<m.t, m.i>>) IN
                       IF Len(next) = n0
                         THEN /\ pub' = pub \cup {next}
                              /\ rt' = 0 /\ rtotal' = 0 /\ content' = <<>>
                              /\ UNCHANGED back
                         ELSE /\ rt' = t0 /\ rtotal' = n0 /\ content' = next
                              /\ UNCHANGED <<back, pub>>
       \/ /\ m.k = "Cancel"
          /\ IF m.t = rt
               THEN /\ pub' = IF Mut = "PublishPartial" /\ content # <<>> THEN pub \cup {content} ELSE pub
                    /\ rt' = 0 /\ rtotal' = 0 /\ content' = <<>>
               ELSE UNCHANGED <<rt, rtotal, content, pub>>
          /\ UNCHANGED back
    /\ UNCHANGED <<sid, sent, nextId>>

Next == SBegin \/ SChunk \/ SCancel \/ SRefused \/ Take
Spec == Init /\ [][Next]_vars

\* ---- what must hold
TypeOK == /\ Len(wire) <= MaxWire /\ Len(back) <= MaxWire + 4 /\ rt \in 0..Cardinality(Ids)

\* BRIDGE-17: a published text is exactly the chunks of one transfer, in order, all of them.
Whole(c) == \E t \in Ids : /\ Len(c) = Totals[t] /\ Len(c) > 0
                           /\ \A i \in 1..Len(c) : c[i] = <<t, i>>
PublishedOnlyWhole == \A c \in pub : Whole(c)

\* BRIDGE-18: nothing over the limit is published.
LimitHeld == \A c \in pub : Len(c) <= MaxTotal
=========================================================================
