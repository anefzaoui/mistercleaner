"""Generates logo candidates for Mister Cleaner through OpenRouter's image endpoint.

    python -I tools/art/gen_logo.py <out-folder> --refs idm.jpg mdm.png ccleaner.png [-n 4]
        [--add "extra directions, appended to the prompt"]
    python -I tools/art/gen_logo.py <out-folder> --batch variants.json [--workers 8] [--model ...]

The method that made Mister Download Manager's logo: show the model the original logo (1), what
Mister Download Manager made of it (2), and the logo to transform the same way (3), and ask for
exactly that transformation. The reference images are the maintainer's choice and stay outside
the repository. POST https://openrouter.ai/api/v1/images with `background: transparent` and png
output (OpenAI GPT Image 2.5 / 2.6). The key: OPENROUTER_API_KEY, else k/openrouter.key
(git-ignored); it is never printed.
"""

import argparse
import base64
import io
import json
import os
import sys
import threading
import urllib.error
import urllib.request
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
URL = "https://openrouter.ai/api/v1/images"

PROMPT = (
    "Image 1 is the Internet Download Manager logo. Image 2 is the Mister Download Manager logo, "
    "made from image 1: the same composition and the same recognisable shapes, redrawn as a "
    "polished, glossy 3-D vector, with a black top hat and a curly black moustache added on the "
    "globe, and the swoosh's tail turned into a trail of small pixels. Image 3 is the CCleaner "
    "logo. Do to image 3 exactly what was done to image 1 to make image 2, to make the logo of "
    "'Mister Cleaner': keep image 3's composition, colours and recognisable shapes, redraw it as "
    "a polished, glossy 3-D vector, and add the black top hat and the curly black moustache. "
    "No text. Transparent background."
)


def api_key():
    key = os.environ.get("OPENROUTER_API_KEY")
    if not key:
        path = ROOT / "k" / "openrouter.key"
        if path.exists():
            key = path.read_text(encoding="utf-8").strip()
    if not key:
        sys.exit("no OpenRouter key: set OPENROUTER_API_KEY or write k/openrouter.key")
    return key


def data_url(path: str) -> str:
    im = Image.open(path).convert("RGBA")
    im.thumbnail((1024, 1024))
    buf = io.BytesIO()
    im.save(buf, "PNG")
    return "data:image/png;base64," + base64.b64encode(buf.getvalue()).decode()


def generate(key, model, refs, prompt, n, out: Path, results, name=None):
    body = {
        "model": model,
        "prompt": prompt,
        "background": "transparent",
        "input_references": [{"type": "image_url", "image_url": {"url": u}} for u in refs],
    }
    if model.startswith("google/"):
        # Gemini image models size by tier and aspect ratio; they have no quality knob.
        body.update({"resolution": "1K", "aspect_ratio": "1:1"})
    else:
        body.update({"size": "1024x1024", "quality": "high", "output_format": "png"})
    req = urllib.request.Request(URL, data=json.dumps(body).encode(), headers={
        "Authorization": f"Bearer {key}", "Content-Type": "application/json",
        "X-Title": "Mister Cleaner logo",
    })
    try:
        with urllib.request.urlopen(req, timeout=900) as r:
            data = json.load(r)
    except urllib.error.HTTPError as e:  # the server's message only, never the request
        results[n] = f"failed: {e} {e.read().decode(errors='replace')[:300]}"
        return
    except Exception as e:
        results[n] = f"failed: {e}"
        return
    items = data.get("data") or []
    if not items or not items[0].get("b64_json"):
        results[n] = "no image returned: " + json.dumps(data)[:300]
        return
    im = Image.open(io.BytesIO(base64.b64decode(items[0]["b64_json"])))
    path = out / (name or f"mcl-logo-{n}.png")
    im.save(path)
    lo = im.getchannel("A").getextrema()[0] if im.mode == "RGBA" else 255
    cost = (data.get("usage") or {}).get("cost")
    results[n] = f"{path.name} {im.size} transparent={'yes' if lo < 255 else 'NO'} cost={cost}"


def run_batch(key, model, batch_file: Path, out: Path, workers: int):
    """Runs every variant of a batch file (JSON: [{"name", "refs": [...], "add", "count"}]) with at
    most `workers` requests at once; each variant's prompt goes beside its images."""
    variants = json.loads(batch_file.read_text(encoding="utf-8"))
    cache = {}
    jobs = []
    for v in variants:
        refs = [cache.setdefault(p, data_url(p)) for p in v["refs"]]
        prompt = PROMPT + (" " + v["add"].strip() if v.get("add", "").strip() else "")
        (out / f"{v['name']}.prompt.txt").write_text(prompt + "\n", encoding="utf-8")
        for k in range(1, v.get("count", 2) + 1):
            jobs.append((f"{v['name']}-{k}.png", refs, prompt))
    results = {}
    gate = threading.Semaphore(workers)

    def one(name, refs, prompt):
        with gate:
            generate(key, model, refs, prompt, name, out, results, name=name)

    threads = [threading.Thread(target=one, args=j) for j in jobs]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    for name, _, _ in jobs:
        print(name, results.get(name))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--refs", nargs="+", help="original, its Mister version, logo to transform")
    ap.add_argument("--batch", help="JSON file of variants; runs them all, --workers at a time")
    ap.add_argument("--workers", type=int, default=8)
    ap.add_argument("-n", type=int, default=4)
    ap.add_argument("--add", default="", help="extra directions appended to the prompt")
    ap.add_argument("--model", default="openai/gpt-image-2.6-sunburst")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    key = api_key()
    if a.batch:
        run_batch(key, a.model, Path(a.batch), out, a.workers)
        return
    if not a.refs:
        sys.exit("--refs or --batch is required")
    refs = [data_url(p) for p in a.refs]
    prompt = PROMPT + (" " + a.add.strip() if a.add.strip() else "")
    (out / "prompt.txt").write_text(prompt + "\n", encoding="utf-8")
    results = {}
    threads = [threading.Thread(target=generate, args=(key, a.model, refs, prompt, n, out, results))
               for n in range(1, a.n + 1)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    for n in range(1, a.n + 1):
        print(n, results.get(n))


if __name__ == "__main__":
    main()
