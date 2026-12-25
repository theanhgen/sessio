#!/usr/bin/env python3
"""rnd-claim: turn coding sessions and git history into evidence for an R&D tax claim, then attack it.

    rnd_claim.py init CASE                 make a case folder with an empty case.json
    rnd_claim.py build CASE                read sessio and git into evidence.jsonl and hours.csv
    rnd_claim.py report CASE               cost records, reconciliation, drafts, the inspector's list
    rnd_claim.py inspect-document FILE     attack a firm's existing Czech documentation (txt, md, pdf, docx)
    rnd_claim.py templates                 the columns of payroll.csv, attendance.csv and costs.csv

The output is evidence for a qualified tax adviser to review. It is not tax advice and doesn't
decide whether anything is eligible. Nothing leaves this machine."""

import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

from rndclaim import NOTICE, costs, docs, inspector, ledger, ruling, sources  # noqa: E402
from rndclaim.files import Case, CaseError, blank_case, write  # noqa: E402


def init(o):
    path = os.path.join(o.case, "case.json")
    if os.path.exists(path):
        raise CaseError(f"{path} already exists")
    write(path, json.dumps(blank_case(), ensure_ascii=False, indent=1) + "\n")
    print(f"wrote {path}\nGive each project an id and its repos, and list the people. Leave null what nobody knows.")


def build(o):
    case = Case(o.case)
    raw, notes = [], []
    for host in [None, *o.host]:
        got, note = sources.from_sessio(o.sessio, o.since, host)
        raw += got
        notes += note
    for t in o.transcript:
        got, note = sources.from_transcript(t)
        raw += got
        notes += note
    for repo in sorted({os.path.realpath(r) for p in case.projects for r in p["repos"]}):
        got, note = sources.from_git(repo, o.rev)
        raw += got
        notes += note
    entries, elsewhere = ledger.finish(case, raw, o.keep_text)
    entries, gone = ledger.merge(case, entries)
    now = ledger.now_in(case)
    if elsewhere:
        notes.append(f"{elsewhere} prompts or commits belong to no project in case.json and were left out")
    if gone:
        notes.append(f"{gone} earlier entries kept although their source is gone")
    ledger.save(case, entries, notes, now)
    rows = ledger.sheet(case, entries)
    seal = ledger.seal(case, now)
    for n in notes:
        print(n)
    print(f"ledger: {sum(e['kind'] == 'prompt' for e in entries)} prompts, {sum(e['kind'] == 'commit' for e in entries)}"
          f" commits; hours.csv: {rows} days for people to fill in\nseal {seal[:16]}  (send it to your adviser to fix "
          f"today's state)\n{NOTICE['en']}")


def report(o):
    case = Case(o.case)
    entries, today = ledger.load(case), ledger.now_in(case).date()
    hours = ledger.judge_hours(case, today)
    money = costs.build(case, hours, today)
    for p in case.projects:
        docs.czech(case, p, entries, hours, today)
        docs.german(case, p, hours)
    found = inspector.inspect(case, entries, hours, money, today)
    inspector.save(case, found, hours, today)
    stated, ok = [r for r in hours if r["h"]], [r for r in hours if r["counted"]]
    print(f"hours: {len(hours)} days listed, {len(stated)} with hours stated, {len(ok)} counted"
          f" ({sum(r['h'] for r in ok)} h)")
    for pid, total in money["totals"].items():
        print(f"{pid}: recorded costs " + ("blank (nothing can be counted yet)" if total is None
                                           else f"{total:,} {case.data['currency']}"))
    _say(found)
    print(f"written to {case.path('out')}\n{NOTICE['en']}")
    return 1 if o.strict and any(x["severity"] == "hole" for x in found) else 0


def _say(found):
    n = {s: sum(x["severity"] == s for x in found) for s in inspector.RANK}
    print(f"inspector: holes {n['hole']}, weak spots {n['weak']}, questions {n['ask']}")
    for x in found:
        if x["severity"] == "hole":
            print(f"  ✗ {x['what']}")


def document(o):
    try:
        with open(o.file, "rb") as f:
            raw = f.read()
        text, form = ruling.to_text(raw)
    except OSError as e:
        raise CaseError(f"can't read {o.file}: {e.strerror}") from None
    except ruling.NoReader as e:
        raise CaseError(str(e)) from None
    if form == "unknown":
        text = raw.decode("utf-8", "replace")
    if len(text.strip()) < 200:
        raise CaseError(f"{o.file}: hardly any text found; a scan needs OCR first")
    found = inspector.inspect_text(text, os.path.basename(o.file))
    print(inspector.report(found, os.path.basename(o.file), ledger.dt.date.today()))


def templates(_):
    print(f"# {NOTICE['en']}\npayroll.csv     {','.join(costs.PAYROLL)}\n"
          "                month is YYYY-MM; person is the id from case.json; document is the payslip or run number\n"
          "attendance.csv  person,day,hours,absence\n                one row per person and day; absence: vacation, sick …\n"
          f"costs.csv       {','.join(costs.COSTS)}\n                kind: {', '.join(sorted(costs.KINDS))}\n"
          "                for material add issue_slip: the slip saying what went into which prototype, when and how much")


def main(argv=None):
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = a.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("init")
    p.add_argument("case")
    p.set_defaults(run=init)
    p = sub.add_parser("build")
    p.add_argument("case")
    p.add_argument("--sessio", default="sessions", help="the sessio binary (default: sessions)")
    p.add_argument("--since", default="520w", help="how far back sessio looks (default 520w)")
    p.add_argument("--host", action="append", default=[], help="also read a machine pulled with `sessions pull`")
    p.add_argument("--transcript", action="append", default=[], metavar="FILE",
                   help="also read this Claude Code transcript directly, for sessions sessio doesn't list")
    p.add_argument("--rev", default="HEAD", help="the branch or commit to read history from")
    p.add_argument("--keep-text", action="store_true", help="store prompt text too, not just its hash")
    p.set_defaults(run=build)
    p = sub.add_parser("report")
    p.add_argument("case")
    p.add_argument("--strict", action="store_true", help="exit 1 while there are holes")
    p.set_defaults(run=report)
    p = sub.add_parser("inspect-document")
    p.add_argument("file")
    p.set_defaults(run=document)
    sub.add_parser("templates").set_defaults(run=templates)
    o = a.parse_args(argv)
    try:
        return o.run(o) or 0
    except CaseError as e:
        print(f"rnd-claim: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
