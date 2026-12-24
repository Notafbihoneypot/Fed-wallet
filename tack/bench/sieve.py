n = 100_000_000
composite = [False] * (n + 1)
count = 0
for i in range(2, n + 1):
    if composite[i]: continue
    count += 1
    j = i * i
    while j <= n:
        composite[j] = True
        j += i
print(count)
