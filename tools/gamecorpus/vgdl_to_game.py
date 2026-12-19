#!/usr/bin/env python3
"""Translates GVGAI's VGDL games (data/raw/gvgai/examples/gridphysics) into our game language.

Training data only: the game model learns game structure from these (who hurts whom, what
you collect, how you win and lose). They're written to library/corpus/, which training reads
and nothing else does: no translated game is ever offered as a preset.

The translation is rough on purpose. VGDL sprites become kinds by what they do to the
avatar: things that kill it are enemies or hazards, things it destroys by touch are pickups,
doors it wins by touching are goals, its missiles are shots. Termination rules become win
and lose rules. Levels give the counts. Anything our language can't say is dropped, and a
game that ends up without a way to win and a way to lose is skipped.

Also writes each game's level layouts as extra map-model training data (style "arcade").
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "data" / "raw" / "gvgai" / "examples" / "gridphysics"
OUT = ROOT / "library" / "corpus"
MAPS = ROOT / "data" / "maps" / "gvgai_maps.txt"
NUMS = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 20, 25, 30, 40, 50, 60, 90, 120, 180, 300]

MOVERS = {
    "Chaser": "chase", "AlternateChaser": "chase", "RandomAltChaser": "chase",
    "Fleeing": "flee", "RandomNPC": "wander", "RandomInertial": "wander", "RandomMissile": "bounce",
    "Missile": "patrol", "Bomber": "patrol", "RandomBomber": "wander", "WalkerJumper": "patrol",
    "Walker": "patrol", "Spreader": "swarm", "PathAltChaser": "chase", "PathChaser": "chase",
    "RandomPathAltChaser": "chase", "AStarChaser": "chase", "ErraticMissile": "bounce",
}


def num(x):
    return min(NUMS, key=lambda n: abs(n - x))


class Sprite:
    def __init__(self, name, cls, params, parent):
        self.name, self.cls, self.params, self.parent = name, cls, params, parent
        self.children = []

    def get(self, key, default=None):
        s = self
        while s:
            if key in s.params:
                return s.params[key]
            s = s.parent
        return default

    def klass(self):
        s = self
        while s:
            if s.cls:
                return s.cls
            s = s.parent
        return "Immovable"

    def leaves(self):
        if not self.children:
            return [self]
        return [l for c in self.children for l in c.leaves()]


def parse_params(tokens):
    cls, params = None, {}
    for t in tokens:
        if "=" in t:
            k, v = t.split("=", 1)
            params[k] = v
        elif cls is None:
            cls = t
    return cls, params


def parse(text):
    sections, cur = {}, None
    sprites, stack = {}, []
    for raw in text.splitlines():
        if not raw.strip() or raw.strip().startswith("#"):
            continue
        line = raw.split("#")[0].rstrip().replace("\t", "    ")
        indent = len(line) - len(line.lstrip())
        s = line.strip()
        if s in ("SpriteSet", "LevelMapping", "InteractionSet", "TerminationSet"):
            cur = s
            sections.setdefault(s, [])
            stack = []
            continue
        if cur is None:
            continue
        if cur == "SpriteSet" and ">" in s:
            name, rest = [x.strip() for x in s.split(">", 1)]
            while stack and stack[-1][0] >= indent:
                stack.pop()
            parent = stack[-1][1] if stack else None
            cls, params = parse_params(rest.split())
            sp = Sprite(name, cls, params, parent)
            if parent:
                parent.children.append(sp)
            sprites[name] = sp
            stack.append((indent, sp))
        else:
            sections[cur].append(s)
    return sprites, sections


def expand(sprites, name):
    if name in ("EOS", "wall"):
        return [sprites[name]] if name in sprites else []
    sp = sprites.get(name)
    return sp.leaves() if sp else []


def translate(path):
    sprites, sec = parse(path.read_text(errors="ignore"))
    avatars = [s for s in sprites.values() if not s.children and "Avatar" in s.klass()]
    if not avatars:
        return None, "no avatar"
    avatar_names = {a.name for a in avatars}
    # Ancestors of avatar leaves count as "avatar" too.
    for a in list(avatars):
        p = a.parent
        while p:
            avatar_names.add(p.name)
            p = p.parent
    akl = avatars[0].klass()
    if "Platformer" in akl or "Inertial" in akl:
        return None, "physics avatar"
    shot_name = avatars[0].get("stype")
    shot_leaves = {s.name for s in expand(sprites, shot_name)} if shot_name and "Shoot" in akl or "Flak" in akl else set()

    lvl = path.with_name(path.stem + "_lvl0.txt")
    counts = {}
    mapping = {}
    for m in sec.get("LevelMapping", []):
        if ">" in m:
            ch, names = m.split(">", 1)
            mapping[ch.strip()] = names.split()
    grid = lvl.read_text(errors="ignore").splitlines() if lvl.exists() else []
    for row in grid:
        for ch in row:
            for n in mapping.get(ch, []):
                for leaf in expand(sprites, n):
                    counts[leaf.name] = counts.get(leaf.name, 0) + 1

    role, harm, collect, shotkill, score, wins_on_touch = {}, set(), set(), set(), {}, set()
    spawns = {}
    for s in sprites.values():
        if not s.children and s.klass() == "SpawnPoint" and s.get("stype"):
            for t in expand(sprites, s.get("stype")):
                spawns[t.name] = int(s.get("cooldown", "10") or 10)

    def is_avatar(n):
        return n in avatar_names

    for rule in sec.get("InteractionSet", []):
        if ">" not in rule:
            continue
        lhs, rhs = rule.split(">", 1)
        names = lhs.split()
        if len(names) < 2:
            continue
        effect, params = parse_params(rhs.split())
        sc = int(float(params.get("scoreChange", "0") or 0))
        a, others = names[0], names[1:]
        for b in others:
            for al in expand(sprites, a) or ([sprites[a]] if a in sprites else []):
                for bl in expand(sprites, b) or ([sprites[b]] if b in sprites else []):
                    an, bn = al.name, bl.name
                    if effect in ("killSprite", "killBoth", "transformTo", "collectResource", "killIfHasLess", "killIfFromAbove"):
                        if is_avatar(an) and not is_avatar(bn) and effect == "transformTo" and params.get("killSecond", "").lower() == "true":
                            collect.add(bn)
                            score[bn] = score.get(bn, 0) + sc
                        elif is_avatar(an) and not is_avatar(bn) and effect in ("killSprite", "killBoth", "killIfHasLess", "killIfFromAbove"):
                            harm.add(bn)
                        elif is_avatar(bn) and not is_avatar(an):
                            collect.add(an)
                            score[an] = score.get(an, 0) + sc
                        elif bn in shot_leaves and not is_avatar(an):
                            shotkill.add(an)
                            score[an] = score.get(an, 0) + sc
                        elif an in shot_leaves and effect == "killBoth":
                            shotkill.add(bn)

    win_rules, lose_rules = [], []
    clear_targets, goal_targets = [], []
    for t in sec.get("TerminationSet", []):
        cls, params = parse_params(t.split())
        win = params.get("win", "False").lower() == "true"
        if cls == "Timeout":
            secs = num(max(30, min(300, int(params.get("limit", "1000")) // 10)))
            (win_rules if win else lose_rules).append(f"on time {secs} do {'win' if win else 'lose'} ;")
        elif cls in ("SpriteCounter", "MultiSpriteCounter"):
            st = [params.get(k) for k in ("stype", "stype1", "stype2") if params.get(k)]
            leaves = [l.name for s in st for l in expand(sprites, s)]
            if any(is_avatar(l) for l in leaves):
                if not win:
                    lose_rules.append("on dead do lose ;")
            elif win:
                clear_targets.extend(leaves)

    # Siblings that do the same thing (four ghost colours) become one kind, named by their group.
    def canon(n):
        sp = sprites.get(n)
        par = sp.parent if sp else None
        if par is None or is_avatar(par.name) or par.name in ("movable", "moving"):
            return n
        sibs = [l.name for l in par.leaves()]
        same = lambda x: (x in harm) == (n in harm) and (x in collect) == (n in collect) and (x in shotkill) == (n in shotkill)
        return par.name if len(sibs) > 1 and all(same(x) for x in sibs) else n

    def merge(st):
        return {canon(n) for n in st}

    counts = {k: v for k, v in counts.items()}
    for n, c in list(counts.items()):
        g = canon(n)
        if g != n:
            counts[g] = counts.get(g, 0) + c
    score = {**score, **{canon(n): v for n, v in score.items()}}
    spawns = {**spawns, **{canon(n): v for n, v in spawns.items()}}
    clear_targets = list(dict.fromkeys(canon(n) for n in clear_targets))
    harm, collect, shotkill = merge(harm), merge(collect), merge(shotkill)
    for g in list(harm | collect | shotkill):
        if g not in sprites:
            continue

    kinds = []

    def add_kind(n, r):
        if n in [k[0] for k in kinds] or len(kinds) >= 8:
            return
        kinds.append((n, r))

    def klass_of(n):
        sp = sprites.get(n)
        if not sp:
            return "Immovable"
        leaves = sp.leaves()
        return leaves[0].klass() if leaves else sp.klass()

    for n in sorted(collect):
        if n in harm:
            continue
        cls = klass_of(n)
        wins = n in clear_targets and cls in ("Door", "Portal") or (cls == "Door")
        add_kind(n, "goal" if wins else "pickup")
        if len(kinds) >= 3:
            break
    for n in sorted(harm)[:4]:
        cls = klass_of(n)
        add_kind(n, "enemy" if cls in MOVERS or n in spawns else "hazard")
    for n in sorted(shotkill):
        if n not in [k[0] for k in kinds]:
            cls = klass_of(n)
            add_kind(n, "enemy" if cls in MOVERS or n in spawns else "prop")
    for n in clear_targets:
        if n in sprites and n not in [k[0] for k in kinds] and not is_avatar(n):
            add_kind(n, "goal" if klass_of(n) in ("Door", "Portal") else "pickup")
    shot_kind = None
    if shot_leaves and shotkill:
        shot_kind = sorted(shot_leaves)[0]
        add_kind(shot_kind, "shot")
    if not kinds:
        return None, "nothing the avatar meets"
    idx = {n: i for i, (n, _) in enumerate(kinds)}

    lines = []
    lives = 3 if harm else 1
    pace = "steady"
    lines.append("game")
    lines.append("world 3d maze normal " + pace)
    lines.append(f"player walk lives {lives} speed 9")
    for n, r in kinds:
        cls = klass_of(n)
        motion = MOVERS.get(cls, "still") if r in ("enemy", "hazard", "prop") else "still"
        if r == "shot":
            lines.append(f"kind k{idx[n]} shot ball small still speed 40 count 0 place near")
            continue
        shape = {"enemy": "spike", "hazard": "spike", "pickup": "ball", "goal": "tall", "prop": "box"}[r]
        size = "medium" if r in ("enemy", "goal") else "small"
        speed = 0 if motion == "still" else (4 if motion == "chase" else 3)
        c = counts.get(n, 0)
        if c == 0:
            c = 2 if n in spawns else 1
        place = "far" if r in ("enemy", "goal") else "scatter"
        lines.append(f"kind k{idx[n]} {r} {shape} {size} {motion} speed {speed} count {num(min(c, 40))} place {place}")
    rules = []
    if shot_kind:
        rules.append(f"on fire do shoot k{idx[shot_kind]} ;")
    for n, r in kinds:
        k = f"k{idx[n]}"
        s = score.get(n, 0)
        add = f" add score {num(abs(s))}" if s > 0 else ""
        if n in harm:
            rules.append(f"on touch player {k} do sub lives 1 ;")
        elif r == "goal":
            rules.append(f"on touch player {k} do win ;")
        elif r == "pickup" and n in collect:
            rules.append(f"on touch player {k} do remove second{add or ' add score 1'} ;")
        if n in shotkill and shot_kind:
            rules.append(f"on touch k{idx[shot_kind]} {k} do remove second remove first{add} ;")
        if n in spawns:
            every = num(max(5, min(30, spawns[n] // 2)))
            rules.append(f"on every {every} do spawn {k} 1 far ;")
    for n in clear_targets:
        if n in idx and dict(kinds)[n] in ("pickup", "enemy", "prop"):
            rules.append(f"on cleared k{idx[n]} do win ;")
            break
    rules += win_rules
    if not any("win" in r for r in rules):
        if any(r == "pickup" for _, r in kinds):
            first = next(n for n, r in kinds if r == "pickup")
            rules.append(f"on cleared k{idx[first]} do win ;")
        else:
            rules.append("on score 20 do win ;")
    if harm and "on dead do lose ;" not in lose_rules:
        lose_rules.append("on dead do lose ;")
    rules += lose_rules
    if not any("lose" in r for r in rules):
        return None, "no way to lose"
    seen, uniq = set(), []
    for r in rules:
        if r not in seen:
            seen.add(r)
            uniq.append(r)
    lines += uniq[:28]
    lines.append("end")
    tags = ["arcade", "classic", "maze", "gvgai"]
    if shot_kind:
        tags.append("shooter")
    if any(r == "pickup" for _, r in kinds):
        tags.append("collecting")
    if harm:
        tags.append("enemies")
    head = [f'title "{path.stem}"', "tags " + " ".join(tags)]
    names = [f'name k{idx[n]} "{n.lower()}"' for n, _ in kinds]
    return "\n".join(head + lines + names) + "\n", grid


def level_maps(game_path, mapping_text):
    """Every level of a game in the shared map alphabet."""
    sprites, sec = parse(mapping_text)
    mapping = {}
    for m in sec.get("LevelMapping", []):
        if ">" in m:
            ch, names = m.split(">", 1)
            mapping[ch.strip()] = names.split()

    def cell(ch):
        names = mapping.get(ch, [])
        if ch == "w" or "wall" in names:
            return "#"
        classes = [l.klass() for n in names for l in expand(sprites, n)]
        if any("Avatar" in c for c in classes):
            return "P"
        if any(c in MOVERS for c in classes):
            return "e"
        if any(c in ("Door", "Portal") for c in classes):
            return "G"
        if any(c in ("Resource",) for c in classes) or any(n in ("key", "gold", "gem", "diamond", "coin") for n in names):
            return "o"
        return "."

    out = []
    for lvl in sorted(game_path.parent.glob(game_path.stem + "_lvl*.txt")):
        rows = [r for r in lvl.read_text(errors="ignore").splitlines() if r.strip()]
        out.append(["".join(cell(c) for c in r) for r in rows])
    return out


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    MAPS.parent.mkdir(parents=True, exist_ok=True)
    made, skipped = 0, {}
    with MAPS.open("w") as maps:
        for f in sorted(SRC.glob("*.txt")):
            if re.search(r"_(lvl\d+|glvl|ggame)$", f.stem):
                continue
            try:
                text, grid = translate(f)
            except Exception as e:  # a game we can't read is just skipped
                text, grid = None, f"error {e}"
            for g in level_maps(f, f.read_text(errors="ignore")):
                maps.write("\n".join(g) + "\n\n")
            if text is None:
                skipped[grid] = skipped.get(grid, 0) + 1
                continue
            (OUT / f"{f.stem}.game").write_text(text)
            made += 1
    print(f"translated {made} games into {OUT}; skipped {skipped}", file=sys.stderr)


if __name__ == "__main__":
    main()
