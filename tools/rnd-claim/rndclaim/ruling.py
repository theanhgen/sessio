"""Read one court document: its text, case number, decision date and outcome.

Everything here is a mechanical guess over the text (`"read_by": "machine"`). A person or a
model still has to read a ruling before the tool may quote it or rely on its reasons."""

import datetime as dt
import html.parser
import io
import re
import shutil
import subprocess
import zipfile

MONTHS = {m: n for n, m in enumerate(
    "ledna února března dubna května června července srpna září října listopadu prosince".split(), 1)}
_DATE = re.compile(r"(?:V\s+Brně(?:\s+dne)?|Brno,?(?:\s+dne)?)\s+(\d{1,2})\.\s*(" + "|".join(MONTHS) + r")\s+(\d{4})", re.I)
_CASE = re.compile(r"\b(\d{1,3})\s*Afs\s+(\d+)\s*/\s*(20\d\d)")

# Words that point at a reason. They only sort the reading pile; they are not the court's reason.
TOPICS = {
    "goals": r"cíl\w* projektu",
    "control_method": r"způsob\w* kontroly",
    "formal_requirements": r"(formální\w* náležitost\w*|náležitost\w* projektu)",
    "experts_named": r"(řešitel\w*|odborně zajiš\w*)",
    "separate_records": r"odděl\w+ (?:účetní )?evidenc\w*",
    "working_time": r"(odpracovan\w+ (?:hodin\w*|dob\w*)|výkaz\w* práce)",
    "payroll": r"mzdov\w+ (?:list\w*|náklad\w*)",
    "novelty_uncertainty": r"(ocenitelný prvek novosti|(?:výzkumn\w+|technick\w+) nejistot\w*)",
    "notification": r"oznámení o záměru",
    "approval": r"schválen\w* (?:projekt\w*|dokumentac\w*)",
    "services": r"(nehmotn\w+ výsledk\w+|na zakázku)",
}


class NoReader(Exception):
    """The document is fine; this machine lacks what it takes to read it."""


class _Text(html.parser.HTMLParser):
    BLOCK = {"p", "div", "br", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "table", "section"}

    def __init__(self):
        super().__init__()
        self.out, self.mute = [], 0

    def handle_starttag(self, tag, attrs):
        self.mute += tag in ("script", "style")
        if tag in self.BLOCK:
            self.out.append("\n")

    def handle_endtag(self, tag):
        self.mute -= tag in ("script", "style") and self.mute > 0
        if tag in self.BLOCK:
            self.out.append("\n")

    def handle_data(self, data):
        if not self.mute:
            self.out.append(data)


def html_text(raw):
    m = re.search(rb"charset=[\"']?([\w-]+)", raw[:4096])
    try:
        page = raw.decode(m.group(1).decode() if m else "utf-8", "replace")
    except LookupError:
        page = raw.decode("utf-8", "replace")
    p = _Text()
    p.feed(page)
    return "".join(p.out)


def to_text(raw):
    """(text, format). Goes by the bytes: servers mislabel downloads."""
    if raw[:5] == b"%PDF-":
        if shutil.which("pdftotext"):
            r = subprocess.run(["pdftotext", "-layout", "-enc", "UTF-8", "-", "-"], input=raw, capture_output=True)
            return tidy(r.stdout.decode("utf-8", "replace")), "pdf"
        try:
            import pypdf
        except ImportError:
            raise NoReader("PDFs need `pdftotext` (apt-get install poppler-utils) or `pip install pypdf`") from None
        return tidy("\n".join(p.extract_text() or "" for p in pypdf.PdfReader(io.BytesIO(raw)).pages)), "pdf"
    if raw[:4] == b"PK\x03\x04":
        try:
            xml = zipfile.ZipFile(io.BytesIO(raw)).read("word/document.xml").decode("utf-8", "replace")
        except (KeyError, zipfile.BadZipFile):
            return "", "unknown zip"
        return tidy(re.sub(r"<[^>]+>", "", re.sub(r"</w:p>|<w:br/>", "\n", xml))), "docx"
    if re.search(rb"<(?:!doctype|html|body|div|p)\b", raw[:4096], re.I):
        return tidy(html_text(raw)), "html"
    return "", "unknown"


def tidy(s):
    s = re.sub(r"[ \t\u00a0]+", " ", s.replace("\r", ""))
    return re.sub(r"\n\s*\n+", "\n\n", s).strip()


def case_number(text):
    """The document's own number is the first; later ones are citations. A regional court's
    ruling (`Af`) sits in the same database and cites `Afs` ones, so it must not pass as one."""
    m = re.search(r"\b(\d{1,3})\s*(Afs?)\s+(\d+)\s*/\s*(20\d\d)", text)
    return f"{m.group(1)} Afs {m.group(3)}/{m.group(4)}" if m and m.group(2) == "Afs" else None


def cited(text):
    return {f"{a} Afs {b}/{c}" for a, b, c in _CASE.findall(text)}


def decided_on(text):
    """The signature line, which is the last such date; earlier ones belong to other rulings.

    None when that date is older than the case itself: it is then a cited ruling's, and taking it
    would put a new ruling among the old ones, in the open."""
    hits = _DATE.findall(text)
    if not hits:
        return None
    d, m, y = hits[-1]
    case = case_number(text)
    if case and int(y) < int(case[-4:]):
        return None
    try:
        return dt.date(int(y), MONTHS[m.lower()], int(d)).isoformat()
    except ValueError:
        return None


def outcome(text):
    """(what the court did, who complained, whether that favours the taxpayer at this stage)."""
    flat = re.sub(r"\s+", " ", text)
    m = re.search(r"t\s*a\s*k\s*t\s*o\s*:(.*?)O\s*d\s*ů\s*v\s*o\s*d\s*n\s*ě\s*n\s*í", flat, re.I)
    # The court letter-spaces its verdict ("s e z a m í t á"), so look at it without any spaces.
    said = re.sub(r"\s+", "", m.group(1)) if m else ""
    if re.search(r"zrušuj[ei]|seruší", said):
        did = "quashed"
    elif re.search(r"stížnost[^.]{0,120}?zamít", said):
        did = "complaint dismissed"
    elif re.search(r"stížnost[^.]{0,120}?odmít", said):
        did = "complaint rejected unheard"
    else:
        did = None
    who = re.search(r"kasační\w* stížnost\w* (žalob\w+|žalovan\w+)", flat[:m.start()] if m else "", re.I)
    side = None if not who else ("taxpayer" if who.group(1).lower().startswith("žalob") else "tax authority")
    good = None if did is None or side is None else (did == "quashed") == (side == "taxpayer")
    return did, side, good


def about_rnd(text):
    low = text.lower()
    return "výzkum" in low and "vývoj" in low and "odpoč" in low and "34" in low


def describe(text):
    did, side, good = outcome(text)
    return {"case": case_number(text), "decided_on": decided_on(text), "outcome": did, "complainant": side,
            "favours_taxpayer": good, "reasons": None,
            "topics_mentioned": sorted(k for k, rx in TOPICS.items() if re.search(rx, text, re.I)),
            "read_by": "machine"}
