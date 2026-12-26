"""Counts the words of texts whose copyright has expired, for crates/omr-core/src/prose.txt:

    python3 tools/testdata/prose_words.py elberfelder-1905.txt english.txt... > crates/omr-core/src/prose.txt

The first text is German, the others are English. They come from
https://github.com/scrollmapper/bible_databases (formats/txt/GerElb1905.txt) and from the "gutenberg" corpus of
https://github.com/nltk/nltk_data.
"""

import collections
import re
import sys

WORD = re.compile(r"[^\W\d_]+(?:'[^\W\d_]+)?")
COMMON = {"de": 1200, "en": 1000}
ALL = {"de": 7000, "en": 5000}
LEAST = 4


def count(texts):
    """Words, the most frequent ones first. Those at the beginning of a sentence count as in the middle of it."""
    inside, first = collections.Counter(), collections.Counter()
    for text in texts:
        text = re.sub(r"\[\d+:\d+\]|_", "", text).replace("’", "'")
        for m in WORD.finditer(text):
            before = text[max(0, m.start() - 3) : m.start()].strip()
            begins = not before or before[-1] in ".!?:»«\"„“'"
            (first if begins else inside)[m.group()] += 1
    all = collections.Counter(inside)
    for word, n in first.items():
        small = word[0].lower() + word[1:]
        all[small if inside[small] >= inside[word] else word] += n
    return [w for w, n in all.most_common() if n >= LEAST and len(w) > 1 and not w.isupper()]


def main():
    texts = [open(p, encoding="utf-8", errors="replace").read() for p in sys.argv[1:]]
    for language, own in (("de", texts[:1]), ("en", texts[1:])):
        words = count(own)[: ALL[language]]
        for part in (words[: COMMON[language]], words[COMMON[language] :]):
            print(f"{language}: {' '.join(part)}")


main()
