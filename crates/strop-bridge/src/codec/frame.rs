//! Binary encoding and decoding of Protocol 3 `Server::Frame` (`0x20`).
use super::{invalid, too_wide, WireReader, WireWriter, TAG_FRAME};
use crate::{CursorShape, CursorStyle, Facts, Focus, Frame, StyleEntry, StyledSpan, Theme, Title};
use std::io;

const FLAG_FULL_FRAME: u16 = 1 << 0;
const FLAG_CURSOR_VISIBLE: u16 = 1 << 1;
const FLAG_TEXT_INPUT: u16 = 1 << 2;
const FLAG_HAS_FACTS: u16 = 1 << 3;
const FLAG_KNOWN_MASK: u16 =
    FLAG_FULL_FRAME | FLAG_CURSOR_VISIBLE | FLAG_TEXT_INPUT | FLAG_HAS_FACTS;

const FACT_TITLE: u8 = 1 << 0;
const FACT_THEME: u8 = 1 << 1;
const FACT_MOUSE_CAPTURE: u8 = 1 << 2;
const FACT_KNOWN_MASK: u8 = FACT_TITLE | FACT_THEME | FACT_MOUSE_CAPTURE;

pub(super) fn write_frame(out: &mut WireWriter, frame: &Frame) -> io::Result<()> {
    out.write_u8(TAG_FRAME)?;
    out.write_u64(frame.seq)?;
    out.write_u16(frame.size.0)?;
    out.write_u16(frame.size.1)?;
    let mut flags = 0u16;
    if frame.full {
        flags |= FLAG_FULL_FRAME;
    }
    if frame.cursor.is_some() {
        flags |= FLAG_CURSOR_VISIBLE;
    }
    if frame.text_input {
        flags |= FLAG_TEXT_INPUT;
    }
    if frame.facts.is_some() {
        flags |= FLAG_HAS_FACTS;
    }
    out.write_u16(flags)?;
    let (cx, cy) = frame.cursor.unwrap_or((0, 0));
    out.write_u16(cx)?;
    out.write_u16(cy)?;
    let shape = match frame.cursor_style.shape {
        CursorShape::Block => 0u8,
        CursorShape::Bar => 1,
        CursorShape::Underline => 2,
    };
    out.write_u8(shape | if frame.cursor_style.blinking { 0x80 } else { 0 })?;
    out.write_u8(0)?;
    out.write_u32(frame.focus.pane)?;
    out.write_u64(frame.focus.document)?;
    out.write_u64(frame.focus.revision)?;

    write_styles_and_rows(out, &frame.styles, &frame.rows)?;
    if let Some(facts) = &frame.facts {
        write_facts(out, facts)?;
    }
    Ok(())
}

fn write_styles_and_rows(
    out: &mut WireWriter,
    styles: &[StyleEntry],
    rows: &[(u16, Vec<StyledSpan>)],
) -> io::Result<()> {
    let style_count = u16::try_from(styles.len()).map_err(too_wide)?;
    out.write_u16(style_count)?;
    for style in styles {
        out.write_u32(style.fg)?;
        out.write_u32(style.bg)?;
        out.write_u32(style.underline)?;
        out.write_u16(style.modifiers)?;
    }
    let row_count = u16::try_from(rows.len()).map_err(too_wide)?;
    out.write_u16(row_count)?;
    for (row_idx, spans) in rows {
        out.write_u16(*row_idx)?;
        let span_count = u16::try_from(spans.len()).map_err(too_wide)?;
        out.write_u16(span_count)?;
        for span in spans {
            out.write_u16(span.style_idx)?;
            out.write_u16(span.cell_width)?;
            out.write_str16(&span.text)?;
        }
    }
    Ok(())
}

fn write_facts(out: &mut WireWriter, facts: &Facts) -> io::Result<()> {
    let mut mask = 0u8;
    if facts.title.is_some() {
        mask |= FACT_TITLE;
    }
    if facts.theme.is_some() {
        mask |= FACT_THEME;
    }
    if facts.mouse_capture.is_some() {
        mask |= FACT_MOUSE_CAPTURE;
    }
    out.write_u8(mask)?;
    if let Some(title) = &facts.title {
        out.write_bool(title.dirty)?;
        out.write_str16(&title.name)?;
    }
    if let Some(theme) = &facts.theme {
        out.write_u32(theme.base)?;
        out.write_u32(theme.text)?;
        out.write_u32(theme.accent)?;
        out.write_u32(theme.cursor)?;
    }
    if let Some(mouse) = facts.mouse_capture {
        out.write_bool(mouse)?;
    }
    Ok(())
}

pub(super) fn read_frame(input: &mut WireReader<'_>) -> io::Result<Frame> {
    let seq = input.read_u64()?;
    let cols = input.read_u16()?;
    let rows_height = input.read_u16()?;
    let flags = input.read_u16()?;
    if flags & !FLAG_KNOWN_MASK != 0 {
        return Err(invalid("unknown bridge Frame flag bits"));
    }
    let full = flags & FLAG_FULL_FRAME != 0;
    let cursor_visible = flags & FLAG_CURSOR_VISIBLE != 0;
    let text_input = flags & FLAG_TEXT_INPUT != 0;
    let has_facts = flags & FLAG_HAS_FACTS != 0;
    let cx = input.read_u16()?;
    let cy = input.read_u16()?;
    let cursor = cursor_visible.then_some((cx, cy));
    let cursor_byte = input.read_u8()?;
    if cursor_byte & 0x7c != 0 {
        return Err(invalid("unknown bridge cursor_style bits"));
    }
    let shape = match cursor_byte & 0x03 {
        0 => CursorShape::Block,
        1 => CursorShape::Bar,
        2 => CursorShape::Underline,
        _ => return Err(invalid("invalid bridge CursorShape")),
    };
    let cursor_style = CursorStyle {
        shape,
        blinking: cursor_byte & 0x80 != 0,
    };
    if input.read_u8()? != 0 {
        return Err(invalid("non-zero bridge Frame padding byte"));
    }
    let focus = Focus {
        pane: input.read_u32()?,
        document: input.read_u64()?,
        revision: input.read_u64()?,
    };
    let (styles, rows) = read_styles_and_rows(input)?;
    let facts = if has_facts {
        Some(read_facts(input)?)
    } else {
        None
    };
    Ok(Frame {
        seq,
        size: (cols, rows_height),
        full,
        styles,
        rows,
        cursor,
        cursor_style,
        focus,
        text_input,
        facts,
    })
}

type DirtyRows = Vec<(u16, Vec<StyledSpan>)>;

fn read_styles_and_rows(input: &mut WireReader<'_>) -> io::Result<(Vec<StyleEntry>, DirtyRows)> {
    let style_count = usize::from(input.read_u16()?);
    let mut styles = Vec::with_capacity(style_count.min(256));
    for _ in 0..style_count {
        styles.push(StyleEntry {
            fg: input.read_u32()?,
            bg: input.read_u32()?,
            underline: input.read_u32()?,
            modifiers: input.read_u16()?,
        });
    }
    let row_count = usize::from(input.read_u16()?);
    let mut rows = Vec::with_capacity(row_count.min(256));
    for _ in 0..row_count {
        let row_idx = input.read_u16()?;
        let span_count = usize::from(input.read_u16()?);
        let mut spans = Vec::with_capacity(span_count.min(128));
        for _ in 0..span_count {
            let style_idx = input.read_u16()?;
            let cell_width = input.read_u16()?;
            let text = input.read_str16()?;
            spans.push(StyledSpan {
                style_idx,
                cell_width,
                text,
            });
        }
        rows.push((row_idx, spans));
    }
    Ok((styles, rows))
}

fn read_facts(input: &mut WireReader<'_>) -> io::Result<Facts> {
    let mask = input.read_u8()?;
    if mask & !FACT_KNOWN_MASK != 0 {
        return Err(invalid("unknown bridge Facts mask bits"));
    }
    let title = if mask & FACT_TITLE != 0 {
        let dirty = input.read_bool()?;
        let name = input.read_str16()?;
        Some(Title { name, dirty })
    } else {
        None
    };
    let theme = if mask & FACT_THEME != 0 {
        Some(Theme {
            base: input.read_u32()?,
            text: input.read_u32()?,
            accent: input.read_u32()?,
            cursor: input.read_u32()?,
        })
    } else {
        None
    };
    let mouse_capture = if mask & FACT_MOUSE_CAPTURE != 0 {
        Some(input.read_bool()?)
    } else {
        None
    };
    Ok(Facts {
        title,
        theme,
        mouse_capture,
    })
}
