//! The input machine (0016): one typed state machine owns every
//! normal-mode key event. The command table (BINDINGS) IS the trie —
//! prefixes derive from row sequences, never a hardcoded list — and a
//! completed walk yields a typed `Action`: a table row with
//! count/register attached, or a grammar `Command` built from typed
//! parser state. Strings never cross the dispatch boundary.
//!
//! What stays textual, deliberately: the free-text inputs — `:ex`,
//! `/search`, `?search`, `|pipe` are modal text fields (0003 §1); they
//! were never key sequences.

use crate::editor::cmdline::Sigil;
use strop_grammar::{Command, Op};

use strop_core::frontend_input::Key;
mod frontend;
use crate::keymap::{self, AbsorbKind, Binding, Handler};

/// The key after `ctrl-w`, as vim reads it: `ctrl-w ctrl-{key}` is
/// `ctrl-w {key}` (held Ctrl is the common way to type it), whether the
/// terminal reports the control key as its own code, as a raw control
/// character, or — for ctrl-h and ctrl-j on a legacy terminal — as
/// Backspace and Enter. `None` is ctrl-c: cancel.
fn window_key(key: Key) -> Option<Key> {
    Some(Key::Char(match key {
        Key::CtrlC => return None,
        Key::CtrlW => 'w',
        Key::CtrlP => 'p',
        Key::CtrlV => 'v',
        Key::CtrlO => 'o',
        Key::CtrlN => 'n',
        Key::CtrlL => 'l',
        Key::CtrlQ => 'q',
        Key::CtrlS => 's',
        Key::Backspace | Key::Left => 'h',
        Key::Enter | Key::Down => 'j',
        Key::Up => 'k',
        Key::Right => 'l',
        Key::Char(c @ '\x01'..='\x1a') => (c as u8 + 0x60) as char,
        other => return Some(other),
    }))
}

/// Counts combine multiplicatively (vim: 2d3w = 6 words).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParserState {
    /// Digits before the register selector.
    pub count_before_register: Option<usize>,
    /// Digits before the operator.
    pub count1: Option<usize>,
    /// `"x` — the named/system register selector.
    pub register: Option<char>,
    /// The pending operator (d/y/c/>/<), once seen.
    pub op: Option<Op>,
    /// Digits between operator and motion.
    pub count2: Option<usize>,
}

impl ParserState {
    pub(crate) fn empty(&self) -> bool {
        self.count_before_register.is_none()
            && self.count1.is_none()
            && self.register.is_none()
            && self.op.is_none()
            && self.count2.is_none()
    }

    /// vim's count multiplication: 2d3w = 6 words. A register may
    /// separate two counts before the operator: 2"a3yy = 6 lines.
    /// Saturating: adversarial counts must not overflow (0015).
    pub(crate) fn count(&self) -> Option<usize> {
        match (self.count_before_register, self.count1, self.count2) {
            (None, None, None) => None,
            (before_register, before_op, after_op) => Some(
                before_register
                    .unwrap_or(1)
                    .saturating_mul(before_op.unwrap_or(1))
                    .saturating_mul(after_op.unwrap_or(1)),
            ),
        }
    }
}

/// What a completed walk yields — typed, never a key string (0016 §1).
pub enum Action {
    /// A table row: leaf handler, alias, absorb — with the walker's
    /// count/register (and any absorbed argument char) attached.
    Row {
        row: &'static Binding,
        count: Option<usize>,
        register: Option<char>,
        arg: Option<char>,
        /// The key that completed the sequence (J vs ., p vs P).
        key: char,
    },
    /// Operator composition resolved by the grammar from typed state
    /// (op/register/counts injected; only the motion text re-parses).
    Grammar(Box<Command>),
    /// A free-text line opens (`: / ? |`) — the prompt layer owns
    /// later keys; the typed entry state (count/register/operator)
    /// rides along, so `2d/foo⏎` keeps the 2 and the d (R5/R7).
    EnterText { sigil: Sigil, state: ParserState },
    /// The grammar rejected a query at parse time — a typed error,
    /// never a silent literal reading of a regex the dialect lacks.
    QueryError(strop_grammar::QueryError),
    /// Dead sequence: neither table nor grammar — the editor says so
    /// (the unknown-key marker is a contract, not silence).
    Invalid(String),
    /// A prefix that owns its next key (`ctrl-w`) got one it does not
    /// bind: the key is consumed, never replayed into Normal (0091 B7).
    Unbound(String),
    /// Mid-sequence: prefix, count, operator, register, absorber.
    Pending,
}

/// The machine: typed parser state + trie position.
#[derive(Debug, Default)]
pub struct Walker {
    pub state: ParserState,
    /// Token path so far (trie position), e.g. ["g"] or ["ctrl-w"].
    path: Vec<String>,
    /// Tokens collected while an operator is pending (the motion text
    /// the grammar completes, e.g. "g"+"e" or "i"+"w").
    motion: String,
}

impl Walker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reset to ground (Esc, completion, invalid).
    pub(crate) fn clear(&mut self) {
        self.state = ParserState::default();
        self.path.clear();
        self.motion.clear();
    }

    /// Ground state: no trie prefix, count, register, operator or
    /// absorbed motion in flight. Surface interceptions (terminal-input
    /// entry) must yield to a mid-sequence walk.
    pub(crate) fn idle(&self) -> bool {
        self.path.is_empty() && self.motion.is_empty() && self.state.empty()
    }

    /// A rejected complete sequence must remain observable after grounding.
    fn invalid(&mut self) -> Action {
        let keys = self.display();
        self.clear();
        Action::Invalid(keys)
    }

    /// Checked digit accumulation: counts cap instead of wrapping or
    /// panicking (0015 — adversarial input is "99999…" forever).
    pub(crate) const MAX_COUNT: usize = 99_999;

    fn push_digit(count: Option<usize>, c: char) -> usize {
        let d = c.to_digit(10).map(|d| d as usize).unwrap_or(0);
        count
            .unwrap_or(0)
            .checked_mul(10)
            .and_then(|n| n.checked_add(d))
            .unwrap_or(Self::MAX_COUNT)
            .min(Self::MAX_COUNT)
    }

    /// The pending operator + motion text, when mid-composition
    /// (the preview's window — 0020 §4).
    pub(crate) fn op_motion(&self) -> Option<(Op, &str)> {
        self.state.op.zip(if self.motion.is_empty() {
            None
        } else {
            Some(self.motion.as_str())
        })
    }

    /// The pending motion text (grammar input) — `find_candidates`
    /// reads it to know an `f/F/t/T` awaits its char.
    pub(crate) fn pending_motion(&self) -> &str {
        if self.motion.is_empty() && self.path.len() == 1 {
            &self.path[0]
        } else {
            &self.motion
        }
    }

    /// `"` is typed and the register's name is not yet.
    pub(crate) fn register_pending(&self) -> bool {
        self.state.register == Some('\0')
    }

    /// The motion text collected so far: what follows a pending operator,
    /// or a Visual-mode object prefix (`i`, `a`).
    pub(crate) fn motion_text(&self) -> &str {
        &self.motion
    }

    /// The trie position as a card title: `space g`, `ctrl-w`, `g`.
    pub(crate) fn prefix_title(&self) -> String {
        // a named key is a word (`space g`); single keys run together (`gm`)
        let mut title = String::new();
        let mut named = false;
        for token in &self.path {
            let name = token.chars().count() > 1;
            if !title.is_empty() && (named || name) {
                title.push(' ');
            }
            title.push_str(token);
            named = name;
        }
        title
    }

    /// The trie position as the which-key renderer's prefix string
    /// (" g" style — the table's token vocabulary mapped back).
    pub(crate) fn prefix_display(&self) -> String {
        let mut s = String::new();
        for t in &self.path {
            s.push_str(if t == "space" { " " } else { t });
        }
        s
    }

    /// The pending state as a display string (statusline/which-key):
    /// the FULL structural state — register, counts, operator, path.
    pub(crate) fn display(&self) -> String {
        let mut s = String::new();
        if let Some(n) = self.state.count_before_register {
            s.push_str(&n.to_string());
        }
        if let Some(r) = self.state.register {
            s.push('"');
            // `"` typed, its name not yet: the placeholder never shows
            if r != '\0' {
                s.push(r);
            }
        }
        if let Some(n) = self.state.count1 {
            s.push_str(&n.to_string());
        }
        if let Some(o) = self.state.op {
            s.push_str(o.key());
        }
        if let Some(n) = self.state.count2 {
            s.push_str(&n.to_string());
        }
        // a named key is a word: `space g`, never `spaceg`
        let mut named = false;
        for t in &self.path {
            let name = t.chars().count() > 1;
            if !s.is_empty() && (named || name) {
                s.push(' ');
            }
            s.push_str(t);
            named = name;
        }
        if named && !self.motion.is_empty() {
            s.push(' ');
        }
        s.push_str(&self.motion);
        s
    }

    /// Ground state: nothing typed, nothing pending. The shared
    /// dispatch predicate (surface handlers guard on it).
    pub fn is_ground(&self) -> bool {
        self.state.empty() && self.path.is_empty() && self.motion.is_empty()
    }

    /// The walk sits exactly on these table tokens (e.g. ["ctrl-w"]).
    pub(crate) fn at_prefix(&self, tokens: &[&str]) -> bool {
        self.motion.is_empty()
            && self
                .path
                .iter()
                .map(String::as_str)
                .eq(tokens.iter().copied())
    }

    /// Enter operator composition from typed state (clipboard yank:
    /// `+` register + Yank, counts multiply through the grammar).
    pub(crate) fn begin_operator(&mut self, op: Op, register: Option<char>, count: Option<usize>) {
        self.clear();
        self.state.op = Some(op);
        self.state.register = register;
        self.state.count1 = count;
    }

    /// Hand the typed entry state to a text prompt and ground the walk.
    fn enter_text(&mut self, sigil: Sigil) -> Action {
        let state = std::mem::take(&mut self.state);
        self.clear();
        Action::EnterText { sigil, state }
    }

    /// One visual-mode key. Visual's own rows (the table's `visual`
    /// section, its leader rows included) come first; counts, registers
    /// and the text lines are the ordinary walk; everything else is a
    /// motion or a text object for the grammar.
    pub(crate) fn feed_visual(&mut self, key: Key) -> Action {
        if key == Key::Esc {
            self.clear();
            return Action::Pending;
        }
        // `"x` is the ordinary walker's selector.
        if self.state.register == Some('\0') {
            return self.feed(key);
        }
        if self.motion.is_empty() {
            if self.path.is_empty() {
                match key {
                    Key::Char('"' | ':' | '/' | '?') => return self.feed(key),
                    Key::Char(c)
                        if c.is_ascii_digit() && (c != '0' || self.state.count1.is_some()) =>
                    {
                        return self.feed(key)
                    }
                    _ => {}
                }
            }
            let mut path = self.path.clone();
            path.push(key_token(key));
            if let Some(row) = keymap::find_visual_row(&path) {
                let arg = path.last().and_then(|t| t.chars().last()).unwrap_or('\0');
                match row.handler {
                    Handler::Visual(_) | Handler::Selection(_) | Handler::Leaf(_) => {
                        let (count, register) = (self.state.count(), self.state.register);
                        self.clear();
                        return Action::Row {
                            row,
                            count,
                            register,
                            arg: Some(arg),
                            key: arg,
                        };
                    }
                    Handler::Prefix => {
                        self.path = path;
                        return Action::Pending;
                    }
                    // `space |`: the completing key is the prompt's sigil
                    Handler::TextLine => {
                        if let Some(sigil) = Sigil::of_key(key) {
                            return self.enter_text(sigil);
                        }
                    }
                    // `i<a>` / `a<a>`: the grammar's text objects
                    _ => {}
                }
            } else if keymap::any_visual_child(&path) {
                self.path = path;
                return Action::Pending;
            } else if path[0] == "space" {
                // the leader is Visual's own namespace: what Visual's
                // which-key card does not list is not bound here
                self.clear();
                return Action::Unbound(path.join(" "));
            } else if keymap::find_row(&path).is_none() && keymap::any_child(&path) {
                self.path = path;
                return Action::Pending;
            }
            // not a Visual row: the pending path is motion text, so the
            // sequence parses as one motion (`gg`, `iw`, `'a`)
            for token in std::mem::take(&mut self.path) {
                if token.chars().count() == 1 {
                    self.motion.push_str(&token);
                }
            }
        }
        // arrows speak hjkl at the key layer like everywhere else
        let c = match key {
            Key::Char(c) => c,
            Key::Up => 'k',
            Key::Down => 'j',
            Key::Left => 'h',
            Key::Right => 'l',
            Key::Enter => '\r',
            _ => {
                self.clear();
                return Action::Pending;
            }
        };
        self.motion.push(c);
        match strop_grammar::parse(&self.motion) {
            // an operator Visual has no row for (`=`, `gq`, `zf`): it
            // would wait for a motion that Visual never gives it
            strop_grammar::Parse::Incomplete if Op::from_keys(&self.motion).is_some() => {
                self.invalid()
            }
            strop_grammar::Parse::Incomplete => Action::Pending,
            strop_grammar::Parse::Invalid => self.invalid(),
            strop_grammar::Parse::QueryError(error) => {
                self.clear();
                Action::QueryError(error)
            }
            strop_grammar::Parse::Complete(mut command) => {
                command.count = self.state.count();
                command.register = self.state.register;
                self.clear();
                Action::Grammar(Box::new(command))
            }
        }
    }

    /// One key event in, one typed step out.
    pub(crate) fn feed(&mut self, key: Key) -> Action {
        // Esc/Backspace abort any structural composition (including
        // clipboard yank) — Backspace never edits parser syntax
        let key = if self.at_prefix(&["ctrl-w"]) {
            match window_key(key) {
                Some(key) => key,
                // ctrl-c cancels the prefix, as in vim
                None => {
                    self.clear();
                    return Action::Pending;
                }
            }
        } else {
            key
        };
        if matches!(key, Key::Esc | Key::Backspace) || (key == Key::CtrlC && !self.is_ground()) {
            self.clear();
            return Action::Pending;
        }
        let token = key_token(key);

        // --- register selector absorbs one char — at GROUND only
        // (f" finds a quote; d" is the quote object; only a bare "
        // selects a register)
        if token == "\"" && self.state.op.is_none() && self.path.is_empty() {
            self.state.count_before_register = self.state.count1.take();
            self.state.register = Some('\0');
            return Action::Pending;
        }
        if self.state.register == Some('\0') {
            if let Key::Char(c) = key {
                self.state.register = Some(c);
                self.path.clear();
                return Action::Pending;
            }
            self.clear();
            return Action::Pending;
        }

        // --- operator pending: digits extend count2 (contextual zero),
        // everything else is motion text for the grammar
        if self.state.op.is_some() {
            // an operator awaiting its motion can take a SEARCH as the
            // motion (d/foo⏎): the prompt opens carrying the typed
            // state — counts/register/operator survive the crossing
            // (`g??` is the doubled rot13 operator, not a search)
            if self.motion.is_empty() {
                match key {
                    Key::Char('?') if self.state.op == Some(Op::Rot13) => {}
                    Key::Char('/') => return self.enter_text(Sigil::Search),
                    Key::Char('?') => return self.enter_text(Sigil::SearchBackward),
                    _ => {}
                }
            }
            // after f/F/t/T the next char is the TARGET — digits are
            // text there (0023: df2 deletes through "2")
            let is_find = matches!(self.motion.as_str(), "f" | "F" | "t" | "T");
            if let Key::Char(c) = key {
                if !is_find && c.is_ascii_digit() && (c != '0' || self.state.count2.is_some()) {
                    self.state.count2 = Some(Self::push_digit(self.state.count2, c));
                    return Action::Pending;
                }
            }
            // motion TEXT is literal (0020 §4): a space in /foo bar is
            // a space, not the leader token; Enter completes a search
            // as \r, not the word "enter"
            // a whole motion (after at most a force) may be an arrow, Home
            // or End: `d<Down>` is `dj`, `d<End>` is `d$` (Vim)
            let whole = matches!(self.motion.as_str(), "" | "v" | "V" | "\x16");
            let motion_char = match key {
                Key::Char(c) => c.to_string(),
                Key::Enter => "\r".into(),
                // `d ctrl-v j`: the blockwise force, as the grammar spells it
                Key::CtrlV => "\x16".into(),
                Key::Up if whole => "k".into(),
                Key::Down if whole => "j".into(),
                Key::Left if whole => "h".into(),
                Key::Right if whole => "l".into(),
                Key::Home if whole => "0".into(),
                Key::End if whole => "$".into(),
                _ => return self.invalid(),
            };
            let _ = token;
            self.motion.push_str(&motion_char);
            return match strop_grammar::parse(&self.op_string()) {
                strop_grammar::Parse::Complete(mut cmd) => {
                    cmd.register = self.state.register.filter(|r| *r != '\0');
                    cmd.count = self.state.count();
                    self.clear();
                    Action::Grammar(Box::new(cmd))
                }
                strop_grammar::Parse::Incomplete => Action::Pending,
                strop_grammar::Parse::Invalid => self.invalid(),
                strop_grammar::Parse::QueryError(error) => {
                    self.clear();
                    Action::QueryError(error)
                }
            };
        }

        // --- ground state: counts before anything (contextual zero)
        if let Key::Char(c) = key {
            if self.path.is_empty()
                && c.is_ascii_digit()
                && (c != '0' || self.state.count1.is_some())
            {
                self.state.count1 = Some(Self::push_digit(self.state.count1, c));
                return Action::Pending;
            }
        }

        // --- the trie: extend the path, consult the table
        self.path.push(token);
        let path_str = self.path.concat();
        if let Some(row) = keymap::find_row(&self.path) {
            let row: &'static Binding = row;
            match row.handler {
                Handler::Prefix => Action::Pending,
                Handler::Operator => {
                    // typed op-pending (0016): the operator is machine
                    // state; the motion collects as text for the grammar
                    if let Some(op) = Op::from_keys(&path_str) {
                        self.state.op = Some(op);
                        self.path.clear();
                        self.motion.clear();
                    } else {
                        self.clear();
                    }
                    Action::Pending
                }
                Handler::Motion | Handler::ObjectPrefix => {
                    // single-key grammar atoms ride the grammar too —
                    // the machine's output is always typed
                    match strop_grammar::parse(&path_str) {
                        strop_grammar::Parse::Complete(mut cmd) => {
                            cmd.register = self.state.register;
                            cmd.count = self.state.count();
                            self.clear();
                            Action::Grammar(Box::new(cmd))
                        }
                        strop_grammar::Parse::Incomplete => Action::Pending,
                        strop_grammar::Parse::Invalid => self.invalid(),
                        strop_grammar::Parse::QueryError(error) => {
                            self.clear();
                            Action::QueryError(error)
                        }
                    }
                }
                Handler::AbsorbChar(AbsorbKind::Find) => {
                    // f<c> family: grammar resolves the completed find
                    match strop_grammar::parse(&path_str) {
                        strop_grammar::Parse::Complete(mut cmd) => {
                            cmd.register = self.state.register;
                            cmd.count = self.state.count();
                            self.clear();
                            Action::Grammar(Box::new(cmd))
                        }
                        strop_grammar::Parse::QueryError(error) => {
                            self.clear();
                            Action::QueryError(error)
                        }
                        _ => {
                            self.clear();
                            Action::Pending
                        }
                    }
                }
                Handler::AbsorbChar(_) => {
                    // the placeholder matched this key — it IS the arg
                    let count = self.state.count();
                    let register = self.state.register;
                    let c = self
                        .path
                        .last()
                        .and_then(|t| t.chars().last())
                        .unwrap_or('\0');
                    self.clear();
                    Action::Row {
                        row,
                        count,
                        register,
                        arg: Some(c),
                        key: c,
                    }
                }
                Handler::TextLine => {
                    // A leader can open a text line too ("space |"): the
                    // completing key is the sigil, not the first token's 's'.
                    match Sigil::of_key(key) {
                        Some(sigil) => self.enter_text(sigil),
                        None => {
                            self.clear();
                            Action::Invalid(path_str)
                        }
                    }
                }
                Handler::Alias(_) | Handler::Leaf(_) => {
                    let count = self.state.count();
                    let register = self.state.register;
                    let key = self
                        .path
                        .last()
                        .and_then(|t| t.chars().last())
                        .unwrap_or('\0');
                    self.path.clear();
                    self.state = ParserState::default();
                    Action::Row {
                        row,
                        count,
                        register,
                        arg: None,
                        key,
                    }
                }
                Handler::AbsorbRegister
                | Handler::Soon
                | Handler::Contextual
                | Handler::Visual(_)
                | Handler::Selection(_) => self.invalid(),
            }
        } else if keymap::any_child(&self.path) {
            Action::Pending
        } else if self.path.first().is_some_and(|token| token == "ctrl-w") {
            // ctrl-w owns exactly one following key: an unbound one is
            // reported and dropped, never handed to the grammar
            let keys = self.path.join(" ");
            self.clear();
            Action::Unbound(keys)
        } else {
            // not in the table: maybe a bare grammar atom (motions that
            // need no row), else a dead key — say so (0016)
            match strop_grammar::parse(&path_str) {
                strop_grammar::Parse::Complete(mut cmd) => {
                    cmd.register = self.state.register;
                    cmd.count = self.state.count();
                    self.clear();
                    Action::Grammar(Box::new(cmd))
                }
                strop_grammar::Parse::Incomplete => Action::Pending,
                strop_grammar::Parse::Invalid => {
                    self.clear();
                    Action::Invalid(path_str)
                }
                strop_grammar::Parse::QueryError(error) => {
                    self.clear();
                    Action::QueryError(error)
                }
            }
        }
    }

    /// The motion string as the grammar expects it (op + motion text;
    /// counts/registers inject typed afterwards).
    fn op_string(&self) -> String {
        let mut s = String::new();
        if let Some(o) = self.state.op {
            s.push_str(o.key());
        }
        s.push_str(&self.motion);
        s
    }
}

/// Key events → table tokens (named keys match the table's vocabulary).
fn key_token(key: Key) -> String {
    match key {
        Key::Char(' ') => "space".into(), // the table's leader token
        Key::Char(c) => c.to_string(),
        Key::CtrlSpace => "ctrl-space".into(),
        Key::Home => "home".into(),
        Key::End => "end".into(),
        Key::Delete => "delete".into(),
        Key::CtrlC => "ctrl-c".into(),
        Key::CtrlN => "ctrl-n".into(),
        Key::CtrlP => "ctrl-p".into(),
        Key::CtrlY => "ctrl-y".into(),
        Key::CtrlE => "ctrl-e".into(),
        Key::Esc => "esc".into(),
        Key::Enter => "enter".into(),
        Key::Backspace => "backspace".into(),
        // arrows speak hjkl at the key layer — counts compose through
        // the machine exactly like the letters (0015)
        Key::Up => "k".into(),
        Key::Down => "j".into(),
        Key::Left => "h".into(),
        Key::Right => "l".into(),
        Key::Tab => "tab".into(),
        Key::Backtab => "s-tab".into(),
        Key::CtrlD => "ctrl-d".into(),
        Key::CtrlR => "ctrl-r".into(),
        Key::CtrlO => "ctrl-o".into(),
        Key::CtrlW => "ctrl-w".into(),
        Key::CtrlX => "ctrl-x".into(),
        Key::CtrlA => "ctrl-a".into(),
        Key::CtrlU => "ctrl-u".into(),
        Key::CtrlF => "ctrl-f".into(),
        Key::CtrlB => "ctrl-b".into(),
        // Vim: <PageDown> is CTRL-F, <PageUp> is CTRL-B
        Key::PageDown => "ctrl-f".into(),
        Key::PageUp => "ctrl-b".into(),
        Key::CtrlCaret => "ctrl-^".into(),
        Key::CtrlV => "ctrl-v".into(),
        Key::CtrlL => "ctrl-l".into(),
        Key::CtrlT => "ctrl-t".into(),
        Key::CtrlQ => "ctrl-q".into(),
        Key::CtrlS => "ctrl-s".into(),
        Key::CtrlZ => "ctrl-z".into(),
        Key::Alt(letter) => format!("alt-{letter}"),
    }
}

#[cfg(test)]
mod tests;
