use image::{ImageEncoder, RgbImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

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

    let orient = rect.orient.rem_euclid(360);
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
