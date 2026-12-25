"""Money: payroll split by confirmed hours, other costs line by line, both tied to their source.

"Counted" means a line passed the mechanical tests here (dated on or after the notification,
confirmed, traced). Whether it is eligible is for the adviser."""

import re
from decimal import ROUND_HALF_UP, Decimal

from .files import CaseError, day, number, read_csv, write_csv

PAYROLL = ["person", "month", "gross", "employer_costs", "paid_hours", "document"]
COSTS = ["date", "document", "description", "amount", "project", "kind", "account"]  # and, for material, issue_slip
KINDS = {"material", "depreciation", "energy", "travel", "other", "service", "software", "ai_usage"}
# Section 34b(2) excludes services and licence fees, with a few exceptions only the adviser can grant.
ASK = {"service", "software", "ai_usage"}
RECORD = ["project", "date", "kind", "who_or_what", "hours", "source_total", "amount", "counted", "why_not",
          "account", "source"]
RECON = ["person", "month", "payroll_total", "paid_hours", "rnd_hours", "rnd_amount", "rest_amount",
         "difference", "problem", "source"]
CENT = Decimal("0.01")


def cents(n):
    return n.quantize(CENT, ROUND_HALF_UP)


def payroll(case):
    rows = read_csv(case.path("payroll.csv"), PAYROLL)
    if rows is None:
        return None
    out = {}
    for n, r in enumerate(rows, 1):
        where = f"payroll.csv row {n}"
        if not re.fullmatch(r"\d{4}-(0[1-9]|1[0-2])", r["month"]):
            raise CaseError(f"{where}: month is YYYY-MM, not '{r['month']}'")
        gross, extra, hours = (number(r[c], where) for c in ("gross", "employer_costs", "paid_hours"))
        key = r["person"], r["month"]
        if key in out:
            raise CaseError(f"{where}: {r['person']} {r['month']} is listed twice")
        total = None if gross is None or extra is None else gross + extra
        out[key] = {"total": total, "hours": hours, "source": f"{where}" + (f" ({r['document']})" if r["document"] else "")}
    return out


def wages(case, hours):
    """Each person's month split by confirmed hours. Returns (record lines, reconciliation, totals ok)."""
    book, groups = payroll(case), {}
    for r in hours:
        if r["counted"]:
            groups.setdefault((r["person"], r["day"][:7]), {}).setdefault(r["project"], []).append(r)
    lines, recon = [], []
    for key in sorted(set(groups) | set(book or {})):
        person, month = key
        pay, by_project = (book or {}).get(key), groups.get(key, {})
        claimed = sum((r["h"] for rs in by_project.values() for r in rs), Decimal(0))
        problem = ""
        if case.person(person) is None:
            problem = "nobody in case.json has this id"
        elif pay is None:
            problem = "no payroll given" if book is None else "no payroll row for this month"
        elif pay["total"] is None or not pay["hours"]:
            problem = "payroll row lacks an amount or the paid hours"
        elif claimed > pay["hours"]:
            problem = f"{claimed} h confirmed but only {pay['hours']} h paid"
        usable, total = not problem, pay["total"] if pay else None
        so_far, spent = Decimal(0), Decimal(0)
        for project, rs in sorted(by_project.items()):
            h = sum(r["h"] for r in rs)
            amount = None
            if usable:
                # Round the running total, not each share, so the shares always add up.
                so_far += h
                amount = cents(total * so_far / pay["hours"]) - spent
                spent += amount
            ids = " ".join(i for r in rs for i in r["evidence"].split())
            others = " ".join(sorted({r["other_source"] for r in rs if r["other_source"]}))
            lines.append({"project": project, "date": month, "kind": "wages", "who_or_what": person, "hours": h,
                          "source_total": total, "amount": amount, "counted": "yes" if usable else "no",
                          "why_not": problem, "account": "",
                          "source": "; ".join(x for x in (pay and pay["source"], "hours.csv " + " ".join(r["day"] for r in rs),
                                                          ids, others) if x)})
        rest = total - spent if usable else None
        recon.append({"person": person, "month": month, "payroll_total": total, "paid_hours": pay and pay["hours"],
                      "rnd_hours": claimed, "rnd_amount": spent if usable else None, "rest_amount": rest,
                      "difference": total - spent - rest if usable else None, "problem": problem,
                      "source": pay["source"] if pay else ""})
    return lines, recon


def other(case, today):
    lines = []
    first, last = (day(case.data["tax_period"][k], k) for k in ("start", "end"))
    for n, r in enumerate(read_csv(case.path("costs.csv"), COSTS) or [], 1):
        where = f"costs.csv row {n}"
        d, amount, filed = day(r["date"], where), number(r["amount"], where), case.filed_on(r["project"])
        if r["kind"] not in KINDS:
            raise CaseError(f"{where}: kind is one of {', '.join(sorted(KINDS))}, not '{r['kind']}'")
        why = [text for bad, text in (
            (d is None, "no date"),
            (d and d > today, "dated in the future"),
            (amount is None, "no amount"),
            (case.project(r["project"]) is None, "no project"),
            (filed is None, "no notification date"),
            (d and filed and d < filed, f"before the notification of {filed}"),
            (d and ((first and d < first) or (last and d > last)), "outside the tax period"),
            (not r["document"], "no document number"),
            (not r["account"], "no separate account"),
            (r["kind"] in ASK, "a bought service or intangible, excluded by s. 34b(2) but for a few exceptions"),
        ) if bad]
        lines.append({"project": r["project"], "date": r["date"], "kind": r["kind"], "who_or_what": r["description"],
                      "hours": None, "source_total": amount, "amount": None if why else amount,
                      "counted": "no" if why else "yes", "why_not": "; ".join(why), "account": r["account"],
                      "source": where + (f" ({r['document']})" if r["document"] else "")})
    return lines


def build(case, hours, today):
    lines, recon = wages(case, hours)
    lines += other(case, today)
    totals = {}
    for p in case.projects:
        mine = [x for x in lines if x["project"] == p["id"]]
        write_csv(case.path("out", f"cost-record-{p['id']}.csv"), RECORD, mine)
        known = [x["amount"] for x in mine if x["counted"] == "yes"]
        totals[p["id"]] = sum(known, Decimal(0)) if known else None
    write_csv(case.path("out", "reconciliation.csv"), RECON, recon)
    return {"lines": lines, "recon": recon, "totals": totals}
