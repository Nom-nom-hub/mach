# File reading benchmark: scan every byte of a text file and count lines, words and bytes.
import sys

with open(sys.argv[1], "r", encoding="utf-8", errors="surrogateescape", newline="") as f:
    text = f.read()
lines = 0
words = 0
in_word = False
n = len(text)
i = 0
while i < n:
    c = text[i]
    if c == "\n":
        lines += 1
    if c == " " or c == "\n" or c == "\t" or c == "\r":
        in_word = False
    else:
        if not in_word:
            words += 1
            in_word = True
    i += 1
print(lines, words, n)
