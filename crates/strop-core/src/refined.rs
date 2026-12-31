//! Sovel-DSL refinement types for core editor bounds and identifiers (#1187).
//!
//! Each type validates its invariant in `try_new`, provides zero-cost compile-time
//! `const fn lit::<V>()` for scalar integers, rejects out-of-range Serde inputs,
//! and exports `PREDICATE_LEAN` for formal verification alignment.

/// Bounded tab stop width in spaces (`1..=16`).
#[tauten::refined(value >= 1 && value <= 16, serde)]
pub struct TabWidth(u8);

impl TabWidth {
    pub const DEFAULT: Self = Self::lit::<4>();
}

/// Bounded viewport scrolloff margin (`0..=64` lines).
#[tauten::refined(value <= 64, serde)]
pub struct ScrollMargin(u16);

impl ScrollMargin {
    pub const ZERO: Self = Self::lit::<0>();
}

/// Bounded positive repeat or line count (`1..=10000`).
#[tauten::refined(value >= 1 && value <= 10000, serde)]
pub struct PositiveCount(usize);

impl PositiveCount {
    pub const ONE: Self = Self::lit::<1>();
}

/// Non-empty bounded identifier (e.g. theme, language, or command name, `1..=256` bytes).
#[tauten::refined(!value.is_empty() && value.len() <= 256, serde)]
pub struct Identifier(String);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refined_scalars_validate_const_lit_and_serde() {
        assert_eq!(TabWidth::DEFAULT.get(), 4);
        assert!(TabWidth::try_new(0).is_none());
        assert!(TabWidth::try_new(17).is_none());
        assert_eq!(TabWidth::try_new(8).unwrap().get(), 8);
        assert!(serde_json::from_str::<TabWidth>("0").is_err());
        assert_eq!(serde_json::from_str::<TabWidth>("4").unwrap().get(), 4);
        assert!(!TabWidth::PREDICATE_LEAN.is_empty());

        assert_eq!(ScrollMargin::ZERO.get(), 0);
        assert!(ScrollMargin::try_new(65).is_none());
        assert_eq!(PositiveCount::ONE.get(), 1);
        assert!(PositiveCount::try_new(0).is_none());
    }

    #[test]
    fn refined_identifier_rejects_empty_and_overlong() {
        assert!(Identifier::try_new(String::new()).is_none());
        assert!(Identifier::try_new("a".repeat(257)).is_none());
        assert_eq!(
            serde_json::from_str::<Identifier>("\"copper\"")
                .unwrap()
                .get(),
            "copper"
        );
        assert!(serde_json::from_str::<Identifier>("\"\"").is_err());
    }

    #[test]
    fn pool_and_brand_prototype_holds_generational_and_session_safety() {
        // Evaluation of tauten::pool::Pool<T> & tauten::brand::Brand<'id> (#1187)
        // ahead of Carbon 2 World arena consolidation (#1165).
        let mut docs = tauten::pool::Pool::new();
        let a = docs.insert("alpha".to_owned());
        let b = docs.insert("beta".to_owned());
        let (da, db) = docs.edit_pair(a, b).expect("disjoint handles");
        da.push('!');
        db.push('?');
        assert_eq!(docs.get(a).map(String::as_str), Some("alpha!"));
        assert_eq!(docs.get(b).map(String::as_str), Some("beta?"));
        assert!(docs.edit_pair(a, a).is_none());
        assert_eq!(docs.remove(a), Some("alpha!".to_owned()));
        assert_eq!(docs.get(a), None);

        let sum = tauten::brand::with_brand(|brand| {
            let mut vec = tauten::brand::BrandedVec::new(brand);
            let i0 = vec.push(10usize);
            let i1 = vec.push(32usize);
            *vec.get(i0) + *vec.get(i1)
        });
        assert_eq!(sum, 42);
    }

    #[test]
    fn marked_state_cell_rejects_stale_cross_await_stamps() {
        // Revision-stamped cross-.await evidence (#1197, tauten v2.11.1).
        use tauten::stamped::{Rev, StaleStamp, StateCell};

        #[derive(Debug, tauten::Marked)]
        struct BufferSnapshot {
            revision: Rev,
            text: String,
        }

        let mut cell = StateCell::new(BufferSnapshot {
            revision: Rev::INITIAL,
            text: "draft".to_owned(),
        });

        let fresh = cell.stamp(|s| format!("{} formatted", s.text));
        assert_eq!(fresh.revision(), Rev::INITIAL);
        assert!(cell
            .commit(fresh, |s, formatted| {
                s.text = formatted;
            })
            .is_ok());
        assert_eq!(cell.read().text, "draft formatted");

        // Capture a stamp, then mutate the buffer concurrently (as across an
        // async format/save .await): committing the stale stamp must fail.
        let stale = cell.stamp(|s| s.text.to_uppercase());
        cell.mutate(|s| s.text.push('!'));
        let err = cell
            .commit(stale, |s, formatted| s.text = formatted)
            .expect_err("stale stamp must be refused");
        assert_eq!(
            err,
            StaleStamp {
                expected: Rev::INITIAL.next(),
                actual: Rev::INITIAL.next().next(),
            }
        );
        assert_eq!(cell.read().text, "draft formatted!");
    }

    #[test]
    fn worker_ids_conforms_to_ticket_machine() {
        // Conformance driver over shipped `WorkerIds` (#1197, tauten v2.11.1).
        use crate::worker::WorkerIds;
        use tauten::machine::{verify_driver_conformance, Machine, WorldDriver};

        #[derive(Clone, Debug, PartialEq, Eq)]
        struct TicketModel {
            last: u64,
            issued: u64,
        }

        #[derive(Clone, Debug, PartialEq, Eq)]
        enum TicketEvent {
            Allocate,
        }

        #[derive(Clone, Debug, PartialEq, Eq)]
        enum TicketCmd {
            Issued(u64),
            Exhausted,
        }

        #[derive(tauten::Conform)]
        struct TicketMachine;

        impl Machine for TicketMachine {
            type State = TicketModel;
            type Event = TicketEvent;
            type Command = TicketCmd;

            fn invariant(state: &Self::State) -> bool {
                state.issued == state.last
            }

            fn step(state: &Self::State, event: Self::Event) -> (Self::State, Vec<Self::Command>) {
                match event {
                    TicketEvent::Allocate => match state.last.checked_add(1) {
                        Some(next) => (
                            TicketModel {
                                last: next,
                                issued: state.issued + 1,
                            },
                            vec![TicketCmd::Issued(next)],
                        ),
                        None => (state.clone(), vec![TicketCmd::Exhausted]),
                    },
                }
            }
        }

        struct WorkerIdsDriver {
            ids: WorkerIds,
            last: u64,
            issued: u64,
            world_log: Vec<TicketCmd>,
        }

        impl WorldDriver<TicketMachine> for WorkerIdsDriver {
            fn state(&self) -> TicketModel {
                TicketModel {
                    last: self.last,
                    issued: self.issued,
                }
            }

            fn handle(&mut self, event: TicketEvent) -> Result<(), String> {
                match event {
                    TicketEvent::Allocate => match self.ids.allocate() {
                        Ok(id) => {
                            self.last = id.get();
                            self.issued += 1;
                            self.world_log.push(TicketCmd::Issued(id.get()));
                        }
                        Err(_) => self.world_log.push(TicketCmd::Exhausted),
                    },
                }
                Ok(())
            }

            fn drain_world_log(&mut self) -> Vec<TicketCmd> {
                std::mem::take(&mut self.world_log)
            }
        }

        let mut driver = WorkerIdsDriver {
            ids: WorkerIds::default(),
            last: 0,
            issued: 0,
            world_log: Vec::new(),
        };
        let trace = vec![TicketEvent::Allocate; 8];
        let final_state = verify_driver_conformance::<TicketMachine, _>(
            TicketModel { last: 0, issued: 0 },
            &mut driver,
            &trace,
        )
        .expect("WorkerIds must conform to TicketMachine");
        assert_eq!(final_state.last, 8);
    }
}
