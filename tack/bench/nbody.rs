struct Body { x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, mass: f64 }
fn advance(b: &mut Vec<Body>, dt: f64) {
    let n = b.len();
    for i in 0..n {
        for j in i + 1..n {
            let (dx, dy, dz) = (b[i].x - b[j].x, b[i].y - b[j].y, b[i].z - b[j].z);
            let d2 = dx * dx + dy * dy + dz * dz;
            let mag = dt / (d2 * d2.sqrt());
            let (mi, mj) = (b[i].mass * mag, b[j].mass * mag);
            b[i].vx -= dx * mj; b[i].vy -= dy * mj; b[i].vz -= dz * mj;
            b[j].vx += dx * mi; b[j].vy += dy * mi; b[j].vz += dz * mi;
        }
    }
    for p in b.iter_mut() { p.x += dt * p.vx; p.y += dt * p.vy; p.z += dt * p.vz; }
}
fn energy(b: &[Body]) -> f64 {
    let mut e = 0.0;
    for i in 0..b.len() {
        e += 0.5 * b[i].mass * (b[i].vx * b[i].vx + b[i].vy * b[i].vy + b[i].vz * b[i].vz);
        for j in i + 1..b.len() {
            let (dx, dy, dz) = (b[i].x - b[j].x, b[i].y - b[j].y, b[i].z - b[j].z);
            e -= b[i].mass * b[j].mass / (dx * dx + dy * dy + dz * dz).sqrt();
        }
    }
    e
}
fn body(v: [f64; 7]) -> Body { Body { x: v[0], y: v[1], z: v[2], vx: v[3], vy: v[4], vz: v[5], mass: v[6] } }
fn main() {
    let mut b = vec![
        body([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 39.5]),
        body([4.84, -1.16, -0.10, 0.60, 2.81, -0.02, 0.037]),
        body([8.34, 4.12, -0.40, -1.01, 1.82, 0.008, 0.011]),
        body([12.89, -15.11, -0.22, 1.08, 0.86, -0.01, 0.0017]),
        body([15.37, -25.9, 0.179, 0.979, 0.594, -0.034, 0.002]),
    ];
    for _ in 0..20_000_000 { advance(&mut b, 0.001); }
    println!("{}", energy(&b));
}
