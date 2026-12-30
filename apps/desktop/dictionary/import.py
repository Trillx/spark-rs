"""Rebuild the desktop dictionary from the English Speller Database.

    git clone --depth 1 --branch rel-2026.02.25 https://github.com/en-wl/wordlist-diff.git
    apt-get download wamerican-large=2020.12.07-4build1 wbritish-large=2020.12.07-4build1
    for deb in w*large_2020.12.07-4build1_all.deb; do dpkg-deb -x "$deb" scowl; done
    python3 apps/desktop/dictionary/import.py wordlist-diff scowl/usr/share

The generated data and notices ship with the app. No download at build or run time.
"""
import json
from pathlib import Path
import re
import sys
from textwrap import wrap

source, scowl = map(Path, sys.argv[1:])
dest = Path(__file__).parent
entries = set()
for path in source.glob("en_*.txt"):
    for word in path.read_text(encoding="utf-8").splitlines():
        # Match the tokens the editor checks. Apostrophes, numbers, accented
        # characters and hyphens already keep a token out of autocorrect.
        if word.isascii() and word.isalpha():
            entries.add(word)

# Recognize names, acronyms and words marked offensive or vulgar, but never
# offer them as replacements. The flags are on the lemma and its inflections.
words = {w for w in entries if w.islower()}
for line in (source / "scowl.txt").read_text(encoding="utf-8").splitlines():
    if "(offensive-" in line or "(vulgar-" in line:
        lemma, _, forms = line.partition(" <")
        words.discard(lemma.split()[-1])
        words.difference_update(re.findall(r"[a-z]{3,}", forms.partition("):")[2]))

# The older SCOWL lists include additional names and alternative inflections
# (e.g. "Aetna" and "benefitted"). Recognize them without suggesting them.
for region in ("american", "british"):
    path = scowl / "dict" / f"{region}-english-large"
    for word in path.read_text(encoding="utf-8").splitlines():
        if word.isascii() and word.isalpha():
            entries.add(word)

# "im" and "ive" are listed as affixes. Keep the composer's contractions.
entries -= {"im", "ive"}
words -= {"im", "ive"}
keep = {w.lower() for w in entries} - words
assert len(words) > 130_000 and len(keep) > 15_000


def rows(items):
    return wrap(" ".join(sorted(items)), width=180)


data = {"words": rows(words), "keep": rows(keep)}
(dest / "english.json").write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
copyright = (source / "Copyright").read_text(encoding="utf-8")
main = copyright.split("\n===")[0]
australian = copyright.split("=== AU\n")[1].split("\n===")[0]
older = (scowl / "doc/wamerican-large/copyright").read_text(encoding="utf-8")
notice = f"""English Speller Database, release 2026.02.25
https://github.com/en-wl/wordlist-diff/tree/rel-2026.02.25

The desktop dictionary combines the US, British, Canadian and Australian
speller lists, filtered for alphabetic words and folded to lowercase.

{main}{australian}
Additional recognized spellings from SCOWL 2020.12.07

Adapted from wamerican-large and wbritish-large. Only additional alphabetic
entries are included, in lowercase, to prevent unwanted replacements.

{older}"""
lines = [line.rstrip() for line in notice.splitlines()]
(dest / "NOTICE.txt").write_text("\n".join(lines).rstrip() + "\n", encoding="utf-8")
