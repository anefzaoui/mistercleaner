"""Generates logo candidates for Mister Cleaner through OpenRouter's image endpoint.

    python -I tools/art/gen_logo.py <out-folder> [--only 1,3] [--model openai/gpt-image-2.6-sunburst]

POST https://openrouter.ai/api/v1/images with `background: transparent` and png output, which
OpenAI's GPT Image 2.5 and 2.6 models accept (their endpoint listing:
https://openrouter.ai/api/v1/images/models/<model>/endpoints). Mister Download Manager's logo (the
maintainer's own artwork, art/Mister Download Manager.png in the sibling repository) goes with
every request as the style reference (`input_references`); no other product's artwork is sent: the
reference product's colours and composition are described in words (PALETTE, PROMPTS).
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

# The reference logo's own palette (sampled from it): the logo keeps these colours; only the
# rendering style and the "Mister" touches come from Mister Download Manager's logo.
PALETTE = (
    "Colours, and only these: the C is a red gradient, light coral (#E77056) at its top and right "
    "end deepening to a strong red (#CC2E2A) at its left and bottom, with a darker red (#AE211F) "
    "in its inner shadows; the broom's handle and ferrule are glossy blue (#2091CD highlights to "
    "#045FA2 shade); the broom's bristles go from cream (#F7E2C2) to warm gold (#EBB86A) and tan "
    "(#CB9657). The hat is black with a band in the C's red; the moustache is black. No green."
)

STYLE = (
    "Take ONLY the rendering style from the reference image (the Mister Download Manager logo): "
    "glossy modern vector illustration, smooth gradients with soft highlights, crisp edges, and "
    "its 'Mister' touches, a black top hat, a curly black handlebar moustache and a trail of small "
    "square pixels. Do NOT take its colours, its globe or its arrow. No text, no letters other "
    "than the C, no frame, no backdrop, no ground shadow, centred, on a transparent background. "
    "It must read clearly as a small app icon. " + PALETTE
)

# Round 4: the C is built of separate overlapping segments, as in the classic logo, each one
# glossy and rounded like the broom's handle.
SEGMENTED_C = (
    "The C is not one smooth ring: it is built from three or four separate, overlapping curved "
    "segments, like the classic cleaner logo's C. The upper arc is a lighter coral segment that "
    "tucks under the next one; the left and lower arc is a deeper red segment; the lower-right "
    "end is its own segment with a cleanly angled cut, and the upper-right end is cut at an angle "
    "too. Where one segment passes under another there is a visible seam with a soft dark shadow. "
    "Each segment is fully 3-D and glossy, rounded like the broom's handle, with a bright specular "
    "highlight along its length and shading on its underside, never flat. "
)

PROMPTS = {
    1: "App logo for 'Mister Cleaner', a PC cleaner. " + SEGMENTED_C + "A broom crosses the C "
       "diagonally, its handle rising up and to the right over the C's top, its blue ferrule over "
       "the C's left side and its fan of bristles spilling out past the C's lower-left edge. A "
       "black top hat with a red band sits tilted on top of the C; a curly black moustache sits "
       "in the C's opening as if the C were a face. Small coral, red and cream square pixels are "
       "swept off the bristles to the left, dissolving. ",
    2: "App logo for 'Mister Cleaner', a PC cleaner. " + SEGMENTED_C + "A broom leans across the "
       "C exactly like the classic logo's broom: handle up to the right over the top arc, ferrule "
       "on the left, bristles fanning wide at the lower left. A black top hat with a red band "
       "sits on the C's upper-left shoulder; a curly black moustache sits in the C's opening. A "
       "short trail of coral and cream square pixels leaves the bristles. ",
    3: "App logo for 'Mister Cleaner', a PC cleaner, strongest at small sizes. " + SEGMENTED_C +
       "Bold, simple shapes and big segments. A broom crosses the C diagonally (handle up to the "
       "right, ferrule on the left, bristles out past the lower left). A small black top hat with "
       "a red band on top of the C; a bold curly black moustache in the C's opening; three or "
       "four coral and cream pixels flying off the bristles. ",
    4: "App logo for 'Mister Cleaner', a PC cleaner. " + SEGMENTED_C + "The C sits slightly to "
       "the right, as in the classic logo, and the broom crosses it diagonally with its handle "
       "rising up to the right and its bristles sweeping out to the lower left, beyond the C. A "
       "black top hat with a red band is tipped jauntily on the C's top; a curly black moustache "
       "fills the C's opening. A trail of small coral, red and cream square pixels dissolves to "
       "the left from the bristles. ",
}

# Familiarity first: people who know the classic cleaner's logo must recognise this one at a
# glance, so its layout is described too, and the Mister touches stay small additions to it.
LAYOUT = (
    "Layout, as familiar as possible to people who know the classic cleaner logo: the big C ring "
    "fills most of the frame and opens to the right; the broom's handle rises from the C's upper "
    "middle, the blue ferrule sits over the C's left side, and the fan of bristles spills out "
    "past the C's lower-left edge. The top hat, moustache and pixels are light additions that "
    "must not hide or change this layout. "
)
PROMPTS = {n: p + LAYOUT + STYLE for n, p in PROMPTS.items()}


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
