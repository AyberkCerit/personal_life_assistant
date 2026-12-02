"""Compare two runs of run_eval.py on the same data set (M0 mobile spike, spec MH1).

Usage: python compare_runs.py results/<baseline>.jsonl results/<candidate>.jsonl

Pairs every expected item by (example id, item index) and reports:
  - field accuracy per language for both runs (MH1 line: >= 0.85 per language),
  - an exact two-sided McNemar test on the paired item outcomes (MH1: p >= 0.05 means
    no significant difference),
  - the share of syntactically valid JSON answers in the candidate (must be 1.0).
Exit status 0 when the candidate meets MH1, 1 otherwise.
"""
import json
import sys
from math import comb
from pathlib import Path

ACCURACY_FLOOR = 0.85
ALPHA = 0.05


def load(path):
    rows = [json.loads(line) for line in Path(path).read_text(encoding="utf-8").splitlines() if line.strip()]
    return {r["id"]: r for r in rows}


def item_outcomes(row):
    return [bool(it["correct"]) for it in row["score"]["items"]]


def mcnemar_exact(b, c):
    """Two-sided exact McNemar p-value from the discordant counts b (base right, cand wrong) and c."""
    n = b + c
    if n == 0:
        return 1.0
    k = min(b, c)
    tail = sum(comb(n, i) for i in range(k + 1)) / 2**n
    return min(1.0, 2 * tail)


def accuracy(rows, lang):
    items = [ok for r in rows.values() if lang == "all" or r["lang"] == lang for ok in item_outcomes(r)]
    return sum(items) / len(items) if items else None


def main(base_path, cand_path):
    base, cand = load(base_path), load(cand_path)
    missing = sorted(set(base) ^ set(cand))
    if missing:
        print(f"warning: {len(missing)} example ids are in only one run, they are skipped: {missing[:5]}…")
    b = c = both = neither = 0
    for ex_id in sorted(set(base) & set(cand)):
        for x, y in zip(item_outcomes(base[ex_id]), item_outcomes(cand[ex_id])):
            if x and y:
                both += 1
            elif x:
                b += 1
            elif y:
                c += 1
            else:
                neither += 1
    p = mcnemar_exact(b, c)
    json_ok = sum(r["json_ok"] for r in cand.values()) / len(cand)
    report = {
        "baseline": str(base_path),
        "candidate": str(cand_path),
        "paired_items": both + b + c + neither,
        "both_right": both,
        "only_baseline_right": b,
        "only_candidate_right": c,
        "both_wrong": neither,
        "mcnemar_p": round(p, 4),
        "candidate_json_valid": round(json_ok, 3),
        "accuracy": {
            lang: {"baseline": round(accuracy(base, lang), 3), "candidate": round(accuracy(cand, lang), 3)}
            for lang in ("tr", "en", "all")
        },
    }
    per_lang_ok = all(report["accuracy"][lang]["candidate"] >= ACCURACY_FLOOR for lang in ("tr", "en"))
    report["mh1_pass"] = json_ok == 1.0 and per_lang_ok and p >= ALPHA
    print(json.dumps(report, indent=2, ensure_ascii=False))
    return 0 if report["mh1_pass"] else 1


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1], sys.argv[2]))
