//! Ring-0 bridge protocol machines (`#514`, `docs/specs/bridge.md`).
//!
//! Pure, total, `no_std` step functions for:
//! - `BRIDGE-3`: symmetric handshake negotiation (`negotiate`).
//! - `BRIDGE-5` & `BRIDGE-8`: windowed flow control and cumulative
//!   acknowledgements (`can_send`, `next_seq`, `ack_release`).
//! - `BRIDGE-6` & `BRIDGE-7`: frame header checks, interned row diffing,
//!   atomic mirror application, and fact delta/apply (`frame_is_full`,
//!   `validate_frame_header`, `encode_row_diff`, `apply_row_diff`,
//!   `diff_facts`, `apply_facts`).
//! - `BRIDGE-9`: monotonic single-outstanding clipboard read ticket
//!   (`clipboard_begin_read`, `clipboard_accept_reply`, `clipboard_abort_read`).

use alloc::vec::Vec;

use crate::roomy;

/// Maximum unacknowledged frames in flight when bytes stay below [`BYTE_BUDGET`].
pub const FRAME_CAP: usize = 8;
/// Soft byte budget for unacknowledged frames in flight (32 KiB).
pub const BYTE_BUDGET: usize = 32_768;

/// Handshake capabilities advertised in `Hello` (`BRIDGE-3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HelloCaps {
    pub protocol: u32,
    pub lowest: u32,
    pub cap_bits: u64,
    pub color_depth: u8,
}

/// Agreed protocol version, capability bitmask, and color depth (`BRIDGE-3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgreedCaps {
    pub protocol: u32,
    pub cap_bits: u64,
    pub color_depth: u8,
}

/// One unacknowledged frame entry in `Frames::in_flight`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InFlight {
    pub seq: u64,
    pub bytes: usize,
}

/// Grid dimensions `(cols, rows)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridDims {
    pub cols: u16,
    pub rows: u16,
}

/// Incoming frame header validated by `Mirror::apply` (`BRIDGE-6`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader {
    pub seq: u64,
    pub dims: GridDims,
    pub full: bool,
    pub carried_rows: usize,
}

/// One dirty row `(row, id)` over host-interned row IDs (`BRIDGE-6`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowUpdate {
    pub row: usize,
    pub id: u64,
}

/// Clipboard read ticket state (`BRIDGE-9`): strictly monotonic `last_id`,
/// at most one pending read `pending`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipboardTicket {
    pub last_id: u64,
    pub pending: Option<u64>,
}

/// `BRIDGE-3`: symmetric handshake negotiation. Both sides compute the same
/// highest common protocol, intersected known capability mask, and narrower
/// color depth (larger `u8` discriminant: `Ansi16 = 2` > `Ansi256 = 1` >
/// `TrueColor = 0`), or both refuse (`None`).
pub fn negotiate(local: HelloCaps, peer: HelloCaps, known_caps_mask: u64) -> Option<AgreedCaps> {
    let protocol = if local.protocol <= peer.protocol {
        local.protocol
    } else {
        peer.protocol
    };
    if protocol < local.lowest || protocol < peer.lowest {
        return None;
    }
    let cap_bits = (local.cap_bits & peer.cap_bits) & known_caps_mask;
    let color_depth = if local.color_depth >= peer.color_depth {
        local.color_depth
    } else {
        peer.color_depth
    };
    Some(AgreedCaps {
        protocol,
        cap_bits,
        color_depth,
    })
}

/// `BRIDGE-5`: a frame may be sent when nothing is in flight, or when fewer
/// than `FRAME_CAP` frames are unacknowledged and their total encoded bytes
/// are strictly below `BYTE_BUDGET`.
pub fn can_send(in_flight_count: usize, in_flight_bytes: usize) -> bool {
    if in_flight_count == 0 {
        return true;
    }
    in_flight_count < FRAME_CAP && in_flight_bytes < BYTE_BUDGET
}

/// `BRIDGE-5`: allocate the next frame sequence number (`seq + 1`), failing
/// only at `u64::MAX`.
pub fn next_seq(seq: u64) -> Option<u64> {
    if seq == u64::MAX {
        None
    } else {
        Some(seq + 1)
    }
}

/// `BRIDGE-5`, `BRIDGE-8`: cumulative frame acknowledgement.
///
/// Returns `None` if `ack == 0` or `ack > seq` (frame never sent: ends the
/// session). Otherwise returns `Some((released_count, remaining_bytes))`
/// releasing every leading entry of `in_flight` with `entry.seq <= ack`.
pub fn ack_release(
    seq: u64,
    ack: u64,
    in_flight: &[InFlight],
    in_flight_bytes: usize,
) -> Option<(usize, usize)> {
    if ack == 0 || ack > seq {
        return None;
    }
    let mut dropped = 0usize;
    let mut bytes = in_flight_bytes;
    while dropped < in_flight.len() {
        if in_flight[dropped].seq <= ack {
            bytes = bytes.saturating_sub(in_flight[dropped].bytes);
            dropped += 1;
        } else {
            break;
        }
    }
    Some((dropped, bytes))
}

/// `BRIDGE-6`, `BRIDGE-7`: whether the next frame must be full (no previous
/// sent base, explicit repaint requested, or grid dimensions changed).
pub fn frame_is_full(
    has_base: bool,
    full_requested: bool,
    base_dims: GridDims,
    next_dims: GridDims,
) -> bool {
    !has_base
        || full_requested
        || base_dims.cols != next_dims.cols
        || base_dims.rows != next_dims.rows
}

/// `BRIDGE-6`: validate an incoming frame's header against the receiver's
/// `last_seq`, current grid dimensions, and `max_cells` ceiling.
pub fn validate_frame_header(
    last_seq: u64,
    cur_dims: GridDims,
    header: FrameHeader,
    max_cells: u32,
) -> bool {
    if last_seq == u64::MAX || header.seq != last_seq + 1 {
        return false;
    }
    if header.dims.cols == 0 || header.dims.rows == 0 {
        return false;
    }
    let cells = (header.dims.cols as u32) * (header.dims.rows as u32);
    if cells > max_cells {
        return false;
    }
    if (cur_dims.cols != header.dims.cols || cur_dims.rows != header.dims.rows || header.full)
        && header.carried_rows != header.dims.rows as usize
    {
        return false;
    }
    true
}

fn push_all_rows(next: &[u64], out: &mut Vec<RowUpdate>) {
    let mut i = 0usize;
    while i < next.len() {
        out.push(RowUpdate {
            row: i,
            id: next[i],
        });
        i += 1;
    }
}

fn push_changed_rows(base: &[u64], next: &[u64], out: &mut Vec<RowUpdate>) {
    let mut i = 0usize;
    while i < next.len() {
        let id = next[i];
        if base[i] != id {
            out.push(RowUpdate { row: i, id });
        }
        i += 1;
    }
}

/// `BRIDGE-6`, `BRIDGE-7`: compute the dirty row updates over interned row IDs
/// needed to transform `base` into `next`.
///
/// Clears `out` before writing. Emits every row in ascending order when `full`
/// or `base.len() != next.len()`; otherwise emits only rows with
/// `base[i] != next[i]`. Returns `false` if `roomy` refuses `next.len()`.
pub fn encode_row_diff(base: &[u64], next: &[u64], full: bool, out: &mut Vec<RowUpdate>) -> bool {
    *out = Vec::new();
    if !roomy(0, next.len(), 0) {
        return false;
    }
    if full || base.len() != next.len() {
        push_all_rows(next, out);
    } else {
        push_changed_rows(base, next, out);
    }
    true
}

fn updates_valid(height: usize, updates: &[RowUpdate]) -> bool {
    let mut i = 0usize;
    while i < updates.len() {
        let idx = updates[i].row;
        if idx >= height {
            return false;
        }
        if i > 0 && idx <= updates[i - 1].row {
            return false;
        }
        i += 1;
    }
    true
}

fn fill_mirror(mirror: &mut Vec<u64>, updates: &[RowUpdate]) {
    *mirror = Vec::new();
    let mut j = 0usize;
    while j < updates.len() {
        mirror.push(updates[j].id);
        j += 1;
    }
}

fn patch_mirror(mirror: &mut [u64], updates: &[RowUpdate]) {
    let mut j = 0usize;
    while j < updates.len() {
        let idx = updates[j].row;
        if idx < mirror.len() {
            mirror[idx] = updates[j].id;
        }
        j += 1;
    }
}

/// `BRIDGE-6`: atomically validate and apply `updates` to the receiver's
/// mirrored interned row IDs.
///
/// Returns `false` without mutating `mirror` if `!roomy`, if a full/resized
/// frame does not carry all `height` rows, or if any row index is out of
/// bounds or not strictly ascending.
pub fn apply_row_diff(
    mirror: &mut Vec<u64>,
    height: usize,
    full: bool,
    updates: &[RowUpdate],
) -> bool {
    if !roomy(0, height, updates.len()) {
        return false;
    }
    if (full || mirror.len() != height) && updates.len() != height {
        return false;
    }
    if !updates_valid(height, updates) {
        return false;
    }
    if full || mirror.len() != height {
        fill_mirror(mirror, updates);
    } else {
        patch_mirror(mirror, updates);
    }
    true
}

/// `BRIDGE-6` (D-035): decide whether a frame carries interned `next_facts`.
pub fn diff_facts(
    base_facts: u64,
    next_facts: u64,
    has_base: bool,
    full: bool,
    next_nonempty: bool,
) -> Option<u64> {
    if next_nonempty && (!has_base || full || base_facts != next_facts) {
        Some(next_facts)
    } else {
        None
    }
}

/// `BRIDGE-6` (D-035): apply an incoming frame's optional interned facts.
pub fn apply_facts(cur_facts: u64, frame_facts: Option<u64>) -> u64 {
    match frame_facts {
        Some(next) => next,
        None => cur_facts,
    }
}

/// `BRIDGE-9`: start a new clipboard read. Refuses (`None`) if a read is
/// already pending or `last_id == u64::MAX`. Otherwise allocates
/// `id = last_id + 1` and installs it as the sole pending read.
pub fn clipboard_begin_read(ticket: ClipboardTicket) -> Option<(ClipboardTicket, u64)> {
    let pending = ticket.pending;
    match pending {
        Some(_) => None,
        None => {
            if ticket.last_id == u64::MAX {
                None
            } else {
                let id = ticket.last_id + 1;
                Some((
                    ClipboardTicket {
                        last_id: id,
                        pending: Some(id),
                    },
                    id,
                ))
            }
        }
    }
}

/// `BRIDGE-9`: apply a clipboard reply carrying `id`. Accepts (`true`) and
/// clears `pending` iff `pending == Some(id)`; ignores stale or unmatched IDs
/// (`false`, leaving `ticket` unchanged).
pub fn clipboard_accept_reply(ticket: ClipboardTicket, id: u64) -> (ClipboardTicket, bool) {
    let pending = ticket.pending;
    match pending {
        Some(current) => {
            if current == id {
                (
                    ClipboardTicket {
                        last_id: ticket.last_id,
                        pending: None,
                    },
                    true,
                )
            } else {
                (ticket, false)
            }
        }
        None => (ticket, false),
    }
}

/// `BRIDGE-9`: abort/timeout/disconnect the pending clipboard read without
/// resetting `last_id`, so old IDs are never reused across timeouts or
/// reattaches.
pub fn clipboard_abort_read(ticket: ClipboardTicket) -> (ClipboardTicket, Option<u64>) {
    (
        ClipboardTicket {
            last_id: ticket.last_id,
            pending: None,
        },
        ticket.pending,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn negotiate_window_diff_and_clipboard_ticket() {
        let a = HelloCaps {
            protocol: 3,
            lowest: 2,
            cap_bits: 0b1011,
            color_depth: 0,
        };
        let b = HelloCaps {
            protocol: 2,
            lowest: 2,
            cap_bits: 0b0111,
            color_depth: 2,
        };
        assert_eq!(negotiate(a, b, 0b0011), negotiate(b, a, 0b0011));
        assert_eq!(
            negotiate(a, b, 0b0011),
            Some(AgreedCaps {
                protocol: 2,
                cap_bits: 0b0011,
                color_depth: 2,
            })
        );

        assert!(can_send(0, BYTE_BUDGET + 100));
        assert!(can_send(FRAME_CAP - 1, BYTE_BUDGET - 1));
        assert!(!can_send(FRAME_CAP, 0));
        assert!(!can_send(1, BYTE_BUDGET));

        let flight = [
            InFlight { seq: 2, bytes: 100 },
            InFlight { seq: 3, bytes: 250 },
            InFlight { seq: 5, bytes: 400 },
        ];
        assert_eq!(ack_release(5, 0, &flight, 750), None);
        assert_eq!(ack_release(5, 6, &flight, 750), None);
        assert_eq!(ack_release(5, 1, &flight, 750), Some((0, 750)));
        assert_eq!(ack_release(5, 3, &flight, 750), Some((2, 400)));

        let mut out = Vec::new();
        let base = [10u64, 20, 30];
        let next = [10u64, 99, 30];
        assert!(encode_row_diff(&base, &next, false, &mut out));
        assert_eq!(out, vec![RowUpdate { row: 1, id: 99 }]);
        let mut mirror = base.to_vec();
        assert!(apply_row_diff(&mut mirror, 3, false, &out));
        assert_eq!(mirror, next);

        let t0 = ClipboardTicket {
            last_id: 0,
            pending: None,
        };
        let (t1, id1) = clipboard_begin_read(t0).unwrap();
        assert_eq!(id1, 1);
        assert!(clipboard_begin_read(t1).is_none());
        assert_eq!(clipboard_accept_reply(t1, 99), (t1, false));
        let (t2, aborted) = clipboard_abort_read(t1);
        assert_eq!(aborted, Some(1));
        assert_eq!(clipboard_accept_reply(t2, 1), (t2, false));
        let (t3, id2) = clipboard_begin_read(t2).unwrap();
        assert_eq!(id2, 2);
        assert_eq!(
            clipboard_accept_reply(t3, 2),
            (
                ClipboardTicket {
                    last_id: 2,
                    pending: None
                },
                true
            )
        );
    }
}
