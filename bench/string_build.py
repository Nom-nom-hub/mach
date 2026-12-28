# String building benchmark: join the numbers 0..N-1 with newlines, one append at a time.
n = 50000
s = ""
i = 0
while i < n:
    s += str(i) + "\n"
    i += 1
print(len(s))
