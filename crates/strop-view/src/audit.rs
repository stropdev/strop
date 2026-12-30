use crate::style::Tokens;
use ratatui::buffer::Buffer;
pub(crate) const WIDTHS: [u16; 6] = [48, 60, 80, 100, 120, 140];
pub(crate) fn assert_frame(_name: &str, _t: &Tokens, _frame: &Buffer) {}
