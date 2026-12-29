use super::{CancelReason, Control};

#[test]
fn wire_order_waits_for_submission_or_physical_finish_not_logical_cancellation() {
    for finish_before_submit in [false, true] {
        let control = Control::new();
        assert!(control.state.lock().awaiting_submission());
        control.cancel(CancelReason::Superseded);
        assert!(control.state.lock().awaiting_submission());
        if finish_before_submit {
            control.finish();
        } else {
            control.submitted();
        }
        assert!(!control.state.lock().awaiting_submission());
    }
}
