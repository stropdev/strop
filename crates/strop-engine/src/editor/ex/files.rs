//! Files and windows: `:w :wq :x :up :wa :wqa :e :view :set :enew :new
//! :close :only`.

use strop_core::id::DocumentId;

use super::{ExCall, ExResult};
use crate::editor::{Document, DocumentSource, Editor};
use crate::reducers::files::io::OpenIntent;

/// `:w[!] [file]`, `:wq[!] [file]`, `:x[!]` / `:exit`, `:up[!]`. The
/// last two write only a modified buffer.
pub(crate) fn ex_write(editor: &mut Editor, call: &ExCall<'_>) -> ExResult {
    let close = matches!(call.name, "wq" | "xit" | "exit");
    let only_modified = matches!(call.name, "xit" | "exit" | "update");
    if editor.collect.collections.contains_key(&editor.current()) {
        // a collection's file is its sources (0094 §3.1)
        editor.collection_save(close);
        return Ok(());
    }
    if only_modified && !editor.buf().is_dirty() && call.arg.is_empty() {
        if close {
            editor.close_pane_or_buffer(false);
        }
        return Ok(());
    }
    // vim: readonly buffers refuse plain :w (surfaces, :view);
    // :w! forces through the mutation boundary's rule.
    if !close && editor.buf().readonly && !call.bang && editor.remote_file().is_none() {
        let name = editor.buf().name.as_deref().unwrap_or("readonly buffer");
        return Err(format!("{name}: readonly — :w! to force"));
    }
    editor.request_save(
        (!call.arg.is_empty()).then(|| call.arg.into()),
        call.bang,
        close,
    );
    Ok(())
}

/// `:wa[!]`, and with `quit` `:wqa` / `:xa`: write every modified
/// buffer that has a file. Modified buffers without a name are
/// reported, never skipped in silence; `:wqa` then stays open.
pub(crate) fn write_all(editor: &mut Editor, force: bool, quit: bool) -> ExResult {
    let mut named: Vec<DocumentId> = Vec::new();
    let mut unnamed = 0;
    for (id, document) in editor.world.docs.iter() {
        if !document.buf().is_dirty() || editor.collect.collections.contains_key(&id) {
            continue;
        }
        match document.source {
            DocumentSource::File | DocumentSource::Remote(_) if document.buf().path.is_some() => {
                named.push(id)
            }
            DocumentSource::File | DocumentSource::Scratch => unnamed += 1,
            _ => {}
        }
    }
    let mut written = 0;
    for id in named {
        if editor.request_save_document(id, None, force, false) {
            written += 1;
        } else {
            // The refusal's own message says which write and why.
            return Ok(());
        }
    }
    let plural = |count: usize| if count == 1 { "" } else { "s" };
    editor.world.message = format!("{written} buffer{} written", plural(written));
    if unnamed > 0 {
        editor.world.message.push_str(&format!(
            "; {unnamed} modified buffer{} without a file name not written (:w NAME)",
            plural(unnamed)
        ));
        return Ok(());
    }
    if quit {
        editor.cmdline.ex.quit_after_writes = true;
        quit_after_writes(editor);
    }
    Ok(())
}

/// `:wqa` quits once its writes have landed. A failed write leaves a
/// modified buffer, and `quit_all` then refuses with its own message.
pub(crate) fn quit_after_writes(editor: &mut Editor) {
    if !editor.cmdline.ex.quit_after_writes
        || editor.local_write_pending()
        || editor.files.remote.writes.pending()
    {
        return;
    }
    editor.cmdline.ex.quit_after_writes = false;
    editor.quit_all(false);
}

/// `:e[!] [+N] [file]`
pub(crate) fn ex_edit(editor: &mut Editor, call: &ExCall<'_>) -> ExResult {
    // A path switches documents, just like Files. Only a reload would
    // replace the current text. Identity and +N stay with normal admission.
    if call.arg.is_empty() && editor.buf().is_dirty() && !call.bang {
        return Err("unsaved changes — :e! to force".into());
    }
    if call.arg.is_empty() && editor.buf().is_dirty() && editor.directory().is_some() {
        // A folder's pending edits are its unsaved changes: `:e!` drops
        // them and lists the folder again.
        editor.discard_filename_draft()?;
    } else if call.arg.is_empty() {
        if !editor.refresh_current_resource() {
            return Err("no file or directory to reload".into());
        }
    } else {
        // Only a numeric prefix separated from the path is a destination.
        // Leave the path itself intact (including spaces and literal pluses).
        let destination = call
            .arg
            .strip_prefix('+')
            .and_then(|arg| arg.split_once(char::is_whitespace))
            .filter(|(number, _)| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()));
        if let Some((number, path)) = destination {
            let line = number
                .parse::<usize>()
                .map_err(|error| format!("invalid line number: {error}"))?;
            editor.request_user_open(
                path.trim_start(),
                OpenIntent::AtLine {
                    line: strop_core::id::LineIndex::new(line.saturating_sub(1)),
                    readonly: false,
                },
            );
        } else {
            editor.request_user_open(call.arg, OpenIntent::Switch { readonly: false });
        }
    }
    Ok(())
}

/// `:view [file]`: edit readonly — no argument marks this buffer.
pub(crate) fn ex_view(editor: &mut Editor, call: &ExCall<'_>) -> ExResult {
    if call.arg.is_empty() {
        editor.set_readonly(strop_core::ReadonlyReason::Command);
        editor.world.message = "readonly".into();
    } else {
        editor.request_user_open(call.arg, OpenIntent::Switch { readonly: true });
    }
    Ok(())
}

fn set_bool_option(flag: &mut bool, on: &str, off: &str, action: char) -> String {
    match action {
        '+' => *flag = true,
        '-' => *flag = false,
        '!' => *flag = !*flag,
        _ => {}
    }
    if *flag { on } else { off }.into()
}

/// `:set`: vim's option surface — `noro` (lift a read-only buffer), `mouse=` /
/// `mouse=a`, and soft-wrap options (`wrap`, `linebreak`/`lbr`, `breakindent`/`bri`).
pub(crate) fn ex_set(editor: &mut Editor, call: &ExCall<'_>) -> ExResult {
    let tokens: Vec<&str> = call.arg.split_whitespace().collect();
    if tokens.is_empty() {
        return Err("unknown option: ".into());
    }
    let mut last_msg = String::new();
    for token in tokens {
        last_msg = match token {
            "noro" | "noreadonly" => {
                if editor.directory().is_some_and(|source| {
                    source.draft.as_ref().is_none_or(|draft| !draft.editable())
                }) {
                    return Err(crate::editor::filesystem::draft::OVER_LIMIT.into());
                }
                editor.clear_readonly();
                "writable".into()
            }
            "mouse=" => {
                editor.world.config.mouse = false;
                "mouse off".into()
            }
            "mouse=a" => {
                editor.world.config.mouse = true;
                "mouse on".into()
            }
            arg if arg.starts_with("mouse=") => {
                return Err(format!("mouse takes `a` (on) or nothing (off), not {arg}"))
            }
            "wrap" | "nowrap" | "wrap!" | "wrap?" => {
                let action = match token {
                    "wrap" => '+',
                    "nowrap" => '-',
                    "wrap!" => '!',
                    _ => '?',
                };
                let msg = set_bool_option(&mut editor.world.config.wrap, "wrap", "nowrap", action);
                if editor.world.config.wrap {
                    editor.view_mut().hscroll = strop_core::id::DisplayColumn::new(0);
                } else {
                    editor.view_mut().view_top_subrow = 0;
                }
                msg
            }
            "linebreak" | "lbr" => set_bool_option(
                &mut editor.world.config.linebreak,
                "linebreak",
                "nolinebreak",
                '+',
            ),
            "nolinebreak" | "nolbr" => set_bool_option(
                &mut editor.world.config.linebreak,
                "linebreak",
                "nolinebreak",
                '-',
            ),
            "linebreak!" | "lbr!" => set_bool_option(
                &mut editor.world.config.linebreak,
                "linebreak",
                "nolinebreak",
                '!',
            ),
            "linebreak?" | "lbr?" => set_bool_option(
                &mut editor.world.config.linebreak,
                "linebreak",
                "nolinebreak",
                '?',
            ),
            "breakindent" | "bri" => set_bool_option(
                &mut editor.world.config.breakindent,
                "breakindent",
                "nobreakindent",
                '+',
            ),
            "nobreakindent" | "nobri" => set_bool_option(
                &mut editor.world.config.breakindent,
                "breakindent",
                "nobreakindent",
                '-',
            ),
            "breakindent!" | "bri!" => set_bool_option(
                &mut editor.world.config.breakindent,
                "breakindent",
                "nobreakindent",
                '!',
            ),
            "breakindent?" | "bri?" => set_bool_option(
                &mut editor.world.config.breakindent,
                "breakindent",
                "nobreakindent",
                '?',
            ),
            arg => return Err(format!("unknown option: {arg}")),
        };
    }
    editor.world.message = last_msg;
    Ok(())
}

/// `:enew` (`split` None), `:new` (horizontal), `:vnew`: a new unnamed
/// buffer, here or in a split. As with Neovim's 'hidden', a modified
/// buffer stays open behind it.
pub(crate) fn ex_new(editor: &mut Editor, split: Option<bool>) -> ExResult {
    let document = Document::scratch(strop_core::Buffer::from_text(""));
    let Ok(id) = editor.insert_document(document) else {
        return Err("document identity space exhausted".into());
    };
    match split {
        Some(vertical) => editor.split_document(vertical, id),
        None => {
            editor.push_jump();
            editor.switch_to(id);
        }
    }
    editor.touch_mru(id);
    Ok(())
}

/// `:clo[se]`: close this window, or the tab page it is the only one
/// of; the last one stays.
pub(crate) fn ex_close(editor: &mut Editor) -> ExResult {
    if editor.closes_last_window() {
        return Err("cannot close the last window".into());
    }
    editor.close_pane_or_buffer(false);
    Ok(())
}

/// `:on[ly]`: this window becomes the only one.
pub(crate) fn ex_only(editor: &mut Editor) -> ExResult {
    editor.keep_only_active_pane();
    Ok(())
}
