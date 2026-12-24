//! CLIP ViT-L/14. Turns pictures and sentences into vectors that can be compared.

use anyhow::Result;
use candle_core::{D, DType, Device, Tensor};
use candle_nn::{Conv2d, Conv2dConfig, LayerNorm, Linear, Module, VarBuilder, ops};
use image::{ImageFormat, RgbImage, codecs::jpeg::JpegEncoder, imageops};
use instant_clip_tokenizer::Tokenizer;
use std::path::Path;

pub const DIM: usize = 768;
pub const SIDE: usize = 224;
const MEAN: [f32; 3] = [0.48145466, 0.4578275, 0.40821073];
const STD: [f32; 3] = [0.26862954, 0.261_302_6, 0.275_777_1];
const CONTEXT: usize = 77;

/// The fastest device here, and the number format it likes.
pub fn device() -> (Device, DType) {
    #[cfg(target_os = "macos")]
    if let Ok(d) = Device::new_metal(0) {
        return (d, DType::F16);
    }
    #[cfg(feature = "cuda")]
    if let Ok(d) = Device::new_cuda(0) {
        return (d, DType::F16);
    }
    (Device::Cpu, DType::F32)
}

struct Block {
    ln_1: LayerNorm,
    ln_2: LayerNorm,
    qkv: Linear,
    out: Linear,
    up: Linear,
    down: Linear,
    heads: usize,
}

impl Block {
    fn load(vb: VarBuilder, width: usize, heads: usize) -> Result<Self> {
        let a = vb.pp("attn");
        Ok(Self {
            ln_1: norm(vb.pp("ln_1"), width)?,
            ln_2: norm(vb.pp("ln_2"), width)?,
            qkv: Linear::new(
                a.get((width * 3, width), "in_proj_weight")?,
                Some(a.get(width * 3, "in_proj_bias")?),
            ),
            out: candle_nn::linear(width, width, a.pp("out_proj"))?,
            up: candle_nn::linear(width, width * 4, vb.pp("mlp.c_fc"))?,
            down: candle_nn::linear(width * 4, width, vb.pp("mlp.c_proj"))?,
            heads,
        })
    }

    fn forward(&self, x: &Tensor, mask: Option<&Tensor>) -> candle_core::Result<Tensor> {
        let (b, n, w) = x.dims3()?;
        let head = w / self.heads;
        let qkv = self
            .qkv
            .forward(&self.ln_1.forward(x)?)?
            .reshape((b, n, 3, self.heads, head))?
            .permute((2, 0, 3, 1, 4))?;
        let (q, k, v) = (
            qkv.get(0)?.contiguous()?,
            qkv.get(1)?.contiguous()?,
            qkv.get(2)?.contiguous()?,
        );
        let y = if x.device().is_metal() && mask.is_none() {
            ops::sdpa(&q, &k, &v, None, false, 1.0 / (head as f32).sqrt(), 1.0)?
        } else {
            let mut scores = (q.matmul(&k.transpose(2, 3)?.contiguous()?)? / (head as f64).sqrt())?;
            if let Some(m) = mask {
                scores = scores.broadcast_add(m)?;
            }
            ops::softmax_last_dim(&scores)?.matmul(&v)?
        };
        let y = y.transpose(1, 2)?.reshape((b, n, w))?;
        let x = (x + self.out.forward(&y)?)?;
        let y = self.up.forward(&self.ln_2.forward(&x)?)?;
        // This checkpoint was trained with "quick" GELU. The usual one gives slightly wrong vectors.
        let y = (&y * ops::sigmoid(&(&y * 1.702)?)?)?;
        &x + self.down.forward(&y)?
    }
}

fn norm(vb: VarBuilder, width: usize) -> Result<LayerNorm> {
    Ok(LayerNorm::new(vb.get(width, "weight")?, vb.get(width, "bias")?, 1e-5))
}

fn weights(path: &Path, dev: &Device, dtype: DType) -> Result<VarBuilder<'static>> {
    // SAFETY: the file is only ever written before it gets its final name, never while mapped.
    Ok(unsafe { VarBuilder::from_mmaped_safetensors(&[path], dtype, dev)? })
}

fn unit_rows(x: Tensor) -> Result<Vec<Vec<f32>>> {
    let x = x.to_dtype(DType::F32)?;
    let len = x.sqr()?.sum_keepdim(D::Minus1)?.sqrt()?;
    Ok(x.broadcast_div(&len)?.to_vec2()?)
}

/// The picture half. Big, so it is only loaded while indexing.
pub struct Vision {
    conv: Conv2d,
    class: Tensor,
    position: Tensor,
    ln_pre: LayerNorm,
    ln_post: LayerNorm,
    blocks: Vec<Block>,
    proj: Tensor,
    dev: Device,
    dtype: DType,
}

impl Vision {
    pub fn load(path: &Path) -> Result<Self> {
        let (dev, dtype) = device();
        let vb = weights(path, &dev, dtype)?.pp("visual");
        let w = 1024;
        let cfg = Conv2dConfig { stride: 14, ..Default::default() };
        Ok(Self {
            conv: Conv2d::new(vb.get((w, 3, 14, 14), "conv1.weight")?, None, cfg),
            class: vb.get(w, "class_embedding")?,
            position: vb.get((257, w), "positional_embedding")?,
            ln_pre: norm(vb.pp("ln_pre"), w)?,
            ln_post: norm(vb.pp("ln_post"), w)?,
            blocks: (0..24)
                .map(|i| Block::load(vb.pp(format!("transformer.resblocks.{i}")), w, 16))
                .collect::<Result<_>>()?,
            proj: vb.get((w, DIM), "proj")?,
            dev,
            dtype,
        })
    }

    /// `pixels` holds one or more pictures from [`pixels`], back to back.
    pub fn embed(&self, pixels: Vec<f32>) -> Result<Vec<Vec<f32>>> {
        let n = pixels.len() / (3 * SIDE * SIDE);
        let x = Tensor::from_vec(pixels, (n, 3, SIDE, SIDE), &self.dev)?.to_dtype(self.dtype)?;
        let x = self.conv.forward(&x)?.flatten_from(2)?.transpose(1, 2)?;
        let class = self.class.reshape((1, 1, ()))?.broadcast_as((n, 1, 1024))?;
        let x = Tensor::cat(&[&class, &x], 1)?.broadcast_add(&self.position)?;
        let mut x = self.ln_pre.forward(&x)?;
        for b in &self.blocks {
            x = b.forward(&x, None)?;
        }
        unit_rows(self.ln_post.forward(&x.get_on_dim(1, 0)?)?.matmul(&self.proj)?)
    }
}

/// The sentence half. Small enough to keep in memory.
pub struct Text {
    tokens: Tensor,
    position: Tensor,
    ln: LayerNorm,
    blocks: Vec<Block>,
    proj: Tensor,
    tokenizer: Tokenizer,
    dev: Device,
}

impl Text {
    pub fn load(path: &Path) -> Result<Self> {
        let (dev, dtype) = device();
        let vb = weights(path, &dev, dtype)?;
        Ok(Self {
            tokens: vb.get((49408, DIM), "token_embedding.weight")?,
            position: vb.get((CONTEXT, DIM), "positional_embedding")?,
            ln: norm(vb.pp("ln_final"), DIM)?,
            blocks: (0..12)
                .map(|i| Block::load(vb.pp(format!("transformer.resblocks.{i}")), DIM, 12))
                .collect::<Result<_>>()?,
            proj: vb.get((DIM, DIM), "text_projection")?,
            tokenizer: Tokenizer::new(),
            dev,
        })
    }

    pub fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let mut ids = vec![self.tokenizer.start_of_text()];
        self.tokenizer.encode(text, &mut ids);
        ids.truncate(CONTEXT - 1);
        ids.push(self.tokenizer.end_of_text());
        let ids: Vec<u32> = ids.iter().map(|t| t.to_u16() as u32).collect();
        let n = ids.len();
        // Each word only sees the words before it, so the padding CLIP was trained with can be left out.
        let mask: Vec<f32> = (0..n * n)
            .map(|i| if i % n > i / n { f32::NEG_INFINITY } else { 0.0 })
            .collect();
        let mask = Tensor::from_vec(mask, (n, n), &self.dev)?.to_dtype(self.tokens.dtype())?;
        let x = self.tokens.index_select(&Tensor::from_vec(ids, n, &self.dev)?, 0)?;
        let mut x = (x + self.position.narrow(0, 0, n)?)?.unsqueeze(0)?;
        for b in &self.blocks {
            x = b.forward(&x, Some(&mask))?;
        }
        let last = self.ln.forward(&x)?.get_on_dim(1, n - 1)?;
        Ok(unit_rows(last.matmul(&self.proj)?)?.remove(0))
    }
}

/// Shrinks a frame and cuts out the middle square, the way CLIP was trained.
pub fn pixels(img: &RgbImage) -> Vec<f32> {
    let (w, h) = img.dimensions();
    let side = SIDE as u32;
    let k = side as f32 / w.min(h) as f32;
    let (nw, nh) = (
        ((w as f32 * k).round() as u32).max(side),
        ((h as f32 * k).round() as u32).max(side),
    );
    let small = imageops::resize(img, nw, nh, imageops::FilterType::CatmullRom);
    let (x0, y0) = ((nw - side) / 2, (nh - side) / 2);
    let mut out = Vec::with_capacity(3 * SIDE * SIDE);
    for c in 0..3 {
        for y in 0..side {
            for x in 0..side {
                let v = small.get_pixel(x0 + x, y0 + y)[c] as f32 / 255.0;
                out.push((v - MEAN[c]) / STD[c]);
            }
        }
    }
    out
}

/// CLIP learned from JPEG photos, and matches words to frames a little better when they have been through one.
pub fn as_photo(img: &RgbImage) -> RgbImage {
    let mut jpg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpg, 80)
        .encode_image(img)
        .and_then(|_| image::load_from_memory_with_format(&jpg, ImageFormat::Jpeg))
        .map(|i| i.to_rgb8())
        .unwrap_or_else(|_| img.clone())
}

/// How much fine detail the sharpest parts of a frame have. Smears from a dropped camera score near zero,
/// while a sharp face in front of a blurred background still scores high.
pub fn sharpness(img: &RgbImage) -> f32 {
    const N: usize = 384;
    let g = imageops::resize(&imageops::grayscale(img), N as u32, N as u32, imageops::FilterType::Triangle);
    let at = |x: usize, y: usize| g.as_raw()[y * N + x] as f32;
    let tile = N / 4;
    let mut scores: Vec<f32> = (0..16)
        .map(|t| {
            let (x0, y0) = (t % 4 * tile, t / 4 * tile);
            let (mut sum, mut sq, mut n) = (0.0, 0.0, 0.0);
            for y in y0 + 1..y0 + tile - 1 {
                for x in x0 + 1..x0 + tile - 1 {
                    let v = at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1) - 4.0 * at(x, y);
                    sum += v;
                    sq += v * v;
                    n += 1.0;
                }
            }
            sq / n - (sum / n) * (sum / n)
        })
        .collect();
    scores.sort_by(f32::total_cmp);
    (scores[13] + scores[14]) / 2.0
}

/// A tiny copy of a frame, for telling whether anything moved since the last one.
pub fn glance(img: &RgbImage) -> Vec<u8> {
    imageops::resize(img, 24, 24, imageops::FilterType::Triangle).into_raw()
}

pub fn unchanged(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.abs_diff(*y) <= 6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_frames_count_as_blurry() {
        let flat = RgbImage::from_pixel(512, 288, image::Rgb([120, 100, 80]));
        let busy = RgbImage::from_fn(512, 288, |x, y| image::Rgb([if (x / 8 + y / 8) % 2 == 0 { 255 } else { 0 }; 3]));
        assert!(sharpness(&flat) < 1.0);
        assert!(sharpness(&busy) > 1000.0);
    }

    #[test]
    fn a_small_move_is_noticed() {
        let a = RgbImage::from_pixel(240, 240, image::Rgb([50; 3]));
        let mut b = a.clone();
        assert!(unchanged(&glance(&a), &glance(&b)));
        for y in 0..20 { for x in 0..20 { b.put_pixel(x, y, image::Rgb([200; 3])); } }
        assert!(!unchanged(&glance(&a), &glance(&b)));
    }

    #[test]
    fn pixels_fills_one_square() {
        assert_eq!(pixels(&RgbImage::new(288, 512)).len(), 3 * SIDE * SIDE);
        assert_eq!(pixels(&RgbImage::new(512, 90)).len(), 3 * SIDE * SIDE);
    }
}
