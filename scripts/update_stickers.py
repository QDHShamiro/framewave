#!/usr/bin/env python3
"""Builds Framewave's sticker bundle in crates/fw-media/assets/stickers/.

Standard library only. Run it with `python -I` and pass every downloaded
file as an argument: downloads are only read, never imported or run.

1. List the Noto Emoji files to fetch (a curl config) and fetch them:

     python -I scripts/update_stickers.py noto-urls \
         --emoji-test dl/unicode/emoji-test.txt --commit <noto sha> \
         --dir dl/noto-svg > noto.curl
     curl -fsSL --parallel -K noto.curl

2. Build the bundle:

     python -I scripts/update_stickers.py build \
         --lucide-zip dl/lucide/lucide-icons-<version>.zip --lucide-version <version> \
         --lucide-license dl/lucide-license/LICENSE \
         --noto-dir dl/noto-svg --noto-license dl/noto-license/LICENSE --commit <noto sha> \
         --emoji-test dl/unicode/emoji-test.txt --unicode-version 18.0.0 \
         --unicode-license dl/unicode-license/license.txt

Sources: Lucide release zip (ISC, parts MIT from Feather), Noto Emoji SVGs
from googlefonts/noto-emoji at one pinned commit (Apache-2.0) and Unicode
emoji-test.txt (Unicode License v3). See the README section "Stickers".
"""

import argparse
import hashlib
import json
import re
import sys
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
OUT = REPO / "crates" / "fw-media" / "assets" / "stickers"
BUDGET = 4 * 1024 * 1024
NOTO_RAW = "https://raw.githubusercontent.com/googlefonts/noto-emoji/{commit}/2D/svg/{file}"

# Popular emoji bundled with Framewave (names as in emoji-test.txt). Every
# other emoji is fetched on first use from the same pinned Noto commit.
POPULAR = """
# smileys
grinning face; grinning face with big eyes; grinning face with smiling eyes
beaming face with smiling eyes; grinning squinting face; grinning face with sweat
rolling on the floor laughing; face with tears of joy; slightly smiling face
upside-down face; melting face; winking face; smiling face with smiling eyes
smiling face with halo; smiling face with hearts; smiling face with heart-eyes
star-struck; face blowing a kiss; face savoring food; face with tongue
winking face with tongue; zany face; squinting face with tongue; money-mouth face
smiling face with open hands; face with hand over mouth; shushing face
thinking face; saluting face; zipper-mouth face; face with raised eyebrow
neutral face; expressionless face; face without mouth; face with rolling eyes
smirking face; unamused face; grimacing face; lying face; shaking face
relieved face; pensive face; sleepy face; drooling face; sleeping face
face with medical mask; nauseated face; face vomiting; hot face; cold face
woozy face; face with spiral eyes; exploding head; cowboy hat face
partying face; disguised face; smiling face with sunglasses; nerd face
face with monocle; confused face; worried face; slightly frowning face
face with open mouth; astonished face; flushed face; pleading face
face holding back tears; anxious face with sweat; crying face
loudly crying face; face screaming in fear; disappointed face; weary face
tired face; yawning face; face with steam from nose; enraged face; angry face
face with symbols on mouth; smiling face with horns; skull; pile of poo
clown face; ghost; alien; robot; see-no-evil monkey; hear-no-evil monkey
speak-no-evil monkey
# hearts and feelings
red heart; orange heart; yellow heart; green heart; blue heart; light blue heart
purple heart; brown heart; black heart; grey heart; white heart; pink heart
broken heart; heart on fire; mending heart; heart exclamation; two hearts
revolving hearts; beating heart; growing heart; sparkling heart; heart with arrow
heart with ribbon; love letter; kiss mark; hundred points; anger symbol
collision; dizzy; sweat droplets; dashing away; speech balloon; thought balloon
right anger bubble; zzz; eyes; brain
# signs
sparkles; fire; check mark button; check mark; cross mark; cross mark button
warning; red exclamation mark; red question mark; double exclamation mark
exclamation question mark; prohibited; no entry; stop sign; plus; minus
multiply; heavy dollar sign; red circle; green circle; blue circle
NEW button; FREE button; COOL button; UP! button; SOS button; OK button
VS button; TOP arrow; SOON arrow; recycling symbol
# arrows and media
up arrow; down arrow; right arrow; left arrow; up-right arrow; down-right arrow
down-left arrow; up-left arrow; left-right arrow; up-down arrow
right arrow curving up; right arrow curving down; counterclockwise arrows button
play button; reverse button; pause button; stop button; record button
fast-forward button; next track button; repeat button; shuffle tracks button
# hands and people
thumbs up; thumbs down; clapping hands; raising hands; folded hands; waving hand
OK hand; victory hand; crossed fingers; love-you gesture; sign of the horns
call me hand; backhand index pointing left; backhand index pointing right
backhand index pointing up; backhand index pointing down; index pointing up
index pointing at the viewer; raised fist; oncoming fist; raised hand
hand with fingers splayed; flexed biceps; writing hand; open hands
palms up together; handshake; pinched fingers; heart hands
person facepalming; person shrugging; man technologist; woman technologist
man dancing; woman dancing; person running; ninja
# celebration and things
party popper; confetti ball; balloon; wrapped gift; birthday cake; trophy
sports medal; 1st place medal; 2nd place medal; 3rd place medal; crown
gem stone; money bag; money with wings; dollar banknote; coin; credit card
chart increasing; chart decreasing; bar chart; bullseye; light bulb
round pushpin; pushpin; bell; bell with slash; musical note; musical notes
microphone; headphone; camera; camera with flash; movie camera; clapper board
video camera; television; video game; joystick; laptop; desktop computer
mobile phone; telephone receiver; alarm clock; stopwatch; hourglass done
hourglass not done; calendar; memo; pencil; magnifying glass tilted left
locked; unlocked; key; hammer; wrench; gear; link; paperclip; scissors
package; envelope; megaphone; loudspeaker; muted speaker; battery
electric plug; rocket; airplane; automobile; police car light; ticket
crystal ball; magic wand; puzzle piece; bomb; fireworks; sparkler
jack-o-lantern; Christmas tree; shopping cart; graduation cap; briefcase
globe showing Europe-Africa; house
# weather and plants
sun; sun with face; sun behind cloud; cloud; cloud with rain
cloud with lightning and rain; snowflake; snowman; rainbow
umbrella with rain drops; high voltage; tornado; water wave; droplet
crescent moon; full moon; comet; four leaf clover; seedling; rose
sunflower; cherry blossom; tulip; palm tree; maple leaf; cactus
# food
pizza; hamburger; french fries; hot dog; taco; popcorn; doughnut; cookie
soft ice cream; lollipop; hot beverage; cup with straw; beer mug
clinking beer mugs; clinking glasses; bottle with popping cork; red apple
banana; watermelon; strawberry; avocado; cherries; hot pepper
# animals
dog face; cat face; rabbit face; fox; bear; panda; tiger face; lion; pig face
frog; monkey face; penguin; baby chick; unicorn; dragon; T-Rex; snake; turtle
butterfly; honeybee; octopus; tropical fish; dolphin; shark; owl; paw prints
# sports
soccer ball; basketball; american football; tennis; boxing glove; goal net
"""


def popular_names():
    names = []
    for line in POPULAR.splitlines():
        line = line.strip()
        if line and not line.startswith("#"):
            names += [n.strip() for n in line.split(";") if n.strip()]
    if len(set(n.lower() for n in names)) != len(names):
        sys.exit("POPULAR lists a name twice")
    return names


def read_emoji_test(path):
    """[(name, emoji)] for every fully-qualified emoji, in file order."""
    out = []
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        if "; fully-qualified" not in line:
            continue
        codes, rest = line.split(";", 1)
        m = re.match(r"\s*fully-qualified\s*#\s*\S+\s+E\d+\.\d+\s+(.+)$", rest)
        if not m:
            sys.exit(f"cannot read emoji-test line: {line}")
        out.append((m.group(1).strip(), "".join(chr(int(c, 16)) for c in codes.split())))
    if len(out) < 3000 or len({n for n, _ in out}) != len(out):
        sys.exit(f"emoji-test.txt looks wrong ({len(out)} fully-qualified entries)")
    return out


def noto_code(emoji):
    """Noto file code: code points without U+FE0F, 4+ hex digits, joined by _."""
    return "_".join(f"{ord(c):04x}" for c in emoji if c != "\ufe0f")


def popular(emoji_test):
    by_name = {n.lower(): e for n, e in read_emoji_test(emoji_test)}
    missing = [n for n in popular_names() if n.lower() not in by_name]
    if missing:
        sys.exit(f"not in emoji-test.txt: {', '.join(missing)}")
    return [(n, by_name[n.lower()]) for n in popular_names()]


def minify(svg):
    """Drops comments, XML declarations and whitespace; drawing data stays."""
    svg = re.sub(r"<!--.*?-->", "", svg, flags=re.S)
    svg = re.sub(r"<\?xml.*?\?>", "", svg, flags=re.S)
    svg = re.sub(r"\s+", " ", svg)
    svg = re.sub(r">\s+<", "><", svg)
    svg = re.sub(r"\s+(/?>)", r"\1", svg)
    return svg.strip()


def clean_noto(svg, name):
    """Minified Noto SVG. Illustrator exports also lose their DOCTYPE (its
    entities are written out) and their private <i:aipgf> data, which no
    SVG renderer draws."""
    svg = re.sub(r"<!--.*?-->", "", svg, flags=re.S)
    doctype = re.search(r"<!DOCTYPE[^\[>]*(?:\[(.*?)\])?\s*>", svg, flags=re.S)
    if doctype:
        entities = re.findall(r'<!ENTITY\s+([\w.-]+)\s+"([^"&<]*)"\s*>', doctype.group(1) or "")
        svg = svg[: doctype.start()] + svg[doctype.end():]
        for key, value in entities:
            svg = svg.replace(f"&{key};", value)
    svg = re.sub(r"<i:aipgf\b.*?</i:aipgf>", "", svg, flags=re.S)
    left = set(re.findall(r"&([\w.-]+);", svg)) - {"amp", "lt", "gt", "quot", "apos"}
    if left or "<!" in svg.replace("<![CDATA[", ""):
        sys.exit(f"{name}: cannot clean up {sorted(left) or 'a declaration'}")
    return minify(svg)


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def write_map(path, pairs, as_object=True):
    """JSON with one entry per line, so diffs stay readable."""
    rows = [
        (f"{json.dumps(k)}:{json.dumps(v, ensure_ascii=False)}" if as_object
         else json.dumps([k, v], ensure_ascii=False))
        for k, v in pairs
    ]
    open_, close = ("{", "}") if as_object else ("[", "]")
    text = open_ + "\n" + ",\n".join(rows) + "\n" + close + "\n"
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


def write_text(path, text):
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text.replace("\r\n", "\n"))


def cmd_noto_urls(a):
    for _, emoji in popular(a.emoji_test):
        file = f"emoji_u{noto_code(emoji)}.svg"
        print(f'url = "{NOTO_RAW.format(commit=a.commit, file=file)}"')
        print(f'output = "{Path(a.dir) / file}"'.replace("\\", "/"))


def lucide_icons(zip_path):
    """[(name, svg)] and [(old name, name)] from the Lucide release zip."""
    icons, aliases = {}, {}
    with zipfile.ZipFile(zip_path) as z:
        for info in z.infolist():
            m = re.fullmatch(r"icons/([a-z0-9-]+)\.(svg|json)", info.filename)
            if not m:
                continue
            name, data = m.group(1), z.read(info).decode("utf-8")
            if m.group(2) == "json":
                for alias in json.loads(data).get("aliases") or []:
                    alias = alias if isinstance(alias, str) else alias.get("name", "")
                    aliases.setdefault(alias, set()).add(name)
                continue
            svg = minify(data)
            if 'viewBox="0 0 24 24"' not in svg or 'stroke="currentColor"' not in svg:
                sys.exit(f"{info.filename} is not a 24x24 currentColor icon")
            icons[name] = svg
    if len(icons) < 1000:
        sys.exit(f"only {len(icons)} icons in {zip_path}")
    # Old names that now belong to another icon or to two icons are dropped.
    old = {a: next(iter(n)) for a, n in aliases.items()
           if re.fullmatch(r"[a-z0-9-]+", a) and a not in icons and len(n) == 1}
    return sorted(icons.items()), sorted((a, n) for a, n in old.items() if n in icons)


def cmd_build(a):
    OUT.mkdir(parents=True, exist_ok=True)
    icons, aliases = lucide_icons(a.lucide_zip)
    write_map(OUT / "lucide.json", icons)
    write_map(OUT / "lucide-aliases.json", aliases)

    names = read_emoji_test(a.emoji_test)
    write_map(OUT / "emoji-names.json", names, as_object=False)

    noto, rows = [], []
    for name, emoji in popular(a.emoji_test):
        file = Path(a.noto_dir) / f"emoji_u{noto_code(emoji)}.svg"
        if not file.is_file():
            sys.exit(f"missing {file}; run noto-urls and curl first")
        raw = file.read_bytes()
        try:
            text = raw.decode("utf-8")
        except UnicodeDecodeError:
            text = raw.decode("latin-1")
        noto.append((noto_code(emoji), clean_noto(text, file.name)))
        rows.append(f"| {emoji} | {name} | `{file.name}` | `{sha256(file)}` |")
    write_map(OUT / "noto.json", sorted(noto))

    apache = (REPO / "LICENSE-APACHE").read_text(encoding="utf-8")
    write_text(OUT / "LICENSE-lucide.txt", Path(a.lucide_license).read_text(encoding="utf-8"))
    write_text(
        OUT / "LICENSE-noto.txt",
        "Noto Emoji SVGs (noto.json and emoji fetched on demand) from\n"
        f"https://github.com/googlefonts/noto-emoji/tree/{a.commit}/2D/svg\n\n"
        + Path(a.noto_license).read_text(encoding="utf-8").strip()
        + "\n\n---\n\n" + apache,
    )
    write_text(OUT / "LICENSE-unicode.txt", Path(a.unicode_license).read_text(encoding="utf-8"))

    lv, uv, c = a.lucide_version, a.unicode_version, a.commit
    sources = f"""# Sticker sources

Made by `scripts/update_stickers.py build`; do not edit by hand. SVGs are
minified (comments, XML declarations and whitespace removed; Illustrator
exports also lose their DOCTYPE, whose entities are written out, and their
private `<i:aipgf>` data). The drawing data is unchanged.

| Bundle file | Source | Version | SHA-256 of the download |
|---|---|---|---|
| lucide.json ({len(icons)} icons), lucide-aliases.json ({len(aliases)} old names) | https://github.com/lucide-icons/lucide/releases/download/{lv}/lucide-icons-{lv}.zip | Lucide {lv} | `{sha256(a.lucide_zip)}` |
| LICENSE-lucide.txt | https://raw.githubusercontent.com/lucide-icons/lucide/{lv}/LICENSE | Lucide {lv} | `{sha256(a.lucide_license)}` |
| noto.json ({len(noto)} emoji) | {NOTO_RAW.format(commit=c, file="emoji_u<code>.svg")} | noto-emoji commit `{c}` | per file below |
| LICENSE-noto.txt | {NOTO_RAW.format(commit=c, file="LICENSE")}, plus the Apache-2.0 text from LICENSE-APACHE | noto-emoji commit `{c}` | `{sha256(a.noto_license)}` |
| emoji-names.json ({len(names)} names) | https://www.unicode.org/Public/{uv}/emoji/emoji-test.txt | Unicode {uv} | `{sha256(a.emoji_test)}` |
| LICENSE-unicode.txt | https://www.unicode.org/license.txt | Unicode License v3 | `{sha256(a.unicode_license)}` |

Emoji outside noto.json are downloaded on first use from the same noto-emoji
commit into `~/.framewave/stickers/noto/` (or `$FRAMEWAVE_HOME/stickers/noto/`).

## Bundled Noto Emoji files

| Emoji | Name | File | SHA-256 |
|---|---|---|---|
""" + "\n".join(rows) + "\n"
    write_text(OUT / "SOURCES.md", sources)

    total = sum(f.stat().st_size for f in OUT.iterdir() if f.suffix in (".json", ".txt"))
    print(f"{len(icons)} icons, {len(noto)} emoji, {len(names)} names, {total} bytes embedded")
    if total > BUDGET:
        sys.exit(f"bundle is {total} bytes, more than the {BUDGET} byte budget")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    u = sub.add_parser("noto-urls", help="print a curl config for the bundled Noto emoji")
    u.add_argument("--emoji-test", required=True)
    u.add_argument("--commit", required=True)
    u.add_argument("--dir", required=True)
    b = sub.add_parser("build", help="write the bundle into crates/fw-media/assets/stickers")
    for arg in ["lucide-zip", "lucide-version", "lucide-license", "noto-dir", "noto-license",
                "commit", "emoji-test", "unicode-version", "unicode-license"]:
        b.add_argument(f"--{arg}", required=True)
    a = p.parse_args()
    {"noto-urls": cmd_noto_urls, "build": cmd_build}[a.cmd](a)


if __name__ == "__main__":
    main()
