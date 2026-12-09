//! One case for each key `docs/vim-compat.md` documents that no other list
//! reached (`coverage.rs` finds them). Each is the shortest sequence that
//! shows the key doing something to the state the harness compares.

use super::Case;

const WORDS: &str = "alpha beta gamma\n  delta epsilon\n\nzeta eta\ntheta\n";
const LONG: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n";
const SPACED: &str = "  indented line   \nnext\n";

#[rustfmt::skip]
pub const CASES: &[Case] = &[
    // motions
    ("g$ goes to the line's last character", SPACED, "g$x"),
    ("g^ goes to the first non-blank", SPACED, "$g^x"),
    ("g; goes to the older change", WORDS, "xjjxggg;x"),
    ("g, goes to the newer change", WORDS, "xjjxggg;g;g,x"),
    ("zt puts the cursor line at the top", LONG, "5Gztx"),
    ("zb puts the cursor line at the bottom", LONG, "5Gzbx"),
    ("ctrl-f scrolls a page", LONG, "<c-f>x"),
    ("ctrl-l repaints", WORDS, "w<c-l>x"),
    // search
    ("gN selects the previous match", WORDS, "G$/a<cr>gNd"),
    ("q? opens the search history window", WORDS, "q?:q<cr>x"),
    // registers
    ("a named register yanks", WORDS, "\"ayyj\"ap"),
    ("a named register pastes before", WORDS, "\"ayyj\"aP"),
    // windows
    ("ctrl-w l moves right", WORDS, "<c-w>v<c-w>l"),
    ("ctrl-w p goes to the last used", WORDS, "<c-w>v<c-w>l<c-w>p"),
    ("ctrl-w o keeps only this window", WORDS, "<c-w>v<c-w>s<c-w>o"),
    ("ctrl-w q quits a window", WORDS, "<c-w>v<c-w>q"),
    ("ctrl-w = equalises", WORDS, "<c-w>v<c-w>="),
    // command line
    (":w writes and keeps the buffer", WORDS, "x:w<cr>x"),
    (":up writes only when modified", WORDS, ":up<cr>x:up<cr>"),
    (":wa writes every buffer", WORDS, "x:wa<cr>x"),
    (":noh clears the highlight", WORDS, "/beta<cr>:noh<cr>x"),
    (":%!sort filters the lines", "c\nb\na\n", ":%!sort<cr>"),
    (":.!tr filters one line", "abc\ndef\n", ":.!tr a-z A-Z<cr>"),
    (":cd to the same directory", WORDS, ":cd .<cr>x"),
    (":bn with one buffer", WORDS, ":bn<cr>x"),
    (":bp with one buffer", WORDS, ":bp<cr>x"),
    (":b to the buffer itself", WORDS, ":b1<cr>x"),
    (":e! reloads the file", WORDS, "x:e!<cr>"),
    (":e reloads when unmodified", WORDS, ":e<cr>x"),
    (":pwd is no change", WORDS, ":pwd<cr>x"),
    (":se readonly is a setting", WORDS, ":se noro<cr>x"),
    (":vie opens a file readonly", WORDS, ":vie fixture.txt<cr>"),
];
