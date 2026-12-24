//! For development: fetch <model>, index <data dir> <model> <folder>..., search <data dir> <model> <words>...,
//! or json (the same as search, for programs).
use std::{path::Path, time::Instant};
use thatclip::{index, model, search, store::Store};
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "fetch" {
        return thatclip::fetch::model(Path::new(&a[1]), |_| ());
    }
    let (db, m) = (Path::new(&a[1]).join("index.db"), Path::new(&a[2]));
    std::fs::create_dir_all(&a[1])?;
    if a[0] == "index" {
        let mut s = Store::open(&db)?;
        for f in &a[3..] { s.add_folder(f)?; }
        let t = Instant::now();
        let mut frames = 0;
        index::run(&db, m, std::env::var_os("BREAKS").is_some(), &Default::default(), |p| println!("{:>4.0}s {p:?}", t.elapsed().as_secs_f32()), |v| frames += v.secs.len(), |g| println!("gone {g:?}"))?;
        for (path, why) in s.failures()? { println!("couldn't read {path}: {why}"); }
        println!("{frames} frames in {:.1?}", t.elapsed());
    } else {
        let videos = Store::open(&db)?.load()?;
        let text = model::Text::load(m)?;
        for q in &a[3..] {
            let t = Instant::now();
            let v = text.embed(q)?;
            let hits = search::search(&videos, &v, 5);
            if a[0] == "json" {
                println!("{}", serde_json::json!({ "words": q, "hits": hits }));
                continue;
            }
            println!("\n{q}  ({:.0?})", t.elapsed());
            for h in hits { println!("  {:.3} {:>3}s {}", h.score, h.sec, h.path); }
        }
    }
    Ok(())
}
