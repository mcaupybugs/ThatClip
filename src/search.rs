//! Compares a sentence with every frame. Plain arithmetic is quick enough for hundreds of hours.

use crate::{model::DIM, store::Video};
use rayon::prelude::*;
use serde::Serialize;

/// Frames with less detail than this are camera smears or blank surfaces, and match almost anything.
pub const BLURRY: f32 = 130.0;

#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    pub video: i64,
    pub sec: u32,
    pub score: f32,
    pub path: String,
    pub name: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub secs: Vec<u32>,
    /// How well each of `secs` matches, from 0 to 1.
    pub trace: Vec<f32>,
}

/// The best moment of each video, best first.
pub fn search(videos: &[Video], query: &[f32], limit: usize) -> Vec<Hit> {
    let scored: Vec<(usize, usize, Vec<f32>)> = videos
        .par_iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let s: Vec<f32> = v
                .vecs
                .chunks_exact(DIM)
                .map(|f| f.iter().zip(query).map(|(a, b)| a * b).sum())
                .collect();
            let best = (0..s.len())
                .filter(|&k| v.sharp[k] >= BLURRY)
                .max_by(|&a, &b| s[a].total_cmp(&s[b]))?;
            Some((i, best, s))
        })
        .collect();

    let mut all: Vec<f32> = scored.iter().flat_map(|(_, _, s)| s.iter().copied()).collect();
    if all.is_empty() {
        return Vec::new();
    }
    let quarter = all.len() / 4;
    let usual = *all.select_nth_unstable_by(quarter, f32::total_cmp).1;
    let top = scored.iter().map(|(_, b, s)| s[*b]).fold(f32::MIN, f32::max);
    let range = (top - usual).max(1e-4);

    let mut order: Vec<usize> = (0..scored.len()).collect();
    order.sort_by(|&a, &b| scored[b].2[scored[b].1].total_cmp(&scored[a].2[scored[a].1]));
    order
        .into_iter()
        .take(limit)
        .map(|i| {
            let (v, best, s) = (&videos[scored[i].0], scored[i].1, &scored[i].2);
            Hit {
                video: v.id,
                sec: v.secs[best],
                score: s[best],
                path: v.path.clone(),
                name: v.path.rsplit(['/', '\\']).next().unwrap_or(&v.path).to_string(),
                duration: v.duration,
                width: v.width,
                height: v.height,
                secs: v.secs.clone(),
                trace: s.iter().map(|x| ((x - usual) / range).clamp(0.0, 1.0)).collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(id: i64, frames: &[(usize, f32)]) -> Video {
        let mut v = Video { id, path: format!("/x/{id}.mov"), ..Default::default() };
        for (i, (axis, sharp)) in frames.iter().enumerate() {
            let mut f = vec![0.0; DIM];
            f[*axis] = 1.0;
            v.vecs.extend(f);
            v.secs.push(i as u32);
            v.sharp.push(*sharp);
        }
        v
    }

    #[test]
    fn finds_the_second_and_skips_blurry_frames() {
        let videos = [video(1, &[(0, 500.0), (1, 500.0)]), video(2, &[(1, 10.0), (0, 500.0)]), video(3, &[(1, 1.0)])];
        let mut q = vec![0.0; DIM];
        q[1] = 1.0;
        let hits = search(&videos, &q, 5);
        assert_eq!((hits[0].video, hits[0].sec), (1, 1));
        assert_eq!((hits[1].video, hits[1].sec), (2, 1));
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].trace, [0.0, 1.0]);
    }

    #[test]
    fn an_empty_library_finds_nothing() {
        assert!(search(&[], &vec![0.0; DIM], 5).is_empty());
    }
}
