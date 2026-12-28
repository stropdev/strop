---
rfc: 2026-12-08-native-painted-window
title: Paint the WSL editor in a native Windows window
authors: [strop maintainers]
created: 2026-12-08
updated: 2026-12-28
status: superseded
implementation: removed
issue: https://github.com/stropdev/strop/issues/380
milestone: 'GUI 2: GUI MVP (native Windows)'
supersedes: []
superseded_by: [2026-12-28-tui-first-presentation-and-binary-span-bridge]
blocked_on: [2026-12-08-painted-grid-bridge]
---

# Paint the WSL editor in a native Windows window

The maintainer chose native Windows GPUI and an editor running beside the files in WSL (#371, #380). The prototype in #395 fixed the GPUI revision, `278361180c07efbbe137a99321888c3c5a014aa4`. Do not link a second editor or resurrect the old semantic UI protocol. A separate Windows workspace links the portable [painted-grid bridge](2026-12-08-painted-grid-bridge.md); the Linux workspace does not resolve GPUI.

The client's selected distro, user, working directory and editor executable are WSL arguments, not a shell command. Convert a Windows command-line operand inside the selected distro. Keep pipe IO off the window thread. A frame acknowledgement follows application of the rows, including after resize. Render cell backgrounds before glyphs; choose whole device-pixel advances at the current scale. The executable and HWND use the square app mark, not the site's wordmark.

A committed scalar supplies the printable character, not the layout key's `key_char`. The key stream distinguishes press, held repeat and release; it also supplies keys that commit no text. A composition or multi-scalar commit is text. Do not infer sided modifiers. The shared fixture compares both the terminal decoder and the window against the same wire events. Measure from a native keystroke to the actual Present of an updated WSL document, not just drawing time.

A drop in this MVP only displays `drag-and-drop arrives in #409`. [#409](https://github.com/stropdev/strop/issues/409) owns a typed open in the current session. No synthetic keys, new window or extra bridge message for drops here.
