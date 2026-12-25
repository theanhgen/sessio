"""A made-up firm with known answers. It finds bugs; it says nothing about how a real file fares."""

import contextlib
import datetime as dt
import io
import json
import os
import random
import subprocess
import sys
import tempfile
import unittest
from decimal import Decimal

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))

import rnd_claim  # noqa: E402
from rndclaim import costs, inspector, ledger  # noqa: E402
from rndclaim.files import Case, CaseError, fingerprint, read_csv, write_csv  # noqa: E402

TODAY = dt.date(2026, 6, 30)


class Firm(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir, self.repo = tmp.name + "/case", tmp.name + "/repo"
        os.makedirs(self.dir)
        self.git("init", "-q", "-b", "main", self.repo, cwd=tmp.name)
        # 23:30 UTC on 9 April is already 10 April in Prague, the day of the notification.
        for at, subject in (("2026-04-08T10:00:00+02:00", "feat: early"), ("2026-04-09T23:30:00+00:00", "feat: midnight"),
                            ("2026-04-13T10:00:00+02:00", "=HYPERLINK(1) try B"), ("2026-05-04T09:00:00+02:00", "docs: x")):
            self.git("commit", "-q", "--allow-empty", "-m", subject, at=at)
        self.prompts = [{"at": "2026-04-13T08:15:00.000Z", "text": "tajny prompt"}, {"at": None, "text": "x"}]
        self.sessio = tmp.name + "/sessio"
        self.write_sessio()
        self.case = {
            "company": {"name": "Vymyšlená s.r.o.", "seat": "Brno", "tax_id": "CZ00000000"},
            "tax_period": {"start": "2026-01-01", "end": "2026-12-31", "return_deadline": "2027-07-01"},
            "people": [{"id": "eva", "name": "Eva Vymyšlená", "git": ["eva@example.com"],
                        "sessions_on_this_machine": True, "activity_de": "Entwicklung"}],
            "projects": [{
                "id": "p1", "name_cs": "Vymyšlený projekt", "name_en": "Made-up project", "repos": [self.repo],
                "session_projects": ["repo"], "notification": {"filed_on": "2026-04-10", "proof": "DS-1"},
                "start": "2026-04-10", "end": "2026-12-01",
                "goals": [{"goal_cs": "Párovat 95 % řádků", "goal_en": "Match 95% of lines", "measure": "≥95 % na sadě A",
                           "baseline_cs": "60 % na sadě A", "by": "2026-11-01"}],
                "activity_cs": "experimentální vývoj", "novelty_cs": "a", "uncertainty_cs": "b",
                "control": {"who": "Eva", "how_often": "měsíčně", "criteria_cs": "≥95 %", "record": "zápis"},
                "expected_costs": {"2026": 9000}, "expected_total": 9000,
                "experts": [{"name": "Eva Vymyšlená", "from": "2026-04-10"}],
                "ordered_by_customer": False, "public_funding": False, "annual_report_agrees": True,
                "approval": {"approved_on": "2026-05-01", "approved_by": "Eva Vymyšlená", "authority": "jednatelka"}}]}
        self.save()
        self.build()

    def git(self, *a, cwd=None, at=None):
        env = {**os.environ, "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_AUTHOR_NAME": "Eva", "GIT_AUTHOR_EMAIL": "eva@example.com",
               "GIT_COMMITTER_NAME": "Eva", "GIT_COMMITTER_EMAIL": "eva@example.com"}
        if at:
            env.update(GIT_AUTHOR_DATE=at, GIT_COMMITTER_DATE=at)
        subprocess.run(["git", *a], cwd=cwd or self.repo, env=env, check=True, capture_output=True)

    def write_sessio(self):
        row = [{"ref": "claude:abc", "transcript": "/t.jsonl", "project": "repo", "cwd": "/x", "prompts": self.prompts,
                "earlier_prompts": 0, "files": []}] if self.prompts else []
        with open(self.sessio, "w") as f:
            f.write("#!/bin/sh\ncat <<'EOF'\n" + json.dumps(row) + "\nEOF\n")
        os.chmod(self.sessio, 0o755)

    def save(self):
        with open(self.dir + "/case.json", "w", encoding="utf-8") as f:
            json.dump(self.case, f)

    def run_cli(self, *a):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = rnd_claim.main(list(a))
        return code, out.getvalue() + err.getvalue()

    def build(self, *extra):
        code, said = self.run_cli("build", self.dir, "--sessio", self.sessio, *extra)
        self.assertEqual(code, 0, said)

    def rows(self):
        return {r["day"]: r for r in read_csv(self.dir + "/hours.csv", [])}

    def confirm(self, day, stated, **over):
        rows = list(self.rows().values())
        for r in rows:
            if r["day"] == day:
                r.update({"hours": str(stated), "nature": "rnd", "confirmed_by": "eva", "confirmed_on": day, "note": "zkouška"})
                r.update(over)
        write_csv(self.dir + "/hours.csv", ledger.HOURS, rows)

    def file(self, name, text):
        with open(f"{self.dir}/{name}", "w", encoding="utf-8") as f:
            f.write(text)

    def results(self):
        case = Case(self.dir)
        hours = ledger.judge_hours(case, TODAY)
        money = costs.build(case, hours, TODAY)
        return hours, money, inspector.inspect(case, ledger.load(case), hours, money, TODAY)

    def holes(self):
        return {x["check"] for x in self.results()[2] if x["severity"] == "hole"}

    def complete(self):
        self.case["projects"][0]["approval"]["fingerprint"] = fingerprint(Case(self.dir).projects[0])
        self.save()
        self.confirm("2026-04-13", "6,5")
        self.file("payroll.csv", "person,month,gross,employer_costs,paid_hours,document\neva,2026-04,100000,33800,176,PAY-4\n")
        self.file("attendance.csv", "person,day,hours,absence\neva,2026-04-13,8,\n")

    # the ledger

    def test_facts_carry_sources_and_never_hours(self):
        es = ledger.load(Case(self.dir))
        self.assertEqual([e["kind"] for e in es], ["commit", "commit", "commit", "prompt", "commit"])
        for e in es:
            self.assertIsNone(e["hours"])
            self.assertTrue(e["source"].get("sha") or e["source"].get("transcript"))
            self.assertEqual(e["person"], "eva")
        self.assertEqual([e["day"] for e in es][:2], ["2026-04-08", "2026-04-10"])
        self.assertEqual([e["before_notification"] for e in es], [True, False, False, False, False])
        with open(self.dir + "/evidence.jsonl", encoding="utf-8") as f:
            self.assertNotIn("tajny prompt", f.read())
        self.assertTrue(all(r["hours"] == "" for r in self.rows().values()))

    def test_a_subject_can_not_become_a_formula(self):
        self.assertEqual(self.rows()["2026-04-13"]["commits_what"][:2], "'=")

    def test_rebuild_keeps_hours_and_outlives_the_transcript(self):
        self.confirm("2026-04-13", 5)
        self.prompts = []
        self.write_sessio()
        self.build()
        self.assertEqual(self.rows()["2026-04-13"]["hours"], "5")
        gone = [e for e in ledger.load(Case(self.dir)) if e.get("source_gone")]
        self.assertEqual([e["kind"] for e in gone], ["prompt"])

    def test_naming_an_author_later_keeps_their_hours(self):
        people, self.case["people"] = self.case["people"], []
        self.save()
        os.remove(self.dir + "/hours.csv")
        self.build()
        self.confirm("2026-05-04", 3)
        self.assertEqual(self.rows()["2026-05-04"]["person"], "UNMAPPED: Eva")
        self.case["people"] = people
        self.save()
        self.build()
        r = self.rows()["2026-05-04"]
        self.assertEqual((r["person"], r["hours"]), ("eva", "3"))
        self.assertEqual(self.why("2026-05-04"), [])

    def test_reading_twice_changes_nothing(self):
        before = [e["id"] for e in ledger.load(Case(self.dir))]
        self.build()
        self.assertEqual([e["id"] for e in ledger.load(Case(self.dir))], before)

    def test_edited_seal_is_noticed(self):
        self.build()
        with open(self.dir + "/seals.jsonl") as f:
            text = f.read()
        self.assertIsNone(ledger.broken_seal(Case(self.dir)))
        self.file("seals.jsonl", text.replace('"at": "2', '"at": "1', 1))
        self.assertEqual(ledger.broken_seal(Case(self.dir)), 2)

    # what counts

    def why(self, day):
        return next(r for r in self.results()[0] if r["day"] == day)["why"]

    def test_nothing_before_the_notification_counts(self):
        self.complete()
        self.confirm("2026-04-08", 8)
        self.confirm("2026-04-10", 4)
        self.assertEqual(self.why("2026-04-08"), ["before the notification of 2026-04-10"])
        self.assertEqual(self.why("2026-04-10"), [])
        self.file("costs.csv", "date,document,description,amount,project,kind,account\n"
                  "2026-04-09,F1,early,1000,p1,material,501.1\n2026-04-10,F2,same day,2000,p1,material,501.1\n"
                  "2026-05-01,F3,no account,4000,p1,material,\n2026-05-01,F4,tokens,8000,p1,ai_usage,518.1\n")
        lines = [x for x in self.results()[1]["lines"] if x["kind"] != "wages"]
        self.assertEqual([x["amount"] for x in lines], [None, Decimal(2000), None, None])

    def test_no_notification_means_nothing_counts(self):
        self.complete()
        self.case["projects"][0]["notification"]["filed_on"] = None
        self.save()
        hours, money, _ = self.results()
        self.assertFalse(any(r["counted"] for r in hours))
        self.assertIsNone(money["totals"]["p1"])

    def test_a_mistyped_notification_date_stops_the_run(self):
        self.case["projects"][0]["notification"]["filed_on"] = "10.4.2026"
        self.save()
        self.assertEqual(self.run_cli("report", self.dir)[0], 2)

    def test_only_the_person_can_confirm(self):
        self.complete()
        for over, want in (({"confirmed_by": "boss"}, "not confirmed by the person who did the work"),
                           ({"confirmed_by": ""}, "not confirmed by the person who did the work"),
                           ({"confirmed_on": ""}, "no confirmation date"),
                           ({"confirmed_on": "2026-04-12"}, "confirmation date is before the work or in the future"),
                           ({"nature": "routine"}, "routine work"), ({"nature": ""}, "nobody said whether it was research"),
                           ({"evidence": "C-made-up"}, "evidence that isn't in the ledger"),
                           ({"evidence": ""}, "no source"), ({"hours": ""}, "no hours stated")):
            self.confirm("2026-04-13", 5)
            self.confirm("2026-04-13", 5, **over)
            self.assertIn(want, self.why("2026-04-13"), over)
            traces = " ".join(e["id"] for e in ledger.load(Case(self.dir)) if e["day"] == "2026-04-13")
            self.confirm("2026-04-13", 5, evidence=traces)

    # payroll

    def test_payroll_reconciles(self):
        self.complete()
        money = self.results()[1]
        self.assertEqual(money["totals"]["p1"], Decimal("4941.48"))  # 133800 * 6.5 / 176
        r = money["recon"][0]
        self.assertEqual((r["rest_amount"], r["difference"]), (Decimal("128858.52"), 0))
        self.assertIn("payroll.csv row 1 (PAY-4)", money["lines"][0]["source"])
        self.assertIn("C-", money["lines"][0]["source"])

    def test_shares_always_add_up(self):
        rnd = random.Random(3)
        case = Case(self.dir)
        for _ in range(300):
            paid = rnd.randint(1, 180)
            total = Decimal(rnd.randint(1, 30_000_000)) / 100
            self.file("payroll.csv", f"person,month,gross,employer_costs,paid_hours,document\neva,2026-04,{total},0,{paid},\n")
            left, hours = Decimal(paid), []
            for i in range(rnd.randint(1, 5)):
                h = min(left, Decimal(rnd.randint(0, 200)) / 4)
                left -= h
                hours.append({"counted": True, "person": "eva", "day": "2026-04-13", "project": f"p{i}", "h": h,
                              "evidence": "", "other_source": ""})
            lines, recon = costs.wages(case, hours)
            self.assertEqual(sum(x["amount"] for x in lines) + recon[0]["rest_amount"], total)
            self.assertTrue(all(x["amount"] >= 0 for x in lines) and recon[0]["rest_amount"] >= 0)

    def test_payroll_contradictions_leave_the_amount_blank(self):
        self.complete()
        self.file("payroll.csv", "person;month;gross;employer_costs;paid_hours;document\neva;2026-04;100000,50;33800;4;\n")
        self.assertIsNone(self.results()[1]["totals"]["p1"])
        self.assertIn("payroll.unreconciled", self.holes())
        self.complete()
        self.file("attendance.csv", "person,day,hours,absence\neva,2026-04-13,0,vacation\n")
        self.assertEqual(self.why("2026-04-13"), ["attendance says vacation that day"])
        self.assertIn("hours.contradict_attendance", self.holes())
        os.remove(self.dir + "/payroll.csv")
        self.file("attendance.csv", "person,day,hours,absence\neva,2026-04-13,8,\n")
        self.assertIsNone(self.results()[1]["totals"]["p1"])

    # the inspector

    def test_a_complete_file_has_no_holes_and_each_defect_makes_its_own(self):
        self.complete()
        self.assertEqual(self.holes(), set())
        good = json.dumps(self.case)
        for change, want in (
            (lambda p: p.update(goals=[]), "goals.none"),
            (lambda p: p["goals"][0].update(measure=None), "goals.not_assessable"),
            (lambda p: p["goals"][0].update(baseline_cs=None), "goals.no_starting_state"),
            (lambda p: p["goals"][0].update(goal_cs="Řešit 95 % zakázek podle přání"), "goals.umbrella"),
            (lambda p: p.update(end="2027-12-01"), "documentation.cost_years"),
            (lambda p: p.update(activity_cs=None), "documentation.incomplete"),
            (lambda p: p.update(start="2026-04-14"), "hours.outside_project"),
            (lambda p: p.update(goals=[{"goal_cs": "Zlepšit výkon", "measure": "ano", "by": "2026-11-01"}]), "goals.generic"),
            (lambda p: p["control"].update(criteria_cs=None), "control.undefined"),
            (lambda p: p.update(experts=[]), "experts.none"),
            (lambda p: p.update(experts=[{"name": "Jiný"}]), "experts.omitted"),
            (lambda p: p.update(uncertainty_cs=None), "research.not_argued"),
            (lambda p: p["notification"].update(filed_on=None), "notification.missing"),
            (lambda p: p["notification"].update(proof=None), "notification.unproven"),
            (lambda p: p["notification"].update(filed_on="2026-06-01"), "notification.nothing_after"),
            (lambda p: p["approval"].update(approved_on="2027-08-01"), "approval.late"),
            (lambda p: p["approval"].update(approved_on=None), "approval.missing"),
            (lambda p: p.update(name_cs="Jiný název"), "approval.changed_after"),
            (lambda p: p.update(end=None), "documentation.incomplete"),
            (lambda p: p.update(ordered_by_customer="ACME"), "customer.service"),
        ):
            self.case = json.loads(good)
            change(self.case["projects"][0])
            self.save()
            self.assertIn(want, self.holes())

    def weak(self):
        return {x["check"] for x in self.results()[2] if x["severity"] != "hole"}

    def test_weak_spots_courts_noticed(self):
        self.complete()
        self.assertEqual(self.weak(), {"evidence.novel_kind", "notification.earlier_work"})
        good = json.dumps(self.case)
        for change, want in (
            (lambda p: p["approval"].update(authority=None), "approval.authority"),
            (lambda p: p.update(annual_report_agrees=None), "consistency.annual_report"),
            (lambda p: p["goals"][0].update(goal_cs="Registrace přípravku do 95 dnů"), "goals.depends_on_others"),
            (lambda p: p.update(expected_total=1), "costs.over_estimate"),
            (lambda p: p["experts"].append({"name": "Pozdní Host", "from": "2026-06-01"}), "experts.joined_unexplained"),
        ):
            self.case = json.loads(good)
            change(self.case["projects"][0])
            self.save()
            self.assertIn(want, self.weak())
        self.case["projects"][0]["changes"] = [{"on": "2026-06-01", "what_cs": "Pozdní Host nahradil nemocného kolegu"}]
        self.save()
        self.assertNotIn("experts.joined_unexplained", self.weak())

    def test_material_needs_an_issue_slip(self):
        self.complete()
        head = "date,document,description,amount,project,kind,account,issue_slip\n"
        self.file("costs.csv", head + "2026-05-01,F1,steel,10,p1,material,501.1,\n")
        self.assertIn("costs.material_untraced", self.holes())
        self.file("costs.csv", head + "2026-05-01,F1,steel,10,p1,material,501.1,V-12\n2026-05-01,F2,lathe,10,p1,depreciation,551.1,\n")
        self.assertNotIn("costs.material_untraced", self.holes())
        self.assertIn("costs.depreciation_use", self.weak())

    def test_an_average_rate_and_copied_descriptions_show(self):
        r = {"counted": True, "h": Decimal(8), "nature": "rnd", "why": [], "late_days": 0, "events": 2, "note": "Testování"}
        rows = [{**r, "person": p, "day": f"2026-04-{d}", "date": dt.date(2026, 4, d)} for p in ("eva", "jan") for d in (13, 14, 15)]
        recon = [{"person": p, "month": "2026-04", "payroll_total": Decimal(1000), "paid_hours": Decimal(30),
                  "rnd_hours": Decimal(24), "problem": ""} for p in ("eva", "jan")]
        self.file("payroll.csv", "person,month,gross,employer_costs,paid_hours,document\n")
        f = inspector.Findings(inspector.Authorities())
        inspector.records(f, Case(self.dir), [], rows, {"recon": recon, "lines": []})
        self.assertLessEqual({"payroll.same_rate", "hours.repeated_description", "hours.capacity"}, {x["check"] for x in f.list})

    def test_every_cited_source_was_read(self):
        for k, a in inspector.Authorities().all.items():
            self.assertIn(a["read"], ("read_full", "not_applicable"), k)
            self.assertTrue(a["read"] == "not_applicable" or a["quotes"], k)

    def test_every_check_cites_something_and_says_when_nobody_read_it(self):
        os.remove(self.dir + "/hours.csv")
        self.case["projects"] = [{"id": "p1"}]
        self.save()
        for x in self.results()[2]:
            self.assertTrue(x["cites"], x["check"])
            for c in x["cites"]:
                self.assertEqual("warning" in c, c["read"] == "summary_only")

    def test_a_quote_needs_the_ruling_itself(self):
        a = {"kind": "ruling", "label": "x", "case": "1 Afs 1/2020", "read": "summary_only", "says": "", "via": [],
             "quotes": ["slova  soudu"]}
        path, corpus = self.dir + "/rulings.json", self.dir + "/corpus"

        def load(**over):
            self.file("rulings.json", json.dumps({"authorities": {"k": {**a, **over}}}))
            return inspector.Authorities(path, corpus)
        with self.assertRaises(CaseError):
            load()
        # The texts aren't published: without them the quote stands, marked as not rechecked here.
        self.assertFalse(load(read="read_full").cite("k")["rechecked"])
        os.makedirs(corpus + "/rulings")
        with open(corpus + "/rulings/a.json", "w") as f:
            json.dump({"case": "1 Afs 1/2020"}, f)
        with open(corpus + "/rulings/a.txt", "w") as f:
            f.write("Toto jsou slova\nsoudu.")
        self.assertTrue(load(read="read_full").cite("k")["rechecked"])
        with self.assertRaises(CaseError):
            load(read="read_full", quotes=["slova soudu", "jiná slova"])

    def test_a_statute_quote_must_stand_in_its_own_section(self):
        os.makedirs(self.dir + "/corpus/statute")
        self.file("corpus/statute/586-1992-s34.txt", "# x\n\n§ 34b\n\nprvní slova\n\n§ 34c\n\ndruhá slova")

        def load(section):
            self.file("rulings.json", json.dumps({"authorities": {"k": {
                "kind": "statute", "label": "x", "section": section, "read": "read_full", "says": "", "via": [],
                "quotes": ["druhá slova"]}}}))
            return inspector.Authorities(self.dir + "/rulings.json", self.dir + "/corpus")
        load("34c")
        with self.assertRaises(CaseError):
            load("34b")

    def test_a_firms_own_document(self):
        self.file("d.md", "Doba řešení projektu 2026.\nCílem projektu je zlepšit výkon a kvalitu moderního softwaru.\n"
                  "Kontrola bude probíhat průběžně po etapách.\nŘešitelé: tým.\n" + "Text. " * 40)
        code, said = self.run_cli("inspect-document", self.dir + "/d.md")
        self.assertEqual(code, 0)
        for w in ("text.goal_generic", "text.control_generic", "text.costs", "text.approval", "text.period_not_exact", "text.no_starting_state",
                  "text.activity", "Not tax advice"):
            self.assertIn(w, said)
        self.assertNotIn("text.period`", said)

    def test_a_sound_document_raises_nothing(self):
        self.file("d.md", "Projekt experimentálního vývoje.\nDoba řešení projektu: od 1. 2. 2026 do 30. listopadu 2026.\n"
                  "Výchozí stav: spáruje se 60 % řádků.\nCílem projektu je párovat 95 % řádků na sadě A.\n"
                  "Předpokládané výdaje 2026: 100 Kč, celkem 100 Kč.\nZpůsob kontroly: vedoucí měsíčně, kritéria: podíl na sadě A, "
                  "zápis.\nŘešitelé: Eva Vymyšlená.\nTechnická nejistota: a. Novost: b.\nSchválila dne 1. 5. 2026, podpis: Eva.\n")
        said = self.run_cli("inspect-document", self.dir + "/d.md")[1]
        self.assertIn("holes 0 · weak spots 0", said)
        self.file("d.md", "Cílem projektu je řešit 95 % zakázek podle požadavků zákazníků.\nOcenitelný prvek novosti a vyjasnění "
                  "výzkumné nebo technické\nnejistoty.\n" + "Text. " * 40)
        said = self.run_cli("inspect-document", self.dir + "/d.md")[1]
        self.assertIn("text.goal_umbrella", said)
        self.assertIn("text.copied_guideline", said)

    # what a person opens

    def test_every_output_says_what_it_is(self):
        self.complete()
        code, said = self.run_cli("report", self.dir)
        self.assertEqual(code, 0, said)
        names = [os.path.join(r, n) for r, _, ns in os.walk(self.dir + "/out") for n in ns]
        self.assertEqual(len(names), 7)
        for n in [*names, self.dir + "/hours.csv", self.dir + "/evidence.jsonl"]:
            with open(n, encoding="utf-8") as f:
                self.assertRegex(f.read(), "Not tax advice|Nejde o daňové|Keine Steuerberatung", n)

    def test_german_record_ignores_the_czech_notification(self):
        self.complete()
        self.case["projects"][0]["notification"]["filed_on"] = None
        self.save()
        self.run_cli("report", self.dir)
        rows = read_csv(self.dir + "/out/stundennachweis-p1-eva.csv", [])
        self.assertEqual({r["Datum"]: r["Status"] for r in rows}["2026-04-13"], "bestätigt")


if __name__ == "__main__":
    unittest.main()
