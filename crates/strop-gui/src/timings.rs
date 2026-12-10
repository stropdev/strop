//! Opt-in observation of ordinary rendering. The driver sends one printable
//! key at a time into a real file. Do not time a local echo or an unrelated
//! blink: wait for a painted newer revision of the *same* document.
use gpui::{FrameEvent, FrameTimingCollector, Window};
use std::{cell::Cell, io::Write, path::PathBuf, sync::mpsc, thread, time::Instant};
use strop_bridge::Focus;
pub struct Timings {
    pending: Cell<Option<(Instant, Focus)>>,
    output: mpsc::Sender<String>,
}
impl Timings {
    pub fn open(path: PathBuf) -> std::io::Result<Self> {
        let mut file = std::fs::File::create_new(path)?;
        let (output, lines) = mpsc::channel::<String>();
        thread::spawn(move || {
            for line in lines {
                if let Err(e) = writeln!(file, "{line}") {
                    eprintln!("timings: {e}");
                    break;
                }
            }
        });
        gpui::set_trace_enabled(true);
        Ok(Self {
            pending: Cell::new(None),
            output,
        })
    }
    pub fn down(&self, at: Instant, focus: Focus) {
        if self.pending.replace(Some((at, focus))).is_some() {
            crate::shutdown::delivered(self.output.send("overlapping keys: invalid run".into()));
        }
    }
    pub fn painted(&self, focus: Focus, w: &Window) {
        let Some((at, base)) = self.pending.get() else {
            return;
        };
        if focus.document != base.document || focus.revision == base.revision {
            return;
        }
        self.pending.set(None);
        let mut collector = FrameTimingCollector::new();
        let tx = self.output.clone();
        w.on_next_frame(move |_, _| {
            let mut drawn = None;
            for event in collector.collect_unseen() {
                match event {
                    FrameEvent::Draw(t) => drawn = Some(t.window_id),
                    FrameEvent::Present(t) if drawn == Some(t.window_id) => {
                        crate::shutdown::delivered(
                            tx.send(t.present_end.duration_since(at).as_micros().to_string()),
                        );
                        return;
                    }
                    _ => {}
                }
            }
            crate::shutdown::delivered(tx.send("missing Present: invalid run".into()));
        });
    }
}
