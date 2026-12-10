use super::*;
impl Editor {
    pub(crate) fn capture_filename_register(
        &self,
        ranges: impl IntoIterator<Item = (strop_core::Range, bool)>,
        deleted: bool,
        separators: bool,
    ) -> Option<Arc<FileRegister>> {
        let directory = self.directory()?;
        let draft = directory.draft.as_ref()?;
        if draft.error().is_some() || draft.revision != self.buf().revision() {
            return None;
        }
        let mut rows = Vec::new();
        let mut previous_break = false;
        for (range, linewise) in ranges {
            if !linewise {
                return None;
            }
            let start = range.start.get();
            let end = range.end.get();
            let first = self.buf().line_of(start);
            let last = self.buf().line_of(end);
            if start != self.buf().line_start(first)
                || (end != self.buf().line_start(last) && end != self.buf().len_bytes())
            {
                return None;
            }
            if separators && !rows.is_empty() && previous_break {
                rows.push(None);
            }
            let end_line = last + usize::from(end > self.buf().line_start(last));
            for line in first..end_line {
                let row = draft.geometry.rows.get(line)?;
                rows.push(match &row.origin {
                    Some(Origin::Original(index)) => Some(RegisterEntry {
                        source: draft.base.get(*index)?.clone(),
                        cut: deleted,
                    }),
                    Some(Origin::Copy(source)) => Some(RegisterEntry {
                        source: source.clone(),
                        cut: false,
                    }),
                    None => None,
                });
                if rows.len() > ROW_LIMIT {
                    return None;
                }
            }
            previous_break = end > start && self.buf().byte(end - 1) == b'\n';
        }
        rows.iter()
            .any(Option::is_some)
            .then(|| Arc::new(FileRegister { rows }))
    }
}
