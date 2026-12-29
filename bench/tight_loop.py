# Tight loop benchmark: sum (i * 3) % 7 for i in 0..N.
n = 20000000
total = 0
i = 0
while i < n:
    total += (i * 3) % 7
    i += 1
print(total)
