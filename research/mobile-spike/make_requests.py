"""M0 Task 0.6: write the extraction test set's exact request bodies (prompt v3, JSON schema) for the spike app.

Usage: python make_requests.py  ->  fgs-app/app/src/main/assets/requests.jsonl
Each line is {"id": ..., "lang": ..., "body": {...}} with "body" last (the app slices it out).
"""
import json
import os
import sys
from pathlib import Path

HERE = Path(__file__).parent
EVAL = HERE.parent / "f1-model-eval"
os.environ["PROMPT"] = "v3"  # the desktop baseline's prompt (results/summary.json)
sys.path.insert(0, str(EVAL))
import run_eval  # noqa: E402

data = [json.loads(l) for l in (EVAL / "data" / "test.jsonl").read_text(encoding="utf-8").splitlines()]
out = HERE / "fgs-app" / "app" / "src" / "main" / "assets" / "requests.jsonl"
out.parent.mkdir(parents=True, exist_ok=True)
with out.open("w", encoding="utf-8") as f:
    for ex in data:
        body = run_eval.request_body(ex["ref"], ex["text"])
        f.write(json.dumps({"id": ex["id"], "lang": ex["lang"], "body": body}, ensure_ascii=False) + "\n")
print(f"{len(data)} requests -> {out}")
