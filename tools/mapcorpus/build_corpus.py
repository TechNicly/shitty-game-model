#!/usr/bin/env python3
"""Turns public level collections into the map model's training corpus.

Every source is translated into one shared alphabet of what a cell *does*, not what it
looked like in the original game, then cut into fixed 16x24 windows. The map model learns
layout from these; it never plays one of them back.

    #  solid          .  open            ~  hazard (lava, spikes, deep water)
    o  pickup         e  enemy           D  door
    L  climbable      P  start           G  goal / exit / stairs
    B  pushable box   T  target spot

Output: data/maps/corpus.txt, one sample per block:
    <view> <style>
    16 lines of 24 cells
    (blank line)
"""

import json
import random
import sys
from pathlib import Path

H, W = 16, 24
ROOT = Path(__file__).resolve().parents[2]
RAW = ROOT / "data" / "raw"
OUT = ROOT / "data" / "maps" / "corpus.txt"
CAP = 6000  # samples per style, so one huge source can't drown the rest

rng = random.Random(7)


def from_legend(path):
    """Maps a VGLC tile legend (json) to our alphabet by the tags each tile carries."""
    tiles = json.loads(Path(path).read_text())["tiles"]
    out = {}
    for ch, tags in tiles.items():
        t = set(x.lower() for x in tags)
        if "enemy" in t:
            out[ch] = "e"
        elif t & {"hazard", "damaging"}:
            out[ch] = "~"
        elif t & {"collectable", "pickupable", "coin", "gold", "powerup"}:
            out[ch] = "o"
        elif t & {"climbable", "ladder", "rope"}:
            out[ch] = "L"
        elif "door" in t:
            out[ch] = "D"
        elif t & {"solid", "solidtop", "cannon"}:
            out[ch] = "#"
        else:
            out[ch] = "."
    return out


def windows(grid, pad, stride_x, stride_y, anchor_bottom):
    """Cuts a grid into HxW windows. Short grids are padded (side views on top, so the
    ground stays at the bottom); narrow ones on both sides."""
    rows = [list(r) for r in grid]
    if not rows:
        return
    w = max(len(r) for r in rows)
    rows = [r + [pad] * (w - len(r)) for r in rows]
    if len(rows) < H:
        fill = [["." if anchor_bottom else pad] * w for _ in range(H - len(rows))]
        rows = fill + rows if anchor_bottom else rows + fill
    if w < W:
        left = (W - w) // 2
        rows = [[pad] * left + r + [pad] * (W - w - left) for r in rows]
        w = W
    ys = list(range(len(rows) - H, -1, -stride_y)) if anchor_bottom else list(range(0, len(rows) - H + 1, stride_y))
    for y in ys:
        for x in range(0, w - W + 1, stride_x):
            yield ["".join(r[x : x + W]) for r in rows[y : y + H]]


def useful(win):
    cells = "".join(win)
    open_ = sum(c not in "#" for c in cells) / len(cells)
    return 0.12 < open_ < 0.97


def vglc(game, view, style, stride=6, legend=None, remap=None, glob="Processed/*.txt"):
    base = RAW / "vglc" / game
    table = from_legend(base / legend) if legend else {}
    table.update(remap or {})
    for f in sorted(base.glob(glob)):
        if "Annotated" in f.name:
            continue
        grid = ["".join(table.get(c, ".") for c in line.rstrip("\n")) for line in f.read_text(errors="ignore").splitlines() if line.strip()]
        for win in windows(grid, "#", stride, 4, anchor_bottom=(view == "side")):
            if useful(win):
                yield view, style, win


def boxoban():
    files = sorted((RAW / "boxoban").glob("*/train/*.txt"))
    rng.shuffle(files)
    table = {"#": "#", " ": ".", "$": "B", ".": "T", "@": "P", "*": "B", "+": "P"}
    for f in files[:40]:
        cur = []
        for line in f.read_text().splitlines() + [";"]:
            if line.startswith(";"):
                if cur:
                    grid = ["".join(table.get(c, ".") for c in r) for r in cur]
                    for win in windows(grid, "#", 6, 4, anchor_bottom=False):
                        yield "top", "puzzle", win
                cur = []
            elif line.strip():
                cur.append(line)


DCSS_SOLID = set("xcvbmXntGT ")
DCSS_ITEM = set("$%*|d")
DCSS_EXIT = set("{}<>()[]AN")


def dcss_cell(c):
    if c in DCSS_SOLID:
        return "#"
    if c == "w" or c == "l":
        return "~"
    if c == "+" or c == "=":
        return "D"
    if c == "@":
        return "G"  # vault entries are where you come in from, so they read as exits here
    if c.isdigit():
        return "e"
    if c in DCSS_ITEM:
        return "o"
    if c in DCSS_EXIT:
        return "G"
    return "."


def dcss():
    for f in sorted((RAW / "dcss" / "crawl-ref" / "source" / "dat" / "des").rglob("*.des")):
        lines, cur, inside = f.read_text(errors="ignore").splitlines(), [], False
        for line in lines:
            if line.startswith("MAP"):
                inside, cur = True, []
            elif line.startswith("ENDMAP"):
                inside = False
                if 4 <= len(cur) and max(map(len, cur)) >= 6:
                    grid = ["".join(dcss_cell(c) for c in r) for r in cur]
                    for win in windows(grid, "#", 8, 8, anchor_bottom=False):
                        if useful(win):
                            yield "top", "dungeon", win
            elif inside:
                cur.append(line)


def library():
    table = {"#": "#", ".": ".", "P": "P"}
    for f in sorted((ROOT / "library" / "maps").glob("*.txt")):
        text = f.read_text()
        view = "side" if "side" in text.splitlines()[0] else "top"
        grid = ["".join(table.get(c, "o" if c.isdigit() else ".") for c in l) for l in text.splitlines() if l and not l.startswith("//")]
        for win in windows(grid, "#", 3, 2, anchor_bottom=(view == "side")):
            yield view, "library", win


def gvgai():
    """Arcade levels, written by tools/gamecorpus/vgdl_to_game.py in the shared alphabet."""
    f = ROOT / "data" / "maps" / "gvgai_maps.txt"
    if not f.exists():
        return
    for block in f.read_text().split("\n\n"):
        grid = [r for r in block.splitlines() if r]
        if len(grid) >= 4:
            for win in windows(grid, "#", 4, 3, anchor_bottom=False):
                if useful(win):
                    yield "top", "arcade", win


def mirror(win):
    return [r[::-1] for r in win]


def main():
    sources = [
        vglc("Super Mario Bros", "side", "platformer", legend="smb.json"),
        vglc("Super Mario Bros 2 (Japan)", "side", "platformer", legend="smb.json"),
        vglc("Super Mario Land", "side", "platformer", legend="../Super Mario Bros/smb.json"),
        vglc("Kid Icarus", "side", "climber", stride=4, legend="KidIcarus.json"),
        vglc("Lode Runner", "side", "ladders", legend="Loderunner.json", remap={"M": "P", "G": "o"}),
        vglc("MegaMan", "side", "climber", legend="MM.json", remap={"@": "#", "P": "P"}, glob="megaman_*.txt"),
        vglc("Rainbow Islands", "side", "climber", remap={"B": "#", ".": ".", "G": "o"}),
        vglc("The Legend of Zelda", "top", "dungeon",
             remap={"W": "#", "B": "#", "I": "#", "-": "#", "F": ".", "O": ".", "P": "~", "M": "e", "D": "D", "S": "G"}),
        vglc("Doom", "top", "shooter", stride=8, legend="doom_tile.json",
             remap={"-": "#", "X": "#", "E": "e", "W": "o", "A": "o", "H": "o", "K": "o", "B": "~", "<": "P", ">": "G", "+": "D", "L": "D"}),
        vglc("Doom2", "top", "shooter", stride=8, legend="doom_tile.json",
             remap={"-": "#", "X": "#", "E": "e", "W": "o", "A": "o", "H": "o", "K": "o", "B": "~", "<": "P", ">": "G", "+": "D", "L": "D"}),
        boxoban(),
        dcss(),
        library(),
        gvgai(),
    ]
    by_style = {}
    for src in sources:
        for view, style, win in src:
            assert len(win) == H and all(len(r) == W for r in win), (style, win)
            by_style.setdefault((view, style), []).append(win)
            by_style[(view, style)].append(mirror(win))
    OUT.parent.mkdir(parents=True, exist_ok=True)
    total = 0
    with OUT.open("w") as out:
        for (view, style), wins in sorted(by_style.items()):
            uniq = list(dict.fromkeys("\n".join(w) for w in wins))
            rng.shuffle(uniq)
            keep = uniq[:CAP]
            total += len(keep)
            print(f"{view:5} {style:11} {len(uniq):7} unique windows, keeping {len(keep)}", file=sys.stderr)
            for w in keep:
                out.write(f"{view} {style}\n{w}\n\n")
    print(f"{total} samples -> {OUT}", file=sys.stderr)


if __name__ == "__main__":
    main()
