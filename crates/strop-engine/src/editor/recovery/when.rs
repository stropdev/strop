//! Both timestamps come from the tape or the checkpoint, never the host.

pub(super) fn age(now_ms: u64, saved_ms: u64) -> String {
    let Some(elapsed) = now_ms.checked_sub(saved_ms) else {
        return "in the future (check clock)".into();
    };
    if elapsed < 60_000 {
        return "just now".into();
    }
    let seconds =
        i64::try_from(std::time::Duration::from_millis(elapsed).as_secs()).unwrap_or(i64::MAX);
    format!("{} ago", strop_git::memory::age_at(seconds, 0))
}

pub(in crate::editor) fn checkpoint(now_ms: u64, saved_ms: u64, count: usize) -> String {
    let noun = if count == 1 { "draft" } else { "drafts" };
    format!("{count} {noun} saved {}", age(now_ms, saved_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_and_action_time_decide_the_age() {
        let saved = 1_798_153_136_140;
        assert_eq!(
            checkpoint(saved + 59_999, saved, 1),
            "1 draft saved just now"
        );
        assert_eq!(
            checkpoint(saved + 60_000, saved, 2),
            "2 drafts saved 1m ago"
        );
        assert_eq!(age(saved + 7_200_000, saved), "2h ago");
        assert_eq!(age(saved + 86_400_000, saved), "1d ago");
        assert!(age(0, u64::MAX).contains("check clock"));
    }
}
