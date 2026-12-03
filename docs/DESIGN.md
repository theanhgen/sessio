# sessio design specification

The shared visual and interaction contract for the terminal dashboard (`src/ui.rs`, `src/md.rs`),
the colour roles behind it (`src/theme.rs`) and the website (`docs/index.html`). Later design work
(#21–#27) builds on it: change this file in the same pull request as a change to what it describes.

## Principles

1. **The terminal owns the surface.** sessio never paints a background except the two selections.
   Body text is the terminal's own foreground. Dark mode is not a prerequisite.
2. **Colour carries state, never decoration.** Anything coloured is saying one of the roles below.
3. **Never colour alone.** Every state also has a glyph or a word, so a monochrome terminal, a
   colour-blind reader or a greyscale screenshot loses nothing.
4. **Keys mean one thing everywhere.** A key does not change meaning with window size or layout.
5. **Nothing moves under you.** The chrome is a fixed height, and a state changes what a row says,
   never which row says it. Feedback has its own region; it never displaces the hints or the preview.

## Colour roles

One set of names across the code and the site. In Rust each role is a constant plus a style
function in `src/theme.rs` (`theme::ATTENTION` / `theme::attention()`). In CSS it is a custom
property of the same name. No other file may name a colour: `theme::tests::no_colour_outside_the_theme`
fails on any `Color::`, `.fg(` or `.bg(` outside `src/theme.rs`.

| Role | Means | Terminal (`src/theme.rs`) | Website variable | Dark | Light |
|---|---|---|---|---|---|
| Surface | The background. Never painted. | terminal default (`Color::Reset`, not set) | `--surface` (also `--surface-raised`, `--surface-sunken` for cards, kbd, the terminal bar) | `#0c0b10` | `#fbfafc` |
| Primary text | Body text, info feedback | `TEXT` = terminal default fg | `--text` | `#ece8f2` | `#18151d` |
| Secondary / dim | Hints, metadata, rules, unselected rows | `DIM` = ANSI bright black (`DarkGray`) | `--dim` (and `--faint`, a site-only tertiary step) | `#978ea5` | `#4f4759` |
| Accent | The thing you are looking at: session title, key names, a hint that is switched on | `ACCENT` = ANSI cyan | `--accent` | `#a882d5` | `#6d3fa3` |
| Selection | The focused session tab (plum) and the selected project (neutral) | `TAB_SEL` = 54, `PANEL_SEL` = 238, text `ON_SEL` = 255 | `--selection`, `--on-selection` | `#6b4a8f` / `#f4effa` | `#6b4a8f` / `#ffffff` |
| Code | Inline and fenced code in markdown | `CODE` = ANSI cyan | `--code` | `#5fd7d7` | `#0b6e75` |
| Attention | Your move: waiting (`◆`), unfinished (`▶`), content-search hits, warnings | `ATTENTION` = ANSI yellow | `--attention` | `#e0b341` | `#8a6100` |
| Running | A `claude` is attached (`◉`), or written in the last 5 minutes (`●`) | `RUNNING` = ANSI green | `--running` | `#4ec96a` | `#1b6e31` |
| Recent | Written in the last 24 hours (`○`) | `RECENT` = xterm 202 | `--recent` | `#e88a2b` | `#a4520c` |
| Voice | Claude's own words: recap and reply labels | `VOICE` = xterm 98 | `--voice` | `#af87ff` | `#4b3a9e` |
| Agent tag | `copilot` on another agent's sessions | `AGENT_TAG` = xterm 68 | (not used on the site) | — | — |
| Success | An action you asked for happened | `SUCCESS` = ANSI green | `--success` | `#4ec96a` | `#1b6e31` |
| Error | An action you asked for failed | `ERROR` = ANSI red | `--error` | `#f07178` | `#b3261e` |

Accent is cyan in the terminal and plum on the site. The site's brand colours are the selection
plum and the running green (see Brand); the terminal keeps cyan because it is an ANSI colour the
user's theme already tunes.

The named ANSI roles (dim, accent, code, attention, running, success, error) are remapped by the
terminal theme, which is what keeps them legible on light and dark backgrounds alike. The fixed
xterm-256 roles (recent, voice, agent tag, the selections) are not remapped, so they are chosen to
hold up on both: see the contrast tables.

### Selection

- Two selections are on screen at once and must never look the same: the project panel row takes
  `PANEL_SEL` (neutral grey), the session tab `TAB_SEL` (plum) **and bold**.
- Neither uses reverse video (`the_panel_and_the_tab_strip_highlight_differently`).
- Status glyphs on the focused tab keep their own colour and take only the selection's background
  and weight (`theme::on_selection`), so `◉` and `○` stay different colours when focused.

### Feedback tones

Flashes (the message in the feedback row at the bottom of the frame) have a `theme::Tone`. They used to be green
whatever they said, including failures.

| Tone | Colour | Mark | Used for |
|---|---|---|---|
| Info | primary text | none | neutral acknowledgement: `reply to "x" discarded`, `following "x" …`, `your failed reply to "x" is back …` (a running `^f` says `searching…` on the query row instead) |
| Pending | primary text | `⏳ ` added by the renderer | started, not finished: `sending to "x"…`, `ending "x" (pid N)…`, `issues still loading…`. The result replaces it |
| Success | success (green) | the message's own `↗` / `↩` / `✓` / `🗄` | resumed or switched to, reply landed, archived / unarchived, session ended, an archived session back |
| Warning | attention (yellow) | none: worded as what to press next or why not | refused preconditions (`"x" is running (pid · tty · status) — …`, `still sending to "x"`, `^f needs ripgrep`), `↵ again` / `^o again` / `^k again` confirmations, the token warning, "waiting on you" |
| Error | error (red) | `✗ ` added by the renderer | reply failed, window or browser could not open, search or issues failed, `^k` could not end |

Only something that happened is green. In progress (pending), refused (warning) and failed (error)
never are (`theme::tests::an_error_is_marked_without_colour`,
`ui::tests::session_feedback_names_its_session_and_is_never_falsely_green`).

### Consequences

What each action says, and what it leaves behind. `"x"` is the session's **target**: the first
words of its alias or native title, quoted, at most `TARGET_MAX = 32` columns (`target()`).

- **Every message about a session names it.** Refusals, warnings, progress and results all carry
  the target, so a message still says which session it means after `←→` has moved on, and a result
  that arrives later (a reply, a `^k`, a session un-archiving itself) names the one it is about,
  not the one highlighted (`a_reply_names_its_session_when_it_lands_after_you_moved`). Messages
  about a folder (`^g`, `^n`) name the folder or repo instead.
- **A target is not a bare id.** Commands accept `claude:<id>`, `copilot:<id>`, `codex:<id>` and `agy:<id>` within one
  host scope. A unique prefix still works; an ambiguous one lists qualified candidates. JSON
  returns the full `ref`, plus `host` on a pulled copy. If Claude and Copilot used the same id,
  only the Claude row can inherit a Claude pid, and a draft or failed reply stays with its
  original source when a refresh reorders the rows. A pulled row never inherits either.
- **Reply (`^r`).** The first `^r` of a run warns that it spends tokens and names the target; the
  composer row reads ` ↳ reply to "x" ` so you see what you answer while you type. `↵` sends:
  `⏳ sending to "x"…` in the feedback row, and until the answer lands the session's tab carries
  `⏳` and its preview a short `⏳ sending "…"` row, wherever you are looking in between; the
  feedback row carries the explanation. The result: `↩ "x" replied · …` (success) or `✗ reply to
  "x" failed · why · your text is kept: ^r on it to retry` (error), and the preview keeps `✗ reply
  failed · why · ^r retries` until you act (the reason stays, since the flash does not). The next `^r` on that session restores the
  failed text into the composer; `↵` sends it again, `esc` discards it for good. **Nothing is
  ever resent on its own.** While a reply is in flight, `^r` on that session and a second send are
  refused (`still sending to "x" — one reply at a time`). A running session is refused with where
  it runs: `"x" is running (pid · tty · status) — answer it in that terminal`.
- **CLI reply receipt.** `sessions reply --json` sends the same one Claude turn as plain `reply`.
  A successful child with a nonblank text answer gives `{ref, outcome: "answered", answer}` on
  stdout (exit `0`). Once Claude has started, a lost, failed or unreadable response gives
  `outcome: "unknown"`, `answer: null` and exit `1`, even if the transcript now has a reply.
  The diagnostic points to `sessions tail <ref>`; sessio neither guesses from the transcript
  nor resends. A refusal or launch error has no turn to report and leaves stdout empty.
- **Archive (`^a`).** `🗄 archived "x" · to restore it: ↑↓ to 🗄
  archived, then ^a`; the preview there says `🗄 archived · hidden from every other tab · ^a
  restores it`; unarchiving says `↩ unarchived "x" · back in its project and ⌂ everything`. A
  helper returns to `⚙ helpers` instead. A session written to again comes back on its own:
  `↩ "x" is back from 🗄 archived — written to again`.
- **Running sessions (`↵`, `^o`).** Under Ghostty 1.3+ sessio switches to the session's own
  terminal by tty: `↗ switched to "x"'s Ghostty terminal — already running (pid · tty · status)`.
  Inside Rex, `↵` checks local terminal blocks in the dashboard's own Rex session on demand.
  Both the dashboard and the target must match their respective panes by pid. A successful
  `rex focus` selects the block and its tab; the dashboard never selects a different Rex session,
  enables Remote Control or sends keys. Without an exact switch, the guard says: `"x" is already
  running (pid · tty · status) — go to that terminal, or ↵ again to open it twice`. Only
  `SESSIO_FOCUS=1` tries raising a Ghostty window by title, and says `raised`, never `focused`.
  A Rex lookup failure never falls back to raising a window by title.
- **Spotlight launchers (macOS).** `sessions spotlight sync` indexes running Claude sessions
  with a tty regardless of terminal; the launcher stores a session ID, not a pane. At open time
  the helper resolves the live pid and tty. It searches Rex's local terminal blocks across
  sessions for that exact pid, focuses the matching block, asks Rex.app to select its session
  and window, then brings the app forward. If Remote Control is off, the pane focus still works,
  but Rex.app stays on its current session. Without a verified Rex match, the helper uses
  Ghostty's existing tty lookup. `spotlight status` probes a read-only Rex.app action; it
  neither moves focus nor changes Remote Control.
- **Consent** (`↵ again`, `^o again`, `^k again`) is armed by its warning and withdrawn by any
  other key, by the flash expiring (`FLASH`), and by a background result taking the feedback row
  (`App::report`), so it never stays armed behind a message that no longer asks
  (`consent_expires_and_anything_else_withdraws_it`).
- **`^o` outside Ghostty** is a warning: `^o needs Ghostty (it asks Ghostty for the window) — ↵
  resumes "x" here`. `^n` outside Ghostty replaces sessio in this window, like `↵`.

## Status vocabulary

Each state has exactly one glyph and one word. `every_status_reads_apart_without_colour` checks the
glyphs are pairwise distinct.

| Glyph | Word | Where | Meaning | Role |
|---|---|---|---|---|
| `◆` | waiting | dot, `◆ waiting` tab, key bar `◆ N waiting on you`, preview `◆ waiting on you · <what for> · pid · tty` | a running session is stopped on a question or permission prompt | attention, bold |
| `◉` | running | dot, preview `◉ running · busy · pid · tty` or `◉ running (background)` | an attached process or a fresh job reporting `running` | running |
| `●` | active | dot, preview `● active · 2m ago · not running` (local Claude) | transcript written in the last 5 minutes | running |
| `○` | recent | dot, preview `○ recently updated · 3h ago · not running` (local Claude) | written in the last 24 hours | recent |
| (none) | — | dot, preview `updated 3d ago · not running` (local Claude) | older than 24 hours | — |
| `▶` | unfinished | tab mark, preview `▶ unfinished · <reason>` | the reason (`open_reason`): `your prompt got no reply`, `recap says your move`, `Claude asked / proposed next` (only for 3 days), `uncommitted changes` (git WIP, on the folder's newest session) | attention |
| `⏸` | open | tab `⏸ open` | the collection of unfinished sessions | dim / selection |
| `★` | pinned | tab `★ pinned` | sessions explicitly bookmarked on this machine, including older sessions and helpers | dim / selection |
| `✦` | new reply | session tab, CLI list | assistant text appended since this session's local dashboard preview | attention |
| `🗄` | archived | tab `🗄️ archived` (with U+FE0F: terminals draw `🗄` two cells wide, and only that form measures as two), preview line | hidden locally by `^a`; comes back when written to again | dim |
| `⌂` | everything | tab `⌂ everything` | ordinary, non-archived sessions; an exact identity or full-text hit can also reveal a helper | dim / selection |
| `⚙` | helpers | tab `⚙ helpers` | non-archived Codex companion/exec runs and untitled agy conversations | dim / selection |
| `copilot` | — | tab and preview tag | written by GitHub Copilot CLI | agent tag |
| `codex` | — | tab and preview tag | Codex rollout; `codex helper` for companion or exec runs (preview adds `· via claude` or `· via exec`, respectively) | agent tag |
| `agy` | — | tab and preview tag | Antigravity CLI summary, not a decoded conversation body | agent tag |
| `stale` | stale | preview `◉ running · stale · idle Nd · pid · tty`, key bar `^k end-stale` | running but idle for more than 48 hours; `^k` can end it | dim |
| `◌` | ended / follow paused | follow header | local Claude stopped, or the background job reports a non-running state; keep the last tail | attention |
| `⏳` | sending | tab mark, preview `⏳ sending "…"`, pending feedback | a `^r` reply is on its way to this session | primary text |
| `✓` | contains | preview `✓ contains "…"` | matched a `^f` content search | attention |
| `⚑` | issues | preview line, `^g` list | open GitHub issues for the folder's repo | attention / dim |

The waiting dot outranks running, which outranks recency: a session shows one dot, the most urgent.

**New reply** is independent of that dot and `open_reason`. A normal preview that shows the
reply or `no reply yet` establishes the baseline; never-previewed sessions stay quiet. Help,
the issues list, follow mode, a clipped-off reply, a pending detail read and CLI reads do not
acknowledge it. `seen.json` in sessio's private store holds the full local ref, transcript
path and displayed byte position, not message text. Only appended main-assistant text counts;
a tool result, rename or prompt is not a reply. Refresh resumes the scan at complete JSONL
records, so trailing tool output cannot hide an unread answer. Pulled copies neither inherit
nor write these positions.

### State summary

The preview says the highlighted session's state in words, on fixed rows: the row under the title
(`CHROME + 2`) is always the state, and an unfinished session's `▶ unfinished · <reason>` is always
the row after it. State the observed process, job, or transcript age. Only a process has a pid
and tty. With no job or attached process, local Claude says `not running`. Copilot, Codex, agy and
pulled `--host` rows say `status unknown`: there is no live detector for them.

The model label names a recorded model, not the agent that resumes the row. Use Claude's
main assistant `message.model`, Copilot's `selectedModel`, `newModel` or main assistant
`data.model`, and Codex's `turn_context.payload.model`. Prefer the last valid observation in
the list's tail to its head; the selected session's full read can refine it. Omit the label
when unknown (JSON `model: null`), including for agy's summary catalog. Do not guess from a
provider or count subagent responses. The pulled-row label `host last pulled 2d ago` and
`host_pulled_at` describe the host marker, never the age of an individual copy. A missing
marker leaves the time unknown. Transcript age and live state remain separate.

**Background jobs:** read local `jobs/*/state.json` under the Claude config directory. Cache the
parse by path and mtime; recheck freshness and transcript identity every refresh. Join `sessionId`
to a Claude transcript, falling back to `resumeSessionId` if the primary transcript is absent.
Ignore unmatched records, invalid timestamps, reports older than seven days or predating a
transcript write. Never create a job-only row or inspect local jobs for a pulled host.
The newest applicable report controls the mark: `blocked` means `◆ waiting on you (background)`
with `needs` or `reason not reported`, `running` means `◉`, and `failed` means
`✗ failed (background)` in the preview only. Other states are words only. The same wait feeds
the tab, count, notification and CLI filters. Job notifications have no tty to focus. The JSON
`background` field is separate from the existing PID-bearing `running` field. No agent command
is run to observe a job; `SESSIO_AGENTS=0` disables this read.

Announce a new wait once, never on startup or just because its question changed. A single
wait names the session (title clipped to 60 characters) and includes its reported reason.
Simultaneous transitions share one count instead. A single attached session supplies its tty for a click.

- The parts are joined by ` · ` and **wrap between parts**, continuation rows indented two
  columns, so a narrow window keeps the pid and tty (the route to the running window) instead of
  cutting them. Only a single part wider than the row ends in `…`.
- Below the minimum size the same summary, two rows at most, follows the highlighted session.
- It is presentation only: it reads `live` and `open_reason` and decides nothing. The dot, the
  `⏸ open` and `◆ waiting` tabs and `sessions --json` classify on their own
  (`presentation_does_not_change_classification`).
- The key bar's `◆ N waiting on you` is the exact number the `◆ waiting` tab holds (waiting,
  listed, not archived), never "several".

### Help overlay

`?` shows the keys, then the status legend grouped by what each mark is evidence of: **process**
(`◆ waiting`, `◉ running`, including job reports; `stale` for processes), **transcript** (`●` `○` for age, `✦` for a new reply since preview), **unfinished** (`▶`
and its four reasons) and **agent** (`copilot`, `codex`, `agy`). It fits 80x24; a shorter window ends on
`… a taller window shows the rest`. The `↵` line says what happens on a running session under
Ghostty (try its tty) or Rex (try its pane in this Rex session); otherwise it gives the pid · tty.
It must not promise to raise an arbitrary window.

The CLI's `resume --check` describes the same target as `resume`, without acting. A local
folder blocker is still a report on stdout, but exits `1`; returning a command, a running
terminal, a managed job or a pulled host exits `0`. `--json` changes the format, not the verdict.

## Keybinding invariants

Verified against `handle_key` and `compose_key` in `src/ui.rs`.

| Key | Action |
|---|---|
| `↑` `↓` | previous / next project or collection, including `★ pinned` and `⚙ helpers` (in the `^g` list: previous / next issue) |
| `←` `→` | previous / next session tab; viewing its reply clears `✦` |
| type | filter by alias, native title, project, first prompt, branch, cwd, source or exact ref (literal first, fuzzy fallback) |
| `⌫` | delete a character of the query |
| `^w`, `⌥⌫` | delete the last word of the query |
| `^u`, `⌘⌫` | clear the query |
| `^f` | full-text search of the query across every transcript on disk; without ripgrep or with an empty query it says why instead |
| `^a` | archive / unarchive the highlighted session, naming it and how to undo it |
| `^r` | reply without opening (first press warns it spends tokens; Claude only; refused while running or while a reply to it is in flight; restores a failed reply's text). CLI: `sessions reply --json` returns the answer |
| `⇥`, `^e` | give the latest reply more room (hide the first / last prompts), or back |
| `PgUp` `PgDn` | scroll the latest reply a page (its window's height less one line); nothing else moves |
| `↵` | resume here; on an attached session try its Ghostty tty or verified pane in this Rex session, else say where and require a second `↵`. Background: `open it with: claude agents`, never arm a second press. CLI: `resume --check` reports the CLI guard (pid and tty), not a promise to switch |
| `^o` | resume in a new Ghostty window, keeping sessio open (same running guard as `↵`) |
| `^n` | new session in the highlighted session's folder (new window under Ghostty) |
| `^t` | follow / unfollow a running Claude session's tail, read-only; `sessions tail <ref>` reads a transcript once (not agy) |
| `^g` | show / hide the folder's GitHub issues; `↵` opens one, `esc` or `^g` goes back |
| `^k` | end a running session idle > 48h; a second `^k` on the same pid confirms. Refuse any background state: `managed by claude agents` |
| `?` | help; any key closes it |
| `esc` | leave the `^f` text search (results, a search still running, or a failed one), otherwise quit (in the composer: discard the draft) |
| `^c` | quit, from anywhere except the composer |

Invariants:

- **Projects are a column, sessions are a row**: `↑↓` always moves projects and `←→` always moves
  sessions, at every window size and in every layout.
- **Plain printable keys always type.** Every command is a control key, `⇥`, `↵`, `esc` or `?`,
  so a filter can contain any word. New commands take a `^` binding.
- **Consent is the very next key, and the same key.** `↵ again` / `^o again` and `^k again` are
  armed by the warning and disarmed by any other key.
- **The composer owns the keyboard** until `↵` sends or `esc` discards. Nothing behind it moves.
- **Only the keys the issues list uses are borrowed** while it is up (`↑↓`, `↵`, `esc`, `^g`);
  `←→` still walks the sessions.
- **Scrolling reads, it never navigates.** `PgUp` `PgDn` move only the latest reply's window: the
  project and session stay put, a different session (by `←→`, `↑↓`, typing or a search) starts at
  the top of its reply, and a live refresh keeps the reader's line. While `^t` or `^g` owns the
  preview they do nothing. Nothing else here used the page keys; the arrows keep their meaning.
- The website demo reads keys the way `handle_key` and `compose_key` do (`ui::demo::key`): any
  key closes help, the composer owns the keyboard, `esc` leaves `^f` and otherwise quits — which
  on the page means leaving the demo. `^f` searches the fixtures' text and `^a` archives on the
  page only. What a browser cannot do (`↵`, `^o`, `^n`, sending a `^r` reply, `^k`, `^t` on a
  running session, `^g`) answers `browser demo: …` in the warning tone with what the key does in a
  terminal; it never prints the terminal's success message. `⇥` is never taken, so Tab always
  moves focus on; `^e` expands instead.

## Layout, spacing and truncation

- **Regions.** The frame is fixed regions, each starting on a fixed row whatever is selected,
  typed or said:

  | Region | Where | Rows |
  |---|---|---|
  | Key bar | body row 0 (`KEYBAR_ROW`) | 1 |
  | Query | body row 1 (`QUERY_ROW`) | 1 |
  | Session strip | body row 2 (`STRIP_ROW`), never wraps, leads with the position `3/18` | 1 |
  | Reply composer | under the strip while `^r` is open | 0 or 1 |
  | Preview | from row `CHROME = 3` (4 with the composer) to the feedback region | the rest |
  | Feedback | the bottom row, the full terminal width, under the panel too | 1, or 2 while a message needs it; blank when idle |
  | Project panel | left column, from row 0 down to the feedback region | all but feedback |

  The preview's first row never depends on the highlighted project or session
  (`the_regions_hold_their_rows_at_every_supported_size`). A long message takes the feedback
  region's second row from the bottom of the preview and the panel, never from the top.
- **Every row is cut to its region** (`clip`): a row wider than its region ends in `…` at the
  region's edge, measured in display columns, so a CJK or emoji title, a long branch or a deep path
  cannot push the panel's rule or run past the terminal
  (`unicode_titles_and_long_paths_stay_in_their_regions`).
- **Minimum size**: `MIN_COLS = 50` x `MIN_ROWS = 12`, the panel at its narrowest plus a body that
  holds a readable strip, and the chrome plus a few lines of preview and the feedback row. Below it
  the frame is `window too small (need 50x12)`, then any feedback, the composer if open, the
  selected tab and position, the highlighted session and its state summary (two rows at most,
  so a running one keeps its pid and tty), and the keys, each cut to the width. Every
  key keeps its meaning; only the drawing gives up
  (`below_the_minimum_the_frame_says_so_and_keeps_the_essentials`).
- **Supported sizes** held by fixtures: 60x18, 80x24, 104x26 (the website demo), 160x40, the
  minimum itself and sizes below it.
- **Project panel** on the left at every size, separated by ` │ ` (`SIDE_GAP = 3`). Width is the
  widest name + 2 + the count columns, clamped to `SIDE_MIN = 10`…`SIDE_MAX = 22` (plus counts),
  and it gives up columns before the body drops under `BODY_MIN = 80`. Names are cut by `clip`,
  ending in `…`, never wrapped. The old wrapping project strip must not return.
- **Counts**: `24h` and `all`, right-aligned, each at least 3 wide, `·` for zero in the 24h column.
  Dropped whole when the name would get fewer than `COUNT_NAME_MIN = 12` columns.
- **Panel groups**: a dim `╌` rule sits wherever the kind of tab changes: collections
  (`⌂ everything`, `⏸ open`, `◆ waiting`, `★ pinned`), then projects, then `⚙ helpers` and
  `🗄 archived` when nonempty. Helpers contribute to their own counts and, if explicitly
  bookmarked, to pins; they do not count in a project. An archived row counts only in the archive.
- **Panel scrolling**: centred on the selection (rules included); the label then shows `N/total`.
- **Session strip**: the focused tab shows its whole title up to `TAB_MAX = 44` columns, others
  their first two words, ending in `…` when words were dropped (the `copilot` tag is not one of
  them). It leads with the position (`3/18`), grows outwards from the focused tab
  and shows `‹N` / `+N›` for hidden tabs, holding `MARKERS = 12` columns for them. The focused tab
  always fits: on a narrow strip its title is cut with `…`, never the tab. The status dot survives
  at any width. Before the preview loads, a Claude tab uses the last `/rename` in the final
  64 KiB, then the early custom title, generated title or first prompt. A cached preview from
  before a rename must not replace the new title on refresh. `sessions name <ref> "label"`
  puts a private local alias ahead of that native title; `--clear` reveals the current title.
  The alias never replaces the source-qualified ref, a native window title used for focus,
  or JSON `title`. JSON session rows add `alias` (`null` if absent). Duplicate aliases are fine;
  neither another source with the same id nor a pulled copy inherits one.
- **Key bar shedding**: hints drop from the highest priority number down until the bar fits (the
  flash no longer competes for it). A key that acts on the highlighted session (`←→`, `↵`, `^o`,
  `^r`, `^a`, `⇥`, `^t follow`, `^g`) is offered only while there is one, and `^r` and `^t` only on a
  Claude session:

  | Priority | Hints |
  |---|---|
  | 0 (never shed) | `◆ N waiting on you` (exact count), `? help` |
  | 1 | `↵ resume` |
  | 2 | `^o new-window` (Ghostty only), `^r reply`, `esc quit` (`esc back-to-filter` in text search) |
  | 3 | `←→ session`, `^k end-stale` (only when it would act) |
  | 4 | `type`, `⇥ expand-reply` / `⇥ collapse`, `^g issues`, `^t unfollow` |
  | 5 | `^f search-in-text` (only with ripgrep), `^a archive` / `unarchive`, `^t follow`, `live` |

  `↑↓` is not in the bar: the panel's own label carries it. While the `^g` list is up the bar is
  replaced by that list's keys.
- **Preview hierarchy**, top to bottom by what you act on:

  | Rows | Content | Shed in a short window |
  |---|---|---|
  | rule, title | the session's name (`copilot` tag first) | never |
  | state | `CHROME + 2` onward, then `▶ unfinished · <reason>` (see State summary) | never |
  | native title | `title: …` when the heading is a private alias | with location |
  | location | `project · branch · N prompts` | 5th |
  | flags | `✓ contains "…"`, `🗄 archived …`, `⚑` issues | never; issues 3rd |
  | file facts | `tokens in … · out … · cache w … · r … · 12K file · auto-named`: what the file is, below what it is about; `auto-named` goes before the row is cut | 1st |
  | recap | Claude's recap (or the compact summary), italic, at most `RECAP_MAX = 6` rows, ending ` …` when cut | rows past `RECAP_MIN = 2` 6th, the rest last |
  | first, last | the conversation's two ends, 2 rows each; hidden by `⇥` | first 2nd, last 4th |
  | reply | Claude's latest reply, whole, in a scrolling window over the rest of the box | never |

  Where the width allows, the facts sit in two columns: location beside the state's first row,
  `⚑` issues beside the file facts, both starting at one column. A pair that does not fit stays
  stacked, and a state that wraps keeps its rows to itself.

  Blocks are shed until the reply keeps `REPLY_MIN = 4` rows (three lines and its indicator);
  the recap's first rows outlast that and the reply goes down to one line and the indicator first.
- **Labels**: a preview at least `GUTTER_MIN = 72` columns wide puts `recap` `first` `last`
  `reply` right-aligned in a `GUTTER = 12` column, content lined up after it. Narrower, the label
  leads its first row (`recap 3h: Goal…`), or takes a row of its own when the text opens on a fence,
  table, heading or list, and the text gets the full width. Prose measure is the width (minus the
  gutter when there is one), capped at `MEASURE_MAX = 140`.
- **Reply window**: a reply that fits is shown whole with no indicator. One that does not gets
  the rest of the box less one row, and that row says where the window is, parts dropped from the
  end (never cut) to fit: `↓ 40 more lines · PgDn scrolls · ⇥ more room` at the top,
  `lines 20–38 of 88 · ↓ 50 more · PgUp PgDn` in the middle, `lines 69–88 of 88 · end of reply ·
  PgUp` at the end (`⇥ more room` only while collapsed). With inline labels the label scrolls
  away with the reply's first row, so a scrolled window opens on `reply 9m: ↑ 12 lines above`
  (one row less of reply) rather than reading on from the recap as if it were part of it. It never says "full": `⇥` gives the reply
  more rows, it does not un-cut it; scrolling is what reaches every line.
- **Loading and missing**: before the transcript is read the reply's place says
  `reading transcript…`; once read, `no reply yet` and (Claude sessions only) `no recap yet`. A
  refresh that finds the session written again keeps showing the previous read until the new one
  lands, so the reply neither blanks nor jumps.
- **Markdown**: code is hard-wrapped at the measure, never cut; headings wrap like prose; a table
  whose columns do not fit side by side at their natural widths is set as one wrapped
  `header: cell · header: cell` line per row instead of cutting cells.
- Times are one format everywhere: `22m`, `3h`, `2d`.
- **Feedback** lasts `FLASH = 5s` and the list refreshes every `REFRESH = 2s`.

## Transcript tail

`sessions tail <ref>` is one observation of a saved transcript, not of a terminal or process.
Resolve against the full catalog of the selected host, then open only the matching transcript.
Unlike `show`, this needs no first prompt, full detail read, archive refresh, git or process
check. `--host` reads a pulled snapshot; its observation time is when we read the copy.

`^t` reads only the final 256 KiB on each tick. The CLI starts there and doubles its window
up to 16 MiB, reading only older bytes from the same file and never past the initial EOF.
Keep a cut record for the next window; one look-behind byte identifies an exact line boundary.
Scan newest first and skip noncandidate lines before decoding JSON. Return entries in file order
(20 by default). Set `truncated` and show `earlier transcript omitted` only if the byte cap
leaves unread bytes and the request is not filled (`-n 0` requests all entries). Reaching the
file start is a complete read, even when fewer entries exist than requested.

Use the event's timestamp, or `null`, never the file time. Show human
prompts, assistant text and tool names, not arguments, results or reasoning. Group consecutive
tool calls before applying the entry limit, with the earliest known event time. Keep call order:
`bash ×3 · rg · bash` counts as one entry; a prompt or reply starts a new group. `^t` still refreshes
only for a running Claude; the CLI neither follows nor attaches.

## Codex storage

Read only dated `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-…-<uuid>.jsonl` files. One row per
thread id, newest copy first; a later `session_index.jsonl` name wins. `session_meta` supplies
the cwd and helper origin. Count visible `response_item` messages, not their `event_msg` echoes.
The bounded tail supplies recent messages and usage before the selected row's full read lands.
Use the last cumulative `token_count`, not the sum of snapshots: assign cached input to
`cache_read`, the rest to `input`, and leave `cache_write` zero. Live status is unknown.

**Helper is an origin, not a parent link.** Match `session_meta.payload.originator` exactly:
`Claude Code` → `via: "claude"`; `codex_exec` → `via: "exec"`. `codex-tui` and unknown or
missing origins are ordinary. Never infer ownership from a title, cwd or timestamp. Do not
discover child files for this collection. The rollout keeps its Codex ref, transcript and resume command.

**Why rollouts only (2026-12-03).** A read-only local check found 54 legacy and 165 paginated
threads. All 219 had a matching readable rollout with user-role text. All 109 paginated threads
with an assistant item in SQLite also had assistant text in the rollout; no projected thread
was missing from the index. This is coverage on one installation, not a Codex format guarantee.

**Follow-up for SQLite-only bodies:** if rollouts stop covering threads, use `state_5.sqlite`
for native history mode and cwd, `thread_history_1.sqlite` for paginated items, and any matching
rollout for missing fields such as the token breakdown. Merge by thread id. Open both databases
through SQLite with `?mode=ro` so the WAL is visible; never copy just the main file. No SQLite
reader is needed for Codex on this evidence.

## Antigravity CLI storage

Read only `conversation_id`, `title`, `preview`, `workspace_uris` and `last_modified_time`
from `~/.gemini/antigravity-cli/conversation_summaries.db`. Sort by the row's timestamp,
not the shared file's mtime. A local `file:` workspace URI supplies the folder; do not treat
a remote authority as a local path. Use the UUID for `agy:<id>` and `agy --conversation <id>`.
Do not infer a process from the catalog's status or count steps as human prompts.

**Why summaries only (2026-12-03).** In a read-only structural probe all 710 conversation
files had catalog entries, but 497 more entries had no file. The per-conversation `steps`
payloads sampled were binary blobs; the separate full-text index covered only part of the
catalog and groups text by role. Neither is used to reconstruct turns. A saved preview is
searchable metadata and appears as `summary`, never as `first_prompt` or `last_reply`.
`summary_only: true` identifies these rows. `find --text` matches the saved title or preview
as a case-insensitive literal; never search the database as transcript bytes. There is no tail or `✦`.

**Why untitled agy rows are helpers.** A counts-only probe found 647 titled and 560 blank
titles among 1,207 rows (zero NULL titles). All had blank `source`; there was no mode or
client column. Only 42 blank-title rows recorded a parent; the other 518 did not. Use a
missing or blank **native** title as a browsing heuristic for print runs, not proof of
`--print` or a launcher. An alias does not change it. Emit `helper: true` without `via`.

SQLite is bundled only for native targets. All connections use `mode=ro`. A checkpointed
catalog is opened immutable so even WAL-mode databases cannot create sidecars. When a WAL
exists, read the database **and** WAL from a private temporary copy: SQLite may create its
own sidecars there, never in the agent store. Discard a scan if either file changed during
the read; reuse an unchanged catalog on dashboard refresh. Pulled hosts never use this source.

## Search states

The query row and an empty list share one `QueryState`, so they cannot disagree. The row is
`🔍 <query>▏  <mode> · <found>`; the mode is dim, the count takes the role in the table. A filter
covers the selected tab, which the panel's highlight names, so the query row does not repeat
it; text search, which reaches past the tab, says `all sessions` (or the tab it is counting in).
Typing and CLI `find` rank the same metadata. Take the newest 300 ordinary rows plus the
newest 300 helpers, not 300 per source. Merge by recency; pins, exact refs and text matches
can add older rows without a duplicate. The dashboard also loads older bookmarks.
A complete native id or `source:id` ranks first (never fuzzy-match an id), then an exact alias,
then literal matches in the title, alias, project, first prompt, branch, recorded cwd or source.
Literal hits rank by position, then recency; only without a literal hit do subsequences count.
A dashboard refresh keeps the selected session by key if it still matches.

`--source` on `ls` and `find` takes one agent (`claude`, `copilot`, `codex` or `agy`) and intersects
the other filters. `^f` and `find --text` search beyond both caps. With `--source`,
`find --text` searches just that agent; for agy this is catalog text only and needs no ripgrep.
`ls` and metadata `find` exclude helpers before ranking or limiting. `--helpers` is additive;
`--source codex`, `--source agy`, an exact ref/id, and text hits also admit helpers, still subject to the
other filters. CLI `find` loads an exact identity from the catalog even outside the browse cap.
Plain list results mark `[helper]`. All helpers add `helper: true` in JSON; `via` requires a known launcher.

`pin` and `unpin` change only the set of full local refs in `pins.json`, atomically under its
own lock. `ls --pinned` and the `★ pinned` collection load the newest file for each exact ref
even beyond the shared cap; never resolve a stored ref as a prefix, a title or a cwd. Both
list newest first, with no change to default CLI scope or result limits. Archiving hides a
pin; unarchiving or new activity reveals it again. Missing pins do not become actionable
rows: `ls --pinned` reports the unavailable refs on stderr; `unpin` by full ref still works.
Pinning and browsing never launch or resume an agent. Pulled copies never inherit local pins.

`ls --repo` scopes the same newest-first list to the calling directory's local Git repository.
Resolve each distinct eligible session cwd with `git rev-parse --path-format=absolute
--git-common-dir --show-toplevel` on bounded workers. Compare the shared Git directory, not the
checkout basename, branch, remote URL or path prefix. A detached worktree counts; a separate clone
or an unresolvable cwd does not. No fallback to a guessed project. A caller outside a worktree
gets an error; a known repo with no matches gets an empty list. Apply the limit after filtering.
Show the checkout name in the location column (full root on a pipe). Only `ls --repo --json`
adds `git_common_dir` and `worktree_root`; the transcript's `cwd` and `branch` stay historical.
This is an alternative to `--here` / `-p`, not a new dashboard grouping. Refuse `--host` before
loading: the local filesystem cannot establish a pulled row's repository.

| State | Query row | Session strip (empty list) | Advice under it |
|---|---|---|---|
| No sessions at all | `type to filter` | `no sessions yet` | `sessions doctor` checks the effective stores; start an agent and send a prompt |
| Empty tab, no query | `type to filter` | `no sessions here` | `↑↓` picks another project |
| Filter, literal | `filter · N matches` | — | — |
| Filter, fuzzy fallback | `filter · N fuzzy matches · none exact` (dim) | — | — |
| Filter, none | `filter · no matches` (attention) | `nothing in <tab> matches "q"` (attention) | what filtering looks at and the cap; `^f` instead, or `brew install ripgrep`; `^w` / `^u` |
| Searching | `search in text · all sessions · searching…` | `searching every transcript for "q"…` | — |
| Search failed | `… · ✗ failed · esc back to filter` (error) | `✗ text search failed` (error) | the reason; `^f` retries, `esc` back |
| Text results | `search in text · all sessions · N matches` (attention; `N of T` on another tab) | — | — |
| Text, none | `… · no text matches` (attention) | `no session's text contains "q"` (attention) | what was searched; `esc` back, or edit and `^f` |
| Text, none in this tab | `search in text · <tab> · 0 of T matches` | `no text match in <tab>` | `T elsewhere · ↑↓ to ⌂ everything`; `esc` back |

- A failure also flashes `✗ text search failed · <reason>`; missing ripgrep and `^f` on an empty
  query flash a warning and change no state. Ordinary filtering never depends on ripgrep.
- A cold empty dashboard prints the effective roots before exiting. `sessions doctor [--json]`
  checks supported file layouts (or catalog IDs), PATH executables, optional ripgrep, platform,
  Ghostty and local pull stamps. A count is records, not proof of readable conversations.
  An unavailable or unreadable store has no count. No transcript parsing, provider execution,
  login check, network request or repair. A pulled empty state suggests refreshing that host instead.
- While `^f` owns the list (running, failed or showing results) the key bar's `esc quit` reads
  `esc back-to-filter`, and the 🔍 takes the attention colour.
- **Stale results never land.** Every query edit, `^f` and `esc` bumps `search_gen`; a result is
  taken only under the generation it started with
  (`a_stale_search_never_overwrites_newer_query_state`).
- **Every string from a transcript** passes through `sanitize` before it is drawn.

## Brand

Every mark is the dashboard's selected session row: a plum bar (`--selection`) holding the
session's running dot (`--running` green). There is one shape, used five ways, and each has one
job. `scripts/brand.swift` draws all of them from one description into `docs/brand/`; change a
mark there, never by hand. The letters are Fraunces SemiBold (the postmark's rim is Menlo),
turned into outlines, so no file needs the fonts.

- **Bar** (`bar.svg`, 5:2): the row, with a circle bitten out of its left end and the green dot in
  the bite. It is the unit the rest are cut from, and the horizontal mark where space is short.
  The bite-only form (no green) works in one ink.
- **Band**: the bar run edge to edge across the top of a surface, its bitten end at the left, a
  green rule under it. It is always the full width and never a box. The site draws it in CSS
  above the nav; `social.png` has it across its top.
- **Capsule** (`icon.svg`, the app icon): the bar stood on end, the dot in a bite at its top, the
  `s` below in `--on-selection`. At 32px and under (`icon-small.svg`, `icon-32.png`) it drops the
  `s` and keeps a bigger dot, since a letter that size only blurs. The logo uses the outline form,
  the capsule's edge in plum with the `s` in the text colour, which reads on dark and light with
  no tile. `icon-180.png` and `icon-1024.png` sit on an opaque `#0c0b10` square because Apple's
  touch icons must be opaque. The binary embeds `icon-256.png` for notifications.
- **Wordmark** (`wordmark-{dark,light}.svg`): "sessio" with a dotless i and the running dot as its
  tittle. The logo (`logo-{dark,light}.svg`) is the outline capsule beside it. On the site, `s●` in
  running text is the inline form.
- **Postmark** (`postmark.svg` in plum, `postmark-dark.svg` in a light plum): `SESSIO ·
  ~/.CLAUDE/PROJECTS` round the rim, the date of the newest release in `CHANGELOG.md` inside, the
  dot under it. It dates things (the changelog, the social card) and is never the logo.
  `brand.swift` reads the date, so run it as part of a release.

The plum and the green are the identity and stay the same in both schemes. The site's neutrals
lean towards the plum (a violet-grey rather than a blue one), so the page belongs to the row.
The terminal's colours are the user's theme's and are not part of this (principle 1).

## Contrast

WCAG 2.x ratios, computed from the sRGB values (4.5:1 is AA for body text; 3:1 applies only to
large text, at least 24px regular or 18.66px bold, and to glyphs and other non-text marks).

### Website (`docs/index.html`)

Type: the headline, the section heads and the logo are Fraunces SemiBold; the headline's promise is
drawn as the dashboard's selected row (plum, led by the running dot). Body text is the system sans;
code and labels the system monospace; the hero ledger and the demo are Fira Code, so the status
marks are drawn at one size. Everything smaller than body text takes one of three sizes,
`--fs-s` 12px, `--fs-m` 13.5px, `--fs-l` 15px.

Motion: buttons animate colour only and press to 97%; in-page links scroll smoothly; the running
dot in the headline blinks (a 1.6s ease-in-out fade to 25% and back), because a running session's
dot is live; the postmark is tilted 8°. Nothing else moves. `prefers-reduced-motion` turns off the
transitions, the smooth scroll, the blink and the tilt. The terminal never animates (principle 5).

The page follows `prefers-color-scheme`. Terminal windows (`.term`) stay dark in both schemes: the
demo draws the palette a dark terminal shows, and `.term` re-declares the dark roles for
everything inside it.

The page runs in this order: the task, the ledger, install (copying is the primary action, and a
refused copy selects the command and says so), the demo, find / understand / continue, the CLI and
agent skill, keys, the changelog, requirements.

The **ledger** under the headline lists five of the demo's own fixture sessions the way the
dashboard does (mark, age, project, title, state), with the selected one lit in `--selection` like
the headline. Its marks and states are the fixtures' (`demo::build`), so the hero never shows
something the demo contradicts; change them together. It is a list, not a `<table>`: the key table
must stay the page's first table (`ui::guidance`). Below 560px it drops the age and project.

The demo window sits on a **stage**: a dark field, permanently dark like the window, lit from
behind with `--glow`. The glow and the page's top glow are the site's two decorative uses of colour
(the terminal has none), both in the selection hue at under 10% opacity. The headline's blinking
dot is the brand's running dot, not a third one. The **band** above the
nav is the brand, not decoration: the selected row and its running dot, at full strength. The stage never transforms
the window: `measure()` fits the frame to the window's real width. The **changelog** is a dated
list, newest first, one line per release linking to its notes.

How it works is three columns of text under one rule, numbered 1-3 in Fraunces: the numbers are
the order you need them in. The demo is entered with **Try the demo** (or by tabbing to it) and left with
`esc`, **Exit demo** or `Tab`; while it has focus the whole window (title bar included) wears an accent ring and says `keys go to the
demo`. It lays the frame out for its container — 104x26 on a desktop, down to 60x18 — and never
shrinks the text below 12px; narrower than 60 columns it scrolls sideways inside its window, never
the page. If the wasm fails to load, the screen says so and the rest of the page is unaffected. The demo's screen is set in Fira Code, served from `docs/fonts/` as a subset that keeps the
geometric shapes (Google's subsets drop them), so every status mark is drawn at one size and
height; ligatures are off. After each key a screen reader hears the feedback row, or else a
one-line summary (`demo::summary`: the project and the highlighted session). Every non-ASCII glyph
the demo draws is boxed to its terminal cells (`1ch` or `2ch`), because the fallback font that
draws it has its own width and would push the columns after it. The header (logo and section
links) stays at the top while the page scrolls; on a phone its links scroll sideways in one row.

| Variable | Dark | on surface | on raised | on sunken | Light | on surface | on raised | on sunken |
|---|---|---|---|---|---|---|---|---|
| `--text` | `#ece8f2` | 16.24 | 15.37 | 14.63 | `#18151d` | 17.34 | 16.09 | 14.66 |
| `--dim` | `#978ea5` | 6.28 | 5.95 | 5.66 | `#4f4759` | 8.49 | 7.87 | 7.18 |
| `--faint` | `#877e95` | 5.09 | 4.82 | 4.58 | `#605869` | 6.52 | 6.05 | 5.51 |
| `--accent` | `#a882d5` | 6.37 | 6.03 | 5.74 | `#6d3fa3` | 6.98 | 6.48 | 5.90 |
| `--code` | `#5fd7d7` | 11.38 | 10.77 | 10.26 | `#0b6e75` | 5.76 | 5.35 | 4.87 |
| `--attention` | `#e0b341` | 9.99 | 9.45 | 9.00 | `#8a6100` | 5.32 | 4.94 | 4.50 |
| `--running` | `#4ec96a` | 9.23 | 8.74 | 8.32 | `#1b6e31` | 6.08 | 5.64 | 5.14 |
| `--recent` | `#e88a2b` | 7.56 | 7.16 | 6.82 | `#a4520c` | 5.32 | 4.94 | 4.50 |
| `--voice` | `#af87ff` | 7.22 | 6.84 | 6.51 | `#4b3a9e` | 8.42 | 7.81 | 7.12 |
| `--success` | `#4ec96a` | 9.23 | 8.74 | 8.32 | `#1b6e31` | 6.08 | 5.64 | 5.14 |
| `--error` | `#f07178` | 6.85 | 6.49 | 6.17 | `#b3261e` | 6.28 | 5.83 | 5.31 |

Buttons: `--on-selection` on `--selection` is 6.19 (dark) and 7.00 (light); the primary
button's hover darkens the plum (`--selection` 86% with black), which raises it to
7.51 and 8.49. Every pair passes AA.

`--faint` replaced the old `--dimmer` (`#5c6470`), which was 3.25:1 on the page and 3.06:1 on
cards: below AA for the kicker, section headings, table headings, footer and demo note it set.

### Terminal

The ANSI roles depend on the user's theme; the values below are the xterm defaults the website
demo draws (bright variants), on a black terminal, a white one, and the demo's `#14121a`.

| Role | xterm value | on black | on white | on demo |
|---|---|---|---|---|
| `DIM` | `#808080` | 5.32 | 3.95 | 4.70 |
| `ACCENT`, `CODE` | `#00ffff` | 16.75 | 1.25 | 14.81 |
| `ATTENTION` | `#ffff00` | 19.56 | 1.07 | 17.29 |
| `RUNNING`, `SUCCESS` | `#00ff00` | 15.30 | 1.37 | 13.53 |
| `ERROR` | `#ff0000` | 5.25 | 4.00 | 4.64 |
| `RECENT` (202) | `#ff5f00` | 6.89 | 3.05 | 6.09 |
| `VOICE` (98) | `#875fd7` | 4.65 | 4.52 | 4.11 (the demo draws `#af87ff`: 6.84) |
| `AGENT_TAG` (68) | `#5f87d7` | 5.93 | 3.54 | 5.25 |

The "on white" column for the ANSI roles is the raw xterm value and does not describe a real light
theme, which remaps them (a light theme's yellow is dark). That is a manual check. The fixed roles
are ours: they were 208 / 141 / 75, at 2.41 / 2.72 / 2.32 on white, and now clear 3:1 on black and
white (`fixed_colours_survive_a_light_terminal`). `RECENT` marks a glyph, so 3:1 is its bar.
`VOICE` and `AGENT_TAG` label short text at the terminal's size, which is not large text, so 3:1
is only the floor the test holds them to: `AGENT_TAG` on white (3.54) is below AA. The website
demo, whose text is 12.5px, draws `VOICE` as `#af87ff` (`theme::demo_rgb`,
`the_demo_voice_clears_aa_on_its_background`); the terminal keeps xterm 98.

Fixed pairs, independent of the terminal theme (`selection_text_clears_aa_on_both_selections`,
`status_colours_stay_legible_on_the_focused_tab`):

| Pair | Ratio |
|---|---|
| `ON_SEL` on `PANEL_SEL` (`#eeeeee` on `#444444`) | 8.39 |
| `ON_SEL` on `TAB_SEL` (`#eeeeee` on `#5f0087`) | 9.86 |
| `ATTENTION` / `RUNNING` / `RECENT` / `AGENT_TAG` on `TAB_SEL` | 10.65 / 8.33 / 3.75 / 3.23 |

## Checks

Automated (in `cargo test`):

- `theme::tests::no_colour_outside_the_theme`: no colour outside `src/theme.rs`.
- `theme::tests::selection_text_clears_aa_on_both_selections`,
  `status_colours_stay_legible_on_the_focused_tab`, `fixed_colours_survive_a_light_terminal`: the
  fixed pairs above.
- `theme::tests::an_error_is_marked_without_colour`.
- `theme::tests::the_demo_voice_clears_aa_on_its_background`: the demo's `VOICE` on its screen.
- `ui::tests::every_status_reads_apart_without_colour`: every status glyph distinct.
- `ui::tests::a_failed_action_does_not_flash_green`: errors carry `✗` and not the success colour.
- #25, consequences: `a_target_is_short_quoted_and_never_wider_than_its_budget`,
  `a_reply_names_its_session_when_it_lands_after_you_moved`,
  `the_composer_names_the_session_it_answers`, `a_reply_in_flight_stays_marked_until_it_lands`,
  `a_second_submit_is_refused_while_one_is_in_flight`,
  `a_failed_reply_keeps_its_text_for_a_deliberate_retry`,
  `a_running_session_refusal_says_where_it_runs`, `archiving_says_what_happened_and_how_to_undo_it`,
  `consent_expires_and_anything_else_withdraws_it`,
  `session_feedback_names_its_session_and_is_never_falsely_green`.
- `ui::tests::every_state_keeps_the_same_rows`: normal, waiting, error and empty frames share rows.
- `ui::tests::the_regions_hold_their_rows_at_every_supported_size`,
  `feedback_takes_its_own_row_and_leaves_the_key_bar_alone`,
  `the_selected_project_and_session_stay_visible_while_lists_overflow`,
  `below_the_minimum_the_frame_says_so_and_keeps_the_essentials`,
  `unicode_titles_and_long_paths_stay_in_their_regions`: the region layout at 60x18, 80x24,
  104x26, 160x40 and below the minimum, with width assertions on every row.
- `ui::tests::the_panel_and_the_tab_strip_highlight_differently`: no reverse video.
- `ui::tests::the_preview_says_each_state_in_the_same_place`: the state fixtures (waiting, busy,
  idle, recent-but-not-running, unanswered prompt, git WIP) and the row each lands on;
  `narrow_layouts_keep_the_state_and_the_route_to_it` (pid and tty at every size and below the
  minimum); `presentation_does_not_change_classification`;
  `the_key_bar_counts_the_sessions_waiting_on_you`; `the_key_bar_offers_only_keys_that_can_act`;
  `help_groups_the_status_legend`.
- `ui::tests::the_query_row_names_the_mode_the_scope_and_the_count`,
  `every_empty_state_reads_differently`, `empty_states_name_the_way_out`,
  `a_stale_search_never_overwrites_newer_query_state`, `a_failed_search_is_an_error_you_can_leave`,
  `missing_ripgrep_explains_itself_and_filtering_still_works`,
  `text_search_on_an_empty_query_says_to_type_first`, `esc_is_labelled_for_what_it_will_do`: the
  search states above.
- `ui::tests::every_reply_line_is_reachable_without_resuming` (every supported size and the
  minimum), `a_cut_reply_says_how_much_is_left_and_how_to_reach_it`,
  `scrolling_never_moves_the_selection_and_a_new_session_starts_at_the_top`,
  `a_refresh_does_not_move_a_reader_off_their_place`,
  `narrow_previews_lead_with_their_labels_and_wide_ones_line_them_up`,
  `the_preview_reads_state_then_recap_then_context_then_reply`, `a_short_window_keeps_what_you_act_on`,
  `loading_and_missing_content_say_so`, `code_tables_and_cjk_stay_inside_the_preview_and_reachable`;
  `md::tests::a_table_too_wide_to_set_keeps_every_cell`, `a_long_heading_wraps_instead_of_being_cut`.
- #27, the release gate:
  - `ui::frames::every_scene_matches_its_golden_frames`: golden text frames (`tests/frames/`) of
    every state above — normal, waiting, running, unfinished, archived, no sessions, filter (literal,
    fuzzy, none), text search (running, failed, results, none), a scrolled reply, the composer with
    a long draft, a reply sending and failed, help, `^t`, `^g` (stubbed issues), a Copilot session,
    CJK and emoji, forty projects, a refresh while reading, concurrent feedback — at every
    supported size, the minimum and below it. The clock, ripgrep, Ghostty and `gh` are pinned, so
    the frames are the same on every machine. `SESSIO_BLESS=1 cargo test frames` rewrites them;
    review the diff. `every_golden_file_has_a_scene`, `no_scene_overflows_any_size`,
    `a_refresh_keeps_the_reader_on_the_same_lines_in_every_size`,
    `concurrent_feedback_keeps_every_message_in_its_place`.
  - `ui::parity`: `ui::demo::key_on` and `key_step` pressed with the same keys on the demo's
    fixture must draw the same frame after every key, at 104x26 and 60x18 — navigation, help
    dismissal, `PgUp` `PgDn` and `⇥` / `^e`, filtering and the word keys, `^f` states and `esc`,
    the composer (it owns the keyboard, `esc` discards, an empty `↵` sends nothing), archive. `↵`,
    `^o`, `^n` and a composer `↵` must answer `browser demo: …` in the warning tone on the page and
    ask for the launch in the terminal (`Step`), which the test never carries out.
  - `ui::guidance::every_overlay_key_is_documented_everywhere`: every key in the `?` overlay is in
    the README key table, `sessions --help`'s `KEYS`, the site's key table and the table above.
  - `scripts/smoke-tui.py` (CI, Linux and macOS): the binary through a pty against a throwaway
    `HOME` of synthetic transcripts with a decoy waiting session; `claude`, `copilot`, `gh`, `git`
    and the browser openers are stubs that fail the run if called.
  - `scripts/check-demo.sh` (CI, after the demo build): `docs/demo/` is not committed, the build
    left a module, and it exports every function `docs/index.html` calls.

Manual, for a release or a change to this file:

1. **Dark terminal**: run `sessions` in a dark theme (e.g. Ghostty's default). The selected
   project (grey) and focused tab (plum, bold) are distinct; `◆ ◉ ● ○ ▶` are all readable.
2. **Light terminal**: switch to a light theme (any light Ghostty theme, or macOS Terminal
   "Basic"). Same checks; in particular yellow `◆`/`▶`, dim hints, and the orange `○` read against
   white.
3. **Monochrome**: take a screenshot and desaturate it: every state in the vocabulary table is
   still told apart by its glyph, and a failed action (e.g. `^o` outside Ghostty is a warning;
   `^r` then `↵` on a session with `claude` missing from `PATH` is an error) shows `✗`.
4. **Website**: open `docs/index.html` with the OS in dark and then light mode. Text is readable in
   both; the terminal windows stay dark in light mode.
5. **Website, desktop and mobile**: at a desktop width the demo lays out 104x26; at phone width
   (about 390px) the page does not scroll sideways, the demo narrows toward 60x18 and scrolls
   inside its own window below that. **Try the demo** gives it the keyboard with a visible ring,
   `esc`, **Exit demo** and `Tab` give it back, and with the wasm blocked the screen says so and
   the rest of the page works. `node scripts/site-check.cjs` (needs Playwright and a built demo)
   checks this headlessly and saves light and dark screenshots of each.

## Known divergences

For the issue that owns each:

- None open. (#26 fixed the website's key table: `^o` is a new Ghostty window behind the same
  guard, and `^n`, `^t`, `^g`, `^k`, `^c` are listed.)
