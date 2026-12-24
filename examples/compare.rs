//! Development check: do the Rust vectors match the Python ones from the first tests?
//! compare <model> <clips.json> <folder of .npy> <how many>
use std::{path::Path, time::Instant};
use thatclip::{model, video};
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let clips: serde_json::Value = serde_json::from_slice(&std::fs::read(&a[2])?)?;
    let t = Instant::now();
    let v = model::Vision::load(Path::new(&a[1]))?;
    println!("model loaded in {:.1?}", t.elapsed());
    let (mut n, mut dec, mut gpu, mut low, mut sum) = (0, 0.0, 0.0, 1f32, 0.0);
    for c in clips.as_array().unwrap().iter().take(a[4].parse()?) {
        let p = Path::new(c["path"].as_str().unwrap());
        let t = Instant::now();
        let mut px = Vec::new();
        video::frames(p, &video::probe(p)?, |_, f| { px.push(model::pixels(&f)); true })?;
        dec += t.elapsed().as_secs_f64();
        let t = Instant::now();
        let mut e = Vec::new();
        for b in px.chunks(16) { e.extend(v.embed(b.concat())?); }
        gpu += t.elapsed().as_secs_f64();
        let raw = std::fs::read(Path::new(&a[3]).join(format!("{:04}.npy", c["id"].as_u64().unwrap())))?;
        let start = 10 + u16::from_le_bytes([raw[8], raw[9]]) as usize;
        let old: Vec<f32> = raw[start..].chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let cos: Vec<f32> = e.iter().zip(old.chunks(768)).map(|(x, y)| x.iter().zip(y).map(|(p, q)| p * q).sum()).collect();
        let worst = cos.iter().copied().fold(1.0, f32::min);
        println!("clip {:>2}: {:>2} frames, python {:>2}, worst match {worst:.4}", c["id"], e.len(), old.len() / 768);
        n += e.len(); low = low.min(worst); sum += cos.iter().sum::<f32>();
    }
    println!("{n} frames | average match {:.4}, worst {low:.4} | decode {dec:.1}s, model {gpu:.1}s ({:.1} frames/s)", sum / n as f32, n as f64 / gpu);
    Ok(())
}
