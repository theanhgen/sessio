# rnd-claim

Turns coding sessions and git history into evidence for a Czech R&D tax deduction (and a German
Forschungszulage time record), then attacks the file the way a tax inspector might.

**The output is evidence for a qualified tax adviser to review. It is not tax advice and doesn't decide
whether anything is eligible.** Nobody has yet read a full ruling or the current statute for this tool: its
checks rest on search summaries, and every one says `UNVERIFIED` until that changes.

It is a separate tool. It reads `sessions digest --json` and `git log`, needs Python 3.11 or newer and nothing
else, and sends nothing anywhere. Only `collect.py` uses the network.

## Use

```sh
python3 tools/rnd-claim/rnd_claim.py init my-case       # then fill in my-case/case.json
python3 tools/rnd-claim/rnd_claim.py build my-case      # facts: evidence.jsonl, and hours.csv to fill in
python3 tools/rnd-claim/rnd_claim.py report my-case     # my-case/out/: records, drafts, inspection.md
python3 tools/rnd-claim/rnd_claim.py inspect-document existing-documentation.pdf
```

Keep the case folder out of any repository: it holds people's names, hours and wages.

| File | Who writes it | What it is |
|---|---|---|
| `case.json` | a person | Company, people, projects, notification, goals. `null` means nobody has said; the tool never fills one in. |
| `evidence.jsonl` | the tool | One line per prompt or commit: when, who, and the session or commit it came from. `hours` is always null. Prompt text is stored as a hash unless you pass `--keep-text`. |
| `hours.csv` | both | A row per person and day with evidence. The person adds `hours`, `nature` (`rnd` or `routine`), `confirmed_by`, `confirmed_on` and a `note`. Rebuilding keeps what they typed. |
| `payroll.csv`, `attendance.csv`, `costs.csv` | the accountant | `rnd_claim.py templates` prints the columns. |
| `seals.jsonl` | the tool | A chain of file hashes. Sending a seal to somebody else fixes what the files said that day. |
| `out/` | the tool | Cost record per project, reconciliation, Czech documentation draft with English, German records, the inspector's list. |

## What counts

A stated hour counts only if the person who did the work confirmed it, called it research, has evidence or
another named source for that day, attendance doesn't contradict it, and the day is **on or after the
project's notification date**. Without a notification date nothing counts. Everything left out is listed with
its reason. Wages are the month's actual cost times confirmed hours over paid hours, and the parts add up to
payroll to the last heller. Services, software and AI usage stay out until the adviser says otherwise.

## Rulings

`rulings.json` holds what the checks rest on. An entry may carry a `quote` only when it is marked `read_full`
and the quote stands word for word in a ruling under `corpus/rulings`; otherwise the tool refuses to start.

```sh
python3 tools/rnd-claim/collect.py
```

It fetches the documents in `corpus/seeds.json` from vyhledavac.nssoud.cz and www.zakonyprolidi.cz, and
sections 34a to 34e of the Income Tax Act. One request every five seconds or more, robots.txt obeyed, nothing
fetched twice; run it again to go on. PDFs need `pdftotext` (poppler-utils) or `pypdf`. It writes:

| Path | |
|---|---|
| `corpus/rulings/<id>.txt`, `.json` | The older three quarters: text, case number, decision date, outcome, topics mentioned. The metadata is read by machine; `reasons` is null until somebody reads the ruling. |
| `corpus/statute/` | The statute sections. |
| `corpus/split.json` | The date the split was fixed at. |
| `corpus/manifest.json`, `cited.json` | Counts; rulings the older ones cite that aren't here. |
| `corpus-holdout/` | The newest quarter, for a separate grader. Ignored by git. Whoever builds the inspector must not open it. |

Every download lands in `corpus-holdout/` first and only leaves it once its date is known to be older than the
split. A document without a readable date stays there. `corpus/seen.json` lists the rulings whose summaries the
builder had already seen; they aren't a fair test if they end up withheld.

## Limits

- A prompt or a commit shows a moment, not work done. No authority was found that has accepted agent logs.
- Git times are set by the author's computer, and a squash merge hides the days before it.
- Upkeep is guessed from commit subjects (`docs:`, `chore:` …). It is a hint for the person deciding.
- sessio 1.9.2 doesn't list cloud sessions and its digest covers Claude only. `build --transcript FILE` reads one
  Claude Code transcript directly.
- `inspect-document` finds what is missing or generic. It can't tell whether a section is any good.
- Nothing here predicts how a dispute would end.

Tests: `python3 -m unittest discover -s tools/rnd-claim/tests`. They use a made-up firm and a local server.
