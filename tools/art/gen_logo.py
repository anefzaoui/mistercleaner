"""Generates logo candidates for Mister Cleaner with an image model through OpenRouter.

    python -I tools/art/gen_logo.py <out-folder> [--only 1,3]

Each candidate's prompt is below. Mister Download Manager's logo (art/Mister Download Manager.png
in the sibling repository, the maintainer's own artwork) goes with every request as the style
reference; no other product's artwork is sent. The key: OPENROUTER_API_KEY, else k/openrouter.key
(git-ignored); it is never printed. The model can't draw transparency (its endpoint accepts
opaque only), so it draws on flat magenta and images get one (the magenta backdrop keyed out), and the original is kept beside it.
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
MODEL = "openai/gpt-5.4-image-2"
URL = "https://openrouter.ai/api/v1/chat/completions"
STYLE_REF = ROOT.parent / "misterdownloadmanager" / "art" / "Mister Download Manager.png"

STYLE = (
    "Match the attached Mister Download Manager logo exactly in style: glossy, modern vector "
    "illustration, smooth gradients with soft highlights, saturated greens and blues, a black top "
    "hat with a bright green band, a curly black handlebar moustache, crisp edges, no text, no "
    "letters other than the one described, no frame, no shadow box, no ground shadow, centred, "
    "square 1024x1024, on a perfectly flat, uniform pure magenta (#FF00FF) background and nothing "
    "else, with no magenta or pink anywhere in the logo itself (the magenta is cut out later). It "
    "must read clearly as a small app icon."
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
    im.thumbnail((512, 512))
    buf = io.BytesIO()
    im.save(buf, "PNG")
    return "data:image/png;base64," + base64.b64encode(buf.getvalue()).decode()


KEY = (255, 0, 255)


def transparent(im: Image.Image) -> Image.Image:
    """Cuts out the flat magenta backdrop: alpha from each pixel's distance to magenta (soft
    between the two thresholds), and the edge colours un-mixed from magenta (no pink fringe)."""
    im = im.convert("RGB")
    out = Image.new("RGBA", im.size)
    src, dst = im.load(), out.load()
    near, far = 60.0, 160.0
    for y in range(im.height):
        for x in range(im.width):
            r, g, b = src[x, y]
            d = ((r - KEY[0]) ** 2 + (g - KEY[1]) ** 2 + (b - KEY[2]) ** 2) ** 0.5
            a = min(1.0, max(0.0, (d - near) / (far - near)))
            if a <= 0.0:
                dst[x, y] = (0, 0, 0, 0)
                continue
            # p = a*c + (1-a)*key  =>  c = (p - (1-a)*key) / a
            c = [min(255, max(0, round((v - (1 - a) * k) / a))) for v, k in zip((r, g, b), KEY)]
            dst[x, y] = (c[0], c[1], c[2], round(a * 255))
    return out


def generate(key, ref, n, prompt, out: Path, results):
    body = {
        "model": MODEL,
        "modalities": ["image", "text"],
        "messages": [{
            "role": "user",
            "content": [
                {"type": "text", "text": prompt},
                {"type": "image_url", "image_url": {"url": ref}},
            ],
        }],
        "image_config": {"background": "opaque", "size": "1024x1024", "quality": "high"},
    }
    req = urllib.request.Request(URL, data=json.dumps(body).encode(), headers={
        "Authorization": f"Bearer {key}", "Content-Type": "application/json",
        "X-Title": "Mister Cleaner logo",
    })
    try:
        with urllib.request.urlopen(req, timeout=600) as r:
            data = json.load(r)
    except urllib.error.HTTPError as e:  # the server's message only, never the request
        results[n] = f"failed: {e} {e.read().decode(errors='replace')[:400]}"
        return
    except Exception as e:
        results[n] = f"failed: {e}"
        return
    msg = data["choices"][0]["message"]
    images = msg.get("images") or []
    if not images:
        results[n] = "no image returned: " + str(msg.get("content"))[:300]
        return
    raw = base64.b64decode(images[0]["image_url"]["url"].split(",", 1)[1])
    im = Image.open(io.BytesIO(raw))
    path = out / f"mcl-logo-{n}.png"
    alpha = im.mode == "RGBA" and im.getchannel("A").getextrema()[0] < 255
    if alpha:
        im.save(path)
    else:
        im.save(out / f"mcl-logo-{n}-original.png")
        transparent(im).save(path)
    cost = data.get("usage", {}).get("cost")
    results[n] = f"{path.name} {im.size} alpha={'model' if alpha else 'added'} cost={cost}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    which = [int(v) for v in a.only.split(",") if v] or list(PROMPTS)
    key, ref = api_key(), ref_data_url()
    results = {}
    threads = [threading.Thread(target=generate, args=(key, ref, n, PROMPTS[n], out, results)) for n in which]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    for n in which:
        print(n, results.get(n))


if __name__ == "__main__":
    main()
