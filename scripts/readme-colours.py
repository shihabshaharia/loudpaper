# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# One palette for a whole clip, so still areas stay exactly the same from frame to frame. Only while one colour fades
# into another does a frame get a palette of its own. See readme-pictures.mjs.
import glob, sys
from multiprocessing import Pool
from PIL import Image, ImageChops

out, name = sys.argv[1:3]
files = sorted(glob.glob(f"{out}/{name}-[0-9]*.png"))


def palette():
    some = [Image.open(f).convert("RGB") for f in files[:: max(1, len(files) // 24)]]
    w, h = some[0].size
    # every other dot is enough to choose colours from
    sheet = Image.new("RGB", (w // 2, h // 2 * len(some)))
    for i, im in enumerate(some):
        sheet.paste(im.resize((w // 2, h // 2), Image.Resampling.NEAREST), (0, i * (h // 2)))
    return sheet.quantize(255, method=Image.Quantize.MEDIANCUT, kmeans=2)


def one(job):
    file, colours = job
    im = Image.open(file)
    full = im.convert("RGB")
    flat = full.quantize(palette=colours, dither=Image.Dither.NONE).convert("RGB")
    off = ImageChops.difference(flat, full).convert("L").histogram()
    fading = sum(off[7:]) > .02 * sum(off)
    if fading:
        flat = full.quantize(255, method=Image.Quantize.MEDIANCUT, kmeans=2).convert("RGB")
    if im.mode == "RGBA":
        flat.putalpha(im.getchannel("A"))
    flat.save(file, compress_level=1)
    return fading


if __name__ == "__main__":
    colours = palette()
    with Pool(3) as pool:
        print(name, "frames", len(files), "with their own colours", sum(pool.map(one, [(f, colours) for f in files], chunksize=8)))
