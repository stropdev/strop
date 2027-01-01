/*
 * Which binding runs when a person types keys and both the built-in table and a `[keys]` table of
 * config.toml apply.
 *
 * Sources: KEYS-1 in docs/specs/user-keys.md, and the code of v0.85.4: `match_chord` in
 * crates/strop-grammar/src/user_keys.rs, `intercept_modal` and `flush_normal_prefix` in
 * crates/strop-engine/src/editor/user_keys.rs (both read). KEYS-1 says nothing about bindings that
 * begin one another, so the model follows the code. Limit_ShortBindingOnASharedKeyNeverRuns and
 * Limit_LongBindingWithoutCollisionNeverRuns were also seen in the released binary.
 * Objective: O2 of docs/world-charter.md, which is a draft; the link is provisional. The help page
 * and the key cards list a binding as active, so it has to run.
 *
 * The outside actor is the person at the terminal, who types any keys, Esc included, in any order,
 * and the configuration, which is any set of chords of up to 3 keys (the code allows 4).
 * `expect 0` on a check means: no counterexample was found at the scope on its command. That says
 * nothing about the Rust code, and the rules `prefixFree` and `walkable` are not in the code:
 * they are what a check of the tables (#1278) would have to refuse or report.
 *
 * Assumptions: BuiltInTable (no complete built-in command begins another one; each of the five
 * shared keys begins one). Not modelled: Insert mode and its 150 ms; counts, registers and pending
 * operators, where the code skips the user's table; what a binding does, so not that it never
 * starts another binding; `"none"`; Esc inside a chord; how the terminal encodes keys.
 */
module StropKeys

------------------------------------------------------------------------------------------
-- The two key tables
------------------------------------------------------------------------------------------

sig Key {}
one sig Esc extends Key {}

-- A non-empty sequence of keys: what comes before its last key, and its last key.
sig Chord {
  front: lone Chord,
  last: one Key - Esc
}
sig BuiltIn in Chord {}   -- complete built-in commands
sig User    in Chord {}   -- the left-hand sides of `[keys.normal]` or `[keys.visual]`
sig Shared  in Key {}     -- Space, g, [, ] and Ctrl-W: a single one is left to the built-in walker

fact Chords {
  all disj c, d: Chord | c.front != d.front or c.last != d.last
  no Chord.front.front.front
}

-- The built-in table of one mode, and the five shared keys, which all begin built-in commands.
fact BuiltInTable {
  no BuiltIn & BuiltIn.^front
  Shared in { c: BuiltIn.^front | no c.front }.last
}

fun add[c: lone Chord, k: Key]: lone Chord { { d: Chord | d.front = c and d.last = k } }

------------------------------------------------------------------------------------------
-- One key at a time
------------------------------------------------------------------------------------------

abstract sig Act {}
one sig Consume, Flush extends Act {}

one sig Editor {
  var key:    one Key,       -- the key that the terminal delivers next
  var held:   lone Chord,    -- keys kept back because a user chord may follow
  var walk:   lone Chord,    -- the built-in prefix typed so far
  var ranUser:    set Chord, -- what the last step ran
  var ranBuiltIn: set Chord,
  var act:    one Act,       -- the step that leads to the next state
  var typed:  set Chord,     -- history: what has been typed since each moment of rest
  var recent: set Chord      -- history: every chord that the latest keys spell
}

pred atRest { no Editor.held and no Editor.walk }

fun nextWalk[w: lone Chord, k: Key]: lone Chord { add[w, k] & BuiltIn.^front }
fun runs[w: lone Chord, k: Key]: set Chord { add[w, k] & BuiltIn }

pred builtInStep[k: Key] {
  Editor.walk' = nextWalk[Editor.walk, k]
  Editor.ranBuiltIn' = runs[Editor.walk, k]
  no Editor.ranUser'
  Editor.held' = Editor.held
}

-- One key meets the user's table first. The longer chord wins over the exact one.
pred consume {
  Editor.act = Consume
  let k = Editor.key,
      c = (some Editor.held implies add[Editor.held, k] else add[Editor.walk, k]),
      longer = (c in User.^front and some c) | {
    k = Esc implies {
      no Editor.held'
      no Editor.walk'
      no Editor.ranUser'
      no Editor.ranBuiltIn'
    } else longer implies {
      (some Editor.walk or (no c.front and k in Shared)) implies builtInStep[k] else {
        Editor.held' = c
        Editor.walk' = Editor.walk
        no Editor.ranUser'
        no Editor.ranBuiltIn'
      }
    } else some c & User implies {
      Editor.ranUser' = c
      no Editor.ranBuiltIn'
      no Editor.held'
      no Editor.walk'
    } else {
      no Editor.held
      builtInStep[k]
    }
  }
  Editor.typed' = { d: Chord | d.last = Editor.key and
    (some d.front implies d.front in Editor.typed else atRest) }
  Editor.recent' = { d: Chord | d.last = Editor.key and d.front in Editor.recent }
}

-- The held keys do not go on to a user chord: they are played first, the key then starts again.
pred flush {
  Editor.act = Flush
  some Editor.held
  Editor.key != Esc
  no add[Editor.held, Editor.key] & (User + User.^front)
  no Editor.held'
  Editor.held in User implies {
    Editor.ranUser' = Editor.held
    no Editor.ranBuiltIn'
    no Editor.walk'
  } else {
    no Editor.ranUser'
    let first = Editor.held.front.last | {
      some first implies {
        Editor.walk' = nextWalk[nextWalk[none, first], Editor.held.last]
        Editor.ranBuiltIn' = runs[none, first] + runs[nextWalk[none, first], Editor.held.last]
      } else {
        Editor.walk' = nextWalk[none, Editor.held.last]
        Editor.ranBuiltIn' = runs[none, Editor.held.last]
      }
    }
  }
  Editor.key' = Editor.key
  Editor.typed' = Editor.typed
  Editor.recent' = Editor.recent
}

fact Typing {
  atRest and no Editor.ranUser and no Editor.typed and no Editor.recent
  always (consume or flush)
}

------------------------------------------------------------------------------------------
-- Objectives
------------------------------------------------------------------------------------------

-- O2. A binding that the help page lists runs when its keys are typed from rest.
pred everyBindingRuns {
  always (Editor.act = Consume implies after (Editor.typed & User in Editor.ranUser))
}

-- The rule that #1278 asks for, and a second one that the code needs as well.
pred prefixFree { no (User + BuiltIn) & (User.^front + BuiltIn.^front) }
pred walkable {
  all u: User | (some u.front.front and u.front.front.last in Shared) implies
    u.front in BuiltIn.^front
}

-- Known failure (#1278): today's tables need not satisfy either rule.
assert EveryBindingRuns { everyBindingRuns }

assert BindingsRunInACheckedTable { (prefixFree and walkable) implies everyBindingRuns }

-- O2. In a checked table the user's chords hide no built-in command but the ones they replace.
assert BuiltInsRunInACheckedTable {
  prefixFree implies always (Editor.act = Consume implies
    after (Editor.typed & BuiltIn - User in Editor.ranBuiltIn))
}

-- O2, the other direction. In any table, a binding runs only if the latest keys spell it.
assert OnlyTypedBindingsRun { always Editor.ranUser in Editor.recent }

check EveryBindingRuns for 4 Key, 6 Chord, 6 steps expect 1
check BindingsRunInACheckedTable for 4 Key, 6 Chord, 6 steps expect 0
check BuiltInsRunInACheckedTable for 4 Key, 6 Chord, 6 steps expect 0
check OnlyTypedBindingsRun for 4 Key, 6 Chord, 6 steps expect 0

-- Chord u is typed from rest and does not run.
pred typedInVain[u: Chord] {
  eventually (Editor.act = Consume and after (u in Editor.typed and u not in Editor.ranUser))
}

run Show_BothTablesWork {
  prefixFree and walkable
  some u: User, b: BuiltIn | some u.front and some b.front and u.front.last not in Shared
    and eventually u in Editor.ranUser and eventually b in Editor.ranBuiltIn
} for 4 Key, 5 Chord, 8 steps expect 1

-- `g` and `g x`, both the user's: `g` alone never runs.
run Limit_ShortBindingOnASharedKeyNeverRuns {
  some disj g, gx: User | gx.front = g and no g.front and g.last in Shared and typedInVain[g]
} for 4 Key, 5 Chord, 6 steps expect 1

-- `g` alone runs at once; the built-in `g j` is out of reach.
run Limit_BindingHidesBuiltIns {
  some g: User, gj: BuiltIn - User | gj.front = g and no User.^front
    and eventually (Editor.act = Consume and after (gj in Editor.typed and gj not in Editor.ranBuiltIn))
} for 4 Key, 5 Chord, 6 steps expect 1

-- `w x`: a typed `w` waits, and Esc drops it.
run Limit_BuiltInWaitsAndIsDropped {
  some wx: User, w: BuiltIn | wx.front = w
    and eventually (Editor.held = w and Editor.key = Esc and Editor.act = Consume)
} for 4 Key, 5 Chord, 6 steps expect 1

-- `g g x`: the built-in `g g` runs first.
run Limit_BindingBelowABuiltInNeverRuns {
  some ggx: User | ggx.front in BuiltIn and ggx.front.front.last in Shared and typedInVain[ggx]
} for 4 Key, 5 Chord, 6 steps expect 1

-- `g x y` where no built-in begins with `g x`: no binding collides with another, and it never runs.
run Limit_LongBindingWithoutCollisionNeverRuns {
  prefixFree
  some gxy: User | some gxy.front.front and typedInVain[gxy]
} for 4 Key, 5 Chord, 6 steps expect 1
