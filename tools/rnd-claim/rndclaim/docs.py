"""Drafts: Czech project documentation (section 34c) with English beside it, and a German
work-time record. A blank the company hasn't filled is printed as a blank."""

import re

from . import NOTICE
from .files import fingerprint, write, write_csv
from .ledger import CZECH_ONLY, UNMAPPED, who

GAP_CS, GAP_EN = "**[DOPLNÍ FIRMA]**", "[company to fill in]"


def v(x, gap=GAP_CS):
    return gap if x in (None, "", [], {}) else str(x)


def czech(case, p, entries, hours, today):
    mine = [e for e in entries if e["project"] == p["id"]]
    filed, c = case.filed_on(p["id"]), case.data["company"]
    out = []

    def part(ref, cs, en, *lines):
        out.append(f"## {cs}\n*{en}*" + (f" · § 34c odst. 1 písm. {ref}) ZDP" if ref else ""))
        out.extend(lines)

    out.append(f"# Projektová dokumentace projektu výzkumu a vývoje: NÁVRH\n*R&D project documentation: DRAFT*\n\n"
               f"> **{NOTICE['cs']}**\n> *{NOTICE['en']}*\n\n"
               f"Vygenerováno {today.isoformat()} z podkladů `case.json` a `evidence.jsonl`. Místa označené "
               f"{GAP_CS} nástroj nevyplňuje, protože je z podkladů nezná. Písmena odpovídají § 34c odst. 1 "
               "zákona č. 586/1992 Sb. ve znění zobrazeném na zakonyprolidi.cz 25. 12. 2026.\n"
               f"*Generated from the case file and the ledger. The tool leaves {GAP_EN} wherever it doesn't know. "
               "The letters follow section 34c(1) as shown on zakonyprolidi.cz on 25 December 2026; an earlier tax "
               "period may fall under an earlier wording.*")
    part("", "Název projektu", "Project name", f"- {v(p['name_cs'])}", f"- *{v(p['name_en'], GAP_EN)}*",
         "", "Musí se shodovat s názvem v oznámení podle § 34ba. *Must match the name in the notification.*")
    part("", "Činnost ve výzkumu a vývoji", "The R&D activity, defined under the R&D Support Act (130/2002), s. 34c(1)",
         f"- {v(p['activity_cs'])}", f"- *{v(p['activity_en'], GAP_EN)}*")
    part("a", "Poplatník", "Taxpayer", f"- Název / *name*: {v(c['name'])}", f"- Sídlo / *seat*: {v(c['seat'])}",
         f"- DIČ / *tax ID*: {v(c['tax_id'])}")
    part("", "Oznámení správci daně", "Notification to the tax office (s. 34ba)",
         f"- Podáno / *filed*: {v(p['notification']['filed_on'])}",
         f"- Doklad / *proof*: {v(p['notification']['proof'])}",
         "", "Výdaje vynaložené před tímto dnem nástroj nikdy nezapočítává. "
         "*Costs incurred before that day are never counted.*")
    part("b", "Doba řešení projektu", "Project period",
         f"- Zahájení / *start*: {v(p['start'])}", f"- Ukončení / *end*: {v(p['end'])}")
    goals = []
    for n, g in enumerate(p["goals"], 1):
        goals += [f"### Cíl {n} / *Goal {n}*", f"- {v(g.get('goal_cs'))}", f"- *{v(g.get('goal_en'), GAP_EN)}*",
                  f"- Výchozí stav / *starting state*: {v(g.get('baseline_cs') or g.get('baseline_en'))}",
                  f"- Jak se pozná splnění / *how it is assessed*: {v(g.get('measure'))}",
                  f"- Do kdy / *by*: {v(g.get('by'))}"]
    part("c", "Cíle projektu", "Goals: achievable during the project, assessable after it",
         *(goals or [f"- {GAP_CS} *{GAP_EN}*",
                     "", "Nástroj cíle nenavrhuje: cíl sepsaný zpětně podle hotové práce by byl antedatovaný. "
                         "*The tool proposes no goals: a goal written afterwards to fit finished work is backdated.*"]))
    part("", "Novost a nejistota", "What is new, and what nobody knew how to do at the start",
         f"- Novost: {v(p['novelty_cs'])}", f"- *Novelty: {v(p['novelty_en'], GAP_EN)}*",
         f"- Výzkumná nebo technická nejistota: {v(p['uncertainty_cs'])}",
         f"- *Research or technical uncertainty: {v(p['uncertainty_en'], GAP_EN)}*")
    costs = p["expected_costs"] if isinstance(p["expected_costs"], dict) else {}
    part("d", "Předpokládané výdaje", "Expected costs, by year from the year of notification, and in total",
         *[f"- {y}: {v(a)} {case.data['currency']}" for y, a in sorted(costs.items())] or [f"- {GAP_CS}"],
         f"- Celkem / *total*: {v(p['expected_total'])}")
    experts = [f"- {v(x.get('name'))}, od / *from* {v(x.get('from'))}" for x in p["experts"]]
    part("e", "Osoby, které projekt odborně zajišťují", "People professionally responsible for the project",
         *(experts or [f"- {GAP_CS}"]))
    seen = sorted({who(e) for e in mine if not e.get("bot")})
    if seen:
        names = [(case.person(s) or {}).get("name") or s for s in seen]
        out.append("V podkladech se objevují / *appearing in the evidence*: " + ", ".join(
            n.replace(UNMAPPED, "nepřiřazeno / unmapped: ") for n in names))
    k = p["control"]
    part("f", "Způsob kontroly a hodnocení", "How progress and results are checked and assessed",
         f"- Kdo / *who*: {v(k['who'])}", f"- Jak často / *how often*: {v(k['how_often'])}",
         f"- Kritéria: {v(k['criteria_cs'])}", f"- *Criteria: {v(k['criteria_en'], GAP_EN)}*",
         f"- Záznam / *record kept*: {v(k['record'])}")
    a = p["approval"]
    part("g", "Den schválení", "Approval date", f"- {v(a['approved_on'])}",
         f"- Lhůta pro podání přiznání / *tax return deadline*: {v(case.data['tax_period']['return_deadline'])}")
    part("h", "Schvalující osoba", "Approved by", f"- Jméno / *name*: {v(a['approved_by'])}",
         f"- Oprávnění jednat za poplatníka / *authority to act for the taxpayer* (§ 34c odst. 3): {v(a['authority'])}",
         "- Podpis / *signature*: ______________________")

    changes = [f"- {v(x.get('on'))}: {v(x.get('what_cs') or x.get('what_en'))}" for x in p["changes"]]
    part("", "Změny po schválení", "Changes after approval; the name and the goals can't change (s. 34c(4))",
         *(changes or ["- žádné nezapsány / *none recorded*"]))

    prompts, commits = ([e for e in mine if e["kind"] == t] for t in ("prompt", "commit"))
    part("", "Příloha: co podklady skutečně ukazují", "Annex: what the evidence actually shows")
    if mine:
        early = [e for e in mine if e["before_notification"]]
        out += [f"- Období / *span*: {mine[0]['day']} – {mine[-1]['day']}",
                f"- Zadání agentovi (okamžik, ne doba práce) / *prompts (a moment, not time worked)*: {len(prompts)}",
                f"- Commity / *commits*: {len(commits)}, z toho podle názvu spíše údržba / *whose subject suggests "
                f"upkeep*: {sum(e['upkeep_hint'] for e in commits)}",
                "- Před oznámením / *before the notification*: " + (str(len(early)) if filed else
                                                                    "nelze určit, datum chybí / *unknown, no date*"),
                "", "| Měsíc / month | prompts | commits |", "|---|---|---|"]
        for m in sorted({e["day"][:7] for e in mine}):
            out.append(f"| {m} | {sum(e['day'][:7] == m for e in prompts)} | {sum(e['day'][:7] == m for e in commits)} |")
    else:
        out.append("- žádné / *none*")
    ok = [r for r in hours if r["project"] == p["id"] and r["counted"]]
    out.append(f"\nHodiny potvrzené lidmi / *hours confirmed by people*: "
               + (str(sum(r["h"] for r in ok)) if ok else "žádné / *none*"))
    out.append(f"\nOtisk názvu a cílů / *fingerprint of name and goals*: `{fingerprint(p)[:16]}`")
    text = re.sub(r"\n+(?=- |\|)", "\n", "\n\n".join(out)).replace("\n| Měsíc", "\n\n| Měsíc")
    write(case.path("out", f"projektova-dokumentace-{p['id']}.md"), re.sub(r"\n{3,}", "\n\n", text) + "\n")


DE = ["Datum", "FuE-Stunden", "Tätigkeit", "Nachweis", "Bestätigt von", "Bestätigt am", "Gegengezeichnet von",
      "Status"]


def german(case, p, hours):
    """One sheet per person and project, plus the project record."""
    g = p["germany"]
    mine = [r for r in hours if r["project"] == p["id"]]
    gap = "**[AUSZUFÜLLEN]**"
    out = [f"# Forschungszulage: Vorhaben- und Stundenaufzeichnung (ENTWURF)\n\n> **{NOTICE['de']}**",
           "Stunden stammen ausschließlich aus Angaben der Beschäftigten. Zeitpunkte von Prompts und Commits "
           "belegen nur, dass zu diesem Zeitpunkt etwas geschah, nicht wie lange gearbeitet wurde. Die Mindestangaben "
           "folgen Suchergebnissen zum BMF-Schreiben vom 27.10.2026 (Rn. 124) und sind am Original zu prüfen.",
           "## Vorhaben",
           "\n".join([f"- Kurzbezeichnung des FuE-Vorhabens: {v(g['short_name'], gap)}",
                      f"- Vorhabens-ID laut BSFZ-Bescheinigung: {v(g['bsfz_id'], gap)}",
                      f"- Beginn: {v(p['start'], gap)} · Ende: {v(p['end'], gap)}",
                      f"- Wirtschaftsjahr: {v(case.data['tax_period']['start'], gap)} bis "
                      f"{v(case.data['tax_period']['end'], gap)}",
                      f"- Auftragsforschung für Dritte: {v(p['ordered_by_customer'], gap)}",
                      f"- Andere Förderung derselben Kosten: {v(p['public_funding'], gap)}"]),
           "## Stunden je Person"]
    for person in sorted({r["person"] for r in mine}):
        who_, rows = case.person(person), []
        for r in (x for x in mine if x["person"] == person):
            left = [w for w in r["why"] if not w.startswith(CZECH_ONLY)]
            rows.append({"Datum": r["day"], "FuE-Stunden": r["h"], "Tätigkeit": r["note"], "Nachweis": r["evidence"]
                         or r["other_source"], "Bestätigt von": r["confirmed_by"], "Bestätigt am": r["confirmed_on"],
                         "Gegengezeichnet von": r["countersigned_by"],
                         "Status": "offen" if left else "bestätigt"})
        done = [r for r in rows if r["Status"] == "bestätigt"]
        name = (who_ or {}).get("name") or gap + (f" ({person})" if who_ is None else "")
        out.append(f"### {name}\n- FuE-Tätigkeit: {v((who_ or {}).get('activity_de'), gap)}\n"
                   f"- Tage mit Nachweis: {len(rows)} · bestätigt: {len(done)}\n"
                   f"- Bestätigte FuE-Stunden: {sum(r['FuE-Stunden'] for r in done) if done else 'keine'}\n"
                   + ("- Tabelle: `stundennachweis-" + p["id"] + f"-{person}.csv`\n\nUnterschrift: ______________________"
                      if who_ else "- Kein Stundenzettel, solange die Person nicht benannt ist."))
        if who_:
            write_csv(case.path("out", f"stundennachweis-{p['id']}-{person}.csv"), DE, rows, "de")
    if not mine:
        out.append("Keine Einträge.")
    write(case.path("out", f"forschungszulage-{p['id']}.md"), "\n\n".join(out) + "\n")


