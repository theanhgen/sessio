"""Attack a file the way a tax inspector would, with the reasons courts are reported to have given.

It lists holes. No holes found means only that these checks found none."""

import json
import os
import re

from . import NOTICE
from .files import CaseError, day, fingerprint, read_csv, write
from .ledger import UNMAPPED, broken_seal, who

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RANK = {"hole": 0, "weak": 1, "ask": 2}
LATE_DAYS = 31
UNVERIFIED = "UNVERIFIED: known only from a search summary; nobody has read this source for the tool yet"

# Goals made of these words could belong to any project.
VAGUE = re.compile(
    r"\b(zlepš\w*|zlepši\w*|zvýš\w*|zvyš\w*|optimaliz\w*|zefektivn\w*|moderní\w*|modern\w*|inovativn\w*|"
    r"kvalitn\w*|nov\w+ (?:generac\w+|řešení)|improv\w*|enhanc\w*|optimi[sz]\w*|innovative|better|"
    r"state[- ]of[- ]the[- ]art|high[- ]quality)\b", re.I)


class Authorities:
    def __init__(self, path=None, corpus=None):
        with open(path or os.path.join(HERE, "rulings.json"), encoding="utf-8") as f:
            self.all = json.load(f)["authorities"]
        self.corpus = corpus or os.path.join(HERE, "corpus")
        for key, a in self.all.items():
            if a["read"] not in ("summary_only", "read_full", "not_applicable"):
                raise CaseError(f"rulings.json: {key} has an unknown `read` value")
            if "quotes" in a and a["read"] != "read_full":
                raise CaseError(f"rulings.json: {key} carries a quote but isn't marked read_full")
            text = self._source(a) if "quotes" in a else None
            a["rechecked"] = text is not None
            for q in a.get("quotes", []) if text is not None else []:
                if " ".join(q.split()) not in text:
                    raise CaseError(f"rulings.json: {key} carries a quote that isn't word for word in its source: {q[:60]}")

    def _source(self, a):
        """The text a quote must stand in, or None on a machine without the collected texts,
        which aren't published. Whoever changes rulings.json needs them; the tests say so."""
        if a["kind"] == "statute":
            path = os.path.join(self.corpus, "statute", "586-1992-s34.txt")
            if not os.path.exists(path):
                return None
            with open(path, encoding="utf-8") as f:
                part = re.search(rf"^§ {re.escape(a['section'])}\n.*?(?=^§ |\Z)", f.read(), re.M | re.S)
            return " ".join(part.group(0).split()) if part else ""
        folder = os.path.join(self.corpus, "rulings")
        for n in sorted(os.listdir(folder)) if os.path.isdir(folder) else []:
            if n.endswith(".json"):
                with open(os.path.join(folder, n), encoding="utf-8") as f:
                    if json.load(f).get("case") != a.get("case"):
                        continue
                with open(os.path.join(folder, n[:-5] + ".txt"), encoding="utf-8") as f:
                    return " ".join(f.read().split())
        return None

    def cite(self, key):
        a = self.all[key]
        out = {"id": key, "label": a["label"], "read": a["read"], "decided_on": a.get("decided_on"),
               "outcome": a.get("outcome"), "says": a["says"], "via": a["via"]}
        out.update({k: a[k] for k in ("caution", "quotes", "rechecked") if k in a})
        if a["read"] == "summary_only":
            out["warning"] = UNVERIFIED
        return out


class Findings:
    def __init__(self, laws):
        self.laws, self.list = laws, []

    def add(self, check, severity, project, what, fix, *cites):
        self.list.append({"check": check, "severity": severity, "project": project, "what": what, "fix": fix,
                          "cites": [self.laws.cite(c) for c in cites]})


def _some(items, n=4):
    items = [str(x) for x in items]
    return ", ".join(items[:n]) + (f" and {len(items) - n} more" if len(items) > n else "")


def _count(n, one, many=None):
    return f"{n} {one if n == 1 else many or one + 's'}"


def goals(f, pid, listed):
    if not listed:
        f.add("goals.none", "hole", pid, "The project states no goals.",
              "Write goals that can be reached within the project and judged when it ends. Don't write them to fit "
              "work that is already done.", "s34c", "5 Afs 56/2024", "3 Afs 304/2016")
    for n, g in enumerate(listed, 1):
        text = " ".join(str(g.get(k) or "") for k in ("goal_cs", "goal_en")).strip()
        if not text:
            f.add("goals.none", "hole", pid, f"Goal {n} is empty.", "State it.", "s34c")
            continue
        if not g.get("measure"):
            f.add("goals.not_assessable", "hole", pid, f"Goal {n} doesn't say how anyone would tell it was reached.",
                  "Give a test, a number or an observable result, and what counts as failure.", "s34c")
        if not g.get("by"):
            f.add("goals.no_date", "weak", pid, f"Goal {n} has no date to be reached by.", "Add one inside the project "
                  "period.", "s34c")
        if VAGUE.search(text) and not re.search(r"\d", text + str(g.get("measure") or "")):
            f.add("goals.generic", "hole", pid, f"Goal {n} could describe any project: "
                  f"“{VAGUE.search(text).group(0)}” with no figure behind it.",
                  "Name the specific thing that didn't exist or didn't work before.", "s34c", "D-288")


def project(f, case, p, entries, hours, today):
    pid = p["id"]
    filed, mine = case.filed_on(pid), [e for e in entries if e["project"] == pid]
    rows = [r for r in hours if r["project"] == pid]
    claimed = [r for r in rows if r["h"]]

    if filed is None:
        f.add("notification.missing", "hole", pid, "No notification date, so nothing can be counted: "
              f"{_count(len(mine), 'ledger entry', 'ledger entries')} so far have no claimable cost behind them.",
              "File the notification before spending more, then enter the date and its receipt.", "s34ba")
    else:
        if not p["notification"]["proof"]:
            f.add("notification.unproven", "hole", pid, f"Notification dated {filed}, with nothing showing it was filed.",
                  "Add the data-box or filing receipt number.", "s34ba")
        early = sum(bool(e["before_notification"]) for e in mine)
        if early:
            f.add("notification.earlier_work", "weak", pid, f"{early} of {len(mine)} ledger entries are older than the "
                  "notification. An inspector may say the project was already under way or finished.",
                  "Show what was still open on the notification day.", "s34ba")
        if mine and early == len(mine):
            f.add("notification.nothing_after", "hole", pid, "There is no evidence of work after the notification.",
                  "Nothing here supports a claim.", "s34ba")

    empty = [n for n, x in (("name", p["name_cs"]), ("start", p["start"]), ("end", p["end"]),
                            ("expected costs by year", p["expected_costs"]), ("expected total", p["expected_total"]),
                            ("approver", p["approval"]["approved_by"]), ("company name", case.data["company"]["name"]),
                            ("company tax ID", case.data["company"]["tax_id"])) if x in (None, "", {}, [])]
    if empty:
        f.add("documentation.incomplete", "hole", pid, "The documentation lacks: " + ", ".join(empty) + ".",
              "Fill these in before approval. Courts are reported to refuse to let other papers make up for them.",
              "s34c", "3 Afs 304/2016", "8 Afs 169/2020", "1 Afs 357/2021")
    goals(f, pid, p["goals"])

    if not (p["novelty_cs"] or p["novelty_en"]) or not (p["uncertainty_cs"] or p["uncertainty_en"]):
        f.add("research.not_argued", "hole", pid, "Nothing says what was new or what nobody knew how to do.",
              "Say what a competent specialist couldn't have settled from public knowledge, and what was tried.",
              "D-288", "3 Afs 15/2025")
    commits = [e for e in mine if e["kind"] == "commit"]
    upkeep = sum(e["upkeep_hint"] for e in commits)
    if commits and upkeep * 3 >= len(commits):
        f.add("research.looks_routine", "weak", pid, f"{upkeep} of {len(commits)} commits are releases, docs, tests or "
              "chores going by their subjects.", "Separate the research from the upkeep; mark the rest routine.",
              "5 Afs 263/2023")
    ids = {e["id"]: e for e in mine}
    for r in claimed:
        es = [ids[i] for i in r["evidence"].split() if i in ids]
        if r["nature"] == "rnd" and es and all(e.get("upkeep_hint") for e in es):
            f.add("research.routine_day", "weak", pid, f"{r['day']} {r['person']}: {r['h']} h claimed as research, but "
                  f"the only trace is upkeep ({r['commits_what'][:80]}).", "Explain it or mark it routine.",
                  "5 Afs 263/2023")

    c = p["control"]
    lacking = [n for n, x in (("who checks", c["who"]), ("how often", c["how_often"]),
                              ("by what criteria", c["criteria_cs"] or c["criteria_en"]),
                              ("what record is kept", c["record"])) if not x]
    if lacking:
        f.add("control.undefined", "hole", pid, "The method of control and assessment doesn't say " + ", ".join(lacking)
              + ".", "Name a person, an interval, pass criteria and where the result is written down.",
              "s34c", "1 Afs 341/2024")

    named = {str(x.get("name") or "").casefold() for x in p["experts"]} - {""}
    if not named:
        f.add("experts.none", "hole", pid, "Nobody is named as professionally responsible for the project.",
              "Ask the adviser whether the 2026 wording still requires names, then list everybody who does the "
              "research.", "s34c", "5 Afs 56/2024")
    else:
        extra = sorted({r["person"] for r in claimed if r["nature"] == "rnd"
                        and str((case.person(r["person"]) or {}).get("name") or "").casefold() not in named})
        if extra:
            f.add("experts.omitted", "hole", pid, f"Research hours claimed for people the project doesn't name: "
                  f"{_some(extra)}.", "Name every researcher from the day they start, or don't claim them.",
                  "5 Afs 56/2024")

    a, due = p["approval"], day(case.data["tax_period"]["return_deadline"], "deadline")
    on = day(a["approved_on"], "approved_on")
    if on is None:
        f.add("approval.missing", "hole", pid, "The documentation has no approval date.",
              "It must be approved and signed by the tax return deadline, claim or no claim.", "s34c")
    elif due and on > due:
        f.add("approval.late", "hole", pid, f"Approved {on}, after the return deadline of {due}.",
              "This can't be repaired for that period; ask the adviser.", "s34c")
    elif on > today:
        f.add("approval.future", "hole", pid, f"Approval is dated {on}, which hasn't come.", "Date it truthfully.", "s34c")
    if on and not due:
        f.add("approval.deadline_unknown", "ask", pid, "The return deadline isn't given, so nobody can tell whether the "
              "approval is in time.", "Enter it.", "s34c")
    if on and not a["fingerprint"]:
        f.add("approval.unsealed", "weak", pid, "Nothing ties the approval to this wording of the name and goals.",
              f"If they are unchanged since approval, record the fingerprint {fingerprint(p)[:16]}.", "MF-17")
    elif a["fingerprint"] and not fingerprint(p).startswith(a["fingerprint"]):
        f.add("approval.changed_after", "hole", pid, "The name or the goals differ from what was approved.",
              "Restore the approved wording; ask the adviser about a new project.", "MF-17")

    if p["ordered_by_customer"] is None:
        f.add("customer.unknown", "ask", pid, "Not stated whether a customer ordered this work.", "Answer it.",
              "1 Afs 122/2025", "6 Afs 107/2025")
    elif p["ordered_by_customer"]:
        f.add("customer.service", "hole", pid, "The work was ordered by a customer, so it may be a service in somebody "
              "else's project.", "Ask the adviser who carried the risk and who owned the project.",
              "1 Afs 122/2025", "6 Afs 107/2025")
    if p["public_funding"] is None:
        f.add("funding.unknown", "ask", pid, "Not stated whether public money paid for any of it.", "Answer it.", "s34b2")
    elif p["public_funding"]:
        f.add("funding.public", "weak", pid, "Public money paid for part of the project.",
              "Take the supported costs out with the adviser.", "s34b2")

    if not claimed:
        f.add("hours.none", "hole", pid, "Nobody has stated any hours. Prompts and commits show moments, not work done.",
              "Each person fills in and confirms their own days in hours.csv, soon after the work.",
              "9 Afs 63/2024", "21 Afs 21/2025", "10 Afs 12/2021")


def records(f, case, entries, hours, costs):
    """Weaknesses of the time and cost records, across projects."""
    claimed = [r for r in hours if r["h"]]
    unmapped = sorted({who(e)[len(UNMAPPED):] for e in entries if who(e).startswith(UNMAPPED) and not e.get("bot")})
    if unmapped:
        f.add("people.unmapped", "hole", None, f"{_count(len(unmapped), 'author')} in the evidence not matched to a "
              f"named person: {_some(unmapped)}.", "List each person's git names and addresses in case.json.",
              "9 Afs 63/2024", "21 Afs 21/2025")
    bad = [r for r in claimed if any("attendance says" in w or "claimed in one day" in w for w in r["why"])]
    if bad:
        f.add("hours.contradict_attendance", "hole", None, "Hours contradict the attendance record: " + _some(
            [f"{r['person']} {r['day']} ({r['why'][-1]})" for r in bad], 3) + ".",
            "Settle which record is right. One such day can sink the credibility of the rest.",
            "7 Afs 161/2025", "3 Afs 226/2024")
    strays = [r for r in claimed if r["nature"] == "rnd" and not r["counted"] and r not in bad]
    if strays:
        f.add("hours.not_counted", "weak", None, f"{_count(len(strays), 'row')} of research hours don't count yet, e.g. "
              f"{strays[0]['person']} {strays[0]['day']}: {'; '.join(strays[0]['why'])}.", "See hours in the report.",
              "21 Afs 21/2025")
    ok = [r for r in claimed if r["counted"]]
    late = [r for r in ok if r["late_days"] > LATE_DAYS]
    if late:
        f.add("hours.confirmed_late", "weak", None, f"{_count(len(late), 'row')} confirmed more than {LATE_DAYS} days "
              f"after the work, the latest after {max(r['late_days'] for r in late)} days.",
              "Keep the first-hand record from the time, or expect these to be called reconstructed.", "10 Afs 12/2021")
    undescribed = [r for r in ok if not r["note"]]
    if undescribed:
        f.add("hours.no_description", "weak", None, f"{_count(len(undescribed), 'counted row')} without a description of "
              "the work.", "Have the person add one line in `note`.", "7 Afs 161/2025")
    thin = [r for r in ok if r["events"] <= 1 and r["h"] >= 6]
    if thin:
        f.add("hours.thin_trace", "weak", None, f"{_count(len(thin), 'row')} of six hours or more resting on one trace "
              f"or none, e.g. {thin[0]['person']} {thin[0]['day']}.", "Point to another record: a test log, notes, a "
              "design draft.", "21 Afs 21/2025")
    if any(r["h"] > 12 for r in ok):
        f.add("hours.long_day", "weak", None, "Some days have more than 12 hours.", "Check them.", "7 Afs 161/2025")

    if read_csv(case.path("payroll.csv"), []) is None:
        f.add("payroll.missing", "hole", None, "No payroll records, so wage amounts are blank.",
              "Export gross pay, employer contributions and paid hours per person and month.", "s34b", "4 Afs 215/2024")
    else:
        broken = [r for r in costs["recon"] if r["problem"]]
        if broken:
            f.add("payroll.unreconciled", "hole", None, f"{_count(len(broken), 'person-month')} don't reconcile, e.g. "
                  f"{broken[0]['person']} {broken[0]['month']}: {broken[0]['problem']}.", "Fix the source record.",
                  "3 Afs 115/2024", "7 Afs 161/2025")
    if ok and read_csv(case.path("attendance.csv"), []) is None:
        f.add("payroll.not_checked_against_reality", "hole", None, "There is no attendance record to compare the hours "
              "with.", "Add attendance.csv: leave, sickness and hours present per day.", "3 Afs 115/2024", "7 Afs 161/2025")
    lines = [x for x in costs["lines"] if x["kind"] != "wages"]
    loose = [x for x in lines if "no separate account" in x["why_not"]]
    if loose:
        f.add("costs.not_separate", "hole", None, f"{_count(len(loose), 'cost')} not booked to a separate account.",
              "Agree an account or analytical code per project with the accountant.", "s34b", "4 Afs 215/2024")
    if any("bought service" in x["why_not"] for x in lines):
        f.add("costs.services", "ask", None, "Bought services, software or AI usage are listed. They are left out until "
              "the adviser says otherwise.", "Ask.", "s34b2")

    if entries:
        f.add("evidence.novel_kind", "ask", None, "No authority was found that has accepted coding-agent logs as evidence. "
              "Git times are set by the author's own computer.", "Treat them as support for a person's statement, "
              "never as the time record.", "tool")
    gone = [e for e in entries if e.get("source_gone")]
    if gone:
        f.add("evidence.source_gone", "weak", None, f"{_count(len(gone), 'entry', 'entries')} whose session or commit is no "
              "longer there. Only the ledger line is left.", "Back up transcripts; Claude Code deletes them after 30 days "
              "unless cleanupPeriodDays is raised.", "tool")
    if broken_seal(case):
        f.add("evidence.seal_broken", "hole", None, f"seals.jsonl was edited at line {broken_seal(case)}.",
              "Find the unedited copy.", "tool")


def inspect(case, entries, hours, costs, today, laws=None):
    f = Findings(laws or Authorities())
    for p in case.projects:
        project(f, case, p, entries, hours, today)
    records(f, case, entries, hours, costs)
    return sorted(f.list, key=lambda x: RANK[x["severity"]])


SECTIONS = (
    ("period", r"dob\w* řešení", "the project period"),
    ("goals", r"cíl\w*", "the goals"),
    ("costs", r"předpokládan\w+ (?:celkov\w+ )?(?:výdaj\w*|náklad\w*)", "the expected costs"),
    ("control", r"(?:způsob\w*|postup\w*) kontroly", "the method of control and assessment"),
    ("people", r"(?:odborně zajišťuj\w*|řešitel\w*)", "the people responsible"),
    ("approval", r"schvál\w*|schvalov\w*|schvaluj\w*", "the approval"),
    ("signature", r"podpis\w*|podeps\w*", "a signature"),
    ("uncertainty", r"nejistot\w*", "any research or technical uncertainty"),
    ("novelty", r"novost\w*|nov\w+ poznat\w*", "what is new"),
)


def inspect_text(text, name, laws=None):
    """A firm's own Czech documentation. It only looks for what is absent or generic: finding the
    word doesn't mean the section is any good."""
    f = Findings(laws or Authorities())
    for key, rx, what in SECTIONS:
        if not re.search(rx, text, re.I):
            f.add(f"text.{key}", "hole" if key not in ("uncertainty", "novelty") else "weak", name,
                  f"The document never mentions {what}.", "Add it before approval.",
                  *(("D-288",) if key in ("uncertainty", "novelty") else
                    ("s34c", "1 Afs 341/2024") if key == "control" else
                    ("s34c", "5 Afs 56/2024") if key == "people" else ("s34c", "3 Afs 304/2016")))
    lines = text.splitlines()
    for n, line in enumerate(lines):
        if re.search(r"\bcíl(?:em|e|ů|)\b", line, re.I) and len(line) > 25:
            near = " ".join(lines[n:n + 4])
            if VAGUE.search(near) and not re.search(r"\d", near):
                f.add("text.goal_generic", "hole", name, f"Line {n + 1}: a goal with “{VAGUE.search(near).group(0)}” and no "
                      "figure in or after it.", "Say what is measured and what counts as reached.", "s34c", "D-288")
    if re.search(r"kontrol\w*[^.\n]{0,120}\b(?:průběžně|pravideln\w+|po etapách|v etapách)", text, re.I) \
            and not re.search(r"kritéri\w*", text, re.I):
        f.add("text.control_generic", "hole", name, "Control is only promised as regular or by phase, with no criteria.",
              "State who checks what, against which criteria, and where it is recorded.", "s34c", "1 Afs 341/2024")
    return sorted(f.list, key=lambda x: RANK[x["severity"]])


def report(found, title, today, hours=()):
    n = {s: sum(x["severity"] == s for x in found) for s in RANK}
    out = [f"# Inspector's list: {title}", f"> **{NOTICE['en']}**\n> *{NOTICE['cs']}*",
           f"{today.isoformat()} · holes {n['hole']} · weak spots {n['weak']} · questions {n['ask']}",
           "The checks come from reasons courts are reported to have given. **None of the cited sources has been read in "
           "full where it says UNVERIFIED**: read it before relying on it. An empty list wouldn't mean the claim is safe."
           if any(c.get("warning") for x in found for c in x["cites"]) else
           "An empty list wouldn't mean the claim is safe."]
    for sev, head in (("hole", "Holes"), ("weak", "Weak spots"), ("ask", "Questions")):
        some = [x for x in found if x["severity"] == sev]
        if some:
            out.append(f"## {head}")
        for x in some:
            out.append(f"**{x['what']}**" + (f" ({x['project']})" if x["project"] else "") + f"  \n→ {x['fix']}  \n"
                       + f"`{x['check']}` · rests on: " + ", ".join(
                           c["label"] + (" (UNVERIFIED)" if c.get("warning") else "") for c in x["cites"]))
    used = {c["id"]: c for x in found for c in x["cites"] if c["id"] != "tool"}
    if used:
        out.append("## What the checks rest on")
        out += ["- **" + c["label"] + "**" + (f", {c['decided_on']}" if c["decided_on"] else "")
                + (f", {c['outcome']}" if c["outcome"] else "") + f". {c['says']}"
                + "".join(f" “{q}”" for q in c.get("quotes", [])) + (f" Caution: {c['caution']}" if "caution" in c else "")
                + (f" **{c['warning']}.**" if "warning" in c else "") + " " + " ".join(f"<{u}>" for u in c["via"])
                for c in used.values()]
    no = [r for r in hours if r["h"] and not r["counted"]]
    if no:
        out.append("## Hours stated but not counted")
        out += [f"- {r['day']} {r['person']} {r['project'] or '(no project)'} {r['h']} h: {'; '.join(r['why'])}" for r in no]
    return "\n\n".join(out).replace("\n\n- ", "\n- ") + "\n"


def save(case, found, hours, today):
    write(case.path("out", "inspection.md"), report(found, os.path.basename(case.dir), today, hours))
    write(case.path("out", "inspection.json"),
          json.dumps({"notice": NOTICE["en"], "findings": found}, ensure_ascii=False, indent=1) + "\n")
