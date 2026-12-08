use super::Taste;
use gpui::*;
use std::{
    io::Write,
    ops::Range,
    process::{Command, Stdio},
};

#[derive(Default)]
pub struct Text {
    units: Vec<u16>,
    selection: Range<usize>,
    mark: Option<Range<usize>>,
}
impl Text {
    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        s: &str,
        mark: bool,
        selection: Option<Range<usize>>,
    ) {
        let r = range.or(self.mark.take()).unwrap_or(self.selection.clone());
        let start = r.start.min(self.units.len());
        let end = r.end.clamp(start, self.units.len());
        let n = s.encode_utf16().count();
        self.units.splice(start..end, s.encode_utf16());
        self.mark = (mark && n > 0).then_some(start..start + n);
        self.selection = selection
            .map(|r| start + r.start.min(n)..start + r.end.min(n))
            .unwrap_or(start + n..start + n);
    }
}
impl EntityInputHandler for Taste {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let s = self.text.units.get(r.clone())?;
        *actual = Some(r);
        Some(String::from_utf16_lossy(s))
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.units.len())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.text.selection.clone(),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.text.mark.clone()
    }
    fn unmark_text(&mut self, w: &mut Window, _: &mut Context<Self>) {
        println!("unmark {:?}", self.text.mark);
        self.text.mark = None;
        w.notify_text_input_changed(&self.focus);
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        w: &mut Window,
        _: &mut Context<Self>,
    ) {
        println!("commit {s:?} replacing {r:?}");
        self.text.replace(r, s, false, None);
        w.notify_text_input_changed(&self.focus);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        sel: Option<Range<usize>>,
        w: &mut Window,
        _: &mut Context<Self>,
    ) {
        println!("marked {s:?} replacing {r:?} selection {sel:?}");
        self.text.replace(r, s, true, sel);
        w.notify_text_input_changed(&self.focus);
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(b.origin, size(px(9.), px(19.))))
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.text.selection.start)
    }
}

pub fn pipe() {
    std::thread::spawn(|| {
        let result = (|| -> std::io::Result<bool> {
            let mut p = Command::new("wsl.exe")
                .args(["--", "cat"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let bytes = b"\0GPUI\xff\n";
            p.stdin.take().unwrap().write_all(bytes)?;
            let out = p.wait_with_output()?;
            Ok(out.status.success() && out.stdout == bytes)
        })();
        println!("worker wsl-cat byte equality {result:?}");
    });
}
