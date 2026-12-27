use super::{Editor, FrameAnalysis};
use std::sync::Arc;

impl Editor {
    /// Whether any analysis/match work is in flight (test/inspection probe).
    pub fn analysis_pending_probe(&self) -> bool {
        self.analysis.pending()
    }

    pub fn analysis_fixture(&mut self) -> Result<Arc<FrameAnalysis>, &'static str> {
        self.analysis_fixture_width(80)
    }

    /// The fixture at an explicit text budget: the pane's reserved
    /// scrollbar column (0064 §1) narrows what paint requests, so a
    /// test seeding spans for an N-wide terminal seeds at N-1.
    pub fn analysis_fixture_width(
        &mut self,
        width: usize,
    ) -> Result<Arc<FrameAnalysis>, &'static str> {
        // 0066: document_analysis serves the interim frame before the
        // exact result lands, so the fixture must await the exact cache
        // explicitly — a projected frame must never satisfy a consumer
        // asking for fresh analysis.
        let document = self.current();
        let len = self.buf().len_bytes();
        self.analysis_key(document, 0, len, 0, width)
            .ok_or("analysis fixture requires a syntax, guides or search surface")?;
        loop {
            let _interim = self.document_analysis(document, 0, len, 0, width);
            if let Some(frame) = self
                .analysis_key(document, 0, len, 0, width)
                .and_then(|key| self.exact_analysis(&key))
            {
                return Ok(frame);
            }
            let delivery = self
                .scheduler
                .recv_matching(crate::editor::test_support::PATIENCE, |delivery| {
                    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_analysis())
                })
                .ok_or("timed out waiting for analysis completion")?;
            self.handle_delivery(delivery);
        }
    }
}
