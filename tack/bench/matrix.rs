fn make(n: usize) -> Vec<Vec<f64>> {
    let mut m = vec![vec![0.0; n]; n];
    for i in 0..n { for j in 0..n { m[i][j] = (i * j % 7) as f64 + 0.5; } }
    m
}
fn multiply(a: &Vec<Vec<f64>>, b: &Vec<Vec<f64>>) -> Vec<Vec<f64>> {
    let n = a.len();
    let mut c = vec![vec![0.0; n]; n];
    for i in 0..n { for k in 0..n {
        let x = a[i][k];
        for j in 0..n { c[i][j] += x * b[k][j]; }
    } }
    c
}
fn main() {
    let c = multiply(&make(1000), &make(1000));
    let mut total = 0.0;
    for row in &c { for x in row { total += x; } }
    println!("{total:.1}");
}
