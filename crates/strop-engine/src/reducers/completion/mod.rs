//! Completion feature reducer presentation & key-disposition models (`#501`, RFC D3).

pub(crate) enum KeyDisposition {
    Requested,
    Navigated,
    Accepted,
    Dismissed,
    DismissAndForward,
    PassThrough,
}

pub struct CompletionRow<'a> {
    pub label: &'a str,
    pub kind: &'static str,
    pub source: &'static str,
    pub detail: &'a str,
    pub unsupported: Option<&'static str>,
}

pub struct CompletionDocumentation<'a> {
    pub text: &'a str,
    pub spans: &'a [strop_syntax::Span],
    pub truncated: bool,
}

#[derive(Clone, Copy)]
pub struct CompletionProviderStatus<'a> {
    pub source: &'static str,
    pub state: &'static str,
    pub explanation: &'a str,
}

impl CompletionRow<'_> {
    /// Protocol labels can include a call suffix, and a resolved detail can
    /// repeat the entire declaration. Show the name only once.
    pub(crate) fn signature(&self) -> (&str, &str) {
        if !matches!(self.kind, "method" | "function" | "constructor") {
            return (self.label, self.detail);
        }
        let (name, suffix) = self
            .label
            .find('(')
            .map_or((self.label, ""), |at| self.label.split_at(at));
        if let Some(at) = self.detail.find('(') {
            return (name, self.detail.split_at(at).1);
        }
        (
            name,
            if suffix.is_empty() {
                self.detail
            } else {
                suffix
            },
        )
    }
}
