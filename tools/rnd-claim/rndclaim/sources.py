"""Facts, each with its source: when somebody prompted, when somebody committed. Never hours."""

import datetime as dt
import json
import re
import subprocess

from .files import CaseError, sha

# Conventional-commit types that are usually upkeep. A hint for the person deciding, never a verdict.
UPKEEP = {"release", "docs", "chore", "ci", "style", "site", "brand", "build", "deps", "test"}


def _run(cmd):
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    except OSError as e:
        raise CaseError(f"can't run {cmd[0]}: {e.strerror}") from None
    if r.returncode:
        raise CaseError(f"`{' '.join(cmd[:4])} …` failed: {r.stderr.strip()[:300]}")
    return r.stdout


def when(iso):
    t = dt.datetime.fromisoformat(iso.replace("Z", "+00:00"))
    if t.tzinfo is None:
        raise CaseError(f"a time without a zone: {iso}")
    return t


def _prompt(at, text, ref, where, session_project, cwd, via):
    return {
        "kind": "prompt", "at": at, "text_sha256": sha(text), "text_chars": len(text), "text": text,
        "session_project": session_project, "cwd": cwd,
        "source": {"type": "session", "ref": ref, "transcript": where, "read_by": via},
    }


def from_sessio(binary, since, host=None):
    """Timed prompts from `sessio digest --json`. Returns (entries, notes)."""
    cmd = [binary, "digest", "--since", since, "--json"] + (["--host", host] if host else [])
    try:
        rows = json.loads(_run(cmd))
    except json.JSONDecodeError:
        raise CaseError("sessio digest --json did not print JSON") from None
    out, untimed, earlier = [], 0, 0
    for r in rows:
        earlier += r.get("earlier_prompts") or 0
        for p in r["prompts"]:
            if not p.get("at"):
                untimed += 1
                continue
            e = _prompt(p["at"], p["text"], r["ref"], r["transcript"], r["project"], r.get("cwd"), "sessio digest")
            if host:
                e["source"]["host"] = host
            out.append(e)
    return out, [f"sessio digest --since {since}" + (f" --host {host}" if host else "")
                 + f": {len(rows)} sessions, {len(out)} timed prompts"
                 + (f", {untimed} without a time (left out)" if untimed else "")
                 + (f", {earlier} before the window" if earlier else "")]


def from_transcript(path):
    """Prompts a person sent, straight from one Claude Code transcript.

    A stopgap: sessio 1.9.2 skips cloud sessions, whose prompts are marked `sdk`. Only records
    that say a human wrote them count, so messages from other agents and task notices stay out."""
    out, skipped = [], 0
    try:
        f = open(path, encoding="utf-8", errors="replace")
    except OSError as e:
        raise CaseError(f"can't read {path}: {e.strerror}") from None
    with f:
        for line in f:
            try:
                o = json.loads(line)
            except json.JSONDecodeError:
                skipped += 1
                continue
            if not isinstance(o, dict) or o.get("type") != "user" or o.get("isMeta"):
                continue
            if (o.get("origin") or {}).get("kind") != "human":
                continue
            c = (o.get("message") or {}).get("content")
            if isinstance(c, list):
                c = "\n".join(b.get("text", "") for b in c if isinstance(b, dict) and b.get("type") == "text")
            if not isinstance(c, str) or not o.get("timestamp"):
                skipped += 1
                continue
            cwd = o.get("cwd")
            out.append(_prompt(o["timestamp"], c, f"claude:{o.get('sessionId')}", path,
                               (cwd or "").rstrip("/").rsplit("/", 1)[-1], cwd, "transcript"))
    return out, [f"transcript read directly: {len(out)} human prompts, {skipped} unreadable records"]


def from_git(repo, rev="HEAD"):
    """Commits without merges, by author time. Git times are set by the author's own machine."""
    fmt = "%x1e%H%x1f%aI%x1f%cI%x1f%an%x1f%ae%x1f%s%x1f%(trailers:key=Co-Authored-By,valueonly,separator=%x2C)"
    text = _run(["git", "-C", repo, "log", "--no-merges", "--shortstat", f"--format={fmt}", rev, "--"])
    out = []
    for rec in text.split("\x1e")[1:]:
        head, _, stat = rec.partition("\n")
        full, author_at, commit_at, name, email, subject, co = head.split("\x1f")
        nums = {k: int(n) for n, k in re.findall(r"(\d+) (file|insertion|deletion)", stat)}
        kind = re.match(r"([a-z]+)(\([^)]*\))?!?:", subject)
        out.append({
            "kind": "commit", "at": author_at, "committed_at": commit_at, "author": name, "email": email,
            "subject": subject, "files": nums.get("file", 0),
            "insertions": nums.get("insertion", 0), "deletions": nums.get("deletion", 0),
            "upkeep_hint": bool(kind and kind.group(1) in UPKEEP),
            "agent_coauthored": bool(re.search(r"claude|copilot|codex|gemini|cursor", co, re.I)),
            "bot": "[bot]" in name or "[bot]" in email,
            "source": {"type": "commit", "repo": repo, "sha": full},
        })
    shallow = _run(["git", "-C", repo, "rev-parse", "--is-shallow-repository"]).strip() == "true"
    return out, [f"git log {rev} in {repo}: {len(out)} commits"
                 + ("; SHALLOW clone, older commits are missing" if shallow else "")]
