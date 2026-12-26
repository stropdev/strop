//! Colour and attribute codes shared by the bridge and recorded frames (BRIDGE-20).
//! `Run` still carries the numbers, not the Rust representation of these types.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Default,
    /// ANSI names from black (1) to bright white (16), not palette indices.
    Named(u8),
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl Color {
    pub fn encode(self) -> u32 {
        match self {
            Self::Default => 0,
            Self::Named(name) => {
                debug_assert!((1..=16).contains(&name));
                u32::from(name)
            }
            Self::Indexed(index) => u32::from_be_bytes([0, 0, 1, index]),
            Self::Rgb(r, g, b) => u32::from_be_bytes([1, r, g, b]),
        }
    }

    pub fn decode(code: u32) -> Option<Self> {
        match code.to_be_bytes() {
            [0, 0, 0, 0] => Some(Self::Default),
            [0, 0, 0, name @ 1..=16] => Some(Self::Named(name)),
            [0, 0, 1, index] => Some(Self::Indexed(index)),
            [1, r, g, b] => Some(Self::Rgb(r, g, b)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Underline {
    #[default]
    None,
    Single,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: Underline,
    pub slow_blink: bool,
    pub rapid_blink: bool,
    pub reverse: bool,
    pub hidden: bool,
    pub crossed_out: bool,
}

const BOLD: u16 = 1;
const DIM: u16 = 2;
const ITALIC: u16 = 4;
const UNDERLINE: u16 = 8;
const SLOW_BLINK: u16 = 16;
const RAPID_BLINK: u16 = 32;
const REVERSE: u16 = 64;
const HIDDEN: u16 = 128;
const CROSSED_OUT: u16 = 256;

impl Style {
    pub fn encode(self) -> u16 {
        let mut bits = 0;
        for (enabled, flag) in [
            (self.bold, BOLD),
            (self.dim, DIM),
            (self.italic, ITALIC),
            (self.underline == Underline::Single, UNDERLINE),
            (self.slow_blink, SLOW_BLINK),
            (self.rapid_blink, RAPID_BLINK),
            (self.reverse, REVERSE),
            (self.hidden, HIDDEN),
            (self.crossed_out, CROSSED_OUT),
        ] {
            if enabled {
                bits |= flag;
            }
        }
        bits
    }

    pub fn decode(bits: u16) -> Self {
        Self {
            bold: bits & BOLD != 0,
            dim: bits & DIM != 0,
            italic: bits & ITALIC != 0,
            underline: if bits & UNDERLINE != 0 {
                Underline::Single
            } else {
                Underline::None
            },
            slow_blink: bits & SLOW_BLINK != 0,
            rapid_blink: bits & RAPID_BLINK != 0,
            reverse: bits & REVERSE != 0,
            hidden: bits & HIDDEN != 0,
            crossed_out: bits & CROSSED_OUT != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_keep_the_wire_numbers_and_gaps() {
        let pin = |color: Color, code| {
            assert_eq!(color.encode(), code);
            assert_eq!(Color::decode(code), Some(color));
        };
        pin(Color::Default, 0);
        for name in 1..=16 {
            pin(Color::Named(name), u32::from(name));
        }
        for index in 0..=255 {
            pin(Color::Indexed(index), 256 + u32::from(index));
            let n = u32::from(index);
            pin(Color::Rgb(index, 0, 0), 0x01000000 | (n << 16));
            pin(Color::Rgb(0, index, 0), 0x01000000 | (n << 8));
            pin(Color::Rgb(0, 0, index), 0x01000000 | n);
        }
        pin(Color::Rgb(255, 255, 255), 0x01ffffff);
        for gap in [17, 255, 512, 0xffffff, 0x02000000, u32::MAX] {
            assert_eq!(Color::decode(gap), None);
        }
    }

    #[test]
    fn the_mock_reader_uses_the_same_cell_codes() {
        let runs: Vec<crate::Run> =
            serde_json::from_str(include_str!("../tests/cell-codes.json")).unwrap();
        let rgb = Color::Rgb(1, 2, 3).encode();
        let reset = Color::Default.encode();
        let bold = Style {
            bold: true,
            ..Style::default()
        };
        let italic = Style {
            italic: true,
            ..Style::default()
        };
        let underline = Style {
            underline: Underline::Single,
            ..Style::default()
        };
        assert_eq!(
            runs,
            [
                crate::Run(1, "b".into(), rgb, reset, reset, bold.encode(), false),
                crate::Run(1, "i".into(), reset, rgb, reset, italic.encode(), false),
                crate::Run(1, "u".into(), reset, reset, rgb, underline.encode(), false),
            ]
        );
    }

    #[test]
    fn all_nine_attributes_are_independent_and_ignore_reserved_bits() {
        for bits in 0u16..=511 {
            let style = Style {
                bold: bits & 1 != 0,
                dim: bits & 2 != 0,
                italic: bits & 4 != 0,
                underline: if bits & 8 != 0 {
                    Underline::Single
                } else {
                    Underline::None
                },
                slow_blink: bits & 16 != 0,
                rapid_blink: bits & 32 != 0,
                reverse: bits & 64 != 0,
                hidden: bits & 128 != 0,
                crossed_out: bits & 256 != 0,
            };
            assert_eq!(style.encode(), bits);
            assert_eq!(Style::decode(bits), style);
            assert_eq!(Style::decode(bits | 0xfe00), style);
        }
    }
}
