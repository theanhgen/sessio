"""The case folder: what a person wrote, what the tool wrote, and how both are read."""

import csv
import datetime as dt
import hashlib
import io
import json
import os
import re
from decimal import Decimal, InvalidOperation

from . import NOTICE


class CaseError(Exception):
    """Something a person has to fix in their files; printed without a traceback."""


def blank_project():
    return {
        "id": "", "name_cs": None, "name_en": None,
        "repos": [], "session_refs": [], "session_projects": [], "session_cwds": [],
        "notification": {"filed_on": None, "proof": None},
        "start": None, "end": None,
        "activity_cs": None, "activity_en": None,
        "goals": [],
        "uncertainty_cs": None, "uncertainty_en": None,
        "novelty_cs": None, "novelty_en": None,
        "control": {"who": None, "how_often": None, "criteria_cs": None, "criteria_en": None, "record": None},
        "expected_costs": {}, "expected_total": None,
        "experts": [],
        "ordered_by_customer": None, "public_funding": None, "annual_report_agrees": None,
        "approval": {"approved_on": None, "approved_by": None, "authority": None, "fingerprint": None},
        "changes": [],
        "germany": {"bsfz_id": None, "short_name": None},
    }


def blank_case():
    return {
        "about": NOTICE["en"] + " null means nobody has said yet; the tool never fills it in.",
        "company": {"name": None, "seat": None, "tax_id": None},
        "timezone": "Europe/Prague",
        "tax_period": {"start": None, "end": None, "return_deadline": None},
        "currency": "CZK",
        "people": [{"id": "", "name": None, "git": [], "sessions_on_this_machine": False,
                    "activity_cs": None, "activity_de": None}],
        "projects": [blank_project()],
    }


def _fill(template, value):
    """A case written by hand may leave fields out; a missing field is an unknown one."""
    if isinstance(template, dict) and isinstance(value, dict):
        out = {k: _fill(v, value[k]) if k in value else v for k, v in template.items()}
        out.update({k: v for k, v in value.items() if k not in template})
        return out
    return value


class Case:
    def __init__(self, folder):
        self.dir = os.path.abspath(folder)
        try:
            with open(self.path("case.json"), encoding="utf-8") as f:
                raw = json.load(f)
        except FileNotFoundError:
            raise CaseError(f"no case.json in {self.dir}; run `init` first") from None
        except json.JSONDecodeError as e:
            raise CaseError(f"case.json is not valid JSON: {e}") from None
        self.data = _fill(blank_case(), raw)
        self.projects = [_fill(blank_project(), p) for p in self.data["projects"]]
        self.people = [p for p in self.data["people"] if p.get("id")]
        ids = [p["id"] for p in self.projects]
        if not all(ids) or len(set(ids)) != len(ids):
            raise CaseError("every project needs its own non-empty id")
        for i in ids + [p["id"] for p in self.people]:
            if not re.fullmatch(r"[\w-]+", i):  # they become file names
                raise CaseError(f"id '{i}': use letters, digits, - and _ only")
        if len({p["id"] for p in self.people}) != len(self.people):
            raise CaseError("two people share an id")
        # A mistyped date must stop the run: read as unknown, it could let an early cost through.
        for p in self.projects:
            for where, v in ((f"{p['id']}.notification.filed_on", p["notification"]["filed_on"]),
                             (f"{p['id']}.start", p["start"]), (f"{p['id']}.end", p["end"]),
                             (f"{p['id']}.approval.approved_on", p["approval"]["approved_on"])):
                day(v, where)
        for k, v in self.data["tax_period"].items():
            day(v, f"tax_period.{k}")

    def path(self, *parts):
        return os.path.join(self.dir, *parts)

    def project(self, pid):
        return next((p for p in self.projects if p["id"] == pid), None)

    def filed_on(self, pid):
        p = self.project(pid)
        return day(p["notification"]["filed_on"], "filed_on") if p else None

    def person(self, pid):
        return next((p for p in self.people if p["id"] == pid), None)

    def person_for_git(self, name, email):
        """A person claims a commit by address or by exact author name, never by a guess."""
        keys = {name.casefold(), email.casefold()}
        hits = [p["id"] for p in self.people if keys & {g.casefold() for g in p.get("git", [])}]
        return hits[0] if len(hits) == 1 else None


def day(v, where):
    if v in (None, ""):
        return None
    try:
        return dt.date.fromisoformat(v)
    except (TypeError, ValueError):
        raise CaseError(f"{where}: '{v}' is not a date (YYYY-MM-DD)") from None


def number(v, where):
    v = (v or "").strip().replace("\u00a0", "").replace(" ", "")
    if v == "":
        return None
    if "," in v and "." not in v:
        v = v.replace(",", ".")  # 7,5 as a Czech or German spreadsheet writes it
    try:
        n = Decimal(v)
    except InvalidOperation:
        raise CaseError(f"{where}: '{v}' is not a number") from None
    if not n.is_finite() or n < 0:
        raise CaseError(f"{where}: '{v}' can't be negative or infinite")
    return n


def read_csv(path, need):
    """Rows of a CSV, `;` or `,`, skipping the `#` notice lines. None if the file isn't there."""
    if not os.path.exists(path):
        return None
    with open(path, encoding="utf-8-sig", newline="") as f:
        text = f.read()
    while text.startswith("#"):
        text = text.partition("\n")[2]
    if not text.strip():
        return []
    head = text.splitlines()[0]
    rows = csv.DictReader(io.StringIO(text), delimiter=";" if head.count(";") > head.count(",") else ",")
    missing = [c for c in need if c not in (rows.fieldnames or [])]
    if missing:
        raise CaseError(f"{os.path.basename(path)} lacks the column(s) {', '.join(missing)}")
    out = []
    for r in rows:
        if any((v or "").strip() for k, v in r.items() if k is not None):
            out.append({k: (v or "").strip() for k, v in r.items() if k is not None})
    return out


def _is_number(s):
    try:
        Decimal(s)
        return True
    except InvalidOperation:
        return False


def _cell(v):
    """A commit subject starting with = or + would run as a formula in the adviser's spreadsheet."""
    s = "" if v is None else str(v)
    return "'" + s if s[:1] in ("=", "+", "-", "@", "\t") and not _is_number(s) else s


def write_csv(path, columns, rows, lang="en"):
    buf = io.StringIO()
    buf.write(f"# {NOTICE[lang]}\n")
    w = csv.writer(buf, lineterminator="\n")
    w.writerow(columns)
    for r in rows:
        w.writerow([_cell(r.get(c)) for c in columns])
    write(path, buf.getvalue())


def write(path, text):
    """Whole file or nothing: a person's hours live in one of these."""
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path + ".tmp", "w", encoding="utf-8", newline="") as f:
        f.write(text)
    os.replace(path + ".tmp", path)


def sha(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def file_sha(path):
    if not os.path.exists(path):
        return None
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def fingerprint(project):
    """What may not change after approval: the name and the goals."""
    return sha(json.dumps([project["name_cs"], project["goals"]], ensure_ascii=False, sort_keys=True))
