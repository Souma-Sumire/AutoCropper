use crate::cropper::{compute_box_points, sort_rects_reading_order, RectItem, RotatedInfo};
use crate::orient::{build_session, find_file_in_candidates};
use image::{imageops::FilterType, RgbImage};
use ort::session::Session;
use std::sync::{Mutex, OnceLock};

const OBB_INPUT_SIZE: u32 = 1024;
const OBB_CONF_THRES: f32 = 0.55;
const OBB_IOU_THRES: f64 = 0.45;
const OBB_PAD_VALUE: f32 = 114.0 / 255.0;

struct ObbEngine {
    session: Mutex<Session>,
    provider: &'static str,
}

static OBB_ENGINE: OnceLock<Option<ObbEngine>> = OnceLock::new();

fn init_obb_engine() -> Option<ObbEngine> {
    let model_path = find_file_in_candidates(&["models/photo_obb.onnx", "photo_obb.onnx"])?;
    let (session, provider) = build_session(&model_path)?;
    Some(ObbEngine {
        session: Mutex::new(session),
        provider,
    })
}

pub fn engine_status() -> String {
    match OBB_ENGINE.get_or_init(init_obb_engine) {
        Some(eng) => format!("photo_obb.onnx ({})", eng.provider),
        None => "unavailable (fallback to detect_rects)".to_string(),
    }
}

#[derive(Clone, Copy)]
struct ObbCandidate {
    cx: f64,
    cy: f64,
    w: f64,
    h: f64,
    conf: f32,
    angle_rad: f64,
}

#[derive(Clone, Copy)]
struct Pt {
    x: f64,
    y: f64,
}

fn obb_corners(c: &ObbCandidate) -> [Pt; 4] {
    let cos_a = c.angle_rad.cos();
    let sin_a = c.angle_rad.sin();
    let dx1 = 0.5 * c.w * cos_a;
    let dy1 = 0.5 * c.w * sin_a;
    let dx2 = -0.5 * c.h * sin_a;
    let dy2 = 0.5 * c.h * cos_a;
    [
        Pt { x: c.cx + dx1 + dx2, y: c.cy + dy1 + dy2 },
        Pt { x: c.cx - dx1 + dx2, y: c.cy - dy1 + dy2 },
        Pt { x: c.cx - dx1 - dx2, y: c.cy - dy1 - dy2 },
        Pt { x: c.cx + dx1 - dx2, y: c.cy + dy1 - dy2 },
    ]
}

fn polygon_area(poly: &[Pt]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut area = 0.0;
    for i in 0..poly.len() {
        let j = (i + 1) % poly.len();
        area += poly[i].x * poly[j].y - poly[j].x * poly[i].y;
    }
    area.abs() * 0.5
}

fn clip_polygon_edge(poly: &[Pt], a: Pt, b: Pt) -> Vec<Pt> {
    if poly.is_empty() {
        return Vec::new();
    }
    let cross = |p: Pt| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let intersect = |p1: Pt, p2: Pt| {
        let d1 = cross(p1);
        let d2 = cross(p2);
        let denom = d1 - d2;
        if denom.abs() < 1e-12 {
            p1
        } else {
            let t = d1 / denom;
            Pt {
                x: p1.x + t * (p2.x - p1.x),
                y: p1.y + t * (p2.y - p1.y),
            }
        }
    };

    let mut out = Vec::with_capacity(poly.len() + 1);
    for i in 0..poly.len() {
        let curr = poly[i];
        let prev = poly[(i + poly.len() - 1) % poly.len()];
        let curr_in = cross(curr) >= 0.0;
        let prev_in = cross(prev) >= 0.0;
        if curr_in {
            if !prev_in {
                out.push(intersect(prev, curr));
            }
            out.push(curr);
        } else if prev_in {
            out.push(intersect(prev, curr));
        }
    }
    out
}

fn rotated_iou(a: &ObbCandidate, b: &ObbCandidate) -> f64 {
    // 快速 AABB 半径过滤，避免无重叠框做多边形裁剪
    let ra = 0.5 * (a.w * a.w + a.h * a.h).sqrt();
    let rb = 0.5 * (b.w * b.w + b.h * b.h).sqrt();
    let dx = a.cx - b.cx;
    let dy = a.cy - b.cy;
    if dx * dx + dy * dy > (ra + rb) * (ra + rb) {
        return 0.0;
    }

    let mut poly = obb_corners(a).to_vec();
    let clip = obb_corners(b);
    for i in 0..4 {
        poly = clip_polygon_edge(&poly, clip[i], clip[(i + 1) % 4]);
        if poly.is_empty() {
            return 0.0;
        }
    }
    let inter = polygon_area(&poly);
    if inter <= 0.0 {
        return 0.0;
    }
    let union = a.w * a.h + b.w * b.h - inter;
    if union <= 1e-9 {
        0.0
    } else {
        inter / union
    }
}

/// 将模型原始输出 `[1, 6, N]` 解码为预览图坐标系下的 `RectItem` 列表
fn decode_obb_predictions(
    data: &[f32],
    num_preds: usize,
    scale: f64,
    pad_left: f64,
    pad_top: f64,
    img_w: u32,
    img_h: u32,
    padding: i32,
    min_area_pct: f64,
    max_area_pct: f64,
) -> Vec<RectItem> {
    if data.len() < 6 * num_preds || num_preds == 0 || scale <= 0.0 {
        return Vec::new();
    }

    let mut cands = Vec::new();
    for i in 0..num_preds {
        let conf = data[4 * num_preds + i];
        if conf < OBB_CONF_THRES {
            continue;
        }
        let w = data[2 * num_preds + i] as f64;
        let h = data[3 * num_preds + i] as f64;
        if w <= 1.0 || h <= 1.0 {
            continue;
        }
        cands.push(ObbCandidate {
            cx: data[i] as f64,
            cy: data[num_preds + i] as f64,
            w,
            h,
            conf,
            angle_rad: data[5 * num_preds + i] as f64,
        });
    }

    cands.sort_by(|a, b| b.conf.total_cmp(&a.conf));

    let mut kept: Vec<ObbCandidate> = Vec::new();
    for cand in cands {
        if kept.iter().all(|k| rotated_iou(k, &cand) < OBB_IOU_THRES) {
            kept.push(cand);
        }
    }

    let max_w = img_w as i32;
    let max_h = img_h as i32;
    let total_area = (img_w as f64) * (img_h as f64);
    let min_area = total_area * (min_area_pct.max(0.0) / 100.0);
    let max_area = total_area * (max_area_pct.min(100.0) / 100.0);
    let pad_px = padding.max(0) as f64 * 2.0;
    let mut rects = Vec::with_capacity(kept.len());

    for k in kept {
        let cx_prev = (k.cx - pad_left) / scale;
        let cy_prev = (k.cy - pad_top) / scale;
        let raw_w = (k.w / scale).max(1.0);
        let raw_h = (k.h / scale).max(1.0);
        let area = raw_w * raw_h;
        if area < min_area || area > max_area {
            continue;
        }
        let mut rw = (raw_w + pad_px).max(1.0);
        let mut rh = (raw_h + pad_px).max(1.0);
        let mut angle = k.angle_rad.to_degrees();

        // 严格将旋转角归一化到 [-45°, 45°]，超出时加减 90° 并互换宽高，防止放倒竖版照片
        while angle > 45.0 {
            angle -= 90.0;
            std::mem::swap(&mut rw, &mut rh);
        }
        while angle < -45.0 {
            angle += 90.0;
            std::mem::swap(&mut rw, &mut rh);
        }

        let points = compute_box_points(cx_prev, cy_prev, rw, rh, angle);
        let min_x = points.iter().map(|p| p[0]).min().unwrap_or(0).clamp(0, max_w.saturating_sub(1));
        let min_y = points.iter().map(|p| p[1]).min().unwrap_or(0).clamp(0, max_h.saturating_sub(1));
        let max_x = points.iter().map(|p| p[0]).max().unwrap_or(0).clamp(min_x + 1, max_w);
        let max_y = points.iter().map(|p| p[1]).max().unwrap_or(0).clamp(min_y + 1, max_h);

        rects.push(RectItem {
            x: min_x,
            y: min_y,
            w: (max_x - min_x).max(1),
            h: (max_y - min_y).max(1),
            orient: 0,
            excluded: false,
            flip180: None,
            rotated: Some(RotatedInfo {
                cx: cx_prev,
                cy: cy_prev,
                w: rw,
                h: rh,
                angle,
                points,
            }),
        });
    }

    sort_rects_reading_order(rects)
}

/// 使用 `models/photo_obb.onnx` 检测预览图中的照片旋转框；模型不可用或推理失败时返回 `None`
pub fn detect_obb_rects(
    preview: &RgbImage,
    padding: i32,
    min_area_pct: f64,
    max_area_pct: f64,
) -> Option<Vec<RectItem>> {
    let eng = OBB_ENGINE.get_or_init(init_obb_engine).as_ref()?;
    let (img_w, img_h) = preview.dimensions();
    if img_w == 0 || img_h == 0 {
        return None;
    }

    let size = OBB_INPUT_SIZE as usize;
    let scale = (OBB_INPUT_SIZE as f64 / img_w as f64).min(OBB_INPUT_SIZE as f64 / img_h as f64);
    let new_w = ((img_w as f64 * scale).round() as u32).clamp(1, OBB_INPUT_SIZE);
    let new_h = ((img_h as f64 * scale).round() as u32).clamp(1, OBB_INPUT_SIZE);
    let pad_left = (OBB_INPUT_SIZE - new_w) / 2;
    let pad_top = (OBB_INPUT_SIZE - new_h) / 2;

    let resized = image::imageops::resize(preview, new_w, new_h, FilterType::Triangle);
    let raw = resized.as_raw();

    let plane = size * size;
    let mut flat = vec![OBB_PAD_VALUE; 3 * plane];
    for y in 0..new_h as usize {
        let dst_row = (pad_top as usize + y) * size + pad_left as usize;
        let src_row = y * new_w as usize * 3;
        for x in 0..new_w as usize {
            let s = src_row + x * 3;
            let d = dst_row + x;
            flat[d] = raw[s] as f32 / 255.0;
            flat[plane + d] = raw[s + 1] as f32 / 255.0;
            flat[2 * plane + d] = raw[s + 2] as f32 / 255.0;
        }
    }

    let mut sess = eng.session.lock().ok()?;
    let input_val = ort::value::Tensor::from_array(([1usize, 3, size, size], flat)).ok()?;
    let outputs = sess.run(ort::inputs!["images" => input_val]).ok()?;
    let (shape, data) = outputs[0].try_extract_tensor::<f32>().ok()?;
    if shape.len() != 3 || shape[0] != 1 || shape[1] != 6 || shape[2] <= 0 {
        return None;
    }
    let num_preds = shape[2] as usize;

    Some(decode_obb_predictions(
        data,
        num_preds,
        scale,
        pad_left as f64,
        pad_top as f64,
        img_w,
        img_h,
        padding,
        min_area_pct,
        max_area_pct,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_obb_nms_and_portrait_angle_normalization() {
        // 构造 3 个候选框：前两个高度重叠（应 NMS 抑制第 2 个），第 3 个为接近 90° 的竖版框
        let n = 3usize;
        let mut data = vec![0.0f32; 6 * n];
        let set_col = |buf: &mut [f32], idx: usize, cx: f32, cy: f32, w: f32, h: f32, conf: f32, ang_deg: f32| {
            buf[idx] = cx;
            buf[n + idx] = cy;
            buf[2 * n + idx] = w;
            buf[3 * n + idx] = h;
            buf[4 * n + idx] = conf;
            buf[5 * n + idx] = ang_deg.to_radians();
        };
        set_col(&mut data, 0, 256.0, 300.0, 200.0, 150.0, 0.92, 5.0);
        set_col(&mut data, 1, 260.0, 304.0, 198.0, 148.0, 0.70, 5.5);
        // 88° 表示 w/h 对应横向/纵向互换后的竖版图，归一化到 [-45°, 45°] 应变为 -2° 且宽高互换
        set_col(&mut data, 2, 700.0, 320.0, 240.0, 160.0, 0.88, 88.0);

        let rects = decode_obb_predictions(&data, n, 1.0, 0.0, 0.0, 1024, 1024, 0, 0.25, 80.0);
        assert_eq!(rects.len(), 2, "重叠框应被 Rotated NMS 抑制");

        let portrait = &rects[1];
        let rot = portrait.rotated.as_ref().expect("应包含旋转框信息");
        assert!((rot.angle - (-2.0)).abs() < 1e-4, "角度应归一化到 [-45, 45]，实际: {}", rot.angle);
        assert!(rot.h > rot.w, "竖版照片归一化后应保持 h > w，实际 w={}, h={}", rot.w, rot.h);
    }
}
