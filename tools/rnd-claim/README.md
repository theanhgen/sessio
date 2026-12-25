# rnd-claim

Turns coding sessions and git history into evidence for a Czech R&D tax deduction (and a German
Forschungszulage time record), then attacks the file the way a tax inspector might.

**The output is evidence for a qualified tax adviser to review. It is not tax advice and doesn't decide
whether anything is eligible.** The checks rest on 23 rulings of the Supreme Administrative Court and sections
34 to 34e of the Income Tax Act, all read in full by machine. No lawyer or adviser has confirmed the reading.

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
payroll to the last heller. Services, software and AI usage stay out: section 34b(2) excludes services and
licence fees, with a few exceptions for the adviser to judge.

## Rulings

`rulings.json` holds what the checks rest on. An entry may carry `quotes` only when it is marked `read_full`.
Where the ruling or statute text is under `corpus/`, each quote must stand in it word for word or the tool refuses
to start. The texts aren't published, so a fresh copy can't recheck until you run the collector.

**Mind the wording.** Most of these rulings apply the law as it was before 2019. Since then:

- Costs count from the day of the notification (s. 34ba, 34b), and the documentation is approved by the return
  deadline (s. 34c(2)). Before, the project had to be approved before the work began.
- If the tax office has doubts, the contents may be proved by further evidence (s. 34c(5)), though not in proceedings
  opened before Act 462/2023 took effect. The strict rulings on defects that can't be repaired are older, and no
  ruling read here applies the new rule.
- Act 360/2025 dropped the experts' qualification and form of employment. All their names are still required.
- The wording read is shown as in force until 31 December 2026. **Check it again from January 2027.**

```sh
python3 tools/rnd-claim/collect.py
```

It fetches the documents in `corpus/seeds.json` from vyhledavac.nssoud.cz and www.zakonyprolidi.cz, and
sections 34 to 34e of the Income Tax Act with their transitional rules. One request every five seconds or more, robots.txt obeyed, nothing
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

## Score on withheld rulings

The checks were frozen at `d1a1569`. A separate reader then took the 8 newest rulings (from 2025-08-28), wrote down the
court's reasons first and only then compared them with the checks. The checks haven't been changed since.

| Decisive reasons against the firm | Unseen (2 rulings) | Summary seen before (6 rulings) |
|---|---|---|
| Inspector: named / partly / missed | 2 / 2 / 1 of 5 | 6 / 3 / 1 of 10 |
| Three generic lines ("vague goals", "costs not provable", "formal defect") | 0 / 3 / 2 | 2 / 1 / 7 |
| "The tax office always wins": right outcome | 2 of 2 | 5 of 6 |

**Two unseen rulings are far too few for a rate.** The inspector predicts no outcomes, so it doesn't beat the last row;
that row names no reasons. Four of the six seen hits come from one check on two near-identical cases. "Named" also
assumes the case file was filled in honestly: `inspect-document` missed the wording quoted in both rulings it was tried on.

Known misses, left as they are:

- **Wages at a person's own yearly average.** 4 Afs 189/2024 refused them, though 3 Afs 301/2023 had said they could do.
  No check catches it. Use each month's actual cost.
- `hours.none` asks for daily rows. Three times a court accepted less, such as monthly hours per person and project.
- Work begun early that shows only in papers outside git, or a goal already met at the start.
- No record of how the development went, or "it's unique, so it's research".

## Limits

- A prompt or a commit shows a moment, not work done. No authority was found that has accepted agent logs.
- Git times are set by the author's computer, and a squash merge hides the days before it.
- Upkeep is guessed from commit subjects (`docs:`, `chore:` …). It is a hint for the person deciding.
- sessio 1.9.2 doesn't list cloud sessions and its digest covers Claude only. `build --transcript FILE` reads one
  Claude Code transcript directly.
- `inspect-document` finds what is missing or generic. It can't tell whether a section is any good.
- The checks look at a firm's file. They don't cover how a dispute was run: late arguments, time limits, whether the
  tax office should have called an expert, or whether an earlier audit protects the firm (three rulings say no).
- Nothing here predicts how a dispute would end.

Tests: `python3 -m unittest discover -s tools/rnd-claim/tests`. They use a made-up firm and a local server.
