def make(n):
    return [[float(i * j % 7) + 0.5 for j in range(n)] for i in range(n)]

def multiply(a, b):
    n = len(a)
    c = [[0.0] * n for _ in range(n)]
    for i in range(n):
        for k in range(n):
            x = a[i][k]
            for j in range(n):
                c[i][j] += x * b[k][j]
    return c

total = 0.0
for row in multiply(make(1000), make(1000)):
    for x in row:
        total += x
print(total)
