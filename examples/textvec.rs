use std::path::Path;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let t = thatclip::model::Text::load(Path::new(&a[0]))?;
    println!("{}", serde_json::to_string(&a[1..].iter().map(|q| t.embed(q).unwrap()).collect::<Vec<_>>())?);
    Ok(())
}
