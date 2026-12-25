"""Attack a file the way a tax inspector would, with the reasons courts gave.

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
BUSY = 0.7  # the share of paid time that made a court doubt the records in 21 Afs 21/2025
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


# A step somebody else decides: the goal has to be the firm's own work.
OTHERS = re.compile(r"\b(registrac\w*|certifikac\w*|schválení úřad\w*|registration|certification)\b", re.I)
UMBRELLA = re.compile(r"(zakáz\w+|požadavk\w+ zákazník\w+|dle potřeb zákazník\w+|customer orders?|future orders?)", re.I)


def goals(f, pid, listed):
    if not listed:
        f.add("goals.none", "hole", pid, "The project states no goals.",
              "Write goals that can be reached within the project and judged when it ends. Don't write them to fit "
              "work that is already done.", "s34c", "5 Afs 56/2024", "1 Afs 89/2023")
    for n, g in enumerate(listed, 1):
        text = " ".join(str(g.get(k) or "") for k in ("goal_cs", "goal_en")).strip()
        if not text:
            f.add("goals.none", "hole", pid, f"Goal {n} is empty.", "State it.", "s34c")
            continue
        if not g.get("measure"):
            f.add("goals.not_assessable", "hole", pid, f"Goal {n} doesn't say how anyone would tell it was reached.",
                  "Give a test, a number or an observable result, and what counts as failure.", "s34c",
                  "1 Afs 89/2023", "2 Afs 240/2022")
        if not (g.get("baseline_cs") or g.get("baseline_en")):
            f.add("goals.no_starting_state", "hole", pid, f"Goal {n} doesn't say where things stood before the project.",
                  "Describe the state at the start, with the same measure as the goal.",
                  "1 Afs 63/2023", "5 Afs 56/2024", "6 Afs 76/2024", "10 Afs 16/2021")
        if OTHERS.search(text):
            f.add("goals.depends_on_others", "weak", pid, f"Goal {n} may depend on somebody else "
                  f"(“{OTHERS.search(text).group(0)}”).", "State the part that is the firm's own work.", "5 Afs 283/2022")
        if UMBRELLA.search(text):
            f.add("goals.umbrella", "hole", pid, f"Goal {n} speaks of orders in general (“{UMBRELLA.search(text).group(0)}”).",
                  "One project, one definite task. Describe a further order as its own project, once its specification is "
                  "known.", "1 Afs 21/2024", "2 Afs 240/2022", "2 Afs 352/2023")
        if not g.get("by"):
            f.add("goals.no_date", "weak", pid, f"Goal {n} has no date to be reached by.", "Add one inside the project "
                  "period.", "s34c")
        if VAGUE.search(text) and not re.search(r"\d", text + str(g.get("measure") or "")):
            f.add("goals.generic", "hole", pid, f"Goal {n} could describe any project: "
                  f"“{VAGUE.search(text).group(0)}” with no figure behind it.",
                  "Name the specific thing that didn't exist or didn't work before. Short is fine, vague isn't.",
                  "s34c", "10 Afs 16/2021", "1 Afs 89/2023", "6 Afs 76/2024", "2 Afs 352/2023")


def project(f, case, p, entries, hours, costs, today):
    pid = p["id"]
    filed, mine = case.filed_on(pid), [e for e in entries if e["project"] == pid]
    rows = [r for r in hours if r["project"] == pid]
    claimed = [r for r in rows if r["h"]]

    if filed is None:
        f.add("notification.missing", "hole", pid, "No notification date, so nothing can be counted: "
              f"{_count(len(mine), 'ledger entry', 'ledger entries')} so far have no claimable cost behind them.",
              "File the notification before spending more, then enter the date and its receipt.", "s34ba", "s34b-a")
    else:
        if not p["notification"]["proof"]:
            f.add("notification.unproven", "hole", pid, f"Notification dated {filed}, with nothing showing it was filed.",
                  "Add the data-box or filing receipt number.", "s34ba")
        early = sum(bool(e["before_notification"]) for e in mine)
        if early:
            f.add("notification.earlier_work", "weak", pid, f"{early} of {len(mine)} ledger entries are older than the "
                  "notification. An inspector may say the project was already under way or finished.",
                  "Show what was still open on the notification day. Early analysis and price talks aren't research yet; "
                  "a finished design is.", "s34b-a", "10 Afs 12/2021", "3 Afs 62/2022", "5 Afs 56/2024")
        if mine and early == len(mine):
            f.add("notification.nothing_after", "hole", pid, "There is no evidence of work after the notification.",
                  "Nothing here supports a claim.", "s34b-a")

    empty = [n for n, x in (("name", p["name_cs"]), ("definition of the R&D activity", p["activity_cs"]), ("start", p["start"]), ("end", p["end"]),
                            ("expected costs by year", p["expected_costs"]), ("expected total", p["expected_total"]),
                            ("approver", p["approval"]["approved_by"]), ("company name", case.data["company"]["name"]),
                            ("company tax ID", case.data["company"]["tax_id"])) if x in (None, "", {}, [])]
    if empty:
        f.add("documentation.incomplete", "hole", pid, "The documentation lacks: " + ", ".join(empty) + ".",
              "Fill these in before approval. One missing item lost whole deductions, and older rulings don't let other "
              "papers or witnesses make up for it. The newer s. 34c(5) may; don't count on it.",
              "s34c", "s34c5", "3 Afs 304/2016", "8 Afs 169/2020", "1 Afs 357/2021", "6 Afs 116/2024")
    first, last = max(x for x in (filed, day(p["start"], "start")) if x) if filed or p["start"] else None, day(p["end"], "end")
    if first and last and p["expected_costs"]:
        lost = [str(y) for y in range(first.year, last.year + 1) if str(y) not in {str(k) for k in p["expected_costs"]}]
        if lost:
            f.add("documentation.cost_years", "hole", pid, f"No expected costs for {', '.join(lost)}.",
                  "Give a figure for every year from the notification to the end.", "s34c", "5 Afs 283/2022")
    goals(f, pid, p["goals"])

    if not (p["novelty_cs"] or p["novelty_en"]) or not (p["uncertainty_cs"] or p["uncertainty_en"]):
        f.add("research.not_argued", "hole", pid, "Nothing says what was new or what nobody knew how to do.",
              "Say what a competent specialist couldn't have settled from public knowledge, and what was tried.",
              "5 Afs 263/2023", "5 Afs 56/2024", "10 Afs 24/2014", "2 Afs 240/2022")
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
              + ".", "Give a person or role, an interval, pass criteria and where the result is written down. Criteria matter "
              "most: a named engineer with a yearly record still failed without them.",
              "s34c", "8 Afs 169/2020", "10 Afs 16/2021", "6 Afs 76/2024", "1 Afs 63/2023")

    named = {str(x.get("name") or "").casefold() for x in p["experts"]} - {""}
    if not named:
        f.add("experts.none", "hole", pid, "Nobody is named as professionally responsible for the project.",
              "List everybody who does expert work from the notification on. The law still asks for all their names, "
              "no longer for qualifications.", "s34c", "s34-rules", "6 Afs 116/2024", "5 Afs 56/2024")
    else:
        extra = sorted({r["person"] for r in claimed if r["nature"] == "rnd"
                        and str((case.person(r["person"]) or {}).get("name") or "").casefold() not in named})
        if extra:
            f.add("experts.omitted", "hole", pid, f"Research hours claimed for people the project doesn't name: "
                  f"{_some(extra)}.", "Name them, however few their hours; leaving out one can lose the whole project, not just their pay. "
                  "If they joined later, record it under `changes` with the unforeseen reason.",
                  "s34c", "s34c4", "6 Afs 116/2024", "5 Afs 56/2024")
        signed = day(p["approval"]["approved_on"], "approved_on")
        told = " ".join(json.dumps(x, ensure_ascii=False) for x in p["changes"]).casefold()
        new = [str(x["name"]) for x in p["experts"] if x.get("name") and signed and day(x.get("from"), "experts.from")
               and day(x["from"], "experts.from") > signed and str(x["name"]).casefold() not in told]
        if new:
            f.add("experts.joined_unexplained", "weak", pid, f"Joined after approval with no reason recorded: {_some(new)}.",
                  "Record the change and what couldn't be foreseen.", "s34c4", "5 Afs 56/2024", "6 Afs 116/2024")

    a, due = p["approval"], day(case.data["tax_period"]["return_deadline"], "deadline")
    on = day(a["approved_on"], "approved_on")
    if on is None:
        f.add("approval.missing", "hole", pid, "The documentation has no approval date.",
              "It must be approved and signed by the tax return deadline, claim or no claim.", "s34c2")
    elif due and on > due:
        f.add("approval.late", "hole", pid, f"Approved {on}, after the return deadline of {due}.",
              "The deduction can't start with that period. Ask the adviser about a later one.", "s34c2")
    elif on > today:
        f.add("approval.future", "hole", pid, f"Approval is dated {on}, which hasn't come.", "Date it truthfully.", "s34c2", "10 Afs 16/2021")
    if on and not due:
        f.add("approval.deadline_unknown", "ask", pid, "The return deadline isn't given, so nobody can tell whether the "
              "approval is in time.", "Enter it.", "s34c2")
    if on and not a["authority"]:
        f.add("approval.authority", "weak", pid, "Nothing says why the approver may act for the company.",
              "Name the office or the power of attorney, and keep the name readable beside the signature.",
              "s34c3", "3 Afs 304/2016")
    if on and not a["fingerprint"]:
        f.add("approval.unsealed", "weak", pid, "Nothing ties the approval to this wording of the name and goals.",
              f"If they are unchanged since approval, record the fingerprint {fingerprint(p)[:16]}.", "s34c4")
    elif a["fingerprint"] and not fingerprint(p).startswith(a["fingerprint"]):
        f.add("approval.changed_after", "hole", pid, "The name or the goals differ from what was approved.",
              "Restore the approved wording; ask the adviser about a new project.", "s34c4")

    if p["ordered_by_customer"] is None:
        f.add("customer.unknown", "ask", pid, "Not stated whether a customer ordered this work.", "Answer it.",
              "4 Afs 341/2019", "10 Afs 24/2014")
    elif p["ordered_by_customer"]:
        f.add("customer.service", "hole", pid, "The work was ordered by a customer, so it may be a service in somebody "
              "else's project.", "Show who set the task, who carried the risk of failure and whose the novelty is. An order "
              "doesn't rule research out.",
              "4 Afs 341/2019", "10 Afs 24/2014")
    if p["public_funding"] is None:
        f.add("funding.unknown", "ask", pid, "Not stated whether public money paid for any of it.", "Answer it.", "s34b2")
    elif p["public_funding"]:
        f.add("funding.public", "weak", pid, "Public money paid for part of the project.",
              "Leave out every cost that got any support, not just the supported part. Show that this project differs from "
              "the funded one.", "s34b2", "5 Afs 56/2024")

    if p["annual_report_agrees"] is None:
        f.add("consistency.annual_report", "ask", pid, "Not stated whether the annual report mentions this research.",
              "Check it: a report saying the firm does none was held against two firms.", "10 Afs 16/2021", "5 Afs 56/2024")
    elif not p["annual_report_agrees"]:
        f.add("consistency.annual_report", "weak", pid, "The annual report is silent about this research or denies it.",
              "Be ready to explain it.", "10 Afs 16/2021", "5 Afs 56/2024")
    begin, end = day(p["start"], "start"), day(p["end"], "end")
    off = [r for r in claimed if r["nature"] == "rnd" and ((begin and r["date"] < begin) or (end and r["date"] > end))]
    if off:
        f.add("hours.outside_project", "hole", pid, f"{_count(len(off), 'row')} of research hours outside the project "
              f"period, e.g. {off[0]['person']} {off[0]['day']}.", "Settle which is wrong, the hours or the period.",
              "9 Afs 63/2024")
    spent, planned = costs["totals"].get(pid), p["expected_total"]
    if spent and isinstance(planned, (int, float)) and spent > planned:
        f.add("costs.over_estimate", "weak", pid, f"Recorded costs of {spent} exceed the expected total of {planned}.",
              "Write down the concrete reason; “it was complex” wasn't enough.", "9 Afs 63/2024")

    if not claimed:
        f.add("hours.none", "hole", pid, "Nobody has stated any hours. Prompts and commits show moments, not work done.",
              "Each person fills in and confirms their own days in hours.csv, soon after the work.",
              "9 Afs 63/2024", "21 Afs 21/2025", "10 Afs 12/2021", "4 Afs 215/2024")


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
            "10 Afs 12/2021", "21 Afs 21/2025")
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
              "Keep and hand over the first-hand record from the time, or expect these to be called reconstructed.",
              "10 Afs 16/2021", "10 Afs 12/2021")
    undescribed = [r for r in ok if not r["note"]]
    if undescribed:
        f.add("hours.no_description", "weak", None, f"{_count(len(undescribed), 'counted row')} without a description of "
              "the work.", "Have the person add one line in `note`.", "21 Afs 21/2025")
    said = {}
    for r in ok:
        said.setdefault(" ".join(r["note"].casefold().split()), []).append(r)
    same = max((v for k, v in said.items() if k), key=len, default=[])
    if len(same) >= 5 and len(same) * 2 >= len(ok):
        f.add("hours.repeated_description", "hole", None, f"{len(same)} of {len(ok)} counted rows carry the same description, "
              f"“{same[0]['note'][:60]}”.", "Say what was done that day.", "21 Afs 21/2025")
    thin = [r for r in ok if r["events"] <= 1 and r["h"] >= 6]
    if thin:
        f.add("hours.thin_trace", "weak", None, f"{_count(len(thin), 'row')} of six hours or more resting on one trace "
              f"or none, e.g. {thin[0]['person']} {thin[0]['day']}.", "Point to another record: a test log, notes, a "
              "design draft.", "21 Afs 21/2025")
    if any(r["h"] > 12 for r in ok):
        f.add("hours.long_day", "weak", None, "Some days have more than 12 hours.", "Check them.", "10 Afs 12/2021")

    if read_csv(case.path("payroll.csv"), []) is None:
        f.add("payroll.missing", "hole", None, "No payroll records, so wage amounts are blank.",
              "Export gross pay, employer contributions and paid hours per person and month.", "s34b", "3 Afs 301/2023", "10 Afs 12/2021")
    else:
        broken = [r for r in costs["recon"] if r["problem"]]
        if broken:
            f.add("payroll.unreconciled", "hole", None, f"{_count(len(broken), 'person-month')} don't reconcile, e.g. "
                  f"{broken[0]['person']} {broken[0]['month']}: {broken[0]['problem']}.", "Fix the source record.",
                  "3 Afs 301/2023", "10 Afs 12/2021")
        rates = {}
        for r in costs["recon"]:
            if r["rnd_hours"] and r["paid_hours"] and r["payroll_total"]:
                rates.setdefault((r["month"], r["payroll_total"] / r["paid_hours"]), set()).add(r["person"])
        alike = max(rates.values(), key=len, default=())
        if len(alike) > 1:
            f.add("payroll.same_rate", "weak", None, f"{_some(sorted(alike))} have exactly the same hourly cost in one month, as "
                  "an average rate would give.", "Use each person's own actual cost.", "3 Afs 301/2023", "10 Afs 12/2021")
        paid = sum(r["paid_hours"] for r in costs["recon"] if r["paid_hours"])
        rnd = sum(r["rnd_hours"] for r in costs["recon"] if r["paid_hours"])
        if paid and rnd >= BUSY * float(paid):
            f.add("hours.capacity", "ask", None, f"Research takes {rnd * 100 / paid:.0f}% of the paid time on record. Did ordinary "
                  "business shrink to match?", "Be ready to show it did.", "21 Afs 21/2025")
    if ok and read_csv(case.path("attendance.csv"), []) is None:
        f.add("payroll.not_checked_against_reality", "hole", None, "There is no attendance record to compare the hours "
              "with.", "Add attendance.csv: leave, sickness and hours present per day.", "10 Afs 12/2021")
    lines = [x for x in costs["lines"] if x["kind"] != "wages"]
    loose = [x for x in lines if "no separate account" in x["why_not"]]
    if loose:
        f.add("costs.not_separate", "hole", None, f"{_count(len(loose), 'cost')} not booked to a separate account.",
              "Agree an account or analytical code per project with the accountant. The law sets no method, but each "
              "cost must lead to its document and its project.", "s34b", "9 Afs 63/2024", "5 Afs 269/2021")
    book = read_csv(case.path("costs.csv"), []) or []
    untraced = [x for x in book if x.get("kind") == "material" and not x.get("issue_slip")]
    if untraced:
        f.add("costs.material_untraced", "hole", None, f"{_count(len(untraced), 'material cost')} with no issue slip showing it "
              "went into the project.", "Add `issue_slip` in costs.csv: a slip from the time saying what, how much, when and "
              "for which prototype. A later calculation doesn't replace it.",
              "21 Afs 21/2025", "1 Afs 63/2023", "9 Afs 63/2024", "4 Afs 215/2024")
    if any(x.get("kind") == "depreciation" for x in book):
        f.add("costs.depreciation_use", "ask", None, "Depreciation is claimed. Do the hour records show how long each machine "
              "served the project?", "Only that part counts.", "s34b3", "21 Afs 21/2025")
    if any("bought service" in x["why_not"] for x in lines):
        f.add("costs.services", "weak", None, "Bought services, software or AI usage are listed. The law excludes services and "
              "licence fees, with few exceptions, so they are left out.", "Ask the adviser only if it came from a public "
              "university or research organisation, proves a legal requirement is met, or is finance leasing.", "s34b2")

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
        project(f, case, p, entries, hours, costs, today)
    records(f, case, entries, hours, costs)
    return sorted(f.list, key=lambda x: RANK[x["severity"]])


SECTIONS = (
    ("period", r"dob\w* řešení", "the project period"),
    ("activity", r"(?:experimentáln\w+ vývoj|aplikovan\w+ výzkum|130/2002)", "which kind of research or development it is"),
    ("goals", r"cíl\w*", "the goals"),
    ("costs", r"předpokládan\w+ (?:celkov\w+ )?(?:výdaj\w*|náklad\w*)", "the expected costs"),
    ("control", r"(?:způsob\w*|postup\w*) kontroly", "the method of control and assessment"),
    ("people", r"(?:odborně zajišťuj\w*|řešitel\w*)", "the people responsible"),
    ("approval", r"schvál\w*|schvalov\w*|schvaluj\w*", "the approval"),
    ("signature", r"podpis\w*|podeps\w*", "a signature"),
    ("uncertainty", r"nejistot\w*", "any research or technical uncertainty"),
    ("novelty", r"novost\w*|nov\w+ poznat\w*", "what is new"),
)


DAY = r"\b\d{1,2}\.\s*(?:\d{1,2}\.|[a-zěščřžýáíéúůďťň]{4,9})\s*20\d\d"


def inspect_text(text, name, laws=None):
    """A firm's own Czech documentation. It only looks for what is absent or generic: finding the
    word doesn't mean the section is any good."""
    f = Findings(laws or Authorities())
    for key, rx, what in SECTIONS:
        if not re.search(rx, text, re.I):
            f.add(f"text.{key}", "hole" if key not in ("uncertainty", "novelty") else "weak", name,
                  f"The document never mentions {what}.", "Add it before approval.",
                  *(("5 Afs 56/2024", "10 Afs 16/2021") if key in ("uncertainty", "novelty") else
                    ("s34c", "8 Afs 169/2020") if key == "control" else
                    ("s34c", "6 Afs 116/2024") if key == "people" else
                    ("s34c", "5 Afs 283/2022") if key in ("period", "costs") else ("s34c", "3 Afs 304/2016")))
    if re.search(r"dob\w* řešení", text, re.I) and not any(
            len(re.findall(DAY, text[m.start():m.start() + 250], re.I)) > 1
            for m in re.finditer(r"dob\w* řešení|zahájení", text, re.I)):
        f.add("text.period_not_exact", "hole", name, "The project period isn't given as two exact days.",
              "Give the day of the start and of the end; years or quarters aren't enough.", "s34c", "5 Afs 283/2022")
    if not re.search(r"(?:výchozí|stávající|současn\w+|dosavadní) (?:stav|hodnot|řešení|úrov)\w*", text, re.I):
        f.add("text.no_starting_state", "hole", name, "The document never describes the state before the project.",
              "Say where things stood, with the measure the goal uses.", "1 Afs 63/2023", "6 Afs 76/2024", "5 Afs 56/2024")
    if re.search(r"ocenitelný prvek novosti a vyjasnění výzkumné nebo technické nejistoty", " ".join(text.split()), re.I):
        f.add("text.copied_guideline", "weak", name, "The guideline's own sentence on novelty and uncertainty is copied in.",
              "Replace it with what was new and uncertain in this project.", "2 Afs 240/2022")
    lines = text.splitlines()
    for n, line in enumerate(lines):
        if re.search(r"\bcíl(?:em|e|ů|)\b", line, re.I) and len(line) > 25:
            near = " ".join(lines[n:n + 4])
            if UMBRELLA.search(near):
                f.add("text.goal_umbrella", "hole", name, f"Line {n + 1}: the goal speaks of orders in general "
                      f"(“{UMBRELLA.search(near).group(0)}”).", "One project, one definite task.", "1 Afs 21/2024",
                      "2 Afs 240/2022", "2 Afs 352/2023")
            if OTHERS.search(near):
                f.add("text.goal_depends_on_others", "weak", name, f"Line {n + 1}: the goal may depend on somebody else "
                      f"(“{OTHERS.search(near).group(0)}”).", "State the part that is the firm's own work.", "5 Afs 283/2022")
            if VAGUE.search(near) and not re.search(r"\d", near):
                f.add("text.goal_generic", "hole", name, f"Line {n + 1}: a goal with “{VAGUE.search(near).group(0)}” and no "
                      "figure in or after it.", "Say what is measured and what counts as reached.", "s34c", "1 Afs 89/2023",
                      "10 Afs 16/2021")
    if re.search(r"kontrol\w*[^.\n]{0,120}\b(?:průběžně|pravideln\w+|po etapách|v etapách)", text, re.I) \
            and not re.search(r"kritéri\w*", text, re.I):
        f.add("text.control_generic", "hole", name, "Control is only promised as regular or by phase, with no criteria.",
              "State who checks what, against which criteria, and where it is recorded.", "s34c", "10 Afs 16/2021",
              "1 Afs 63/2023")
    return sorted(f.list, key=lambda x: RANK[x["severity"]])


def report(found, title, today, hours=()):
    n = {s: sum(x["severity"] == s for x in found) for s in RANK}
    out = [f"# Inspector's list: {title}", f"> **{NOTICE['en']}**\n> *{NOTICE['cs']}*",
           f"{today.isoformat()} · holes {n['hole']} · weak spots {n['weak']} · questions {n['ask']}",
           "The checks come from reasons courts gave and from the statute, read by machine; no lawyer or adviser has confirmed "
           "the reading. Many rulings apply older wordings of the law. An empty list wouldn't mean the claim is safe."
           + (" **Sources marked UNVERIFIED haven't been read**: read them before relying on them."
              if any(c.get("warning") for x in found for c in x["cites"]) else "")]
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
