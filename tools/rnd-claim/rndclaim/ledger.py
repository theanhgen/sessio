"""The evidence ledger, and the sheet where people state the hours the ledger can't know."""

import datetime as dt
import json
import os
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

from . import NOTICE
from .files import CaseError, day, file_sha, number, read_csv, sha, write, write_csv
from .sources import when

HUMAN = ["hours", "nature", "other_source", "confirmed_by", "confirmed_on", "countersigned_by", "note"]
HOURS = ["day", "person", "project", "prompts", "prompted_at", "commits", "commits_what", "evidence", *HUMAN]
UNMAPPED = "UNMAPPED: "
# Reasons that come from Czech rules only; a German record of the same hours ignores them.
CZECH_ONLY = ("no notification date", "before the notification", "outside the tax period")


def zone(case):
    try:
        return ZoneInfo(case.data["timezone"])
    except (ZoneInfoNotFoundError, ValueError):
        raise CaseError(f"unknown timezone '{case.data['timezone']}'") from None


def now_in(case):
    return dt.datetime.now(zone(case))


def _place(case, e):
    """The projects this entry could belong to, by what the case file says."""
    if e["kind"] == "commit":
        here = os.path.realpath(e["source"]["repo"])
        return [p["id"] for p in case.projects if here in {os.path.realpath(r) for r in p["repos"]}]
    return [p["id"] for p in case.projects
            if e["source"]["ref"] in p["session_refs"]
            or e["session_project"] in p["session_projects"]
            or (e["cwd"] and e["cwd"] in p["session_cwds"])]


def _assign(case, e):
    """Whose and which project's an entry is, and whether it came before that project's
    notification. All of it follows from case.json, so it is worked out again at every read."""
    projects = _place(case, e)
    e["project"] = projects[0] if len(projects) == 1 else None
    e.pop("project_candidates", None)
    if len(projects) > 1:
        e["project_candidates"] = projects
    if e["kind"] == "commit":
        e["person"] = case.person_for_git(e["author"], e["email"])
    else:
        # A pulled machine is somebody else's until the case says whose.
        here = [p["id"] for p in case.people if p.get("sessions_on_this_machine")]
        e["person"] = here[0] if len(here) == 1 and not e["source"].get("host") else None
    filed = case.filed_on(e["project"]) if e["project"] else None
    e["before_notification"] = dt.date.fromisoformat(e["day"]) < filed if filed else None
    return e


def finish(case, raw, keep_text=False):
    """Raw facts → ledger entries. Returns (entries, how many belong to no project)."""
    tz = zone(case)
    out, elsewhere = {}, 0
    for e in raw:
        if not _place(case, e):
            elsewhere += 1
            continue
        e = dict(e)
        local = when(e["at"]).astimezone(tz)
        e["day"], e["local_time"] = local.date().isoformat(), local.strftime("%H:%M")
        if e["kind"] == "commit":
            e["fact"] = f"committed at {e['day']} {e['local_time']}"
            key = f"commit {e['source']['sha']}"
        else:
            e["author"] = "whoever used " + (e["source"].get("host") or "this machine")
            e["fact"] = f"prompted at {e['day']} {e['local_time']}"
            key = f"prompt {e['source']['ref']} {when(e['at']).timestamp():.3f} {e['text_sha256']}"
            if not keep_text:
                e.pop("text", None)
        _assign(case, e)
        e["hours"] = None
        e["id"] = ("C-" if e["kind"] == "commit" else "P-") + sha(key)[:12]
        out.setdefault(e["id"], e)  # the same prompt seen by two readers is one fact
    return sorted(out.values(), key=lambda e: (when(e["at"]), e["id"])), elsewhere


def load(case):
    path = case.path("evidence.jsonl")
    if not os.path.exists(path):
        return []
    with open(path, encoding="utf-8") as f:
        return [_assign(case, e) for e in map(json.loads, f) if e["kind"] != "about"]


def merge(case, new):
    """Old evidence stays when its source is gone: agents delete transcripts after 30 days."""
    have = {e["id"] for e in new}
    gone = [dict(e, source_gone=True) for e in load(case) if e["id"] not in have]
    return sorted(new + gone, key=lambda e: (when(e["at"]), e["id"])), len(gone)


def save(case, entries, notes, now):
    about = {"kind": "about", "notice": NOTICE["en"], "built_at": now.isoformat(timespec="seconds"),
             "timezone": case.data["timezone"], "read": notes,
             "means": "Each line is a moment somebody prompted or committed. It is not time worked. "
                      "Hours are null here and only ever come from hours.csv, stated by a person."}
    write(case.path("evidence.jsonl"), "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in [about, *entries]))


def who(e):
    return e["person"] or UNMAPPED + e["author"]


def sheet(case, entries):
    """One row per person, project and day with evidence. What people typed is never dropped."""
    people, typed = {e["id"]: e["person"] for e in entries}, {}
    for r in read_hours(case):
        if any(r[c] for c in HUMAN):
            now = {people.get(i) for i in r["evidence"].split()}
            if r["person"].startswith(UNMAPPED) and len(now) == 1 and None not in now:
                r["person"] = now.pop()  # case.json has since said who this author is
            key = r["day"], r["person"], r["project"]
            if key in typed:
                raise CaseError(f"hours.csv has two filled-in rows for {key}; join them")
            typed[key] = r
    groups = {}
    for e in entries:
        if not e.get("bot"):
            groups.setdefault((e["day"], who(e), e["project"] or ""), []).append(e)
    used = {i for k, r in typed.items() if k not in groups for i in r["evidence"].split()}
    rows = {k: {c: r[c] for c in HOURS} for k, r in typed.items() if k not in groups}
    for key, es in groups.items():
        if key not in typed:
            # Somebody moved this day to a project or a name they chose: don't offer it twice.
            es = [e for e in es if e["id"] not in used]
            if not es:
                continue
        prompts, commits = ([e for e in es if e["kind"] == k] for k in ("prompt", "commit"))
        rows[key] = {"day": key[0], "person": key[1], "project": key[2],
                     "prompts": len(prompts), "prompted_at": " ".join(e["local_time"] for e in prompts),
                     "commits": len(commits), "commits_what": " | ".join(e["subject"] for e in commits),
                     "evidence": " ".join(e["id"] for e in es),
                     **({c: typed[key][c] for c in HUMAN} if key in typed else {})}
    write_csv(case.path("hours.csv"), HOURS, [rows[k] for k in sorted(rows)])
    return len(rows)


def read_hours(case):
    rows, seen = read_csv(case.path("hours.csv"), HOURS) or [], set()
    for r in rows:
        key = (r["day"], r["person"], r["project"])
        if key in seen:
            raise CaseError(f"hours.csv has two rows for {key}")
        seen.add(key)
    return rows


def judge_hours(case, today):
    """Each row of hours.csv: counted, or every reason it isn't."""
    known, out = {e["id"]: e for e in load(case)}, []
    first, last = (day(case.data["tax_period"][k], k) for k in ("start", "end"))
    for r in read_hours(case):
        where = f"hours.csv {r['day']} {r['person']}"
        d, hours, on = day(r["day"], where), number(r["hours"], where), day(r["confirmed_on"], where)
        if d is None:
            raise CaseError(f"{where}: no day")
        if hours is not None and hours > 24:
            raise CaseError(f"{where}: {hours} hours in one day")
        if r["nature"] not in ("", "rnd", "routine"):
            raise CaseError(f"{where}: nature is 'rnd' or 'routine', not '{r['nature']}'")
        ids = r["evidence"].split()
        found = [known[i] for i in ids if i in known]
        wrong = [e["id"] for e in found if e["day"] != r["day"]
                 or (e["person"] or r["person"]) != r["person"]
                 or r["project"] not in [e["project"], *e.get("project_candidates", [])]]
        filed, person = case.filed_on(r["project"]), case.person(r["person"])
        why = [text for bad, text in (
            (not hours, "no hours stated"),
            (person is None, "not matched to a named person"),
            (case.project(r["project"]) is None, "no project chosen"),
            (r["nature"] == "", "nobody said whether it was research"),
            (r["nature"] == "routine", "routine work"),
            (person and (not r["confirmed_by"] or r["confirmed_by"] not in (person["id"], person["name"])),
             "not confirmed by the person who did the work"),
            (on is None, "no confirmation date"),
            (on and not d <= on <= today, "confirmation date is before the work or in the future"),
            (d > today, "the day hasn't happened yet"),
            (filed is None, "no notification date"),
            (filed and d < filed, f"before the notification of {filed}"),
            ((first and d < first) or (last and d > last), "outside the tax period"),
            (not ids and not r["other_source"], "no source"),
            (len(found) < len(ids), "evidence that isn't in the ledger"),
            (wrong, f"evidence of another day, person or project: {' '.join(wrong)}"),
        ) if bad]
        out.append({**r, "date": d, "h": hours, "counted": not why, "why": why, "events": len(ids),
                    "late_days": (on - d).days if on else None})
    return _attendance(case, out)


def _attendance(case, rows):
    """Hours the attendance record contradicts don't count until somebody settles which is right."""
    book = {}
    for a in read_csv(case.path("attendance.csv"), ["person", "day", "hours", "absence"]) or []:
        where = f"attendance.csv {a['person']} {a['day']}"
        day(a["day"], where)
        if (a["person"], a["day"]) in book:
            raise CaseError(f"{where}: listed twice")
        book[a["person"], a["day"]] = (number(a["hours"], where) or 0, a["absence"])
    sums = {}
    for r in rows:
        k = r["person"], r["day"]
        sums[k] = sums.get(k, 0) + (r["h"] or 0)
    for r in rows:
        k = r["person"], r["day"]
        there, absence = book.get(k, (None, ""))
        r["attended"], why = there, None
        if r["h"] and there is not None and sums[k] > there:
            why = (f"attendance says {absence or 'absent'} that day" if not there
                   else f"{sums[k]} h claimed that day, attendance says {there} h")
        elif sums[k] > 24:
            why = f"{sums[k]} h claimed in one day"
        if why:
            r["why"], r["counted"] = [*r["why"], why], False
    return rows


def seal(case, now):
    """Chain the hashes of each build. Whoever kept an older seal can show later edits by it;
    on its own it proves nothing about time."""
    path, lines = case.path("seals.jsonl"), []
    if os.path.exists(path):
        with open(path, encoding="utf-8") as f:
            lines = [x.strip() for x in f if x.strip()]
    rec = json.dumps({"at": now.isoformat(timespec="seconds"), "prev": sha(lines[-1]) if lines else "0" * 64,
                      **{n: file_sha(case.path(n)) for n in ("case.json", "evidence.jsonl", "hours.csv",
                                                             "payroll.csv", "attendance.csv", "costs.csv")}})
    write(path, "\n".join([*lines, rec]) + "\n")
    return sha(rec)


def broken_seal(case):
    """The first line of the chain that doesn't follow from the one before, or None."""
    path, prev = case.path("seals.jsonl"), "0" * 64
    if os.path.exists(path):
        with open(path, encoding="utf-8") as f:
            for n, line in enumerate((x.strip() for x in f if x.strip()), 1):
                if json.loads(line)["prev"] != prev:
                    return n
                prev = sha(line)
    return None
