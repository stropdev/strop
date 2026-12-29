//! Receiver-side frame validation (`frames::Mirror`, #1097) and Protocol 3 wire size checks (#1178).
use strop_bridge::{
    codec::{encode, receive},
    frames::{Frames, Grid, Mirror, MirrorError},
    *,
};

fn encode_frame(flow: &mut Frames) -> Frame {
    flow.send_next(|frame| {
        let bytes = encode(&Server::Frame(frame.clone()))?;
        Ok((bytes.len(), frame))
    })
    .unwrap()
    .unwrap()
}

fn default_style() -> StyleEntry {
    StyleEntry {
        fg: 0,
        bg: 1,
        underline: 2,
        modifiers: 3,
    }
}

fn facts(name: &str, mouse: bool) -> Facts {
    Facts {
        title: Some(Title::new(name, false)),
        theme: Some(Theme {
            base: 0x101010,
            text: 0xeeeeee,
            accent: 0xffaa00,
            cursor: 0xeeeeee,
        }),
        mouse_capture: Some(mouse),
    }
}

/// #1097 + BRIDGE-6: `Mirror` reconstructs the exact grid painted by `Frames` across initial
/// full frames, partial row diffs, resizes, and fact updates.
#[test]
fn mirror_tracks_full_diff_resize_and_facts() {
    let kw = StyleEntry {
        fg: cell::Color::Rgb(210, 120, 60).encode(),
        bg: cell::Color::Rgb(20, 20, 24).encode(),
        underline: 0,
        modifiers: cell::Style {
            bold: true,
            ..Default::default()
        }
        .encode(),
    };
    let plain = StyleEntry {
        fg: cell::Color::Rgb(230, 230, 230).encode(),
        bg: cell::Color::Rgb(20, 20, 24).encode(),
        underline: 0,
        modifiers: 0,
    };
    let make = |size: (u16, u16), rows: Vec<Vec<CellSpan>>, cursor, f: Facts| Grid {
        size,
        rows,
        cursor,
        cursor_style: CursorStyle {
            shape: CursorShape::Block,
            blinking: false,
        },
        focus: Focus {
            pane: 1,
            document: 2,
            revision: 3,
        },
        text_input: false,
        facts: f,
    };

    let mut sender = Frames::default();
    let mut mirror = Mirror::new();

    let g1 = make(
        (10, 2),
        vec![
            vec![
                CellSpan {
                    style: kw,
                    cell_width: 3,
                    text: "pub".into(),
                },
                CellSpan {
                    style: plain,
                    cell_width: 7,
                    text: String::new(),
                },
            ],
            vec![CellSpan {
                style: plain,
                cell_width: 10,
                text: String::new(),
            }],
        ],
        Some((3, 0)),
        facts("a.rs", true),
    );
    sender.offer(g1.clone(), false);
    let f1 = encode_frame(&mut sender);
    let wire = encode(&Server::Frame(f1)).unwrap();
    let Some(Server::Frame(f1)) = receive::<Server>(&mut wire.as_slice()).unwrap() else {
        panic!()
    };
    let ack1 = mirror.apply(f1).unwrap();
    assert_eq!(ack1, 1);
    assert_eq!(mirror.rows(), g1.rows.as_slice());
    assert_eq!(mirror.row_text(0), "pub       ");
    assert_eq!(mirror.facts(), &g1.facts);
    sender.acknowledge(ack1).unwrap();

    // Partial diff on row 1 only (different style table order on the wire).
    let mut g2 = g1.clone();
    g2.rows[1] = vec![
        CellSpan {
            style: plain,
            cell_width: 4,
            text: "main".into(),
        },
        CellSpan {
            style: plain,
            cell_width: 6,
            text: String::new(),
        },
    ];
    sender.offer(g2.clone(), false);
    let f2 = encode_frame(&mut sender);
    assert!(!f2.full);
    assert_eq!(f2.rows.len(), 1);
    assert_eq!(f2.styles.len(), 1, "only dirty row's style sent");
    let ack2 = mirror.apply(f2).unwrap();
    assert_eq!(ack2, 2);
    assert_eq!(mirror.rows(), g2.rows.as_slice());
    assert_eq!(mirror.row_text(0), "pub       ");
    assert_eq!(mirror.row_text(1), "main      ");
    sender.acknowledge(ack2).unwrap();

    // Resize triggers a full frame.
    let g3 = make(
        (6, 1),
        vec![vec![CellSpan {
            style: kw,
            cell_width: 6,
            text: "fn f()".into(),
        }]],
        Some((0, 0)),
        facts("b.rs", false),
    );
    sender.offer(g3.clone(), false);
    let f3 = encode_frame(&mut sender);
    assert!(f3.full);
    let ack3 = mirror.apply(f3).unwrap();
    assert_eq!(ack3, 3);
    assert_eq!(mirror.size(), (6, 1));
    assert_eq!(mirror.rows(), g3.rows.as_slice());
    assert_eq!(mirror.facts(), &g3.facts);
}

fn valid_frame(seq: u64, cols: u16, rows: u16, full: bool) -> Frame {
    Frame {
        seq,
        size: (cols, rows),
        full,
        styles: vec![default_style()],
        rows: (0..rows)
            .map(|y| {
                (
                    y,
                    vec![StyledSpan {
                        style_idx: 0,
                        cell_width: cols,
                        text: String::new(),
                    }],
                )
            })
            .collect(),
        cursor: Some((0, 0)),
        cursor_style: CursorStyle::default(),
        focus: Focus::default(),
        text_input: false,
        facts: None,
    }
}

/// #1097 + #1018: `Mirror::apply` rejects sequence, size, resize, row, span, style, cursor,
/// and title violations atomically without mutating state.
#[test]
fn mirror_refuses_every_malformed_frame_atomically() {
    let mut mirror = Mirror::new();
    assert_eq!(mirror.apply(valid_frame(1, 10, 2, true)).unwrap(), 1);
    let snapshot = mirror.clone();

    for bad_seq in [0, 1, 3] {
        assert_eq!(
            mirror.apply(valid_frame(bad_seq, 10, 2, false)),
            Err(MirrorError::Sequence {
                expected: 2,
                got: bad_seq
            })
        );
        assert_eq!(mirror, snapshot);
    }

    for (cols, rows) in [(0, 10), (10, 0), (513, 256)] {
        let mut f = valid_frame(2, 10, 2, true);
        f.size = (cols, rows);
        assert_eq!(
            mirror.apply(f),
            Err(MirrorError::InvalidSize { cols, rows })
        );
        assert_eq!(mirror, snapshot);
    }

    let mut partial_resize = valid_frame(2, 12, 3, false);
    partial_resize.rows.pop();
    assert_eq!(
        mirror.apply(partial_resize),
        Err(MirrorError::ExpectedFullFrame {
            got_rows: 2,
            expected_rows: 3
        })
    );
    assert_eq!(mirror, snapshot);

    let blank = |w| {
        vec![StyledSpan {
            style_idx: 0,
            cell_width: w,
            text: String::new(),
        }]
    };
    let mut dup_row = valid_frame(2, 10, 2, false);
    dup_row.rows = vec![(1, blank(10)), (1, blank(10))];
    assert_eq!(
        mirror.apply(dup_row),
        Err(MirrorError::RowOutOfOrder { row: 1, prev: 1 })
    );
    assert_eq!(mirror, snapshot);

    let mut oob_row = valid_frame(2, 10, 2, false);
    oob_row.rows = vec![(2, blank(10))];
    assert_eq!(
        mirror.apply(oob_row),
        Err(MirrorError::RowOutOfBounds { row: 2, height: 2 })
    );
    assert_eq!(mirror, snapshot);

    let mut empty_span = valid_frame(2, 10, 2, false);
    empty_span.rows[0].1.insert(
        0,
        StyledSpan {
            style_idx: 0,
            cell_width: 0,
            text: String::new(),
        },
    );
    assert_eq!(
        mirror.apply(empty_span),
        Err(MirrorError::EmptySpan { row: 0 })
    );
    assert_eq!(mirror, snapshot);

    let mut bad_style = valid_frame(2, 10, 2, false);
    bad_style.rows[0].1[0].style_idx = 1;
    assert_eq!(
        mirror.apply(bad_style),
        Err(MirrorError::StyleOutOfBounds {
            row: 0,
            style_idx: 1,
            styles: 1
        })
    );
    assert_eq!(mirror, snapshot);

    let mut bad_width = valid_frame(2, 10, 2, false);
    bad_width.rows[0].1[0].cell_width = 9;
    assert_eq!(
        mirror.apply(bad_width),
        Err(MirrorError::RowWidthMismatch {
            row: 0,
            got: 9,
            expected: 10
        })
    );
    assert_eq!(mirror, snapshot);

    for (col, row) in [(10, 0), (0, 2)] {
        let mut bad_cursor = valid_frame(2, 10, 2, false);
        bad_cursor.cursor = Some((col, row));
        assert_eq!(
            mirror.apply(bad_cursor),
            Err(MirrorError::CursorOutOfBounds {
                col,
                row,
                cols: 10,
                rows: 2
            })
        );
        assert_eq!(mirror, snapshot);
    }

    for bad_name in ["a".repeat(Title::MAX_NAME + 1), "bad\x07title".into()] {
        let mut bad_title = valid_frame(2, 10, 2, false);
        bad_title.facts = Some(Facts {
            title: Some(Title {
                name: bad_name,
                dirty: false,
            }),
            theme: None,
            mouse_capture: None,
        });
        assert_eq!(mirror.apply(bad_title), Err(MirrorError::InvalidTitle));
        assert_eq!(mirror, snapshot);
    }
}

/// #1178: Protocol 3 binary styled-span + blank-RLE frames shrink ~10x vs Protocol 2 JSON `Run`s.
#[test]
fn protocol_3_frames_are_an_order_of_magnitude_smaller_than_json_runs() {
    let styles = [
        StyleEntry {
            fg: cell::Color::Rgb(140, 140, 150).encode(),
            bg: cell::Color::Rgb(24, 24, 28).encode(),
            underline: 0,
            modifiers: 0,
        },
        StyleEntry {
            fg: cell::Color::Rgb(210, 130, 70).encode(),
            bg: cell::Color::Rgb(24, 24, 28).encode(),
            underline: 0,
            modifiers: 1,
        },
        StyleEntry {
            fg: cell::Color::Rgb(235, 235, 240).encode(),
            bg: cell::Color::Rgb(24, 24, 28).encode(),
            underline: 0,
            modifiers: 0,
        },
        StyleEntry {
            fg: cell::Color::Rgb(130, 190, 150).encode(),
            bg: cell::Color::Rgb(24, 24, 28).encode(),
            underline: 0,
            modifiers: 0,
        },
    ];
    let (cols, rows_count) = (160u16, 50u16);
    let mut v3_rows = Vec::with_capacity(usize::from(rows_count));
    let mut v2_json_rows: Vec<(u16, Vec<Run>)> = Vec::with_capacity(usize::from(rows_count));
    for y in 0..rows_count {
        let line_no = format!("{:>4} ", y + 1);
        let tokens = [
            (0, line_no.as_str()),
            (1, "pub fn"),
            (2, " apply_frame(&mut self, frame: "),
            (3, "Frame"),
            (2, ") -> Result<u64, Error> {"),
        ];
        let mut row_spans = Vec::new();
        let mut row_runs = Vec::new();
        let mut used = 0u16;
        for (si, text) in tokens {
            let w = text.len() as u16;
            used += w;
            let st = styles[si];
            row_spans.push(CellSpan {
                style: st,
                cell_width: w,
                text: text.to_owned(),
            });
            for ch in text.chars() {
                row_runs.push(Run(
                    1,
                    ch.to_string(),
                    st.fg,
                    st.bg,
                    st.underline,
                    st.modifiers,
                    false,
                ));
            }
        }
        let pad = cols - used;
        row_spans.push(CellSpan {
            style: styles[0],
            cell_width: pad,
            text: String::new(),
        });
        row_runs.push(Run(
            pad,
            " ".into(),
            styles[0].fg,
            styles[0].bg,
            styles[0].underline,
            styles[0].modifiers,
            false,
        ));
        v3_rows.push(row_spans);
        v2_json_rows.push((y, row_runs));
    }

    let mut flow = Frames::default();
    flow.offer(
        Grid {
            size: (cols, rows_count),
            rows: v3_rows.clone(),
            cursor: Some((10, 0)),
            cursor_style: CursorStyle::default(),
            focus: Focus::default(),
            text_input: false,
            facts: Facts::default(),
        },
        true,
    );
    let full_v3 = encode(&Server::Frame(encode_frame(&mut flow))).unwrap();
    let full_v2 = serde_json::to_vec(&v2_json_rows).unwrap();
    assert!(
        full_v3.len() * 10 <= full_v2.len(),
        "expected >=10x reduction on 160x50 full frame: v3={} bytes vs v2_rows_json={} bytes",
        full_v3.len(),
        full_v2.len()
    );

    flow.acknowledge(1).unwrap();
    let mut edited = v3_rows;
    edited[0][2].text = " apply_frame(&mut self, frame:!".into();
    edited[0][2].cell_width += 1;
    edited[0].last_mut().unwrap().cell_width -= 1;
    flow.offer(
        Grid {
            size: (cols, rows_count),
            rows: edited,
            cursor: Some((40, 0)),
            cursor_style: CursorStyle::default(),
            focus: Focus::default(),
            text_input: true,
            facts: Facts::default(),
        },
        false,
    );
    let diff_v3 = encode(&Server::Frame(encode_frame(&mut flow))).unwrap();
    let diff_v2 = serde_json::to_vec(&v2_json_rows[..1]).unwrap();
    assert!(
        diff_v3.len() * 8 <= diff_v2.len(),
        "expected >=8x reduction on 1-row typing diff: v3={} bytes vs v2_row_json={} bytes",
        diff_v3.len(),
        diff_v2.len()
    );
}
