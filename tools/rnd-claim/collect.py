#!/usr/bin/env python3
"""Collect the court rulings and the statute the inspector relies on, politely, into a corpus.

    python3 tools/rnd-claim/collect.py

One request at a time, a pause between them, robots.txt obeyed, nothing fetched twice. Stop it
whenever you like and run it again: it goes on where it was. When every document has been tried
it splits them by decision date: the older three quarters go to corpus/, the newest quarter to
corpus-holdout/. The split date is then fixed for good. It prints counts only, never a case, a
date or an outcome from the newest quarter. Everything collected is evidence for a qualified
tax adviser to review, not tax advice."""

import argparse
import email.utils
import json
import os
import random
import re
import shutil
import ssl
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import urllib.robotparser

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

from rndclaim import NOTICE, ruling  # noqa: E402

AGENT = "rnd-claim-collector/0.1 (slow, single-connection research reader)"
COURT = "https://vyhledavac.nssoud.cz"
LAWS = "https://www.zakonyprolidi.cz"
MAX_BYTES = 40 * 1024 * 1024
GIVE_UP_AFTER = 3
DONE = {"read", "irrelevant", "duplicate", "other court", "missing", "forbidden", "undated", "unreadable", "gave up"}


class Stop(Exception):
    """Nothing more should be asked of this server, or of any."""


def read_json(path, default):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except FileNotFoundError:
        return default


def write_bytes(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path + ".tmp", "wb") as f:
        f.write(data)
    os.replace(path + ".tmp", path)


def write_json(path, value):
    write_bytes(path, (json.dumps(value, ensure_ascii=False, indent=1, sort_keys=True) + "\n").encode())


class Web:
    def __init__(self, delay, allow_http=False):
        self.delay, self.last, self.robots, self.asked = delay, 0.0, {}, 0
        self.allow_http = allow_http

    def _get(self, url):
        wait = self.last + self.delay * random.uniform(1.0, 1.3) - time.monotonic()
        if wait > 0:
            time.sleep(wait)
        self.asked += 1
        try:
            req = urllib.request.Request(url, headers={"User-Agent": AGENT, "Accept-Language": "cs"})
            with urllib.request.urlopen(req, timeout=60) as r:
                if urllib.parse.urlsplit(r.url).netloc != urllib.parse.urlsplit(url).netloc:
                    raise Stop(f"{url} redirected to another host")
                data = r.read(MAX_BYTES + 1)
                if len(data) > MAX_BYTES:
                    raise OSError("document larger than 40 MB")
                return data
        finally:
            self.last = time.monotonic()

    def _allowed(self, url):
        parts = urllib.parse.urlsplit(url)
        if parts.scheme != "https" and not self.allow_http:
            raise Stop(f"not https: {url}")
        base = f"{parts.scheme}://{parts.netloc}"
        if base not in self.robots:
            rp = urllib.robotparser.RobotFileParser()
            try:
                rp.parse(self._get(base + "/robots.txt").decode("utf-8", "replace").splitlines())
            except urllib.error.HTTPError as e:
                if e.code not in (404, 410):
                    raise Stop(f"{parts.netloc} answered {e.code} for robots.txt; not going further") from None
                rp.parse([])
            except (urllib.error.URLError, OSError) as e:
                raise Stop(_unreachable(parts.netloc, e)) from None
            pause = rp.crawl_delay(AGENT)
            if pause:
                self.delay = max(self.delay, float(pause))
            self.robots[base] = rp
        return self.robots[base].can_fetch(AGENT, url)

    def fetch(self, url):
        """(status, bytes): ok, forbidden (robots.txt), missing or failed. Raises Stop when told to."""
        if not self._allowed(url):
            return "forbidden", None
        host = urllib.parse.urlsplit(url).netloc
        for attempt in (1, 2):
            try:
                return "ok", self._get(url)
            except urllib.error.HTTPError as e:
                if e.code in (404, 410):
                    return "missing", None
                if e.code in (401, 403, 407):
                    raise Stop(f"{host} answered {e.code}; it does not want this. Stopping") from None
                if e.code in (429, 503):
                    pause = _retry_after(e.headers.get("Retry-After"))
                    if attempt == 2 or pause is None or pause > 120:
                        raise Stop(f"{host} asked to slow down ({e.code}). Try again later") from None
                    time.sleep(pause)
            except (urllib.error.URLError, OSError) as e:
                if _is_policy(e):
                    raise Stop(_unreachable(host, e)) from None
        return "failed", None


def _is_policy(e):
    reason = getattr(e, "reason", e)
    return "Tunnel connection failed" in str(reason) or isinstance(reason, ssl.SSLCertVerificationError)


def _unreachable(host, e):
    return f"can't reach {host} from this machine: {getattr(e, 'reason', e)}. Its network settings must allow {host}"


def _retry_after(v):
    if not v:
        return 30
    if v.isdigit():
        return int(v)
    try:
        return max(0, email.utils.parsedate_to_datetime(v).timestamp() - time.time())
    except (TypeError, ValueError):
        return None


def seeds(path, extra):
    s = read_json(path, None)
    if s is None:
        raise SystemExit(f"no seed list at {path}")
    docs = {f"nssoud-{i}": f"{COURT}/DokumentOriginal/Index/{i}" for i in s["nssoud_ids"]}
    docs.update({"zpl-" + p: f"{LAWS}/judikat/nsscr/{p}" for p in s["zakonyprolidi_judikat"]})
    for f in extra:
        with open(f, encoding="utf-8", errors="replace") as fh:
            for i in re.findall(r"Dokument\w*/Index/(\d+)", fh.read()):
                docs[f"nssoud-{i}"] = f"{COURT}/DokumentOriginal/Index/{i}"
    return docs


class Corpus:
    """`open` is what builders may read. `shut` receives every download first, so a document
    nobody has dated yet is never lying in the open."""

    def __init__(self, folder, holdout):
        self.open, self.shut = os.path.abspath(folder), os.path.abspath(holdout)
        if os.path.commonpath([self.open, self.shut]) in (self.open, self.shut):
            raise SystemExit("the holdout must be a separate folder, not inside the corpus")
        self.state_path = os.path.join(self.shut, "state.json")
        self.state = read_json(self.state_path, {})
        self.split_path = os.path.join(self.open, "split.json")

    def save(self):
        write_json(self.state_path, self.state)

    def p(self, side, key, ext):
        return os.path.join(side, "raw" if ext == "raw" else "rulings", f"{key}.{ext}")

    def done(self, key):
        return (os.path.exists(self.p(self.open, key, "json"))
                or self.state.get(key, {}).get("status") in DONE)

    def take(self, key, url, web):
        """Fetch (or reuse the cached bytes of) one document and note what it is."""
        raw_path = self.p(self.shut, key, "raw")
        st = self.state.setdefault(key, {"url": url, "tries": 0})
        if os.path.exists(raw_path):
            with open(raw_path, "rb") as f:
                raw = f.read()
        else:
            st["tries"] += 1
            status, raw = web.fetch(url)
            if raw is None:
                st["status"] = "gave up" if status == "failed" and st["tries"] >= GIVE_UP_AFTER else status
                self.save()
                return
            write_bytes(raw_path, raw)
            st["fetched_at"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
        self.save()  # the bytes are safe now, whatever reading them brings
        text, form = ruling.to_text(raw)
        st["format"] = form
        d = ruling.describe(text)
        if len(text) < 500:
            st["status"] = "unreadable"
        elif not d["case"]:
            st["status"] = "other court"
        elif not ruling.about_rnd(text):
            st["status"] = "irrelevant"
        elif d["case"] in self.cases(but=key):
            st["status"] = "duplicate"
        else:
            st["status"] = "read" if d["decided_on"] else "undated"
            d.update({"id": key, "url": url, "fetched_at": st.get("fetched_at"), "notice": NOTICE["en"]})
            st.update({"case": d["case"], "decided_on": d["decided_on"]})
            write_bytes(self.p(self.shut, key, "txt"), text.encode())
            write_json(self.p(self.shut, key, "json"), d)
        self.save()

    def cases(self, but=None):
        have = {v["case"] for k, v in self.state.items() if k != but and v.get("case")}
        folder = os.path.join(self.open, "rulings")
        for n in os.listdir(folder) if os.path.isdir(folder) else []:
            if n.endswith(".json") and n != f"{but}.json":
                have.add(read_json(os.path.join(folder, n), {}).get("case"))
        return have

    def split(self, share, least):
        """Fix the date once, then release what was decided before it."""
        dated = sorted(v["decided_on"] for v in self.state.values() if v.get("status") == "read")
        rule = read_json(self.split_path, None)
        if rule is None:
            if len(dated) < least:
                return None
            # The document at this index opens the newest share. Rulings of the same day stay together, shut.
            cut = dated[len(dated) - max(1, -(-len(dated) * share // 100))]
            rule = {"holdout_from": cut, "share_percent": share, "dated_rulings_at_split": len(dated),
                    "about": "Rulings decided on or after holdout_from are withheld from whoever builds the "
                             "inspector. Fixed at the first split; later runs keep it."}
            write_json(self.split_path, rule)
        for key, v in self.state.items():
            if v.get("status") == "read" and v["decided_on"] < rule["holdout_from"]:
                for ext in ("txt", "json", "raw"):
                    src, dst = self.p(self.shut, key, ext), self.p(self.open, key, ext)
                    if os.path.exists(src):
                        os.makedirs(os.path.dirname(dst), exist_ok=True)
                        shutil.move(src, dst)
        return rule

    def cited(self):
        """Rulings the open ones cite and we don't have: the next seeds to look for."""
        folder, seen = os.path.join(self.open, "rulings"), {}
        for n in sorted(os.listdir(folder)) if os.path.isdir(folder) else []:
            if n.endswith(".txt"):
                with open(os.path.join(folder, n), encoding="utf-8") as f:
                    for c in ruling.cited(f.read()):
                        seen[c] = seen.get(c, 0) + 1
        have = self.cases()
        return {c: n for c, n in sorted(seen.items(), key=lambda x: (-x[1], x[0])) if c not in have}


def statute(web, url, folder):
    """Section 34, sections 34a to 34e and their transitional rules, as the site shows them today."""
    path = os.path.join(folder, "statute", "586-1992-s34.txt")
    if os.path.exists(path):
        return "already here"
    status, raw = web.fetch(url)
    if raw is None:
        return status
    text = ruling.tidy(ruling.html_text(raw))
    parts = {}
    # A contents list repeats the headings, so keep the longest text found under each.
    for m in re.finditer(r"^ ?§ ?(34(?:[a-e][a-z]?)?)\b(.*?)(?=^ ?§ ?\d+[a-z]*\b|\Z)", text, re.M | re.S):
        if len(m.group(0)) > len(parts.get(m.group(1), "")):
            parts[m.group(1)] = m.group(0)
    if len(parts.get("34c", "")) < 300:
        write_bytes(os.path.join(folder, "statute", "586-1992-page.txt"), text.encode())
        return "fetched, but section 34c was not found; the page text is in statute/586-1992-page.txt"
    law, rules = "", []
    for p in text.split("\n\n"):
        m = re.search(r"Přechodná ustanovení zavedena (zákonem č\. \S+ Sb\.[^\n]*)", p)
        law = m.group(1).strip() if m else law
        if law and not m and re.search(r"§ 34[a-e]?\b.*výzkum|výzkum.*§ 34[a-e]?\b|§ 34[a-e]", p, re.S):
            rules.append(f"{law}: {p.strip()}")
    if rules:
        parts["transitional"] = "§ transitional\n\n" + "\n\n".join(rules)
    version = re.search(r"Aktuální znění ([\d.]+ - [\d.]+)?", text)
    shown = version.group(1) if version and version.group(1) else "not stated"
    head = f"# Act 586/1992, sections 34 to 34e, wording in force {shown}, from {url}, fetched {time.strftime('%Y-%m-%d')}\n# {NOTICE['en']}\n\n"
    write_bytes(path, (head + "\n\n".join(parts[k].strip() for k in sorted(parts))).encode())
    return f"{len(parts)} parts"


def main(argv=None):
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--corpus", default=os.path.join(HERE, "corpus"), help="where the older rulings go")
    a.add_argument("--holdout", default=os.path.join(HERE, "corpus-holdout"), help="where the newest quarter goes")
    a.add_argument("--seeds", default=os.path.join(HERE, "corpus", "seeds.json"))
    a.add_argument("--ids-from", action="append", default=[], metavar="FILE",
                   help="also take document numbers from a saved court search page or a list of links")
    a.add_argument("--delay", type=float, default=5.0, help="seconds between requests (default 5)")
    a.add_argument("--max", type=int, default=0, help="stop after this many documents (0: all)")
    a.add_argument("--share", type=int, default=25, help="percent withheld (default 25)")
    a.add_argument("--least", type=int, default=12, help="don't split fewer dated rulings than this")
    a.add_argument("--split-anyway", action="store_true", help="split although some documents still failed")
    a.add_argument("--no-statute", action="store_true")
    a.add_argument("--test-server", help=argparse.SUPPRESS)
    o = a.parse_args(argv)
    if not 0 < o.share < 100 or o.delay < 0 or (o.delay < 2 and not o.test_server):
        a.error("--share is 1 to 99 and --delay at least 2")

    docs, law = seeds(o.seeds, o.ids_from), f"{LAWS}/cs/1992-586"
    if o.test_server:
        docs = {k: u.replace(COURT, o.test_server).replace(LAWS, o.test_server) for k, u in docs.items()}
        law = law.replace(LAWS, o.test_server)
    c, web, stopped = Corpus(o.corpus, o.holdout), Web(o.delay, bool(o.test_server)), []
    todo = [k for k in docs if not c.done(k)]
    todo.sort(key=lambda k: 0 if k.startswith("nssoud-") else 1)  # the court's own copy wins over a mirror
    if o.max:
        todo = todo[:o.max]
    print(f"{len(docs)} documents listed, {len(docs) - sum(not c.done(k) for k in docs)} already handled, "
          f"{len(todo)} to do, about {len(todo) * o.delay / 60:.0f} minutes")
    refused, law_status = set(), "skipped"
    if not o.no_statute:
        try:
            law_status = statute(web, law, c.open)
        except Stop as e:
            stopped.append(str(e))
            refused.add(urllib.parse.urlsplit(law).netloc)
            law_status = "not fetched"
    for n, key in enumerate(todo, 1):
        host = urllib.parse.urlsplit(docs[key]).netloc
        if host in refused:
            continue
        try:
            c.take(key, docs[key], web)
        except ruling.NoReader as e:
            stopped.append(str(e))
            break
        except Stop as e:
            stopped.append(str(e))
            refused.add(host)
        if n % 10 == 0:
            print(f"  {n}/{len(todo)}", flush=True)

    left = sum(not c.done(k) for k in docs)
    frozen = os.path.exists(c.split_path)
    rule = c.split(o.share, o.least) if frozen or left == 0 or o.split_anyway else None
    counts = {}
    for k in docs:
        s = c.state.get(k, {}).get("status") or ("read" if c.done(k) else "not fetched")
        counts[s] = counts.get(s, 0) + 1
    folder = os.path.join(c.open, "rulings")
    opened = sum(n.endswith(".json") for n in os.listdir(folder)) if os.path.isdir(folder) else 0
    held = sum(v.get("status") == "read" and os.path.exists(c.p(c.shut, k, "json")) for k, v in c.state.items())
    write_json(os.path.join(c.open, "manifest.json"), {
        "notice": NOTICE["en"], "listed": len(docs), "by_status": counts, "open": opened, "withheld": held,
        "left_to_fetch": left, "split_done": rule is not None, "statute": law_status,
        "coverage": "Seeds come from web search hits, not from a full court search, so rulings are missing. "
                    "Only disputes reach a court: nothing here says how likely an audit is."})
    write_json(os.path.join(c.open, "cited.json"), c.cited())
    print("documents: " + ", ".join(f"{n} {s}" for s, n in sorted(counts.items())))
    print(f"statute: {law_status}")
    if rule:
        print(f"split done: {opened} older rulings in {c.open}, {held} newest withheld in {c.shut}")
        print("Don't open the withheld folder and don't commit it to the branch the inspector is built on.")
    elif left:
        print(f"not split yet: {left} documents still to fetch. Run the same command again, "
              "or add --split-anyway if a site keeps refusing.")
    else:
        print(f"not split: fewer than {o.least} dated rulings. All {held} stay withheld in {c.shut}")
    for s in dict.fromkeys(stopped):
        print(f"stopped: {s}", file=sys.stderr)
    return 2 if stopped or left else 0


if __name__ == "__main__":
    sys.exit(main())
