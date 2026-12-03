<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo-dark.svg">
    <img src="docs/brand/logo-light.svg" alt="sessio" height="72">
  </picture>
</p>

# sessio

**Find the coding-agent session you left, and pick it back up — [Claude Code](https://claude.com/claude-code), [GitHub Copilot CLI](https://github.com/features/copilot/cli), [Codex CLI](https://github.com/openai/codex) and Antigravity CLI (`agy`), from the terminal.**

🌐 **[Website](https://theanhgen.github.io/sessio/)** · 📦 **[npm](https://www.npmjs.com/package/sessio)**

`sessio` is a fast, self-contained TUI that reads your local agent transcripts and lets you jump back into a past session in the right directory. A project panel, browser-style session tabs, type-to-filter, full-text search, live refresh, a preview of where each session left off — and a reply key that answers a Claude session without opening it. Most of those are also plain commands (`sessions ls`, `find`, `show`, `resume`, `reply`, `archive`, `unarchive`, `kill`) with `--json` for scripts and agents, `sessions digest` says what happened per project, `sessions pull` brings another Mac's sessions over to read, `sessions layout` saves and restores your Ghostty windows with the session in each pane, and an [agent skill](#agent-skill) ships with it.

> The command you type is `sessions`. The npm package is named `sessio` (Latin for "a sitting / session") because `sessions` was taken.

Every key at a glance (the dashboard's own key bar shows only the ones that can act right now):

```
↑↓ project · ←→ session · type to filter · ^f search-in-text · ^a archive · ⇥ expand-reply · PgUp/PgDn scroll-reply · ^r reply · ^t follow · ^g issues · ^k end-stale · ↵ resume · ^o new-window · ^n new-session · ? help · esc quit · live
```

## Install

```sh
npm install -g sessio
```

This puts a `sessions` command on your PATH (and `sessio` as an alias). Run it:

```sh
sessions
```

### Homebrew

```sh
brew install theanhgen/tap/sessio
```

macOS and Linux, Intel and Arm. Installs `sessions` and `sessio`; `brew upgrade` updates it.

### Cargo

```sh
cargo install --git https://github.com/theanhgen/sessio --locked
```

This builds the native binary as `sessio`; no Node needed. Add `alias sessions=sessio` to keep the
command name the rest of this page uses. It builds `main`; add `--tag v1.5.0` (any release tag)
for a release. sessio is not on crates.io yet, so `cargo install sessio` does not work.

### Binaries

Every [release](https://github.com/theanhgen/sessio/releases) has a `.tar.gz` per platform
(`aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`,
`aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-musl`) with its SHA-256 beside it.

### Optional: full-text search

`^f` searches inside every transcript body via [ripgrep](https://github.com/BurntSushi/ripgrep). Without `rg` installed, everything else works, typing still filters, and `^f` says `^f needs ripgrep · brew install ripgrep` instead of searching. Install it with `brew install ripgrep` / `apt install ripgrep`.

## Requirements

- **Node.js ≥ 16** — only to install from npm. sessio itself is a native binary with no runtime
  dependencies; Homebrew, `cargo install` and the prebuilt archives don't need node at all.
- **Claude Code**, **GitHub Copilot CLI**, **Codex CLI** or **Antigravity CLI**, with its command on your PATH to resume
- **ripgrep** (optional) for `^f` full-text search
- **terminal-notifier** (optional, macOS) so a click on a waiting notification opens that session's window
- **Ghostty 1.3+** (optional, macOS) for `↵` switching to a running session, `^o` and `^n` in a new
  window, and `sessions layout`
- **Rex CLI** (optional, inside Rex) for `↵` switching to a running Claude in the same Rex session
- **Accessibility permission** (optional, macOS) for the terminal you run `sessions layout` from, so
  it can read and restore split sizes and window frames
- **gh** (optional) for `^g` GitHub issues
- macOS or Linux

## What it does

- **Projects panel** — sessions grouped by their working directory; `↑`/`↓` to switch, or `⌂ everything`. Launched from inside a project folder (or a subfolder of one), sessio opens on that project. The projects run down the left as a panel at every window size; on a narrow window the panel narrows and abbreviates the names rather than giving way. A rule sets the collections (`⌂ everything`, `⏸ open`, `◆ waiting`) apart from the projects, and `🗄 archived` apart from both. The chrome is a fixed height, so switching projects changes the text and nothing else.
- **Session tabs** — the sessions in the current project are browser-style tabs on one row, moved with `←`/`→`. The focused tab shows its whole title, the rest show two words, and the strip scrolls around the focused one rather than wrapping. It leads with your place in it, like `3/18`.
- **Counts in the project panel** — beside every tab, right-aligned: sessions touched in the last 24 hours (`·` for none), then all of them. The panel drops the numbers before it abbreviates a name.
- **`⏸ open` tab** — "pick up where you left off": surfaces unfinished sessions (Claude ended asking/proposing and you didn't answer, a prompt got no reply, Claude's recap says the move is yours, or the folder has uncommitted git changes — marked on that folder's newest session). Open sessions are marked with an amber `▶` in any view, and the preview says which reason applies: `▶ unfinished · your prompt got no reply`.
- **`◆ waiting` tab** — right below `⏸ open`, while any running session has stopped on a question or permission prompt: exactly those sessions, one `↑↓` away. It disappears again once nothing is waiting. The key bar counts them exactly (`◆ 3 waiting on you`) and never drops that hint, however narrow the window.
- **🔍 Type to filter** — narrows the selected tab among the 300 most recent sessions plus your pins. Type a branch, part of the working directory, a source (`claude`, `copilot`, `codex`, `agy`), or words from the alias, native title, project, first prompt or agy preview. Paste a full `source:id` or native id to put that session first. Exact aliases come next, then literal matches; only if none match does sessio show fuzzy matches (`3 fuzzy matches · none exact`). `^w` (or `⌥⌫`) drops a word; `^u` (or `⌘⌫`) clears the query.
- **`^f` full-text search** — greps Claude, Copilot and Codex transcripts on disk, including ones older than the browse cap. For agy it searches the catalog's titles and previews instead. Only the conversation counts in transcripts: your prompts, the replies, tool calls and their output, and recorded titles. What the agent injects around it (the skill and tool lists, CLAUDE.md, `<system-reminder>` blocks, copies of API requests) is the same in nearly every session, so a match there is ignored. The query row turns to `search in text · all sessions` and shows `searching…`, the match count, or `✗ failed` with the reason in the feedback row. `esc` goes back to filtering the same query. An empty list says why — no sessions yet, nothing in this tab, no filter match, no transcript match — and which key gets you out.
- **`^a` archive** — hides a session you're done with from every tab; press again to unarchive. Archived sessions collect in a `🗄 archived` tab (you can still resume from there). The feedback row names the session and says how to get it back (`↑↓ to 🗄 archived, then ^a`). **A session you work in again comes back out on its own** — archiving records when you hid it, and anything written to afterwards is un-hidden on the next refresh. This is a sessio-local declutter list only — the transcript files are never touched, so `claude --resume` still works and Claude's own cleanup still applies.
- **Live refresh** — the list updates every 2s. `●` and `○` show session age. `◉` means sessio observed an attached Claude process (registry checked against `ps`) or a fresh background job reported `running`. Without an applicable job or attached process, local Claude says `not running`. Copilot, Codex, agy and pulled `--host` rows say `status unknown`.
- **Background Claude jobs** — a record in `$CLAUDE_CONFIG_DIR/jobs/<job>/state.json` (default `~/.claude/jobs`) annotates its existing Claude transcript, never adds a session. sessio ignores reports older than seven days or older than the transcript's last write. A `blocked` job joins `◆ waiting` and shows its question, or `reason not reported`. Failed jobs say `✗ failed (background)`; `done` and other states appear as words, not live marks. Open these sessions with `claude agents`, not resume, reply or kill. `SESSIO_AGENTS=0` turns job detection off.
- **`◆` tells you when a session starts waiting on you.** The notification names the session and includes its waiting reason when available. A continuing wait never repeats, sessions already waiting at startup stay quiet, and simultaneous waits share one notification that counts them. On macOS, with [terminal-notifier](https://github.com/julienXX/terminal-notifier) installed, clicking a single attached session's notification focuses its Ghostty terminal. Without it sessio uses AppleScript; off macOS it rings the terminal bell. `SESSIO_NOTIFY=0` turns alerts off.
- **Feedback row** — what a key did (resumed, refused, failed, `↵ again` to confirm) appears on the bottom row, the full width of the window, instead of pushing hints off the key bar; a long message wraps onto a second row. Every message about a session names it (`"fix login redirect…" is running (pid 4242 · ttys009 · busy) — …`), so it still makes sense after you have moved on, and a result that arrives later — a reply, a `^k` — names the session it is about. Green means it happened; in progress is marked `⏳`, refused is yellow, failed is red with `✗`.
- **Small windows** — the dashboard lays out from 50x12 up. Below that it says `window too small (need 50x12)` and keeps only the highlighted project and session, its state (with the pid and tty of a running one), any feedback, and the keys, which work as usual.
- **Preview** — under the title, the state says what sessio observed: `◆ waiting on you · input needed · pid 4242 · ttys009`, `◉ running · busy · pid · tty`, `✗ failed (background)`, or `● active · 2m ago · not running`. An open session adds `▶ unfinished · <reason>`. On a narrow window the state wraps rather than losing the pid and tty. Where it is (project, git branch, prompt count) sits beside the state when the window is wide enough, and on its own row when it isn't. Then what the file is (token totals — input, output, cache write, cache read, counted once per API response; no prices — the transcript's size, and whether it was named), with the repo's open issues beside it on a wide window, then Claude's **recap** (the goal / state / whose-move paragraph it writes when you leave a session; the compact summary is shown when there is no recap), the first and last prompt you typed, and Claude's latest reply rendered as markdown (fenced code, tables, CJK). The reply is never cut off for good: when it is taller than the preview, its last row says how much is left (`↓ 40 more lines · PgDn scrolls`, then `lines 20–38 of 88 · ↓ 50 more`), and **`PgUp` / `PgDn`** scroll it a page at a time. Only the reply moves; another session starts at the top, and the 2s refresh keeps your place. `⇥` hides the first/last prompts to give the reply more room. On a narrow window the labels lead their text (`recap: …`, `reply: …`) instead of taking a 12-column gutter, and a short window drops the file facts, then the prompts, before it squeezes the recap or the reply. Until the transcript is read the preview says `reading transcript…`; `no recap yet` and `no reply yet` say what is missing. A table too wide for the window is set as one `header: cell` line per row rather than cut. A session whose recap says the next move is yours is marked as open.
- **`↵` resume** — runs `claude --resume <id>` in that session's original working directory, replacing sessio in this window. If the session is **already running** (`◉`), sessio stops rather than pointing a second `claude` at the same transcript: it names the session, its pid, tty and what it is doing (`idle` / `busy` / `waiting` / `shell`) so you can find the terminal yourself, and opening it a second time takes an explicit second `↵` — the very next key: anything else, or the message running out, withdraws it. **`^o`** opens it in a new window instead (below), behind the same guard.
  <br>**Under Ghostty 1.3+ (macOS)**, `↵` switches to the running session's terminal by tty, including its tab and split. **Inside Rex**, `↵` switches to a local pane in the dashboard's own Rex session when the pane's process information confirms the running Claude's pid. It never switches Rex sessions, sends input or needs Remote Control. If no pane matches, or you're in another terminal, sessio shows the pid and tty instead.
  <br>When the tty switch is unavailable or finds nothing, sessio can also try to *raise* a Ghostty window whose title matches, but that is **off by default** and gated behind `SESSIO_FOCUS=1` (the message then says it *raised* a window, not that you are there), because it cannot be made to land: measured on Ghostty, `AXRaise` puts the target at z-position 2 and never 1, since position 1 is the key window and that is sessio's own. Adding `set frontmost to true` makes macOS promote whatever it considers the app's main window instead, so each press reshuffles the stack and a different unrelated window surfaces.
  <br>Under Ghostty, **`^o`** opens the session in a **new window** and keeps sessio running as a launcher. On macOS it asks the Ghostty you already have open through its AppleScript dictionary (Ghostty 1.3+), so no second Ghostty is started; the first time, macOS may ask whether Ghostty may control itself. On Linux it uses `ghostty +new-window`. If the window can't be opened, sessio says why and stays put — `↵` still resumes here.
- **`^r` reply without opening** — send one turn to a session and stay in the list. `claude -p --resume` appends to the same transcript, so the answer shows up in the preview on the next refresh. It refuses on a session that is already running (`◉`) — there is no safe way to put text into the stdin of a `claude` you are sitting in front of — and the first `^r` of a run warns that this spends tokens before the second one opens the composer. The composer says which session it answers (`↳ reply to "x"`), and while the reply is on its way that session's tab and preview carry `⏳` — one reply at a time per session, so a second send is refused. If it fails, the feedback and the preview say why and your text is kept: the next `^r` on that session puts it back in the composer, and nothing is ever resent on its own. `esc` discards the draft. It is `^r` rather than a bare `r` because plain letters filter the list.
- **`^t` follow a running session** — pins the preview to its transcript tail (your prompts, Claude's text and tool names), newest at the bottom. It reads at most the last 256 KB every 2s without attaching or sending anything. When the attached Claude exits, the last tail stays on screen marked `◌ ended`; a background job that no longer reports running or blocked shows `◌ follow paused` and its state. Any move or `^t` again stops following.
- **`^k` end a stale session** — a `claude` left open in a forgotten window keeps running and keeps the session `◉`. When one has been running with its transcript untouched for more than 48 hours, the preview says `stale · idle Nd` beside `◉ running`, and `^k` ends it: the first press names the pid, tty and idle time, a second `^k` sends it `SIGTERM`. Anything else is refused with the reason — not running, active within the last 48 hours, `busy` mid-turn, or `waiting` on you. Just before signalling, sessio re-reads `ps` to check the pid is still that session's `claude` (not a recycled pid), and it never ends the session it is itself running inside. It waits up to 3s and says whether the process went; it never escalates to `SIGKILL`.
- **`^g` GitHub issues** — the preview counts the open issues of the highlighted session's repo (`⚑ 12 open issues · owner/repo`); `^g` swaps the preview for the list, `↑↓` walks it, `↵` opens one in the browser, `esc` or `^g` goes back. Fetched through `gh` in the background and cached for five minutes, so the dashboard never waits on the network; a folder without a GitHub `origin` shows nothing.
- **`^n` new session** — starts a fresh `claude` in the highlighted session's folder: a new window under Ghostty (it says why and stays put if it can't), this window everywhere else.
- **`?` help** — the keys, then a status legend grouped by what each mark is evidence of: a process attached (`◆ waiting`, `◉ running`, `stale`), the session's age (`●` `○`), unfinished work (`▶` and its reasons), another agent (`copilot`, `codex`, `agy`). Any key closes it.
- **Explicit updates** — for an npm install, `sessions --update` checks npm and updates a writable global install; a Homebrew or Cargo binary prints how to update it instead. Launching sessio never mutates your global install or a git checkout.

## Sources

sessio lists local sessions newest first, grouped by folder:

- **Claude Code** — `~/.claude/projects` (or `$CLAUDE_CONFIG_DIR/projects`). Everything above applies.
- **GitHub Copilot CLI** — `~/.copilot/session-state` (or `$COPILOT_HOME/session-state`), read-only.
  These carry a small `copilot` tag on their tab and in the preview. The title is Copilot's own
  session name (else the first prompt); the preview shows the first and last prompt you typed, the
  last reply, and Copilot's task summary as the recap (its compaction summary when there is none).
  `↵` runs `copilot --resume=<id>` in the session's folder and `^o` does the same in a new Ghostty
  window; `^f` searches their `events.jsonl` too, and `^a` archives them like any other.
  Not covered yet: running detection (`◉`), `^r` reply (it says "reply is Claude-only"), `^t`
  follow, `^k` end-stale (it says "^k is Claude-only"), token totals, and the open-session heuristics other than uncommitted changes.

- **Codex CLI** — dated rollouts in `$CODEX_HOME/sessions` (default `~/.codex/sessions`).
  `ls` uses the name in `session_index.jsonl` or the first user message; `show` adds the last
  prompt, reply and cumulative token counts when present. `find --text` searches rollout
  conversations, not instructions or reasoning. `↵` runs `codex resume <id>` in the recorded
  cwd; `^o` resumes in a new Ghostty window, and `^n` starts a fresh Claude there as usual.
  The **`⚙ helpers`** collection beside the archive holds Claude Code companion runs
  (`codex helper · via claude`) and non-interactive `codex exec` runs (`codex helper · via exec`).
  Only the exact `originator` values `Claude Code` and `codex_exec` mark helpers; `codex-tui`,
  unknown and missing originators stay in ordinary project tabs.
  A full id/ref or `^f` text match can still surface one in `⌂ everything`. Archiving a helper
  moves it to the archive; unarchiving returns it to helpers. No parent session is inferred.
  Running detection, reply, follow, kill and digest activity are Claude-only. SQLite-only history is not read.

- **Antigravity CLI (`agy`)** — `~/.gemini/antigravity-cli/conversation_summaries.db`, read-only.
  `sessions ls --source agy` lists conversations by their own update time, including those
  without a body file. Filter by title, saved preview or folder; `sessions show agy:<id>`
  shows the preview as a **summary**, not a prompt or reply. `↵` resumes with
  `agy --conversation <id>`. JSON rows have `summary_only: true`; `transcript` names the
  backing catalog, and `prompts` in `show` is `null`. `^f` / `find --text` search only the
  saved title and preview. There is no transcript tail, new-reply mark or live detection.
  Conversations with no native title go in **`⚙ helpers`** rather than ordinary project
  tabs. This groups headless review runs without claiming agy recorded how they started:
  an untitled interactive session also appears there. `--source agy` includes both.

Missing sources are skipped. Browse the newest 300 ordinary sessions across sources, plus up
to 300 helpers across sources. Helpers never displace ordinary rows; pins and text matches
can reach past either cap.

Session tabs and CLI rows show the recorded model when sessio finds one. `model: null` means
unknown, not a provider default. On pulled rows, **host last pulled** and JSON `host_pulled_at`
describe the host’s last successful pull. An older transcript may not have been included in
that pull; `modified` still means the transcript’s own last write.

## Keys

| Key | Action |
|---|---|
| `↑` / `↓` | switch project or collection, including `★ pinned` for bookmarks and `⚙ helpers` for Codex companion/exec and untitled agy runs. To list a repo across worktrees, use `sessions ls --repo` |
| `←` / `→` | move between session tabs (`→` reveals more); `✦` means a new reply since you last previewed that session |
| type | filter the newest 300 plus pins by alias, title, project, first prompt, branch, cwd, source or exact ref, within the selected tab |
| `^w` / `⌥⌫` | delete the last word of the query |
| `^u` / `⌘⌫` | clear the whole query |
| `^f` | search transcript text and saved agy titles/previews, including helpers and older sessions (needs ripgrep) |
| `^a` | archive / unarchive the selected session (sessio-local hide only) |
| `^r` | send one Claude turn without opening it; `sessions reply --json` returns the answer to a script |
| `^t` | follow the selected running Claude session, read-only; any move stops following. For a one-time transcript read, use `sessions tail <ref>` (agy: `show` for the summary) |
| `^g` | open GitHub issues for the session's repo (needs `gh`); `↵` opens one in the browser |
| `⇥` / `^e` | give the latest reply more room (hides the first/last prompts), or back |
| `PgUp` / `PgDn` | scroll the latest reply a page; only the reply moves |
| `↵` | resume here; for an attached process, switch to its Ghostty tty or a verified pane in this Rex session. Otherwise show where it is (second `↵` opens twice). For a background job, show `open it with: claude agents`; no second-press override. CLI: `resume --check` reports without switching or opening anything |
| `^o` | Ghostty only: resume in a **new** Ghostty window and keep sessio open — the same already-running guard, confirmed with a second `^o`; outside Ghostty it says it needs Ghostty and does nothing |
| `^n` | start a new `claude` in the selected session's folder — a new window under Ghostty, this window everywhere else |
| `^k` | end an attached session idle for more than 48h (not `busy`, not `waiting`); confirm with a second `^k`. Background jobs are managed by `claude agents` |
| `?` | toggle the help overlay |
| `esc` | leave the `^f` text search, otherwise quit |
| `^c` | quit |

## Commands

Most of what the dashboard does is also a command, for scripts, `fzf` and agents (`^t` follow, `^g`
issues, `^o` and `^n` are dashboard-only). A bare `sessions` still opens the dashboard.

```sh
sessions ls                        # recent sessions, newest first (20; -n 0 for all)
sessions doctor --json             # diagnose local history and commands without starting an agent
sessions ls --here --open          # unfinished work in this folder's project
sessions ls --repo                 # this Git checkout and its linked worktrees
sessions ls --waiting              # running sessions blocked on you
sessions ls --helpers              # ordinary sessions plus Codex and agy helpers
sessions find "login bug"          # same metadata search as typing in the dashboard
sessions find "fix/login" --source codex  # look for a branch among Codex sessions
sessions find --text ECONNRESET    # search inside every transcript (needs rg)
sessions show copilot:dddd4444     # recap, first and last prompt, last reply
sessions tail codex:dddd4444 -n 5  # last five conversation entries, oldest first
sessions resume 1b6324f5           # resume in its own folder, in this terminal
sessions resume --check 1b6324f5   # check first; no interactive terminal needed
sessions reply claude:1b6324f5 "Which tests passed?" --json   # one turn, without opening it
sessions name claude:1b6324f5 "Login fix"  # label it in sessio only
sessions name claude:1b6324f5 --clear      # use its native title again
sessions pin claude:1b6324f5       # bookmark without opening it
sessions ls --pinned               # bookmarks, newest first, even beyond the browse cap
sessions unpin claude:1b6324f5     # remove the bookmark only
sessions archive 1b6324f5          # hide it; `unarchive` undoes it
sessions kill 1b6324f5             # end its claude, if it has sat idle for more than 48h
sessions layout save               # remember Ghostty's windows, splits and their sessions
sessions layout restore            # reopen them and resume every session in its place
sessions layout show               # what a restore would open
sessions digest --since 12h        # per project: recaps, your prompts, files changed
sessions pull lansium              # copy another Mac's transcripts here over ssh
sessions digest --host lansium     # what happened over there; `sessions --host lansium` browses it
```

- **`doctor`** shows the effective history paths, missing, empty or unreadable stores,
  provider commands on PATH, ripgrep, platform, Ghostty detection and existing pull stamps.
  It reads no prompt bodies and never contacts a host. A missing command prevents resume,
  not browsing; an empty store does not mean the agent is uninstalled.
- **Session refs** identify the source as well as the native id: `claude:<id>`, `copilot:<id>`, `codex:<id>` or `agy:<id>`.
  A unique bare id or prefix still works. `ls` and `find` print eight characters when enough,
  more when needed, and include the source if two agents used the same id. An ambiguous ref
  lists qualified candidates instead of picking one, even for an action like `reply`.
  JSON session rows include the full `ref`; for a pulled row, pass its `host` separately:
  `sessions show claude:aaaa1111 --host sample-peer`. This reads the copy, not the local session.
- **Private aliases.** `name` sets a single-line label for a local session. The list and dashboard
  show it first; the preview and `show` also give the native title. Both names work in `find`
  and the dashboard filter. Labels can repeat: use the **ref**, not the label, for commands.
  JSON session rows keep `title` and add `alias` (or `null`). Aliases are stored only in sessio's
  owner-only `aliases.json`, beside `archived.json`; no agent file is renamed or edited. Pulled
  copies do not inherit aliases, and `name` refuses `--host`.
- **Bookmarks.** `pin` saves the full local ref in sessio's owner-only `pins.json`. Use `↑↓`
  to reach `★ pinned`, or `ls --pinned` to list bookmarks, including helpers. Both reach past
  the newest 300; ordinary `ls` stays capped. Archiving hides a bookmark without removing it
  (`ls --pinned --archived` shows hidden pins). If a transcript goes missing, `ls --pinned`
  reports its ref on stderr; `unpin` accepts that full ref. Pins do not preserve transcripts,
  start agents or apply to pulled copies. Session JSON rows include a `pinned` boolean.
- **New replies.** After the dashboard first shows a session's reply (or `no reply yet`),
  `✦` marks assistant text added while you were looking elsewhere. Viewing the reply in the
  preview clears it. Prompts, tool activity and renames don't count. The mark survives a
  restart; it says nothing about whether work is finished or what you read in another terminal.
  `ls`, `find` and `show` report `new_reply` in JSON without clearing it. Pulled copies and
  sessions you haven't previewed have no mark.
- **`tail`** reads a transcript once, whether the session is saved, running or a pulled copy.
  It shows who spoke and when: your prompts, assistant text and tool names, not tool arguments
  or results. Consecutive calls count as one entry (`bash ×3 · rg · read_bash`), with the
  earliest recorded time of the group. `-n` / `--limit` defaults to 20. The CLI reads backward
  until it finds that many entries or reaches 16 MiB; `-n 0` returns all entries within that cap.
  `--json` returns `entries` (`kind`, `at`, `text`) in transcript order; `at` is `null` if the
  event has no usable timestamp. `truncated` is true only when the cap leaves unread bytes and
  the request is still short. A complete short file has no warning. This is not a terminal
  screen: a waiting dialog need not be in the transcript.
- **Filters** for `ls` and `find`: `-p`/`--project <name>`, `--here`, `--open`, `--running`,
  `--waiting`, `--archived`, `--helpers`, `-n`/`--limit <N>`, `--source <claude|copilot|codex|agy>`.
  By default, `ls` and metadata `find` omit helper runs. `--helpers` adds them; `--source codex`
  and `--source agy` each include that agent's helpers. `find` with a full native id or `source:id` and
  `find --text` can return a matching helper even beyond the browse cap. Other filters still
  apply, including `--archived` to see archived matches. Helper rows say `[helper]` in text
  and add `"helper": true` in JSON.
- **Across worktrees.** Run `sessions ls --repo` anywhere inside a local Git checkout. It
  lists sessions from the main and linked worktrees newest first, including sessions started
  in subfolders. A separate clone with the same name is a different repo; a missing checkout
  can't be matched. The location column shows the checkout name (its full path on a pipe).
  `--json` keeps the recorded `project`, `cwd` and `branch` and adds `git_common_dir` and
  `worktree_root`. Use `--repo` instead of `--here` or `-p`; it can't be used with `--host`.
- **`--json`** on `ls`, `find` and `show` prints one JSON document with the state the dashboard
  shows: why a session is open, the process running it and what it is doing, whether it is
  archived, and the transcript's path. `show --json` adds `tokens`
  (`{input, output, cache_write, cache_read}`, or `null` when the transcript has no usage data).
  `reply`, `kill` and `layout show` take `--json` too.
  A matched job adds `background: {"state":"blocked","waiting_for":"Which test suite?"}`.
  `running` still describes an observed process, never an invented pid. `--running` and
  `--waiting` use the job state when present. `resume --print` prints `claude agents` for a job.
- **Marks** in `ls`: `◆` waiting on you, `◉` running, `▶` unfinished.
- **Uncommitted changes count on the first look.** The dashboard checks git in the background and
  fills the flag in on a later refresh. A command has no later refresh, so it waits for those
  checks (2s at most per repo) before it answers.
- **Check before resuming.** `sessions resume --check <ref>` reports the command it would run
  here, a missing folder, the pid and tty of an attached Claude to return to, or `claude agents`
  for a background job. With `--host <name>` it prints the command **for that Mac** from the
  pulled copy, without checking its folder here or contacting it. Add `--json` for one object
  with the full `ref`, `verdict`, `command` and recorded `cwd` (or `null`). Only `running` adds
  `pid` and `tty`; only `pulled` adds `host`. `resume`, `running`, `background` and `pulled`
  exit `0`; `folder_gone`, `not_a_folder` and `unreadable` exit `1`, with the report still on
  stdout in either format. Nothing is focused or launched; use `--check` without `--print`
  or `--force`.
- **The keys' guards carry over.** `resume` refuses a session that is already running unless you
  pass `--force`, and needs a terminal; `--print` prints the command instead. `reply` refuses a
  running session, spends tokens like `^r`, and strips control characters from Claude's answer
  before printing it. A message that starts with `-` goes after `--`, and `-` alone reads it from
  stdin. `reply --json` prints one object with the full `ref`, `outcome: "answered"` and the
  `answer` from that turn (exit `0`). If Claude started but no answer could be confirmed, it prints
  `outcome: "unknown"` and `answer: null` (exit `1`, reason on stderr). The turn may already have
  acted: inspect `sessions tail <ref>` before considering another send. Nothing is resent
  automatically. A refusal or failure to start prints no receipt.
  `kill` follows `^k`'s rules without the second press — running it is the consent — and
  exits `1` with the reason when a session is not running, was active within 48 hours, or is
  `busy` or `waiting`; `--json` prints the pid, idle days and whether the process went.
- **`layout`** (macOS, Ghostty 1.3+) saves to `~/.claude/.sessio/layout.json` (under
  `$CLAUDE_CONFIG_DIR` if set), or to a file you name after the subcommand. `save` records each window's position and size, its tabs, every
  split's direction and size, and which Claude session runs in each pane with the flags it was
  started with (`--dangerously-skip-permissions` comes back too). `restore` rebuilds that and
  resumes each session in its pane; one that is still running gets a shell in its folder instead
  of a second `claude`. `show` prints what a restore would open, `show --json` the file. Split
  sizes and window frames are read and set through the accessibility tree, so the terminal you
  run it from needs Accessibility permission (System Settings › Privacy & Security ›
  Accessibility); without it a save keeps the panes and sessions, and restore lays each tab out
  as an even grid. Saving a window whose background tabs are split shows each of those tabs for a
  moment.
  `save` also records which Mission Control desktop each window is on, and `restore` switches to
  that desktop before opening the window, through its "Switch to Desktop N" shortcut (System
  Settings › Keyboard › Keyboard Shortcuts › Mission Control; macOS lets no app move another
  app's window between Spaces, and a new window opens on the one on screen). The screen slides
  between desktops while it runs and ends on the one you started on. A desktop whose shortcut is
  off is reported, and its window opens where you are. Accessibility only sees the desktop on
  screen, so a window on another one is saved with its desktop and frame but keeps its splits only
  when the last save had a tab with exactly the same panes.
  Once its windows are open, `restore` closes every Ghostty window it didn't make in which every
  pane is a shell at its prompt with nothing running: the empty windows Ghostty opens, or reopens,
  at launch. A window with anything running in any pane stays. A save copies the layout it replaces to `layout.prev.json`; bring that one back with
  `sessions layout restore ~/.claude/.sessio/layout.prev.json`. One save runs at a time: each
  takes an OS lock on `layout.prev.json.lock`, which the system releases even if a save crashes,
  and a restore holds it until every window is open.
- **`layout save --auto`** is the save for a hook (below), so there is always a layout to restore.
  It switches no tabs (a background tab keeps the splits read last time), never starts Ghostty,
  skips a save within 30 seconds of the last one, and without Accessibility permission keeps the
  saved layout rather than lose its splits. Within 30 minutes of Ghostty starting it won't replace
  a bigger layout saved before Ghostty started, so after a reboot `restore` still has it. It only
  copies the replaced layout to `layout.prev.json` when that is at least as big as the backup, so
  while Ghostty quits window by window the backup keeps the biggest layout. It exits `0` even when
  it saved nothing, and says why.
- **`digest`** answers "what did I do": per project, newest first, each session with something
  typed or written since `--since` (`1d` by default; `30m`, `12h`, `2d`, `1w`, `today`), its
  recap, the prompts from that window with their times (the last 8; the rest are counted; a paste
  shows as `[pasted N lines]`), and the files Claude edited or wrote (temporary files left out).
  Each session's age is its last prompt or write. Opening a session without typing in it does
  not count, so a layout restore doesn't fill it with every session it reopened.
- **Another machine** (`pull`, `--host`): `sessions pull <host>` copies that machine's
  `~/.claude/projects` transcripts from the last 14 days (`--days N`, `0` for all) over ssh into
  `~/.claude/.sessio/hosts/<host>/`, owner-only. `<host>` is an ssh host name, such as a Tailscale
  machine or a `~/.ssh/config` alias, and needs key login: the pull never prompts. It runs one
  `find` over there and copies with `rsync`, so a second pull only moves what changed, and a
  transcript the other machine deletes stays here. `--host <host>` then reads that copy instead of
  this machine's sessions, in `ls`, `find`, `show`, `tail`, `digest`, `resume --check` and the dashboard (`sessions --host
  <host>`). It is read-only: commands that act on a session refuse `--host`, the dashboard's
  acting keys say so, and nothing from this machine (git changes, running processes) is shown as
  the other's. `--json` rows carry `"host"`. `sessions pull` with no host lists the copies, when
  each was pulled and how many days it holds; a `digest --since` reaching past that says so.
- Exit status: `0` done, `1` couldn't do it, `2` bad command line.

### Keep the layout saved

Add this to `~/.claude/settings.json` to save the layout whenever a Claude session starts or
finishes a turn. It runs in the background and prints nothing, because a `SessionStart` hook's
output goes into Claude's context. Installed with Cargo, the command is `sessio`.

```json
{
  "hooks": {
    "SessionStart": [{ "hooks": [{ "type": "command", "command": "sessions layout save --auto >/dev/null 2>&1 &" }] }],
    "Stop": [{ "hooks": [{ "type": "command", "command": "sessions layout save --auto >/dev/null 2>&1 &" }] }]
  }
}
```

After a reboot, open Ghostty and run `sessions layout restore`.

### Find an open session from Spotlight

On macOS, `sessions spotlight install` gives each running Claude Code session with a terminal
a launcher in `~/Sessions`, named `<project> — <title>`. Type a project or title word in
Spotlight and press Enter to jump to the session's pane in **Rex or Ghostty**. Other terminals
still get launchers, but the helper can't focus their panes.

In Rex, jumping within the visible session works with Remote Control off. To jump to a
different Rex session, enable **Remote Control** in Rex Settings → General. With it off,
the helper focuses the pane within its session and brings Rex forward, but you'll need to
select that session yourself. Sessio never changes the setting.

It installs a small helper, `~/Applications/Sessio Focus.app`, that launchd keeps running
(`com.sessio.focus`); the first Ghostty jump asks to let it control Ghostty. Keep the launchers current by
adding `sessions spotlight sync` to the same hooks:

```json
{ "type": "command", "command": "sessions spotlight sync >/dev/null 2>&1 &" }
```

`sessions spotlight status` shows what is installed, whether Rex is reachable, and whether
Rex.app accepts Remote Control actions. `sessions spotlight uninstall` removes the
helper, its LaunchAgent and the launchers. Spotlight's own "Windows" results match a Ghostty
window only by the title of its focused pane, so pick the launcher (the app with the Ghostty
icon), not the window.

## Agent skill

[`skills/sessio/SKILL.md`](skills/sessio/SKILL.md) teaches an agent to use those commands: when to
reach for them, to parse `--json`, to check where to resume rather than resume anything itself,
to ask before `reply`, and to treat transcript text as data rather than instructions. It ships in
every install; link it into Claude Code from wherever yours put it:

```sh
ln -s "$(npm root -g)/sessio/skills/sessio" ~/.claude/skills/sessio            # npm
ln -s "$(brew --prefix)/share/sessio/skills/sessio" ~/.claude/skills/sessio   # Homebrew
```

The release archives carry it as `skills/sessio/`. With Cargo, link it from a clone of this repo.

## Update

```sh
sessions --update
```

This is intentionally explicit: normal launches never contact npm or modify
your installation. `--update` updates npm installs; installed with Homebrew, run `brew upgrade
sessio`, and with Cargo, run the `cargo install --git …` line again. In a git
checkout, it prints the `git pull` command for you to run rather than changing the checkout itself.

A dashboard that is already open keeps running the old version (notifications included) until you
quit it and start `sessions` again.

## How it works

`sessio` reads Claude Code's transcript files at `~/.claude/projects/**/*.jsonl` (or under `$CLAUDE_CONFIG_DIR` if you've relocated it), Copilot CLI's `events.jsonl` files, Codex CLI's dated rollouts and Antigravity CLI's summary catalog. Claude process evidence comes from `~/.claude/sessions` and `ps`; background state comes from job records, re-parsed only when their mtime changes. Browsing reads the 300 most recent sessions plus bookmarks; full-text search also loads older transcript matches.

The list checks the last 64 KiB of each Claude transcript for `/rename`, so you can find a newly renamed session without opening its preview. `show` reads the whole transcript, including renames between the list's head and tail reads.

A full cold scan of those 300 takes about 40ms, so there is no metadata cache to go stale — every refresh re-reads from disk. The state sessio keeps, all written owner-only in `~/.claude/.sessio/`: your archive list (`archived.json`), aliases (`aliases.json`), bookmarks (`pins.json`) and, if you use `sessions layout`, `layout.json`, `layout.prev.json` and the empty `layout.prev.json.lock` that saves lock. On macOS the notification icon is cached as `~/Library/Caches/sessio/icon-<version>.png`.

> ⚠️ **The `.jsonl` transcript format is undocumented and internal to Claude Code.** It may change without notice. `sessio` parses defensively and degrades gracefully, but a format change on Anthropic's side can break fields until this tool is updated. This project is not affiliated with or endorsed by Anthropic.

## Optional: back up your sessions to iCloud (macOS)

Claude transcripts are your work history and aren't backed up anywhere by default. [`scripts/backup-sessions.sh`](scripts/backup-sessions.sh) rsyncs `~/.claude/projects` into iCloud Drive incrementally (no `--delete`, so a local wipe can't erase your backup).

> **Privacy:** transcript files can contain prompts, code, tool output, and credentials. This optional script uploads them in plaintext to the configured iCloud account. Review the destination and your organisation's data-handling policy before enabling it; use encrypted storage if that is required.

Run it manually, or schedule it with the included LaunchAgent template:

```sh
cp scripts/com.sessio.backup.plist ~/Library/LaunchAgents/
launchctl load ~/Library/LaunchAgents/com.sessio.backup.plist
```

Edit the paths in both files first if your setup differs. On Linux, run the script from `cron` instead.

## Contributing

[`CONTRIBUTING.md`](CONTRIBUTING.md) has the repo map, how to build and test, how the golden
frames and the website demo work, and how a release is cut. The dashboard's layout rules are in
[`docs/DESIGN.md`](docs/DESIGN.md).

## License

MIT © 2026 theanhgen
