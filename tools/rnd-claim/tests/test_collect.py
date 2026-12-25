"""The collector against a local server of made-up rulings. Nothing here touches a real court."""

import contextlib
import http.server
import io
import json
import os
import sys
import tempfile
import threading
import unittest
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))

import collect  # noqa: E402
from rndclaim import ruling  # noqa: E402

MONTHS = list(ruling.MONTHS)
SECRET = "TAJNYVYROK"


def made_up(n, year, month, verdict="Kasační stížnost se zamítá.", who="žalobkyně", extra=""):
    return (f"{n} Afs {n}/{year} - 30\nČESKÁ REPUBLIKA\nR O Z S U D E K\nVYMYŠLENÝ TESTOVACÍ TEXT {extra}\n"
            f"o kasační stížnosti {who} proti rozsudku Krajského soudu ze dne 3. ledna 2001,\nt a k t o :\n"
            f"I. {verdict}\nO d ů v o d n ě n í :\nOdpočet na výzkum a vývoj podle § 34 zákona. Cíle projektu. "
            f"Srov. rozsudek 99 Afs 1/2010. V Brně dne 1. ledna 2002 rozhodl jiný soud.\n" + "Text. " * 100
            + f"\nV Brně dne 7. {MONTHS[month - 1]} {year}\npředseda senátu")


def docx(text):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr("word/document.xml", "".join(f"<w:p><w:t>{x}</w:t></w:p>" for x in text.split("\n")))
    return buf.getvalue()


def page(text):
    return ("<!doctype html><html><head><meta charset='utf-8'><script>var x='9 Afs 9/2099'</script></head><body><p>"
            + text.replace("\n", "</p><p>") + "</p></body></html>").encode()


class Court(http.server.BaseHTTPRequestHandler):
    pages, hits, fail = {}, [], {}

    def do_GET(self):
        self.hits.append(self.path)
        code = self.fail.get(self.path)
        if callable(code):
            code = code()
        body = self.pages.get(self.path)
        self.send_response(code or (200 if body is not None else 404))
        if code in (429, 503):
            self.send_header("Retry-After", "0")
        self.end_headers()
        if not code and body is not None:
            self.wfile.write(body)

    def log_message(self, *a):
        pass


class Collect(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        Court.pages, Court.hits, Court.fail = {}, [], {}
        self.srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Court)
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()
        self.addCleanup(self.srv.server_close)
        self.addCleanup(self.srv.shutdown)
        self.corpus, self.holdout = self.tmp.name + "/corpus", self.tmp.name + "/holdout"
        self.ids = list(range(1, 17))
        for i in self.ids:
            text = made_up(i, 2010 + i, 6, extra=SECRET if i > 12 else "")
            Court.pages[f"/DokumentOriginal/Index/{i}"] = docx(text) if i % 2 else page(text)
        Court.pages["/robots.txt"] = b"User-agent: *\nDisallow: /private\n"
        law = "§ 34a\nodkaz\n§ 34b\nodkaz\n§ 34c\nodkaz\n§ 35\n" + "".join(
            f"§ 34{x}\n(1) Vymyšlené znění. {'Slova zákona. ' * 40}\n" for x in ("a", "b", "ba", "c")) + "§ 35\nkonec"
        law = ("Aktuální znění 01.08.2026 - 31.12.2026 (verze 1)\n" + law + "\nPřechodná ustanovení zavedena zákonem č. 1/2025 Sb. "
               "Čl. II\n1. Něco o výzkumu a vývoji podle § 34c.\n2. Něco jiného.")
        Court.pages["/cs/1992-586"] = page(law)
        self.seed()

    def seed(self, judikat=()):
        with open(self.tmp.name + "/seeds.json", "w") as f:
            json.dump({"nssoud_ids": self.ids, "zakonyprolidi_judikat": list(judikat)}, f)

    def run_it(self, *extra):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = collect.main(["--corpus", self.corpus, "--holdout", self.holdout, "--delay", "0", "--seeds",
                                 self.tmp.name + "/seeds.json", "--test-server",
                                 f"http://127.0.0.1:{self.srv.server_port}", *extra])
        return code, out.getvalue() + err.getvalue()

    def rulings(self, side):
        d = side + "/rulings"
        return sorted(int(n.split("-")[1][:-5]) for n in os.listdir(d) if n.endswith(".json")) if os.path.isdir(d) else []

    def test_newest_quarter_is_withheld_and_not_shown(self):
        code, said = self.run_it()
        self.assertEqual(code, 0, said)
        self.assertEqual(self.rulings(self.corpus), list(range(1, 13)))
        self.assertEqual(self.rulings(self.holdout), [13, 14, 15, 16])
        for word in (SECRET, "dismissed", "zamítá", "Afs", "2023", "2026"):
            self.assertNotIn(word, said)
        for root, _, names in os.walk(self.corpus):
            for n in names:
                with open(os.path.join(root, n), "rb") as f:
                    self.assertNotIn(SECRET.encode(), f.read(), n)
        with open(self.corpus + "/rulings/nssoud-1.json") as f:
            r = json.load(f)
        self.assertEqual((r["case"], r["decided_on"], r["outcome"], r["favours_taxpayer"], r["reasons"]),
                         ("1 Afs 1/2011", "2011-06-07", "complaint dismissed", False, None))
        with open(self.corpus + "/statute/586-1992-s34.txt") as f:
            law = f.read()
        self.assertEqual(law.count("(1) Vymyšlené znění."), 4)
        self.assertNotIn("konec", law)
        self.assertIn("in force 01.08.2026 - 31.12.2026", law)
        self.assertIn("zákonem č. 1/2025 Sb. Čl. II: 1. Něco o výzkumu a vývoji podle § 34c.", law)
        self.assertNotIn("Něco jiného", law)
        with open(self.corpus + "/cited.json") as f:
            self.assertEqual(json.load(f), {"99 Afs 1/2010": 12})

    def test_second_run_asks_nothing_again(self):
        self.run_it()
        Court.hits.clear()
        self.assertEqual(self.run_it()[0], 0)
        self.assertEqual(Court.hits, [])

    def test_resumes_and_does_not_split_early(self):
        code, said = self.run_it("--max", "5")
        self.assertEqual(code, 2)
        self.assertIn("not split yet", said)
        self.assertEqual(self.rulings(self.corpus), [])
        self.assertEqual(self.run_it()[0], 0)
        asked = [h for h in Court.hits if "Dokument" in h]
        self.assertEqual(len(asked), len(set(asked)))
        self.assertEqual(self.rulings(self.corpus), list(range(1, 13)))

    def test_later_additions_keep_the_date(self):
        self.run_it()
        with open(self.corpus + "/split.json") as f:
            before = f.read()
        self.ids += [20, 21]
        Court.pages["/DokumentOriginal/Index/20"] = page(made_up(20, 2012, 1))
        Court.pages["/DokumentOriginal/Index/21"] = page(made_up(21, 2030, 1))
        self.seed()
        self.assertEqual(self.run_it()[0], 0)
        with open(self.corpus + "/split.json") as f:
            self.assertEqual(f.read(), before)
        self.assertIn(20, self.rulings(self.corpus))
        self.assertIn(21, self.rulings(self.holdout))

    def test_what_is_not_a_dated_nss_rnd_ruling_stays_out(self):
        Court.pages["/DokumentOriginal/Index/1"] = page(made_up(1, 2011, 6).replace("výzkum", "něco"))
        Court.pages["/DokumentOriginal/Index/2"] = page(made_up(2, 2012, 6).replace("7. června", "7. dne"))
        Court.pages["/DokumentOriginal/Index/3"] = page("15 Af 19/2024 - 30\n" + made_up(3, 2013, 6))
        Court.pages["/DokumentOriginal/Index/4"] = b"\x00\x01"
        del Court.pages["/DokumentOriginal/Index/5"]
        Court.pages["/judikat/nsscr/6-afs-6-2016-30"] = page(made_up(6, 2016, 6))
        self.seed(["6-afs-6-2016-30"])
        self.run_it("--least", "3")
        with open(self.corpus + "/manifest.json") as f:
            s = json.load(f)["by_status"]
        # Ruling 2 has no signature date of its own, only the 2002 one it cites: undated, so withheld.
        self.assertEqual({k: s[k] for k in s if k != "read"},
                         {"irrelevant": 1, "undated": 1, "other court": 1, "unreadable": 1, "missing": 1,
                          "duplicate": 1})
        self.assertNotIn(2, self.rulings(self.corpus))

    def test_robots_and_refusals_stop_it(self):
        Court.pages["/robots.txt"] = b"User-agent: *\nDisallow: /DokumentOriginal\n"
        self.run_it()
        self.assertFalse([h for h in Court.hits if "Dokument" in h])
        with open(self.corpus + "/manifest.json") as f:
            self.assertEqual(json.load(f)["by_status"], {"forbidden": 16})

    def test_403_stops_at_once(self):
        Court.fail["/DokumentOriginal/Index/1"] = 403
        code, said = self.run_it()
        self.assertEqual(code, 2)
        self.assertEqual(sum("Dokument" in h for h in Court.hits), 1)
        self.assertIn("403", said)

    def test_slow_down_is_waited_out_once(self):
        answers = iter([429])
        Court.fail["/DokumentOriginal/Index/1"] = lambda: next(answers, None)
        self.assertEqual(self.run_it()[0], 0)

    def test_server_error_is_retried_next_run(self):
        Court.fail["/DokumentOriginal/Index/1"] = 500
        code, said = self.run_it()
        self.assertEqual(code, 2)
        self.assertIn("not split yet", said)
        Court.fail.clear()
        self.assertEqual(self.run_it()[0], 0)

    def test_holdout_may_not_sit_in_the_corpus(self):
        with self.assertRaises(SystemExit):
            self.run_it("--holdout", self.corpus + "/x")


class Reading(unittest.TestCase):
    def test_outcomes(self):
        for verdict, who, want in (
            ("Kasační stížnost se zamítá.", "žalobce", ("complaint dismissed", "taxpayer", False)),
            ("Rozsudek Krajského soudu se zrušuje a věc se mu vrací k dalšímu řízení.", "žalobkyně",
             ("quashed", "taxpayer", True)),
            ("Rozsudek Krajského soudu se zrušuje.", "žalovaného", ("quashed", "tax authority", False)),
            ("Kasační stížnost s e z a m í t á .", "žalobkyně", ("complaint dismissed", "taxpayer", False)),
            ("Rozsudek Krajského soudu v Brně s e z r u š u j e .", "žalobkyně", ("quashed", "taxpayer", True)),
            ("Rozsudek Městského soudu, č. j. 9 Af 1/2022 - 72, s e r u š í a věc s e v r a c í .", "žalovaného",
             ("quashed", "tax authority", False)),
            ("Kasační stížnost se odmítá.", "žalovaného", ("complaint rejected unheard", "tax authority", True)),
        ):
            self.assertEqual(ruling.outcome(made_up(1, 2020, 1, verdict, who)), want)

    def test_no_verdict_is_unknown(self):
        self.assertEqual(ruling.outcome("text bez výroku"), (None, None, None))


if __name__ == "__main__":
    unittest.main()
