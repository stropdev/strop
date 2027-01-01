# Decision brief: strop

The world charter written from this brief was accepted by the owner on 1 January 2027; the brief itself has not been signed separately.

Status: **draft, unsigned.** Sections 1 to 3 quote accepted RFCs and `AGENTS.md`; nothing else was added. Section 5 is empty because no document answers it. The open questions are at the end.

## 1. The problem

- "The maintainer's terminal is fragmented: tools look different, behave differently and differ in quality." ([first-party loops](rfcs/2027-01-01-first-party-loops-and-collet-contract.md))
- "Neovim has the right grammar but requires a Lua config ecosystem to reach feature parity". Helix's grammar "diverges from Neovim muscle memory". ([vision](rfcs/2026-08-31-vision-and-design.md) §1)
- Who has it: "a solo personal editor" ([AGENTS.md](../AGENTS.md)). How often, and at what cost: not stated.

## 2. Tasks to be served

| T | Task, in the documents' words | Source |
|---|---|---|
| T1 | Edit text with "Neovim grammar on a Helix-class core" | vision §1 |
| T2 | Search a project: "a world-class search/git/tree UX baked in" | vision §1 |
| T3 | Manage git: "A person can do each task without leaving strop" | [git](rfcs/2027-01-01-git-management-complete.md) |
| T4 | Manage files: "names are text, editing them is the way to change files" | [folders](rfcs/2027-01-01-folder-navigation-complete.md) D1 |
| T5 | Go between the shell and the editor: "A location list from Collet opens in strop"; both doors "return to the shell" | first-party loops |
| T6 | Edit on another machine, with "full-fidelity remote Replace, Git, LSP, and atomic saves" | [bridges and cuts](rfcs/2026-12-31-collet-bridges-security-decommissioning-and-ratchet.md) |

## 3. Non-goals

- "No plugin runtime." (vision §1)
- "A process monitor, prompt, benchmark runner or multiplexer in strop." (first-party loops)
- "Parity with any other git client. Bisect, submodules, patch mail, notes, configuration editing. Pull requests and other forge features." (git)
- "Running external previewers or openers. Mounting, ownership and permission changes. Copies between machines." (folders)

## 4. What exists already

It exists; see the [inventory snapshot](https://github.com/stropdev/strop/blob/f8e60c32069fc15367f5fa413a09d16eb849fde7/docs/world-inventory.md). The documents reject borrowing `lazygit` and `yazi`: a theme and a keymap reach "colour and some keys", not layout, marking or hints (first-party loops, alternatives) `[doc]`.

## 5. What would cancel this

Not stated in any signed document. See B3.

## 6. Effort before looking again

Not stated. See B4.

Signed: not signed.

## Open questions to the owner

This section goes when the brief is signed. The proposals are an agent's; your own words replace them.

| id | Question | Options | Proposed, and why |
|---|---|---|---|
| B1 | Who is strop for? `AGENTS.md` says one person; the README addresses people "coming from Neovim". | (a) you only. (b) you first; others may use it, but no task comes from them. (c) Neovim users in general. | (b): every 2027 task is yours, and the README is public. |
| B2 | Are T1 to T6 your tasks? Language servers ship, and no signed document states a task for them. | (a) yes, as listed. (b) yes, plus a task for language servers in your words. (c) strike or reorder some. | (b): rename, references and diagnostics are in the README's first table. |
| B3 | What would stop or shrink this work? | (a) after the two-week trial you still reach for `lazygit`, `yazi` or `nvim` every week. (b) another editor ships Neovim's grammar with git and folder buffers. (c) both. | (a): the trial already logs it (#1241). Against: the trial "does not decide whether to drop them" today. |
| B4 | When do you look again? | (a) at the end of the trial. (b) when milestone 0.87-M2 closes. (c) after an amount of agent time you name. | (a): it is the first moment with evidence of use. |
| B5 | When Neovim's behaviour and the safety of your text conflict, which wins? | (a) Neovim, always. (b) safety, only where text would be lost unseen. (c) safety, always. | (b): it is the smallest exception to "deviations are bugs" (vision §2). It bears on D2 in the charter. |

## Log
