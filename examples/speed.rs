use std::{path::Path, time::Instant};
use thatclip::model;
fn main() -> anyhow::Result<()> {
    let v = model::Vision::load(Path::new(&std::env::args().nth(1).unwrap()))?;
    for b in [1, 8, 16, 32] {
        let px = vec![0.1f32; b * 3 * 224 * 224];
        v.embed(px.clone())?;
        let t = Instant::now();
        for _ in 0..(64 / b).min(8) { v.embed(px.clone())?; }
        println!("batch {b}: {:.1} frames/s", ((64 / b).min(8) * b) as f64 / t.elapsed().as_secs_f64());
    }
    Ok(())
}
