use image::{GrayImage, ImageEncoder, Luma, RgbImage, imageops::FilterType};
use imageproc::contours::{find_contours, BorderType};
use imageproc::distance_transform::{distance_transform, Norm};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RotatedInfo {
    pub cx: f64,
    pub cy: f64,
    pub w: f64,
    pub h: f64,
    pub angle: f64,
    #[serde(default)]
    pub points: Vec<[i32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RectItem {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[serde(default)]
    pub orient: i32,
    #[serde(default)]
    pub excluded: bool,
    #[serde(default)]
    pub flip180: Option<bool>,
    #[serde(default)]
    pub rotated: Option<RotatedInfo>,
}

/// 多核并行高速双线性缩放至最大高度 <= max_height（36MP 缩到 1600p 仅 ~15ms）
pub fn resize_to_limit(img: &RgbImage, max_height: u32) -> (RgbImage, f64) {
    let (w, h) = img.dimensions();
    if h <= max_height {
        return (img.clone(), 1.0);
    }
    let scale = max_height as f64 / h as f64;
    let new_w = ((w as f64 * scale).round() as u32).max(1);
    let new_h = max_height;
    let src = img.as_raw();
    let sw = w as usize;
    let sh = h as usize;
    let dw = new_w as usize;
    let inv_sx = w as f64 / new_w as f64;
    let inv_sy = h as f64 / new_h as f64;

    let mut dst = vec![0u8; dw * new_h as usize * 3];
    dst.par_chunks_mut(dw * 3).enumerate().for_each(|(dy, row)| {
        let sy = ((dy as f64 + 0.5) * inv_sy - 0.5).clamp(0.0, (sh - 1) as f64);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = (sy - y0 as f64) as f32;
        let fy0 = 1.0 - fy;
        let row0 = y0 * sw * 3;
        let row1 = y1 * sw * 3;
        for dx in 0..dw {
            let sx = ((dx as f64 + 0.5) * inv_sx - 0.5).clamp(0.0, (sw - 1) as f64);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = (sx - x0 as f64) as f32;
            let fx0 = 1.0 - fx;
            let w00 = fx0 * fy0;
            let w10 = fx * fy0;
            let w01 = fx0 * fy;
            let w11 = fx * fy;
            let i00 = row0 + x0 * 3;
            let i10 = row0 + x1 * 3;
            let i01 = row1 + x0 * 3;
            let i11 = row1 + x1 * 3;
            let o = dx * 3;
            row[o] = (src[i00] as f32 * w00 + src[i10] as f32 * w10 + src[i01] as f32 * w01 + src[i11] as f32 * w11) as u8;
            row[o + 1] = (src[i00 + 1] as f32 * w00 + src[i10 + 1] as f32 * w10 + src[i01 + 1] as f32 * w01 + src[i11 + 1] as f32 * w11) as u8;
            row[o + 2] = (src[i00 + 2] as f32 * w00 + src[i10 + 2] as f32 * w10 + src[i01 + 2] as f32 * w01 + src[i11 + 2] as f32 * w11) as u8;
        }
    });
    (RgbImage::from_raw(new_w, new_h, dst).unwrap(), scale)
}

/// 极速可分离整数 3x3 高斯模糊 [1, 2, 1]，多次迭代近似大核，耗时 ~1.5ms
fn fast_gaussian_blur(gray: &GrayImage, passes: usize) -> GrayImage {
    let (w, h) = gray.dimensions();
    let wu = w as usize;
    let hu = h as usize;
    if wu < 3 || hu < 3 || passes == 0 {
        return gray.clone();
    }
    let mut cur = gray.as_raw().clone();
    let mut tmp = vec![0u8; wu * hu];
    for _ in 0..passes {
        // 水平 [1, 2, 1] / 4
        tmp.par_chunks_mut(wu).enumerate().for_each(|(y, dst_row)| {
            let src_row = &cur[y * wu..(y + 1) * wu];
            dst_row[0] = ((src_row[0] as u16 * 3 + src_row[1] as u16 + 2) >> 2) as u8;
            for x in 1..wu - 1 {
                dst_row[x] = ((src_row[x - 1] as u16 + src_row[x] as u16 * 2 + src_row[x + 1] as u16 + 2) >> 2) as u8;
            }
            dst_row[wu - 1] = ((src_row[wu - 2] as u16 + src_row[wu - 1] as u16 * 3 + 2) >> 2) as u8;
        });
        // 垂直 [1, 2, 1] / 4
        cur.par_chunks_mut(wu).enumerate().for_each(|(y, dst_row)| {
            let ym = y.saturating_sub(1);
            let yp = (y + 1).min(hu - 1);
            let rm = &tmp[ym * wu..(ym + 1) * wu];
            let rc = &tmp[y * wu..(y + 1) * wu];
            let rp = &tmp[yp * wu..(yp + 1) * wu];
            for x in 0..wu {
                dst_row[x] = ((rm[x] as u16 + rc[x] as u16 * 2 + rp[x] as u16 + 2) >> 2) as u8;
            }
        });
    }
    GrayImage::from_raw(w, h, cur).unwrap()
}

/// 极速可分离矩形腐蚀/膨胀（并行，耗时 ~1ms）
fn fast_morph_op(img: &GrayImage, radius: usize, is_dilate: bool) -> GrayImage {
    let (w, h) = img.dimensions();
    let wu = w as usize;
    let hu = h as usize;
    if radius == 0 || wu < 3 || hu < 3 {
        return img.clone();
    }
    let src = img.as_raw();
    let mut tmp = vec![0u8; wu * hu];
    tmp.par_chunks_mut(wu).enumerate().for_each(|(y, dst_row)| {
        let srow = &src[y * wu..(y + 1) * wu];
        for x in 0..wu {
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius).min(wu - 1);
            let mut acc = srow[x0];
            if is_dilate {
                for &v in &srow[x0 + 1..=x1] {
                    if v > acc { acc = v; if acc == 255 { break; } }
                }
            } else {
                for &v in &srow[x0 + 1..=x1] {
                    if v < acc { acc = v; if acc == 0 { break; } }
                }
            }
            dst_row[x] = acc;
        }
    });
    let mut dst = vec![0u8; wu * hu];
    dst.par_chunks_mut(wu).enumerate().for_each(|(y, dst_row)| {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius).min(hu - 1);
        for x in 0..wu {
            let mut acc = tmp[y0 * wu + x];
            if is_dilate {
                for yy in (y0 + 1)..=y1 {
                    let v = tmp[yy * wu + x];
                    if v > acc { acc = v; if acc == 255 { break; } }
                }
            } else {
                for yy in (y0 + 1)..=y1 {
                    let v = tmp[yy * wu + x];
                    if v < acc { acc = v; if acc == 0 { break; } }
                }
            }
            dst_row[x] = acc;
        }
    });
    GrayImage::from_raw(w, h, dst).unwrap()
}

fn fast_open(img: &GrayImage, radius: usize) -> GrayImage {
    let e = fast_morph_op(img, radius, false);
    fast_morph_op(&e, radius, true)
}

fn fast_close(img: &GrayImage, radius: usize) -> GrayImage {
    let d = fast_morph_op(img, radius, true);
    fast_morph_op(&d, radius, false)
}

pub fn rgb_to_gray(img: &RgbImage) -> GrayImage {
    let (w, h) = img.dimensions();
    let src = img.as_raw();
    let mut dst = vec![0u8; (w * h) as usize];
    for i in 0..(w * h) as usize {
        let r = src[i * 3] as u32;
        let g = src[i * 3 + 1] as u32;
        let b = src[i * 3 + 2] as u32;
        // BT.601 标准灰度
        dst[i] = ((77 * r + 150 * g + 29 * b + 128) >> 8) as u8;
    }
    GrayImage::from_raw(w, h, dst).unwrap()
}

fn otsu_from_hist(hist: &[f64; 256]) -> u8 {
    let total: f64 = hist.iter().sum();
    if total <= 0.0 {
        return 128;
    }
    let sum_total: f64 = hist.iter().enumerate().map(|(i, &v)| i as f64 * v).sum();
    let mut w_bg = 0.0;
    let mut sum_bg = 0.0;
    let mut best_var = -1.0;
    let mut best_t = 128u8;
    for i in 0..256 {
        w_bg += hist[i];
        let w_fg = total - w_bg;
        if w_bg <= 0.0 || w_fg <= 0.0 {
            continue;
        }
        sum_bg += i as f64 * hist[i];
        let m_bg = sum_bg / w_bg;
        let m_fg = (sum_total - sum_bg) / w_fg;
        let var = w_bg * w_fg * (m_bg - m_fg) * (m_bg - m_fg);
        if var > best_var {
            best_var = var;
            best_t = i as u8;
        }
    }
    best_t
}

fn percentile_u8(mut vals: Vec<u8>, pct: f64) -> f64 {
    if vals.is_empty() {
        return 128.0;
    }
    vals.sort_unstable();
    let idx = ((vals.len() - 1) as f64 * pct / 100.0).round() as usize;
    vals[idx.min(vals.len() - 1)] as f64
}

/// 结合 256-bin Otsu 与四边背景峰建模快速估算最佳阈值
pub fn estimate_best_threshold(gray: &GrayImage, bg_type: &str) -> u8 {
    let blurred = fast_gaussian_blur(gray, 2);
    let (w, h) = blurred.dimensions();
    let mut hist = [0.0f64; 256];
    for &p in blurred.as_raw() {
        hist[p as usize] += 1.0;
    }

    let band = (w.min(h) / 30).clamp(2, 16);
    let mut border = Vec::with_capacity(((w + h) * band * 2) as usize);
    for y in 0..band {
        for x in 0..w {
            border.push(blurred.get_pixel(x, y)[0]);
            border.push(blurred.get_pixel(x, h - 1 - y)[0]);
        }
    }
    for y in band..h.saturating_sub(band) {
        for x in 0..band {
            border.push(blurred.get_pixel(x, y)[0]);
            border.push(blurred.get_pixel(w - 1 - x, y)[0]);
        }
    }

    if bg_type == "light" {
        let total: f64 = hist.iter().sum();
        let slice_sum: f64 = hist[180..249].iter().sum();
        let bg_peak = if slice_sum > total * 0.05 {
            180 + hist[180..249]
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
                .map(|(i, _)| i)
                .unwrap_or(50)
        } else {
            180 + hist[180..]
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
                .map(|(i, _)| i)
                .unwrap_or(50)
        };

        let mut trimmed = hist;
        for v in &mut trimmed[242..] {
            *v = 0.0;
        }
        let base_otsu = if trimmed.iter().sum::<f64>() > 100.0 {
            otsu_from_hist(&trimmed)
        } else {
            otsu_from_hist(&hist)
        };
        let boosted = (base_otsu as f64 * 1.12).round() as i32;

        let b_cut = percentile_u8(border.clone(), 50.0);
        let bg_samples: Vec<u8> = border.into_iter().filter(|&v| v as f64 >= b_cut).collect();
        if !bg_samples.is_empty() {
            let bg_med = percentile_u8(bg_samples.clone(), 50.0);
            let mean = bg_samples.iter().map(|&v| v as f64).sum::<f64>() / bg_samples.len() as f64;
            let var = bg_samples
                .iter()
                .map(|&v| (v as f64 - mean).powi(2))
                .sum::<f64>()
                / bg_samples.len() as f64;
            let bg_std = var.sqrt();
            if bg_med >= 200.0 && bg_std <= 12.0 {
                let ref_bg = if bg_peak >= 200 {
                    (bg_peak as f64).min(bg_med)
                } else {
                    bg_med
                };
                let margin = (bg_std * 3.8 + 8.0).max(14.0);
                let safe_thresh = (ref_bg - margin).round() as i32;
                return boosted.max(safe_thresh).clamp(60, 232) as u8;
            }
        }
        let upper = (bg_peak as i32 - 12).clamp(190, 230);
        return boosted.clamp(60, upper) as u8;
    }

    let bg_peak = hist[..80]
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
        .map(|(i, _)| i as i32)
        .unwrap_or(15);
    let otsu_val = otsu_from_hist(&hist) as i32;
    let lower = (bg_peak + 12).clamp(20, 120);
    otsu_val.clamp(lower, 220) as u8
}

/// 基于简化的 RGB->近似色度 (Cb/Cr) 背景建模提取显著彩色前景掩模（抗浅蓝天空裁切）
fn build_color_foreground_mask(rgb: &RgbImage, bg_type: &str) -> Option<GrayImage> {
    let (w, h) = rgb.dimensions();
    if w < 16 || h < 16 {
        return None;
    }
    let max_dim = w.max(h);
    let small = if max_dim > 800 {
        let scale = 800.0 / max_dim as f64;
        let sw = ((w as f64 * scale).round() as u32).max(16);
        let sh = ((h as f64 * scale).round() as u32).max(16);
        image::imageops::resize(rgb, sw, sh, FilterType::Triangle)
    } else {
        rgb.clone()
    };
    let (sw, sh) = small.dimensions();
    let raw = small.as_raw();

    // 转换至 Y, Cb, Cr（纯整型零浮点，速度极快且色度分离效果接近 Lab）
    let n = (sw * sh) as usize;
    let mut y_ch = vec![0i16; n];
    let mut cb_ch = vec![0i16; n];
    let mut cr_ch = vec![0i16; n];
    for i in 0..n {
        let r = raw[i * 3] as i32;
        let g = raw[i * 3 + 1] as i32;
        let b = raw[i * 3 + 2] as i32;
        y_ch[i] = ((77 * r + 150 * g + 29 * b) >> 8) as i16;
        cb_ch[i] = (((-43 * r - 85 * g + 128 * b) >> 8) + 128) as i16;
        cr_ch[i] = (((128 * r - 107 * g - 21 * b) >> 8) + 128) as i16;
    }

    let band = (sw.min(sh) / 35).clamp(2, 10);
    let mut border_idx = Vec::new();
    for y in 0..band {
        for x in (0..sw).step_by(2) {
            border_idx.push((y * sw + x) as usize);
            border_idx.push(((sh - 1 - y) * sw + x) as usize);
        }
    }
    for y in (band..sh.saturating_sub(band)).step_by(2) {
        for x in 0..band {
            border_idx.push((y * sw + x) as usize);
            border_idx.push((y * sw + (sw - 1 - x)) as usize);
        }
    }
    if border_idx.len() < 16 {
        return None;
    }

    let mut y_vals: Vec<u8> = border_idx.iter().map(|&i| y_ch[i].clamp(0, 255) as u8).collect();
    let y_cut = if bg_type == "light" {
        percentile_u8(y_vals.clone(), 60.0) as i16
    } else {
        percentile_u8(y_vals.clone(), 40.0) as i16
    };
    y_vals.clear();

    let bg_indices: Vec<usize> = border_idx
        .iter()
        .copied()
        .filter(|&i| if bg_type == "light" { y_ch[i] >= y_cut } else { y_ch[i] <= y_cut })
        .collect();
    let use_idx = if bg_indices.len() >= 8 { &bg_indices } else { &border_idx };

    let bg_y = percentile_u8(use_idx.iter().map(|&i| y_ch[i].clamp(0, 255) as u8).collect(), 50.0) as i16;
    let bg_cb = percentile_u8(use_idx.iter().map(|&i| cb_ch[i].clamp(0, 255) as u8).collect(), 50.0) as i16;
    let bg_cr = percentile_u8(use_idx.iter().map(|&i| cr_ch[i].clamp(0, 255) as u8).collect(), 50.0) as i16;

    let devs: Vec<u8> = use_idx
        .iter()
        .map(|&i| ((cb_ch[i] - bg_cb).abs() + (cr_ch[i] - bg_cr).abs()).min(255) as u8)
        .collect();
    let noise95 = percentile_u8(devs, 95.0);
    let chroma_th = ((noise95 * 3.2 + 14.0).round() as i16).max(20);

    let mut mask_raw = vec![0u8; n];
    for i in 0..n {
        let cdist = (cb_ch[i] - bg_cb).abs() + (cr_ch[i] - bg_cr).abs();
        let hit = if bg_type == "light" {
            (cdist >= chroma_th && y_ch[i] <= (bg_y + 4).min(255))
                || (cdist >= (chroma_th - 4).max(14) && y_ch[i] <= (bg_y - 8).max(0))
        } else {
            (cdist >= chroma_th && y_ch[i] >= (bg_y - 4).max(0))
                || (cdist >= (chroma_th - 4).max(14) && y_ch[i] >= (bg_y + 8).min(255))
        };
        if hit {
            mask_raw[i] = 255;
        }
    }

    let mask_small = GrayImage::from_raw(sw, sh, mask_raw)?;
    if max_dim > 800 {
        Some(image::imageops::resize(&mask_small, w, h, FilterType::Nearest))
    } else {
        Some(mask_small)
    }
}

/// 预处理预览图并生成二值化掩模，同时返回实际使用的阈值
pub fn process_preview(
    gray: &GrayImage,
    blur_kernel: i32,
    threshold_val: u8,
    bg_type: &str,
    threshold_mode: &str,
    morph_size: i32,
    rgb: Option<&RgbImage>,
) -> (GrayImage, GrayImage, u8) {
    let passes = ((blur_kernel.max(3) - 1) / 2).clamp(1, 5) as usize;
    let blurred = fast_gaussian_blur(gray, passes);
    let (w, h) = blurred.dimensions();
    let is_light = bg_type == "light";

    let used_th = if threshold_mode == "otsu" {
        estimate_best_threshold(gray, bg_type)
    } else {
        threshold_val
    };

    let mut thresh = if threshold_mode == "adaptive" {
        // 局部均值自适应阈值（积分图 O(1) 实现）
        let radius = ((w.min(h) / 40) as i32).max(12);
        adaptive_threshold_mean(&blurred, radius, 6, is_light)
    } else {
        let mut out = vec![0u8; (w * h) as usize];
        for (i, &p) in blurred.as_raw().iter().enumerate() {
            let fg = if is_light { p < used_th } else { p > used_th };
            out[i] = if fg { 255 } else { 0 };
        }
        GrayImage::from_raw(w, h, out).unwrap()
    };

    if threshold_mode == "otsu" {
        if let Some(rgb_img) = rgb {
            if let Some(cmask) = build_color_foreground_mask(rgb_img, bg_type) {
                for (t, &c) in thresh.as_mut().iter_mut().zip(cmask.as_raw().iter()) {
                    if c > 0 {
                        *t = 255;
                    }
                }
            }
        }
    }

    let r_open = if morph_size > 0 { (morph_size / 2).max(1) as usize } else { 1 };
    let r_close = if morph_size > 0 { ((morph_size + 2) / 2).max(1) as usize } else { 1 };
    thresh = fast_open(&thresh, r_open);
    thresh = fast_close(&thresh, r_close);

    (blurred, thresh, used_th)
}

fn adaptive_threshold_mean(img: &GrayImage, radius: i32, c_val: i32, is_light: bool) -> GrayImage {
    let (w, h) = img.dimensions();
    let wu = w as usize;
    let hu = h as usize;
    let mut integ = vec![0i64; (wu + 1) * (hu + 1)];
    for y in 0..hu {
        let mut row_sum = 0i64;
        for x in 0..wu {
            row_sum += img.get_pixel(x as u32, y as u32)[0] as i64;
            integ[(y + 1) * (wu + 1) + (x + 1)] = integ[y * (wu + 1) + (x + 1)] + row_sum;
        }
    }
    let mut out = vec![0u8; wu * hu];
    for y in 0..hu {
        let y0 = (y as i32 - radius).max(0) as usize;
        let y1 = (y as i32 + radius + 1).min(hu as i32) as usize;
        for x in 0..wu {
            let x0 = (x as i32 - radius).max(0) as usize;
            let x1 = (x as i32 + radius + 1).min(wu as i32) as usize;
            let sum = integ[y1 * (wu + 1) + x1] - integ[y0 * (wu + 1) + x1]
                - integ[y1 * (wu + 1) + x0] + integ[y0 * (wu + 1) + x0];
            let area = ((x1 - x0) * (y1 - y0)) as i64;
            let mean = (sum / area.max(1)) as i32;
            let p = img.get_pixel(x as u32, y as u32)[0] as i32;
            let fg = if is_light { p < mean - c_val } else { p > mean + c_val };
            out[y * wu + x] = if fg { 255 } else { 0 };
        }
    }
    GrayImage::from_raw(w, h, out).unwrap()
}

fn contour_area_pts(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut area = 0.0;
    for i in 0..n {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % n];
        area += x1 * y2 - x2 * y1;
    }
    area.abs() * 0.5
}

fn convex_hull(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if points.len() <= 3 {
        return points.to_vec();
    }
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    pts.dedup();
    if pts.len() <= 3 {
        return pts;
    }
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| -> f64 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let mut lower = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// 最小外接旋转矩形（基于凸包边缘枚举），返回 (cx, cy, rw, rh, angle_deg)
fn min_area_rect(points: &[(f64, f64)]) -> (f64, f64, f64, f64, f64) {
    let hull = convex_hull(points);
    if hull.is_empty() {
        return (0.0, 0.0, 0.0, 0.0, 0.0);
    }
    if hull.len() == 1 {
        return (hull[0].0, hull[0].1, 1.0, 1.0, 0.0);
    }
    let mut best_area = f64::INFINITY;
    let mut best = (0.0, 0.0, 1.0, 1.0, 0.0);
    let m = hull.len();
    for i in 0..m {
        let p0 = hull[i];
        let p1 = hull[(i + 1) % m];
        let dx = p1.0 - p0.0;
        let dy = p1.1 - p0.1;
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-6 {
            continue;
        }
        let ux = dx / len;
        let uy = dy / len;
        let vx = -uy;
        let vy = ux;
        let mut min_u = f64::INFINITY;
        let mut max_u = f64::NEG_INFINITY;
        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;
        for &(px, py) in &hull {
            let u = px * ux + py * uy;
            let v = px * vx + py * vy;
            if u < min_u { min_u = u; }
            if u > max_u { max_u = u; }
            if v < min_v { min_v = v; }
            if v > max_v { max_v = v; }
        }
        let rw = (max_u - min_u).max(1.0);
        let rh = (max_v - min_v).max(1.0);
        let area = rw * rh;
        if area < best_area {
            best_area = area;
            let cu = (min_u + max_u) * 0.5;
            let cv = (min_v + max_v) * 0.5;
            let cx = cu * ux + cv * vx;
            let cy = cu * uy + cv * vy;
            let mut ang = dy.atan2(dx) * 180.0 / PI;
            // 归一化到 [-45, 45]，保持竖版为竖版、横版为横版
            let mut final_w = rw;
            let mut final_h = rh;
            while ang > 45.0 {
                ang -= 90.0;
                std::mem::swap(&mut final_w, &mut final_h);
            }
            while ang < -45.0 {
                ang += 90.0;
                std::mem::swap(&mut final_w, &mut final_h);
            }
            best = (cx, cy, final_w, final_h, ang);
        }
    }
    best
}

pub fn compute_box_points(cx: f64, cy: f64, w: f64, h: f64, angle: f64) -> Vec<[i32; 2]> {
    let rad = angle.to_radians();
    let cos_a = rad.cos() * 0.5;
    let sin_a = rad.sin() * 0.5;
    let p0 = [cx - sin_a * h - cos_a * w, cy + cos_a * h - sin_a * w];
    let p1 = [cx + sin_a * h - cos_a * w, cy - cos_a * h - sin_a * w];
    let p2 = [2.0 * cx - p0[0], 2.0 * cy - p0[1]];
    let p3 = [2.0 * cx - p1[0], 2.0 * cy - p1[1]];
    vec![
        [p0[0].round() as i32, p0[1].round() as i32],
        [p1[0].round() as i32, p1[1].round() as i32],
        [p2[0].round() as i32, p2[1].round() as i32],
        [p3[0].round() as i32, p3[1].round() as i32],
    ]
}

fn bounding_box(pts: &[(f64, f64)]) -> (i32, i32, i32, i32) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &(x, y) in pts {
        if x < min_x { min_x = x; }
        if y < min_y { min_y = y; }
        if x > max_x { max_x = x; }
        if y > max_y { max_y = y; }
    }
    let x0 = min_x.floor() as i32;
    let y0 = min_y.floor() as i32;
    let w = (max_x.ceil() as i32 - x0 + 1).max(1);
    let h = (max_y.ceil() as i32 - y0 + 1).max(1);
    (x0, y0, w, h)
}

fn external_contours_pts(mask: &GrayImage) -> Vec<Vec<(f64, f64)>> {
    // 清零 1px 最外边框，避免扫描仪边缘暗线连成闭合外框导致内部照片变成子轮廓
    let (w, h) = mask.dimensions();
    let mut clean = mask.clone();
    if w > 2 && h > 2 {
        for x in 0..w {
            clean.put_pixel(x, 0, Luma([0]));
            clean.put_pixel(x, h - 1, Luma([0]));
        }
        for y in 0..h {
            clean.put_pixel(0, y, Luma([0]));
            clean.put_pixel(w - 1, y, Luma([0]));
        }
    }
    let cnts = find_contours::<i32>(&clean);
    cnts.into_iter()
        .filter(|c| c.border_type == BorderType::Outer && c.points.len() >= 4)
        .map(|c| c.points.into_iter().map(|p| (p.x as f64, p.y as f64)).collect())
        .collect()
}

/// 扫描线填充单个轮廓到局部 ROI 掩模
fn fill_contour_roi(pts: &[(f64, f64)], ox: i32, oy: i32, bw: u32, bh: u32) -> GrayImage {
    let mut roi = GrayImage::new(bw, bh);
    let n = pts.len();
    if n < 3 {
        return roi;
    }
    let mut xs = Vec::new();
    for y in 0..bh as i32 {
        let fy = (oy + y) as f64 + 0.5;
        xs.clear();
        for i in 0..n {
            let (x1, y1) = pts[i];
            let (x2, y2) = pts[(i + 1) % n];
            if (y1 <= fy && y2 > fy) || (y2 <= fy && y1 > fy) {
                let t = (fy - y1) / (y2 - y1);
                xs.push(x1 + t * (x2 - x1) - ox as f64);
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pair in xs.chunks_exact(2) {
            let x_start = (pair[0].floor() as i32).clamp(0, bw as i32 - 1);
            let x_end = (pair[1].ceil() as i32).clamp(0, bw as i32 - 1);
            for x in x_start..=x_end {
                roi.put_pixel(x as u32, y as u32, Luma([255]));
            }
        }
    }
    roi
}

/// 双阈值核心间隙直切 + 砖墙 L1 兜底拆粘连
fn split_by_core_seeds(
    roi_mask: &GrayImage,
    roi_gray: &GrayImage,
    core_th: u8,
    bg_type: &str,
    min_contour_area: f64,
    depth: usize,
    allow_l1_fallback: bool,
) -> Option<Vec<Vec<(f64, f64)>>> {
    if depth >= 4 {
        return None;
    }
    let (bw, bh) = roi_mask.dimensions();
    if bw < 60 || bh < 60 {
        return None;
    }
    let is_light = bg_type == "light";
    let mut core_raw = vec![0u8; (bw * bh) as usize];
    for (i, (&g, &m)) in roi_gray.as_raw().iter().zip(roi_mask.as_raw().iter()).enumerate() {
        if m > 0 && (if is_light { g < core_th } else { g > core_th }) {
            core_raw[i] = 255;
        }
    }
    let mut core = GrayImage::from_raw(bw, bh, core_raw)?;
    core = fast_open(&core, 2);

    let seed_cnts = external_contours_pts(&core);
    let min_seed_area = (min_contour_area * 0.65).max(1600.0);
    let mut seeds = Vec::new();
    let mut seed_pts_kept = Vec::new();
    for sc in seed_cnts {
        let sa = contour_area_pts(&sc);
        if sa < min_seed_area {
            continue;
        }
        let (sx, sy, sw, sh) = bounding_box(&sc);
        if sw < 40 || sh < 40 {
            continue;
        }
        seeds.push((sx, sy, sw, sh));
        seed_pts_kept.push(sc);
    }
    if seeds.len() < 2 || seeds.len() > 20 {
        return None;
    }

    let mut best_cut: Option<(f64, usize, usize)> = None;
    for axis in 0..2 {
        let length = if axis == 0 { bh as usize } else { bw as usize };
        let other = if axis == 0 { bw as usize } else { bh as usize };
        let margin = ((length as f64 * 0.08) as usize).max(20);
        if length <= margin * 2 + 4 {
            continue;
        }
        let mut core_proj = vec![0usize; length];
        if axis == 0 {
            for y in 0..bh as usize {
                let mut cnt = 0;
                for x in 0..bw as usize {
                    if core.get_pixel(x as u32, y as u32)[0] > 0 {
                        cnt += 1;
                    }
                }
                core_proj[y] = cnt;
            }
        } else {
            for x in 0..bw as usize {
                let mut cnt = 0;
                for y in 0..bh as usize {
                    if core.get_pixel(x as u32, y as u32)[0] > 0 {
                        cnt += 1;
                    }
                }
                core_proj[x] = cnt;
            }
        }

        let min_core = *core_proj[margin..length - margin].iter().min().unwrap_or(&other);
        if min_core > ((other as f64 * 0.06) as usize).max(4) {
            continue;
        }

        let mut best_pos = 0usize;
        let mut best_line_score = f64::NEG_INFINITY;
        let mut found = false;
        for pos in margin..length - margin {
            if core_proj[pos] > min_core + 2 {
                continue;
            }
            let has_left = seeds.iter().any(|&(sx, sy, sw, sh)| {
                let c = if axis == 0 { sy as f64 + sh as f64 * 0.5 } else { sx as f64 + sw as f64 * 0.5 };
                c < pos as f64
            });
            let has_right = seeds.iter().any(|&(sx, sy, sw, sh)| {
                let c = if axis == 0 { sy as f64 + sh as f64 * 0.5 } else { sx as f64 + sw as f64 * 0.5 };
                c > pos as f64
            });
            if !has_left || !has_right {
                continue;
            }

            let mut sum = 0.0;
            let mut cnt = 0usize;
            if axis == 0 {
                for x in 0..bw {
                    if roi_mask.get_pixel(x, pos as u32)[0] > 0 {
                        sum += roi_gray.get_pixel(x, pos as u32)[0] as f64;
                        cnt += 1;
                    }
                }
            } else {
                for y in 0..bh {
                    if roi_mask.get_pixel(pos as u32, y)[0] > 0 {
                        sum += roi_gray.get_pixel(pos as u32, y)[0] as f64;
                        cnt += 1;
                    }
                }
            }
            if cnt == 0 {
                continue;
            }
            let mean_v = sum / cnt as f64;
            let pen = core_proj[pos] as f64 * 4.0;
            let s_val = (if is_light { mean_v } else { 255.0 - mean_v }) - pen;
            if s_val > best_line_score {
                best_line_score = s_val;
                best_pos = pos;
                found = true;
            }
        }
        if !found {
            continue;
        }
        let raw_line_mean = best_line_score + core_proj[best_pos] as f64 * 4.0;
        if is_light && raw_line_mean < (core_th as f64 - 10.0) {
            continue;
        }
        if !is_light && (255.0 - raw_line_mean) > (core_th as f64 + 10.0) {
            continue;
        }
        let total_score = best_line_score - if core_proj[best_pos] == 0 { 0.0 } else { 25.0 };
        if best_cut.map_or(true, |(s, _, _)| total_score > s) {
            best_cut = Some((total_score, axis, best_pos));
        }
    }

    if let Some((_, axis, pos)) = best_cut {
        let mut cut_mask = roi_mask.clone();
        if axis == 0 {
            for dy in -1i32..=1 {
                let y = (pos as i32 + dy).clamp(0, bh as i32 - 1) as u32;
                for x in 0..bw {
                    cut_mask.put_pixel(x, y, Luma([0]));
                }
            }
        } else {
            for dx in -1i32..=1 {
                let x = (pos as i32 + dx).clamp(0, bw as i32 - 1) as u32;
                for y in 0..bh {
                    cut_mask.put_pixel(x, y, Luma([0]));
                }
            }
        }
        let subs: Vec<_> = external_contours_pts(&cut_mask)
            .into_iter()
            .filter(|c| contour_area_pts(c) >= min_contour_area)
            .collect();
        if subs.len() < 2 {
            return None;
        }
        let mut final_cnts = Vec::new();
        for sc in subs {
            let (sx, sy, sw, sh) = bounding_box(&sc);
            let sub_m = fill_contour_roi(&sc, sx, sy, sw as u32, sh as u32);
            let sub_g = image::imageops::crop_imm(roi_gray, sx.max(0) as u32, sy.max(0) as u32, sw as u32, sh as u32).to_image();
            if let Some(deeper) = split_by_core_seeds(&sub_m, &sub_g, core_th, bg_type, min_contour_area, depth + 1, false) {
                for dc in deeper {
                    final_cnts.push(dc.into_iter().map(|(x, y)| (x + sx as f64, y + sy as f64)).collect());
                }
            } else {
                final_cnts.push(sc);
            }
        }
        return Some(final_cnts);
    }

    // 砖墙式错位拼贴 L1 半分辨率归属兜底
    if allow_l1_fallback && depth == 0 && seed_pts_kept.len() >= 2 {
        let ds = if bw.max(bh) > 300 { 0.5 } else { 1.0 };
        let sw_s = ((bw as f64 * ds).round() as u32).max(16);
        let sh_s = ((bh as f64 * ds).round() as u32).max(16);
        let roi_s = if ds < 1.0 {
            image::imageops::resize(roi_mask, sw_s, sh_s, FilterType::Nearest)
        } else {
            roi_mask.clone()
        };
        let n_s = (sw_s * sh_s) as usize;
        let mut best_dist = vec![u8::MAX; n_s];
        let mut labels = vec![0u16; n_s];
        for (idx, sc) in seed_pts_kept.iter().enumerate() {
            let sc_s: Vec<(f64, f64)> = sc.iter().map(|&(x, y)| (x * ds, y * ds)).collect();
            let mut sm = fill_contour_roi(&sc_s, 0, 0, sw_s, sh_s);
            // 反转：种子内为 0，种子外为 255，然后计算 L1 距离变换
            for p in sm.as_mut() {
                *p = if *p > 0 { 0 } else { 255 };
            }
            let dt = distance_transform(&sm, Norm::L1);
            for i in 0..n_s {
                let d = dt.as_raw()[i];
                if d < best_dist[i] {
                    best_dist[i] = d;
                    labels[i] = (idx + 1) as u16;
                }
            }
        }
        for i in 0..n_s {
            if roi_s.as_raw()[i] == 0 {
                labels[i] = 0;
            }
        }

        let mut split_cnts = Vec::new();
        for idx in 1..=seed_pts_kept.len() as u16 {
            let mut part_s = vec![0u8; n_s];
            for i in 0..n_s {
                if labels[i] == idx {
                    part_s[i] = 255;
                }
            }
            let part_img = GrayImage::from_raw(sw_s, sh_s, part_s)?;
            let part_full = if ds < 1.0 {
                image::imageops::resize(&part_img, bw, bh, FilterType::Nearest)
            } else {
                part_img
            };
            if let Some(biggest) = external_contours_pts(&part_full)
                .into_iter()
                .max_by(|a, b| contour_area_pts(a).total_cmp(&contour_area_pts(b)))
            {
                if contour_area_pts(&biggest) >= min_contour_area {
                    split_cnts.push(biggest);
                }
            }
        }
        if split_cnts.len() >= 2 {
            return Some(split_cnts);
        }
    }

    None
}

fn suppress_contained_rects(mut rects: Vec<RectItem>) -> Vec<RectItem> {
    if rects.len() <= 1 {
        return rects;
    }
    rects.sort_by_key(|r| std::cmp::Reverse((r.w as i64) * (r.h as i64)));
    let mut kept: Vec<RectItem> = Vec::with_capacity(rects.len());
    for cand in rects {
        let c_area = ((cand.w as f64) * (cand.h as f64)).max(1.0);
        let contained = kept.iter().any(|big| {
            let ix1 = cand.x.max(big.x);
            let iy1 = cand.y.max(big.y);
            let ix2 = (cand.x + cand.w).min(big.x + big.w);
            let iy2 = (cand.y + cand.h).min(big.y + big.h);
            if ix2 > ix1 && iy2 > iy1 {
                let inter = (ix2 - ix1) as f64 * (iy2 - iy1) as f64;
                inter / c_area >= 0.85
            } else {
                false
            }
        });
        if !contained {
            kept.push(cand);
        }
    }
    kept
}

pub fn sort_rects_reading_order(mut rects: Vec<RectItem>) -> Vec<RectItem> {
    if rects.len() <= 1 {
        return rects;
    }
    rects.sort_by(|a, b| {
        let ca = a.y as f64 + a.h as f64 * 0.5;
        let cb = b.y as f64 + b.h as f64 * 0.5;
        ca.total_cmp(&cb).then(a.x.cmp(&b.x))
    });
    let mut rows: Vec<Vec<RectItem>> = Vec::new();
    for r in rects {
        let r_top = r.y;
        let r_bot = r.y + r.h;
        let mut placed = false;
        for row in &mut rows {
            let rf = &row[0];
            let overlap = r_bot.min(rf.y + rf.h) - r_top.max(rf.y);
            let min_h = r.h.min(rf.h).max(1);
            if overlap as f64 >= 0.4 * min_h as f64 {
                row.push(r.clone());
                placed = true;
                break;
            }
        }
        if !placed {
            rows.push(vec![r]);
        }
    }
    rows.sort_by_key(|row| row.iter().map(|r| r.y).min().unwrap_or(0));
    let mut ordered = Vec::new();
    for mut row in rows {
        row.sort_by_key(|r| r.x);
        ordered.extend(row);
    }
    ordered
}

pub fn detect_rects(
    thresh: &GrayImage,
    min_area_pct: f64,
    max_area_pct: f64,
    padding: i32,
    blurred_gray: Option<&GrayImage>,
    bg_type: &str,
    used_th: u8,
) -> (Vec<RectItem>, usize) {
    let (w, h) = thresh.dimensions();
    let total_area = (w as f64) * (h as f64);
    let min_contour_area = total_area * (min_area_pct / 100.0);
    let max_contour_area = total_area * (max_area_pct / 100.0);

    let raw_cnts = external_contours_pts(thresh);
    let mut contours = Vec::new();
    let mut filtered_count = 0usize;

    for c in raw_cnts {
        let c_area = contour_area_pts(&c);
        if c_area < min_contour_area || c_area > max_contour_area {
            filtered_count += 1;
            continue;
        }
        let (_, _, r0_w, r0_h, _) = min_area_rect(&c);
        let r0_sol = c_area / (r0_w * r0_h).max(1.0);
        let r0_ar = r0_w.max(r0_h) / r0_w.min(r0_h).max(1.0);
        let area_pct = (c_area / total_area) * 100.0;

        let is_suspect = c_area >= min_contour_area * 2.0 && (r0_sol < 0.84 || r0_ar > 2.15 || area_pct > 25.0);
        if is_suspect {
            if let Some(bg_gray) = blurred_gray {
                let (bx, by, bw, bh) = bounding_box(&c);
                let roi_m = fill_contour_roi(&c, bx, by, bw as u32, bh as u32);
                let cx0 = bx.clamp(0, w as i32 - 1) as u32;
                let cy0 = by.clamp(0, h as i32 - 1) as u32;
                let cw = (bw as u32).min(w - cx0);
                let ch = (bh as u32).min(h - cy0);
                if cw >= 60 && ch >= 60 {
                    let roi_g = image::imageops::crop_imm(bg_gray, cx0, cy0, cw, ch).to_image();
                    let roi_m_fit = if cw != bw as u32 || ch != bh as u32 {
                        image::imageops::crop_imm(&roi_m, 0, 0, cw, ch).to_image()
                    } else {
                        roi_m
                    };
                    let core_th = if bg_type == "light" {
                        (used_th as i32 - 30).max(110) as u8
                    } else {
                        (used_th as i32 + 30).min(160) as u8
                    };
                    let allow_l1 = r0_sol < 0.78 || area_pct > 25.0;
                    if let Some(subs) = split_by_core_seeds(&roi_m_fit, &roi_g, core_th, bg_type, min_contour_area, 0, allow_l1) {
                        for sc in subs {
                            contours.push(sc.into_iter().map(|(x, y)| (x + cx0 as f64, y + cy0 as f64)).collect());
                        }
                        continue;
                    }
                }
            }
        }
        contours.push(c);
    }

    let mut valid_rects = Vec::new();
    for c in contours {
        let c_area = contour_area_pts(&c);
        if c_area < min_contour_area || c_area > max_contour_area {
            filtered_count += 1;
            continue;
        }
        let (cx, cy, rw, rh, mut angle) = min_area_rect(&c);
        let solidity = c_area / (rw * rh).max(1.0);
        if solidity < 0.40 {
            filtered_count += 1;
            continue;
        }
        let min_dim = rw.min(rh).max(1.0);
        let ar = rw.max(rh) / min_dim;
        if ar > 8.0 {
            filtered_count += 1;
            continue;
        }

        let (bx, by, bw, bh) = bounding_box(&c);
        let touches_edge = bx <= 2 || by <= 2 || (bx + bw) >= w as i32 - 2 || (by + bh) >= h as i32 - 2;
        if touches_edge && ar > 6.5 && (min_dim / (w.min(h) as f64).max(1.0) < 0.025) {
            filtered_count += 1;
            continue;
        }

        if angle.abs() < 0.5 {
            angle = 0.0;
        }

        let x_new = (bx - padding).max(0);
        let y_new = (by - padding).max(0);
        let w_new = (w as i32 - x_new).min(bw + 2 * padding);
        let h_new = (h as i32 - y_new).min(bh + 2 * padding);

        let rw_p = rw + 2.0 * padding as f64;
        let rh_p = rh + 2.0 * padding as f64;
        let pts = compute_box_points(cx, cy, rw_p, rh_p, angle);

        valid_rects.push(RectItem {
            x: x_new,
            y: y_new,
            w: w_new,
            h: h_new,
            orient: 0,
            excluded: false,
            flip180: None,
            rotated: Some(RotatedInfo {
                cx,
                cy,
                w: rw_p,
                h: rh_p,
                angle,
                points: pts,
            }),
        });
    }

    let before = valid_rects.len();
    valid_rects = suppress_contained_rects(valid_rects);
    filtered_count += before - valid_rects.len();
    valid_rects = sort_rects_reading_order(valid_rects);
    (valid_rects, filtered_count)
}

/// 从原图按预览坐标提取裁剪图（近零角度零插值快速切片，倾斜时双线性仿射插值）
pub fn extract_crop(
    original: &RgbImage,
    rect: &RectItem,
    scale_x: f64,
    scale_y: f64,
    auto_rotate: bool,
    bg_type: &str,
) -> Option<RgbImage> {
    let (orig_w, orig_h) = original.dimensions();
    let mut cropped = if auto_rotate {
        if let Some(rot) = &rect.rotated {
            let cx = rot.cx * scale_x;
            let cy = rot.cy * scale_y;
            let mut rw = rot.w * scale_x;
            let mut rh = rot.h * scale_y;
            let mut angle = rot.angle;
            while angle > 45.0 {
                angle -= 90.0;
                std::mem::swap(&mut rw, &mut rh);
            }
            while angle < -45.0 {
                angle += 90.0;
                std::mem::swap(&mut rw, &mut rh);
            }
            let out_w = (rw.round() as u32).max(1);
            let out_h = (rh.round() as u32).max(1);

            if angle.abs() < 0.25 {
                let x0 = (cx - out_w as f64 * 0.5).round() as i32;
                let y0 = (cy - out_h as f64 * 0.5).round() as i32;
                if x0 >= 0 && y0 >= 0 && (x0 as u32 + out_w) <= orig_w && (y0 as u32 + out_h) <= orig_h {
                    image::imageops::crop_imm(original, x0 as u32, y0 as u32, out_w, out_h).to_image()
                } else {
                    warp_affine_bilinear(original, cx, cy, out_w, out_h, angle, bg_type)
                }
            } else {
                warp_affine_bilinear(original, cx, cy, out_w, out_h, angle, bg_type)
            }
        } else {
            crop_axis_aligned(original, rect, scale_x, scale_y)?
        }
    } else {
        crop_axis_aligned(original, rect, scale_x, scale_y)?
    };

    let mut orient = rect.orient.rem_euclid(360);
    if rect.flip180.unwrap_or(false) && orient == 0 {
        orient = 180;
    }
    cropped = match orient {
        90 => image::imageops::rotate90(&cropped),
        180 => image::imageops::rotate180(&cropped),
        270 => image::imageops::rotate270(&cropped),
        _ => cropped,
    };
    Some(cropped)
}

fn crop_axis_aligned(original: &RgbImage, rect: &RectItem, sx: f64, sy: f64) -> Option<RgbImage> {
    let (ow, oh) = original.dimensions();
    let rx = ((rect.x as f64 * sx) as i32).max(0) as u32;
    let ry = ((rect.y as f64 * sy) as i32).max(0) as u32;
    if rx >= ow || ry >= oh {
        return None;
    }
    let rw = ((rect.w as f64 * sx) as u32).min(ow - rx);
    let rh = ((rect.h as f64 * sy) as u32).min(oh - ry);
    if rw == 0 || rh == 0 {
        return None;
    }
    Some(image::imageops::crop_imm(original, rx, ry, rw, rh).to_image())
}

fn warp_affine_bilinear(
    src: &RgbImage,
    cx: f64,
    cy: f64,
    out_w: u32,
    out_h: u32,
    angle_deg: f64,
    bg_type: &str,
) -> RgbImage {
    let (sw, sh) = src.dimensions();
    let src_raw = src.as_raw();
    let rad = angle_deg.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let half_w = out_w as f64 * 0.5;
    let half_h = out_h as f64 * 0.5;
    let bg = if bg_type == "light" { 255u8 } else { 0u8 };

    let mut dst = vec![bg; (out_w * out_h * 3) as usize];
    let sw_i = sw as i32;
    let sh_i = sh as i32;

    for oy in 0..out_h {
        let dy = oy as f64 - half_h;
        let row_off = (oy * out_w) as usize;
        for ox in 0..out_w {
            let dx = ox as f64 - half_w;
            let sx = cx + dx * cos_a - dy * sin_a;
            let sy = cy + dx * sin_a + dy * cos_a;
            let x0 = sx.floor() as i32;
            let y0 = sy.floor() as i32;
            if x0 < 0 || y0 < 0 || x0 + 1 >= sw_i || y0 + 1 >= sh_i {
                if x0 >= 0 && y0 >= 0 && x0 < sw_i && y0 < sh_i {
                    let idx = ((y0 as u32 * sw + x0 as u32) * 3) as usize;
                    let didx = (row_off + ox as usize) * 3;
                    dst[didx] = src_raw[idx];
                    dst[didx + 1] = src_raw[idx + 1];
                    dst[didx + 2] = src_raw[idx + 2];
                }
                continue;
            }
            let fx = sx - x0 as f64;
            let fy = sy - y0 as f64;
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            let i00 = ((y0 as u32 * sw + x0 as u32) * 3) as usize;
            let i10 = i00 + 3;
            let i01 = i00 + (sw as usize) * 3;
            let i11 = i01 + 3;
            let didx = (row_off + ox as usize) * 3;
            for c in 0..3 {
                let v = src_raw[i00 + c] as f64 * w00
                    + src_raw[i10 + c] as f64 * w10
                    + src_raw[i01 + c] as f64 * w01
                    + src_raw[i11 + c] as f64 * w11;
                dst[didx + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    RgbImage::from_raw(out_w, out_h, dst).unwrap()
}

pub fn rotate_rects_180(rects: &[RectItem], img_w: i32, img_h: i32) -> Vec<RectItem> {
    rects
        .iter()
        .map(|r| {
            let mut nr = r.clone();
            nr.x = (img_w - r.x - r.w).max(0);
            nr.y = (img_h - r.y - r.h).max(0);
            if let Some(rot) = &r.rotated {
                let mut nrot = rot.clone();
                nrot.cx = img_w as f64 - rot.cx;
                nrot.cy = img_h as f64 - rot.cy;
                nrot.points = rot
                    .points
                    .iter()
                    .map(|p| [img_w - p[0], img_h - p[1]])
                    .collect();
                nr.rotated = Some(nrot);
            }
            nr.orient = (r.orient + 180).rem_euclid(360);
            if let Some(f) = r.flip180 {
                nr.flip180 = Some(!f);
            }
            nr
        })
        .collect()
}

pub fn format_crop_name(template: Option<&str>, original_name: &str, index: usize, ext: &str) -> String {
    let tpl = template
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("{original}_{index:02d}");
    let stem = std::path::Path::new(original_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let mut name = tpl
        .replace("{original}", stem)
        .replace("{index:02d}", &format!("{:02}", index))
        .replace("{index:03d}", &format!("{:03}", index))
        .replace("{index}", &index.to_string());
    for ch in ['<', '>', ':', '"', '/', '\\', '|', '?', '*'] {
        name = name.replace(ch, "_");
    }
    let ext_clean = ext.trim_start_matches('.').to_lowercase();
    format!("{}.{}", name, ext_clean)
}

pub fn decode_rgb(bytes: &[u8]) -> Option<RgbImage> {
    image::load_from_memory(bytes).ok().map(|d| d.into_rgb8())
}

pub fn encode_image_bytes(img: &RgbImage, format: &str, quality: u8) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    match format.trim_start_matches('.').to_lowercase().as_str() {
        "jpg" | "jpeg" => {
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
            enc.encode_image(img).ok()?;
        }
        "png" => {
            let enc = image::codecs::png::PngEncoder::new_with_quality(
                &mut buf,
                image::codecs::png::CompressionType::Fast,
                image::codecs::png::FilterType::NoFilter,
            );
            enc.write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgb8).ok()?;
        }
        _ => {
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
            enc.encode_image(img).ok()?;
        }
    }
    Some(buf)
}

pub fn encode_gray_png(img: &GrayImage) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let enc = image::codecs::png::PngEncoder::new_with_quality(
        &mut buf,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::NoFilter,
    );
    enc.write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::L8).ok()?;
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_estimate_threshold_scanner_plate() {
        let mut gray = GrayImage::from_pixel(300, 300, Luma([233]));
        for y in 60..200 {
            for x in 60..200 {
                gray.put_pixel(x, y, Luma([80]));
            }
        }
        let th = estimate_best_threshold(&gray, "light");
        assert!(th >= 200 && th <= 232, "expected scanner plate threshold in [200,232], got {}", th);
    }

    #[test]
    fn test_portrait_crop_keeps_portrait_orientation() {
        let mut img = RgbImage::from_pixel(200, 200, image::Rgb([255, 255, 255]));
        for y in 50..150 {
            for x in 70..130 {
                img.put_pixel(x, y, image::Rgb([30, 60, 200]));
            }
        }
        let rect = RectItem {
            x: 70,
            y: 50,
            w: 60,
            h: 100,
            orient: 0,
            excluded: false,
            flip180: None,
            rotated: Some(RotatedInfo {
                cx: 100.0,
                cy: 100.0,
                w: 60.0,
                h: 100.0,
                angle: 2.0,
                points: vec![],
            }),
        };
        let crop = extract_crop(&img, &rect, 1.0, 1.0, true, "light").unwrap();
        assert_eq!(crop.dimensions(), (60, 100));
    }

    #[test]
    fn test_dual_threshold_splits_adjacent_light_border_photos() {
        let mut gray = GrayImage::from_pixel(500, 300, Luma([235]));
        for y in 60..220 {
            for x in 40..440 {
                gray.put_pixel(x, y, Luma([205]));
            }
        }
        for y in 75..205 {
            for x in 55..225 {
                gray.put_pixel(x, y, Luma([90]));
            }
            for x in 255..425 {
                gray.put_pixel(x, y, Luma([90]));
            }
        }
        let (blurred, thresh, used_th) = process_preview(&gray, 3, 215, "light", "fixed", 0, None);
        let (rects, _) = detect_rects(&thresh, 1.0, 80.0, 0, Some(&blurred), "light", used_th);
        assert_eq!(rects.len(), 2);
        assert!(rects[0].x < rects[1].x);
    }
}
