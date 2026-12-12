use super::*;

#[test]
fn a_completion_error_is_prefixed() {
    assert_eq!(error_message("boom"), "completion failed: boom");
}

#[test]
fn a_message_of_exactly_the_bound_is_kept_whole() {
    let prefix = "completion failed: ".len();
    let text = "x".repeat(4096 - prefix);
    let message = error_message(&text);
    assert_eq!(message.len(), 4096);
    assert!(!message.contains("truncated"));
}

#[test]
fn a_longer_message_is_cut_on_a_character_boundary_and_says_so() {
    let prefix = "completion failed: ".len();
    let text = "x".repeat(4096 - prefix + 1);
    let message = error_message(&text);
    assert!(message.ends_with(" … (message truncated)"));
    assert!(message.starts_with(&format!("completion failed: {}", "x".repeat(10))));
    assert_eq!(message.len(), 4096 + " … (message truncated)".len());
    // A multi-byte character straddling the bound is dropped whole.
    let text = format!("{}{}", "x".repeat(4096 - prefix - 1), "\u{e9}\u{e9}");
    let message = error_message(&text);
    assert!(message.ends_with(" … (message truncated)"));
    assert_eq!(message.len(), 4095 + " … (message truncated)".len());
}
