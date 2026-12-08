use crate::cropper::{
    decode_rgb, detect_rects, encode_gray_png, encode_image_bytes, estimate_best_threshold,
    extract_crop, format_crop_name, process_preview, resize_to_limit, rgb_to_gray, rotate_rects_180,
    RectItem,
};
use crate::obb;
use crate::orient;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use image::{GrayImage, RgbImage};
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tiny_http::{Header, Method, Request, Response, Server};
use uuid::Uuid;

const INDEX_HTML: &str = include_str!("../../templates/index.html");
const STYLE_CSS: &str = include_str!("../../static/css/style.css");
const APP_JS: &str = include_str!("../../static/js/app.js");

pub struct StoredFile {
    pub source_dir: String,
    pub original: Arc<RgbImage>,
    pub preview: Arc<RgbImage>,
    pub preview_gray: Arc<GrayImage>,
    pub preview_png_bytes: Vec<u8>,
    pub orient_cache: HashMap<(i32, i32, i32, i32, bool), i32>,
}

#[derive(Default)]
pub struct AppState {
    pub sessions: HashMap<String, HashMap<String, StoredFile>>,
}

pub type SharedState = Arc<RwLock<AppState>>;

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn respond_json(req: Request, status: u16, val: Value) {
    let body = serde_json::to_vec(&val).unwrap_or_else(|_| b"{}".to_vec());
    let header = Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap();
    let resp = Response::from_data(body).with_status_code(status).with_header(header);
    let _ = req.respond(resp);
}

fn respond_bytes(req: Request, status: u16, content_type: &str, data: Vec<u8>) {
    let header = Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes()).unwrap();
    let resp = Response::from_data(data).with_status_code(status).with_header(header);
    let _ = req.respond(resp);
}

fn read_body_bytes(req: &mut Request) -> Vec<u8> {
    let mut buf = Vec::new();
    let _ = req.as_reader().read_to_end(&mut buf);
    buf
}

fn read_json_body(req: &mut Request) -> Value {
    let bytes = read_body_bytes(req);
    serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}))
}

fn clean_path_str(s: &str) -> String {
    s.trim().trim_matches('"').trim_matches('\'').to_string()
}

fn store_image_in_memory(
    state: &SharedState,
    session_id: &str,
    original_img: RgbImage,
    filename: String,
    source_path: String,
    source_dir: String,
) -> Value {
    let file_id = Uuid::new_v4().to_string();
    let (w, h) = original_img.dimensions();
    let (preview_img, _) = resize_to_limit(&original_img, 1600);
    let gray = rgb_to_gray(&preview_img);
    let auto_thresh = estimate_best_threshold(&gray, "light");
    let preview_png_bytes = encode_image_bytes(&preview_img, "png", 95).unwrap_or_default();

    let resolved_source_dir = if !source_dir.trim().is_empty() {
        clean_path_str(&source_dir)
    } else if !source_path.trim().is_empty() {
        Path::new(&clean_path_str(&source_path))
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    } else {
        String::new()
    };

    let stored = StoredFile {
        source_dir: resolved_source_dir.clone(),
        original: Arc::new(original_img),
        preview: Arc::new(preview_img),
        preview_gray: Arc::new(gray),
        preview_png_bytes,
        orient_cache: HashMap::new(),
    };

    if let Ok(mut guard) = state.write() {
        guard
            .sessions
            .entry(session_id.to_string())
            .or_default()
            .insert(file_id.clone(), stored);
    }

    let thumb_url = format!(
        "/api/get_file_preview?session_id={}&file_id={}&v={}",
        session_id,
        file_id,
        now_ms()
    );
    json!({
        "session_id": session_id,
        "file_id": file_id,
        "filename": filename,
        "source_path": source_path,
        "source_dir": resolved_source_dir,
        "width": w,
        "height": h,
        "thumbnail": thumb_url,
        "suggested_threshold": auto_thresh
    })
}

/// 解析简单 multipart/form-data（用于 /api/upload）
fn parse_multipart(content_type: &str, body: &[u8]) -> (HashMap<String, String>, Option<(String, Vec<u8>)>) {
    let mut fields = HashMap::new();
    let mut file_out = None;
    let boundary = content_type
        .split(';')
        .find_map(|p| p.trim().strip_prefix("boundary="))
        .map(|b| b.trim_matches('"'));
    let Some(b) = boundary else {
        return (fields, file_out);
    };
    let delim = format!("--{}", b).into_bytes();
    let mut pos = 0usize;
    while let Some(idx) = find_subslice(&body[pos..], &delim) {
        let part_start = pos + idx + delim.len();
        if part_start + 2 > body.len() || &body[part_start..part_start + 2] == b"--" {
            break;
        }
        let content_start = if body[part_start..].starts_with(b"\r\n") {
            part_start + 2
        } else {
            part_start
        };
        let next_idx = find_subslice(&body[content_start..], &delim).unwrap_or(body.len() - content_start);
        let mut part = &body[content_start..content_start + next_idx];
        if part.ends_with(b"\r\n") {
            part = &part[..part.len() - 2];
        }
        if let Some(hdr_end) = find_subslice(part, b"\r\n\r\n") {
            let hdr_str = String::from_utf8_lossy(&part[..hdr_end]);
            let payload = &part[hdr_end + 4..];
            let mut field_name = String::new();
            let mut filename = None;
            for line in hdr_str.lines() {
                if line.to_ascii_lowercase().starts_with("content-disposition:") {
                    for seg in line.split(';') {
                        let s = seg.trim();
                        if let Some(v) = s.strip_prefix("name=") {
                            field_name = v.trim_matches('"').to_string();
                        } else if let Some(v) = s.strip_prefix("filename=") {
                            filename = Some(v.trim_matches('"').to_string());
                        }
                    }
                }
            }
            if let Some(fname) = filename {
                if field_name == "file" {
                    file_out = Some((fname, payload.to_vec()));
                }
            } else if !field_name.is_empty() {
                fields.insert(field_name, String::from_utf8_lossy(payload).to_string());
            }
        }
        pos = content_start + next_idx;
    }
    (fields, file_out)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn export_entry_path(folder: &str, name: &str, flat: bool) -> String {
    if flat {
        if name.starts_with(&format!("{}_", folder)) || name.starts_with(folder) {
            name.to_string()
        } else {
            format!("{}_{}", folder, name)
        }
    } else {
        format!("{}/{}", folder, name)
    }
}

fn resolve_obb_train_dir() -> PathBuf {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            roots.push(dir.to_path_buf());
        }
    }
    for root in &roots {
        let mut cur = Some(root.as_path());
        for _ in 0..4 {
            if let Some(dir) = cur {
                let candidate = dir.join("obb_train");
                if candidate.is_dir() {
                    return candidate;
                }
                cur = dir.parent();
            }
        }
    }
    roots
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("obb_train")
}

fn rect_to_obb_line(r: &RectItem, pw: f64, ph: f64) -> String {
    let pts: [[f64; 2]; 4] = if let Some(rot) = &r.rotated {
        if rot.points.len() == 4 {
            [
                [rot.points[0][0] as f64, rot.points[0][1] as f64],
                [rot.points[1][0] as f64, rot.points[1][1] as f64],
                [rot.points[2][0] as f64, rot.points[2][1] as f64],
                [rot.points[3][0] as f64, rot.points[3][1] as f64],
            ]
        } else {
            let rad = rot.angle.to_radians();
            let (cos_a, sin_a) = (rad.cos(), rad.sin());
            let (hw, hh) = (rot.w / 2.0, rot.h / 2.0);
            let local = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]];
            let mut out = [[0.0; 2]; 4];
            for (i, [lx, ly]) in local.iter().enumerate() {
                out[i] = [
                    rot.cx + lx * cos_a - ly * sin_a,
                    rot.cy + lx * sin_a + ly * cos_a,
                ];
            }
            out
        }
    } else {
        let x1 = r.x as f64;
        let y1 = r.y as f64;
        let x2 = (r.x + r.w) as f64;
        let y2 = (r.y + r.h) as f64;
        [[x1, y1], [x2, y1], [x2, y2], [x1, y2]]
    };

    let mut coords = Vec::with_capacity(8);
    for [x, y] in pts {
        let nx = (x / pw).clamp(0.0, 1.0);
        let ny = (y / ph).clamp(0.0, 1.0);
        coords.push(format!("{:.6} {:.6}", nx, ny));
    }
    format!("0 {}", coords.join(" "))
}

fn collect_obb_training_sample(filename: &str, preview: &RgbImage, rects: &[&RectItem]) {
    if rects.is_empty() {
        return;
    }
    let (pw, ph) = preview.dimensions();
    if pw == 0 || ph == 0 {
        return;
    }
    let Some(jpg_bytes) = encode_image_bytes(preview, "jpg", 92) else {
        return;
    };
    let train_dir = resolve_obb_train_dir();
    let img_dir = train_dir.join("raw_images");
    let lbl_dir = train_dir.join("raw_labels");
    if std::fs::create_dir_all(&img_dir).is_err() || std::fs::create_dir_all(&lbl_dir).is_err() {
        return;
    }
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sample");
    let sample_stem = format!("{}_auto", stem);
    let img_path = img_dir.join(format!("{}.jpg", sample_stem));
    let lbl_path = lbl_dir.join(format!("{}.txt", sample_stem));

    let lines: Vec<String> = rects
        .iter()
        .map(|r| rect_to_obb_line(r, pw as f64, ph as f64))
        .collect();
    let label_content = format!("{}\n", lines.join("\n"));

    let _ = std::fs::write(img_path, jpg_bytes);
    let _ = std::fs::write(lbl_path, label_content);
}

fn invert_in_memory(state: &SharedState, session_id: &str, file_id: &str) -> Option<(i32, i32, String)> {
    let mut guard = state.write().ok()?;
    let file = guard.sessions.get_mut(session_id)?.get_mut(file_id)?;
    let rot_orig = image::imageops::rotate180(file.original.as_ref());
    let rot_prev = image::imageops::rotate180(file.preview.as_ref());
    let rot_gray = rgb_to_gray(&rot_prev);
    let (w, h) = rot_prev.dimensions();
    let png_bytes = encode_image_bytes(&rot_prev, "png", 95).unwrap_or_default();

    file.original = Arc::new(rot_orig);
    file.preview = Arc::new(rot_prev);
    file.preview_gray = Arc::new(rot_gray);
    file.preview_png_bytes = png_bytes;
    file.orient_cache.clear();

    let url = format!(
        "/api/get_file_preview?session_id={}&file_id={}&v={}",
        session_id,
        file_id,
        now_ms()
    );
    Some((w as i32, h as i32, url))
}

fn predict_rects_with_cache(
    state: &SharedState,
    session_id: &str,
    file_id: &str,
    preview: &RgbImage,
    rects: &mut [RectItem],
    auto_rotate: bool,
    bg_type: &str,
    use_cache: bool,
) -> usize {
    let cache_snapshot = if use_cache {
        state
            .read()
            .ok()
            .and_then(|g| g.sessions.get(session_id)?.get(file_id).map(|f| f.orient_cache.clone()))
            .unwrap_or_default()
    } else {
        HashMap::new()
    };

    let mut pending_indices = Vec::new();
    let mut pending_keys = Vec::new();
    let mut pending_crops = Vec::new();
    let mut changed = 0usize;

    for (idx, r) in rects.iter_mut().enumerate() {
        if r.excluded {
            continue;
        }
        let key = (r.x / 12, r.y / 12, r.w / 12, r.h / 12, auto_rotate);
        if use_cache {
            if let Some(&deg) = cache_snapshot.get(&key) {
                if deg != 0 {
                    r.orient = (r.orient + deg).rem_euclid(360);
                    changed += 1;
                }
                continue;
            }
        }
        if let Some(crop) = extract_crop(preview, r, 1.0, 1.0, auto_rotate, bg_type) {
            if crop.width() >= 16 && crop.height() >= 16 {
                pending_indices.push(idx);
                pending_keys.push(key);
                pending_crops.push(crop);
            }
        }
    }

    if !pending_crops.is_empty() {
        let degs = orient::predict_orientations_batch(&pending_crops);
        let mut new_entries = Vec::new();
        for ((&idx, key), deg) in pending_indices.iter().zip(pending_keys.into_iter()).zip(degs.into_iter()) {
            new_entries.push((key, deg));
            if deg != 0 {
                rects[idx].orient = (rects[idx].orient + deg).rem_euclid(360);
                changed += 1;
            }
        }
        if use_cache {
            if let Ok(mut guard) = state.write() {
                if let Some(f) = guard.sessions.get_mut(session_id).and_then(|m| m.get_mut(file_id)) {
                    for (k, v) in new_entries {
                        f.orient_cache.insert(k, v);
                    }
                }
            }
        }
    }
    changed
}

#[derive(Deserialize)]
struct ExportFileInput {
    file_id: String,
    #[serde(default = "default_filename")]
    filename: String,
    #[serde(default)]
    rects: Vec<RectItem>,
    #[serde(default = "default_bg")]
    bg_type: String,
    #[serde(default = "default_true")]
    auto_rotate: bool,
    #[serde(default)]
    source_dir: String,
}

fn default_filename() -> String { "image.png".into() }
fn default_bg() -> String { "light".into() }
fn default_true() -> bool { true }

fn handle_request(mut req: Request, state: SharedState) {
    let raw_url = req.url().to_string();
    let parsed = url::Url::parse(&format!("http://127.0.0.1{}", raw_url)).ok();
    let path = parsed.as_ref().map(|u| u.path().to_string()).unwrap_or_else(|| raw_url.clone());
    let method = req.method().clone();

    match (method, path.as_str()) {
        (Method::Get, "/") => {
            respond_bytes(req, 200, "text/html; charset=utf-8", INDEX_HTML.as_bytes().to_vec());
        }
        (Method::Get, "/static/css/style.css") => {
            respond_bytes(req, 200, "text/css; charset=utf-8", STYLE_CSS.as_bytes().to_vec());
        }
        (Method::Get, "/static/js/app.js") => {
            respond_bytes(req, 200, "application/javascript; charset=utf-8", APP_JS.as_bytes().to_vec());
        }
        (Method::Get, "/api/ping") => {
            respond_json(req, 200, json!({"status": "ok", "message": "原生 Rust 引擎在线"}));
        }
        (Method::Get, "/api/get_file_preview") => {
            let mut sid = String::new();
            let mut fid = String::new();
            if let Some(u) = parsed {
                for (k, v) in u.query_pairs() {
                    if k == "session_id" { sid = v.into_owned(); }
                    else if k == "file_id" { fid = v.into_owned(); }
                }
            }
            let bytes = state
                .read()
                .ok()
                .and_then(|g| g.sessions.get(&sid)?.get(&fid).map(|f| f.preview_png_bytes.clone()));
            match bytes {
                Some(b) => respond_bytes(req, 200, "image/png", b),
                None => respond_json(req, 404, json!({"error": "预览图不存在"})),
            }
        }
        (Method::Post, "/api/upload") => {
            let ct = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("Content-Type"))
                .map(|h| h.value.as_str().to_string())
                .unwrap_or_default();
            let body = read_body_bytes(&mut req);
            let (fields, file_opt) = parse_multipart(&ct, &body);
            let Some((fname, fbytes)) = file_opt else {
                respond_json(req, 400, json!({"error": "没有上传文件"}));
                return;
            };
            let sid = fields
                .get("session_id")
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            let source_path = fields.get("source_path").cloned().unwrap_or_default();
            let source_dir = fields.get("source_dir").cloned().unwrap_or_default();
            let Some(img) = decode_rgb(&fbytes) else {
                respond_json(req, 400, json!({"error": "无效的图片格式"}));
                return;
            };
            let res = store_image_in_memory(&state, &sid, img, fname, source_path, source_dir);
            respond_json(req, 200, res);
        }
        (Method::Post, "/api/pick_images") => {
            let data = read_json_body(&mut req);
            let sid = data
                .get("session_id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| Uuid::new_v4().to_string());

            let picked = rfd::FileDialog::new()
                .set_title("选择要裁剪的本地图片")
                .add_filter("图片文件", &["jpg", "jpeg", "png", "bmp", "webp", "tif", "tiff"])
                .pick_files();
            let Some(paths) = picked else {
                respond_json(req, 200, json!({"files": [], "cancelled": true, "session_id": sid}));
                return;
            };
            if paths.is_empty() {
                respond_json(req, 200, json!({"files": [], "cancelled": true, "session_id": sid}));
                return;
            }

            // 并行读取并解码所选本地图片
            let loaded: Vec<(PathBuf, RgbImage)> = paths
                .into_par_iter()
                .filter_map(|p| {
                    let bytes = std::fs::read(&p).ok()?;
                    let img = decode_rgb(&bytes)?;
                    Some((p, img))
                })
                .collect();

            let mut results = Vec::with_capacity(loaded.len());
            for (p, img) in loaded {
                let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("image.jpg").to_string();
                let sp = p.to_string_lossy().to_string();
                let sd = p.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                results.push(store_image_in_memory(&state, &sid, img, fname, sp, sd));
            }
            respond_json(
                req,
                200,
                json!({"session_id": sid, "files": results, "count": results.len(), "cancelled": false}),
            );
        }
        (Method::Post, "/api/pick_folder") => {
            let data = read_json_body(&mut req);
            let title = data.get("title").and_then(|v| v.as_str()).unwrap_or("选择保存切片的目标文件夹");
            let folder = rfd::FileDialog::new()
                .set_title(title)
                .pick_folder()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            respond_json(req, 200, json!({"folder": folder, "cancelled": folder.is_empty()}));
        }
        (Method::Post, "/api/open_folder") => {
            let data = read_json_body(&mut req);
            let raw = data.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let cleaned = clean_path_str(raw);
            if cleaned.is_empty() {
                respond_json(req, 400, json!({"success": false, "error": "未提供文件夹路径"}));
                return;
            }
            let p = PathBuf::from(&cleaned);
            if !p.exists() {
                respond_json(req, 404, json!({"success": false, "error": format!("指定路径不存在: {}", cleaned)}));
                return;
            }
            let target = if p.is_dir() { p } else { p.parent().unwrap_or(&p).to_path_buf() };
            let _ = std::process::Command::new("explorer").arg(&target).spawn();
            respond_json(req, 200, json!({"success": true, "path": target.to_string_lossy()}));
        }
        (Method::Post, "/api/estimate_threshold") => {
            let data = read_json_body(&mut req);
            let sid = data.get("session_id").and_then(|v| v.as_str()).unwrap_or("");
            let fid = data.get("file_id").and_then(|v| v.as_str()).unwrap_or("");
            let bg_type = data.get("bg_type").and_then(|v| v.as_str()).unwrap_or("light");
            let gray = state
                .read()
                .ok()
                .and_then(|g| g.sessions.get(sid)?.get(fid).map(|f| f.preview_gray.clone()));
            let Some(gimg) = gray else {
                respond_json(req, 404, json!({"error": "找不到预览文件"}));
                return;
            };
            let th = estimate_best_threshold(&gimg, bg_type);
            respond_json(req, 200, json!({"threshold": th}));
        }
        (Method::Post, "/api/preview") => {
            let data = read_json_body(&mut req);
            let sid = data.get("session_id").and_then(|v| v.as_str()).unwrap_or("");
            let fid = data.get("file_id").and_then(|v| v.as_str()).unwrap_or("");
            let blur_kernel = data.get("blur_kernel").and_then(|v| v.as_i64()).unwrap_or(3) as i32;
            let threshold_val = data.get("threshold").and_then(|v| v.as_u64()).unwrap_or(200).min(255) as u8;
            let threshold_mode = data.get("threshold_mode").and_then(|v| v.as_str()).unwrap_or("fixed");
            let morph_size = data.get("morph_size").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let bg_type = data.get("bg_type").and_then(|v| v.as_str()).unwrap_or("light");
            let min_area_pct = data.get("min_area_pct").and_then(|v| v.as_f64()).unwrap_or(0.25);
            let max_area_pct = data.get("max_area_pct").and_then(|v| v.as_f64()).unwrap_or(80.0);
            let padding = data.get("padding").and_then(|v| v.as_i64()).unwrap_or(2) as i32;
            let debug_mode = data.get("debug_mode").and_then(|v| v.as_str()).unwrap_or("original");
            let allow_auto_invert = data.get("allow_auto_invert").and_then(|v| v.as_bool()).unwrap_or(true);
            let auto_rotate = data.get("auto_rotate").and_then(|v| v.as_bool()).unwrap_or(true);

            let pair = state.read().ok().and_then(|g| {
                let f = g.sessions.get(sid)?.get(fid)?;
                Some((f.preview.clone(), f.preview_gray.clone()))
            });
            let Some((preview_img, gray_img)) = pair else {
                respond_json(req, 404, json!({"error": "找不到预览文件，会话可能失效"}));
                return;
            };

            let t0 = Instant::now();
            let try_obb = threshold_mode == "obb" && debug_mode == "original";
            let obb_result = if try_obb {
                obb::detect_obb_rects(&preview_img, padding, min_area_pct, max_area_pct)
            } else {
                None
            };

            let (mut blurred, mut thresh, mut rects, filtered_count) = if let Some(obb_rects) = obb_result {
                (None, None, obb_rects, 0)
            } else {
                let (blurred, thresh, used_th) = process_preview(
                    &gray_img,
                    blur_kernel,
                    threshold_val,
                    bg_type,
                    threshold_mode,
                    morph_size,
                    Some(&preview_img),
                );
                let (rects, filtered_count) = detect_rects(
                    &thresh,
                    min_area_pct,
                    max_area_pct,
                    padding,
                    Some(&blurred),
                    bg_type,
                    used_th,
                );
                (Some(blurred), Some(thresh), rects, filtered_count)
            };

            if auto_rotate && !rects.is_empty() {
                predict_rects_with_cache(&state, sid, fid, &preview_img, &mut rects, true, bg_type, true);
            }

            let valid_count = rects.iter().filter(|r| !r.excluded).count();
            let inverted_count = rects
                .iter()
                .filter(|r| !r.excluded && r.orient.rem_euclid(360) == 180)
                .count();
            let mut image_rotated = false;
            let mut new_thumb = None;
            if allow_auto_invert && valid_count > 0 && inverted_count * 2 > valid_count {
                if let Some((nw, nh, url)) = invert_in_memory(&state, sid, fid) {
                    image_rotated = true;
                    new_thumb = Some(url);
                    rects = rotate_rects_180(&rects, nw, nh);
                    if debug_mode == "threshold" || debug_mode == "blurred" {
                        blurred = blurred.map(|b| image::imageops::rotate180(&b));
                        thresh = thresh.map(|t| image::imageops::rotate180(&t));
                    }
                }
            }

            let elapsed_ms = t0.elapsed().as_millis();
            let debug_b64 = if debug_mode == "threshold" {
                thresh
                    .as_ref()
                    .and_then(encode_gray_png)
                    .map(|b| format!("data:image/png;base64,{}", B64.encode(b)))
                    .unwrap_or_default()
            } else if debug_mode == "blurred" {
                blurred
                    .as_ref()
                    .and_then(encode_gray_png)
                    .map(|b| format!("data:image/png;base64,{}", B64.encode(b)))
                    .unwrap_or_default()
            } else {
                String::new()
            };

            let invert_notice = if image_rotated {
                format!(" 检测到超过半数切片倒置（{}/{}），已将大图旋转180°正向放置。", inverted_count, valid_count)
            } else {
                String::new()
            };
            let log_msg = format!(
                "检测到轮廓 {} 个。保留 {} 个，过滤噪点 {} 个。模式: {}，耗时: {}ms。{}",
                rects.len() + filtered_count,
                rects.len(),
                filtered_count,
                threshold_mode,
                elapsed_ms,
                invert_notice
            );

            let mut resp = json!({
                "rects": rects,
                "debug_image": debug_b64,
                "log": log_msg,
                "image_rotated": image_rotated
            });
            if let Some(t) = new_thumb {
                resp["thumbnail"] = json!(t);
            }
            respond_json(req, 200, resp);
        }
        (Method::Post, "/api/auto_orient") => {
            let data = read_json_body(&mut req);
            let sid = data.get("session_id").and_then(|v| v.as_str()).unwrap_or("");
            let fid = data.get("file_id").and_then(|v| v.as_str()).unwrap_or("");
            let bg_type = data.get("bg_type").and_then(|v| v.as_str()).unwrap_or("light");
            let auto_rotate = data.get("auto_rotate").and_then(|v| v.as_bool()).unwrap_or(true);
            let mut rects: Vec<RectItem> = data
                .get("rects")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();

            let preview = state
                .read()
                .ok()
                .and_then(|g| g.sessions.get(sid)?.get(fid).map(|f| f.preview.clone()));
            let Some(preview_img) = preview else {
                respond_json(req, 404, json!({"error": "找不到预览文件"}));
                return;
            };

            let valid_count = rects.iter().filter(|r| !r.excluded).count();
            let changed_count = predict_rects_with_cache(
                &state, sid, fid, &preview_img, &mut rects, auto_rotate, bg_type, false,
            );
            let inverted_count = rects
                .iter()
                .filter(|r| !r.excluded && r.orient.rem_euclid(360) == 180)
                .count();
            let mut image_rotated = false;
            let mut new_thumb = None;
            if valid_count > 0 && inverted_count * 2 > valid_count {
                if let Some((nw, nh, url)) = invert_in_memory(&state, sid, fid) {
                    image_rotated = true;
                    new_thumb = Some(url);
                    rects = rotate_rects_180(&rects, nw, nh);
                }
            }
            let msg = if image_rotated {
                format!("检测到超过半数切片倒置（{}/{}），已将大图旋转180°正向放置并校正切片。", inverted_count, valid_count)
            } else {
                format!("已智能校正 {} 张照片的朝向。", changed_count)
            };
            let mut resp = json!({
                "rects": rects,
                "changed_count": changed_count,
                "image_rotated": image_rotated,
                "message": msg
            });
            if let Some(t) = new_thumb {
                resp["thumbnail"] = json!(t);
            }
            respond_json(req, 200, resp);
        }
        (Method::Post, "/api/export") => {
            let data = read_json_body(&mut req);
            let sid = data.get("session_id").and_then(|v| v.as_str()).unwrap_or("");
            if sid.is_empty() {
                respond_json(req, 400, json!({"error": "缺少 session_id"}));
                return;
            }
            let files: Vec<ExportFileInput> = data
                .get("files")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let export_type = data.get("export_type").and_then(|v| v.as_str()).unwrap_or("local");
            let export_format = data
                .get("format")
                .and_then(|v| v.as_str())
                .unwrap_or("jpg")
                .trim_start_matches('.')
                .to_lowercase();
            let naming_tpl = data.get("naming_template").and_then(|v| v.as_str());
            let quality = data.get("quality").and_then(|v| v.as_u64()).unwrap_or(100).clamp(1, 100) as u8;
            let flat = data.get("flat").and_then(|v| v.as_bool()).unwrap_or(false);
            let collect_sample = data.get("collect_sample").and_then(|v| v.as_bool()).unwrap_or(false);
            let path_mode = data.get("path_mode").and_then(|v| v.as_str()).unwrap_or("subfolder");
            let custom_path = clean_path_str(data.get("custom_path").and_then(|v| v.as_str()).unwrap_or(""));
            let sub_raw = clean_path_str(data.get("subfolder").and_then(|v| v.as_str()).unwrap_or("output"));
            let subfolder = if sub_raw.is_empty() { "output".to_string() } else { sub_raw };

            struct CropTask {
                folder: String,
                name: String,
                source_dir: String,
                orig: Arc<RgbImage>,
                rect: RectItem,
                sx: f64,
                sy: f64,
                auto_rotate: bool,
                bg_type: String,
            }

            let mut tasks = Vec::new();
            if let Ok(guard) = state.read() {
                if let Some(sess) = guard.sessions.get(sid) {
                    for f in files {
                        let Some(stored) = sess.get(&f.file_id) else { continue; };
                        let (ow, oh) = stored.original.dimensions();
                        let (pw, ph) = stored.preview.dimensions();
                        if pw == 0 || ph == 0 {
                            continue;
                        }
                        let sx = ow as f64 / pw as f64;
                        let sy = oh as f64 / ph as f64;
                        let folder = Path::new(&f.filename)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("image")
                            .to_string();
                        let sdir = if !f.source_dir.trim().is_empty() {
                            clean_path_str(&f.source_dir)
                        } else {
                            stored.source_dir.clone()
                        };
                        let mut idx = 0usize;
                        let mut active_rects: Vec<RectItem> = Vec::new();
                        for r in f.rects {
                            if r.excluded {
                                continue;
                            }
                            idx += 1;
                            if collect_sample {
                                active_rects.push(r.clone());
                            }
                            let out_name = format_crop_name(naming_tpl, &f.filename, idx, &export_format);
                            tasks.push(CropTask {
                                folder: folder.clone(),
                                name: out_name,
                                source_dir: sdir.clone(),
                                orig: stored.original.clone(),
                                rect: r,
                                sx,
                                sy,
                                auto_rotate: f.auto_rotate,
                                bg_type: f.bg_type.clone(),
                            });
                        }
                        if collect_sample && !active_rects.is_empty() {
                            let refs: Vec<&RectItem> = active_rects.iter().collect();
                            collect_obb_training_sample(&f.filename, stored.preview.as_ref(), &refs);
                        }
                    }
                }
            }

            if tasks.is_empty() {
                respond_json(req, 400, json!({"error": "没有提取到任何裁剪后的图片，请调整裁剪参数。"}));
                return;
            }

            // 全多核并发裁剪 + 编码
            let encoded: Vec<(String, String, String, Vec<u8>)> = tasks
                .into_par_iter()
                .filter_map(|t| {
                    let crop = extract_crop(&t.orig, &t.rect, t.sx, t.sy, t.auto_rotate, &t.bg_type)?;
                    let bytes = encode_image_bytes(&crop, &export_format, quality)?;
                    Some((t.folder, t.name, t.source_dir, bytes))
                })
                .collect();

            if encoded.is_empty() {
                respond_json(req, 400, json!({"error": "没有提取到任何裁剪后的图片，请调整裁剪参数。"}));
                return;
            }

            if export_type == "images" {
                let imgs: Vec<Value> = encoded
                    .into_iter()
                    .map(|(folder, name, _, bytes)| {
                        let entry = export_entry_path(&folder, &name, flat);
                        json!({"folder": folder, "name": name, "path": entry, "data": B64.encode(bytes)})
                    })
                    .collect();
                respond_json(req, 200, json!({"images": imgs, "count": imgs.len()}));
                return;
            }

            if export_type == "zip" {
                let mut cursor = Cursor::new(Vec::new());
                {
                    let mut zw = zip::ZipWriter::new(&mut cursor);
                    let opts = zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Stored);
                    for (folder, name, _, bytes) in encoded {
                        let entry = export_entry_path(&folder, &name, flat);
                        if zw.start_file(entry, opts).is_ok() {
                            let _ = zw.write_all(&bytes);
                        }
                    }
                    let _ = zw.finish();
                }
                respond_bytes(req, 200, "application/zip", cursor.into_inner());
                return;
            }

            if export_type == "local" {
                let mut written_dirs = HashSet::new();
                let mut write_jobs = Vec::with_capacity(encoded.len());
                for (folder, name, sdir, bytes) in encoded {
                    let base_dir = if !custom_path.is_empty() {
                        PathBuf::from(&custom_path)
                    } else if path_mode == "subfolder" && !sdir.is_empty() && Path::new(&sdir).is_dir() {
                        Path::new(&sdir).join(&subfolder)
                    } else {
                        respond_json(
                            req,
                            400,
                            json!({"error": "未检测到原图所在的本地文件夹，请在导出中指定保存切片的本机文件夹路径。"}),
                        );
                        return;
                    };
                    let _ = std::fs::create_dir_all(&base_dir);
                    written_dirs.insert(base_dir.to_string_lossy().to_string());
                    let rel = export_entry_path(&folder, &name, flat);
                    let out_path = base_dir.join(rel);
                    if let Some(p) = out_path.parent() {
                        let _ = std::fs::create_dir_all(p);
                    }
                    write_jobs.push((out_path, bytes));
                }

                let count = write_jobs.len();
                let failed = write_jobs
                    .into_par_iter()
                    .find_map_any(|(path, bytes)| {
                        std::fs::write(&path, bytes).err().map(|_| path.to_string_lossy().to_string())
                    });
                if let Some(bad) = failed {
                    respond_json(req, 500, json!({"error": format!("写入失败: {}", bad)}));
                    return;
                }
                let mut dirs: Vec<String> = written_dirs.into_iter().collect();
                dirs.sort();
                let display = dirs.first().cloned().unwrap_or_default();
                respond_json(
                    req,
                    200,
                    json!({
                        "message": format!("成功批量分割并导出 {} 张照片（{} 格式）。", count, export_format.to_uppercase()),
                        "local_path": display,
                        "local_paths": dirs,
                        "count": count
                    }),
                );
                return;
            }

            respond_json(req, 400, json!({"error": "不支持的导出类型"}));
        }
        (Method::Post, "/api/check_session") => {
            let data = read_json_body(&mut req);
            let sid = data.get("session_id").and_then(|v| v.as_str()).unwrap_or("");
            let valid = state.read().map(|g| g.sessions.contains_key(sid)).unwrap_or(false);
            respond_json(req, 200, json!({"valid": valid}));
        }
        (Method::Post, "/api/clear_session") => {
            let data = read_json_body(&mut req);
            let sid = data.get("session_id").and_then(|v| v.as_str()).unwrap_or("");
            if sid.is_empty() {
                respond_json(req, 400, json!({"success": false, "error": "缺少 session_id"}));
                return;
            }
            if let Ok(mut g) = state.write() {
                g.sessions.remove(sid);
            }
            respond_json(req, 200, json!({"success": true, "message": "会话内存缓存已清除"}));
        }
        (Method::Post, "/api/cleanup") => {
            respond_json(req, 200, json!({"success": true, "cleaned_count": 0, "freed_mb": 0.0, "message": "纯内存引擎无需磁盘清理。"}));
        }
        _ => {
            respond_json(req, 404, json!({"error": "未找到接口"}));
        }
    }
}

/// 启动内嵌多线程本地内存服务，返回监听端口号
pub fn start_embedded_server() -> u16 {
    let server = Server::http("127.0.0.1:0").expect("无法绑定本地端口");
    let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(5000);
    let state: SharedState = Arc::new(RwLock::new(AppState::default()));

    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let st = state.clone();
            std::thread::spawn(move || {
                handle_request(req, st);
            });
        }
    });
    port
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cropper::RotatedInfo;

    #[test]
    fn test_rect_to_obb_line_axis_and_rotated() {
        let axis = RectItem {
            x: 100,
            y: 200,
            w: 300,
            h: 400,
            orient: 0,
            excluded: false,
            flip180: None,
            rotated: None,
        };
        assert_eq!(
            rect_to_obb_line(&axis, 1000.0, 1000.0),
            "0 0.100000 0.200000 0.400000 0.200000 0.400000 0.600000 0.100000 0.600000"
        );

        let rot = RectItem {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
            orient: 0,
            excluded: false,
            flip180: None,
            rotated: Some(RotatedInfo {
                cx: 500.0,
                cy: 500.0,
                w: 200.0,
                h: 100.0,
                angle: 0.0,
                points: vec![],
            }),
        };
        assert_eq!(
            rect_to_obb_line(&rot, 1000.0, 1000.0),
            "0 0.400000 0.450000 0.600000 0.450000 0.600000 0.550000 0.400000 0.550000"
        );
    }
}
