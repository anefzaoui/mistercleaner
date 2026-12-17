"""Generates logo candidates for Mister Cleaner through OpenRouter's image endpoint.

    python -I tools/art/gen_logo.py <out-folder> [--only 1,3] [--model openai/gpt-image-2.6-sunburst]

POST https://openrouter.ai/api/v1/images with `background: transparent` and png output, which
OpenAI's GPT Image 2.5 and 2.6 models accept (their endpoint listing:
https://openrouter.ai/api/v1/images/models/<model>/endpoints). Mister Download Manager's logo (the
maintainer's own artwork, art/Mister Download Manager.png in the sibling repository) goes with
every request as the style reference (`input_references`); no other product's artwork is sent.
The key: OPENROUTER_API_KEY, else k/openrouter.key (git-ignored); it is never printed.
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
STYLE_REF = ROOT.parent / "misterdownloadmanager" / "art" / "Mister Download Manager.png"

STYLE = (
    "Match the reference image (the Mister Download Manager logo) exactly in style: glossy, "
    "modern vector illustration, smooth gradients with soft highlights, saturated greens and "
    "blues, a black top hat with a bright green band, a curly black handlebar moustache, crisp "
    "edges. No text, no letters other than the one described, no frame, no backdrop, no ground "
    "shadow, centred, on a transparent background. It must read clearly as a small app icon."
)

PROMPTS = {
    1: "App logo for 'Mister Cleaner', a PC cleaner. A thick, bold letter C ring, open on the "
       "right, in a vivid green gradient (the green of the reference logo's arrow), sits at the "
       "centre. A broom with a glossy blue handle and golden straw bristles crosses the lower left "
       "of the C, mid-sweep. The black top hat with the green band sits tilted on top of the C, "
       "and the curly black moustache is placed in the C's opening as if the C were a face. From "
       "the broom's bristles, a trail of small square pixels in green and teal is swept away to "
       "the left, dissolving, like the reference's pixel trail. " + STYLE,
    2: "App logo for 'Mister Cleaner', a PC cleaner. A bold letter C made of a glossy blue "
       "(globe-blue, like the reference's globe) ring with a green inner swoosh, open on the right. "
       "A green-handled broom with golden bristles leans across the C from upper right to lower "
       "left, sweeping. A black top hat with a green band rests on the top of the C; a curly black "
       "moustache sits on the C's lower curve. Small green and teal square pixels scatter from the "
       "bristles toward the lower left. " + STYLE,
    3: "App logo for 'Mister Cleaner', a PC cleaner, as a character: the letter C is the head of "
       "a gentleman mascot, a thick C ring in green-to-blue gradient wearing a black top hat with "
       "a green band, with a curly black moustache in front of the C's opening. He holds a broom "
       "(blue handle, golden bristles) diagonally across the C, the bristles at the lower left "
       "sweeping out a trail of green and teal pixels that fade to the left. Cheerful, iconic, "
       "simple silhouette. " + STYLE,
    4: "App logo for 'Mister Cleaner', a PC cleaner. A large green arrow-like swoosh curves "
       "around into the shape of a bold letter C (like the reference's arrow wrapping the globe, "
       "but forming a C), its tail breaking into small green and teal square pixels on the left. "
       "In the middle of the C, a broom with a blue handle and golden bristles sweeps "
       "diagonally. A black top hat with a green band sits on top of the C and a curly black "
       "moustache crosses the broom's handle where a face would be. " + STYLE,
}


def api_key():
    key = os.environ.get("OPENROUTER_API_KEY")
    if not key:
        path = ROOT / "k" / "openrouter.key"
        if path.exists():
            key = path.read_text(encoding="utf-8").strip()
    if not key:
        sys.exit("no OpenRouter key: set OPENROUTER_API_KEY or write k/openrouter.key")
    return key


def ref_data_url():
    im = Image.open(STYLE_REF).convert("RGBA")
    im.thumbnail((1024, 1024))
    buf = io.BytesIO()
    im.save(buf, "PNG")
    return "data:image/png;base64," + base64.b64encode(buf.getvalue()).decode()


def generate(key, model, ref, n, prompt, out: Path, results):
    body = {
        "model": model,
        "prompt": prompt,
        "size": "1024x1024",
        "quality": "high",
        "output_format": "png",
        "background": "transparent",
        "input_references": [{"type": "image_url", "image_url": {"url": ref}}],
    }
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
    path = out / f"mcl-logo-{n}.png"
    im.save(path)
    lo = im.getchannel("A").getextrema()[0] if im.mode == "RGBA" else 255
    cost = (data.get("usage") or {}).get("cost")
    results[n] = f"{path.name} {im.size} {im.mode} transparent={'yes' if lo < 255 else 'NO'} cost={cost}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--only", default="")
    ap.add_argument("--model", default="openai/gpt-image-2.6-sunburst")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    which = [int(v) for v in a.only.split(",") if v] or list(PROMPTS)
    key, ref = api_key(), ref_data_url()
    results = {}
    threads = [threading.Thread(target=generate, args=(key, a.model, ref, n, PROMPTS[n], out, results)) for n in which]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    for n in which:
        print(n, results.get(n))


if __name__ == "__main__":
    main()
