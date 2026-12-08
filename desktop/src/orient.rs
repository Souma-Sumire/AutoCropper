use image::{imageops::FilterType, RgbImage};
use ort::environment::Environment;
use ort::ep;
use ort::session::Session;
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

static ORT_ENV: OnceLock<Option<Environment>> = OnceLock::new();

pub(crate) fn shared_ort_env() -> Option<&'static Environment> {
    ORT_ENV
        .get_or_init(|| {
            if let Some(dll_path) = find_ort_dll() {
                ort::init_from(dll_path).ok()?.build().ok()
            } else {
                ort::init().build().ok()
            }
        })
        .as_ref()
}

pub(crate) fn build_session(model_path: &Path) -> Option<(Session, &'static str)> {
    let env = shared_ort_env()?;
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
    // 优先启用 Windows DirectML GPU 加速（支持 NVIDIA/AMD/Intel 显卡），不可用时平滑回退 CPU
    let dml_ep = ep::DirectML::default()
        .with_performance_preference(ep::directml::PerformancePreference::HighPerformance)
        .build();
    match Session::builder(env)
        .ok()?
        .with_execution_providers([dml_ep])
        .ok()
        .and_then(|mut b| b.commit_from_file(model_path).ok())
    {
        Some(s) => Some((s, "DirectML GPU")),
        None => {
            let s = Session::builder(env)
                .ok()?
                .with_intra_threads(threads)
                .ok()?
                .commit_from_file(model_path)
                .ok()?;
            Some((s, "CPU"))
        }
    }
}

struct OrientEngine {
    session: Mutex<Session>,
    provider: &'static str,
}

static ENGINE: OnceLock<Option<OrientEngine>> = OnceLock::new();

pub(crate) fn find_file_in_candidates(rel_names: &[&str]) -> Option<PathBuf> {
    let mut bases = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            bases.push(dir.to_path_buf());
            if let Some(p1) = dir.parent() {
                bases.push(p1.to_path_buf());
                if let Some(p2) = p1.parent() {
                    bases.push(p2.to_path_buf());
                    if let Some(p3) = p2.parent() {
                        bases.push(p3.to_path_buf());
                    }
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        bases.push(cwd);
    }
    for base in bases {
        for rel in rel_names {
            let p = base.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn find_ort_dll() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ORT_DYLIB_PATH") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    if let Some(p) = find_file_in_candidates(&["onnxruntime.dll", "models/onnxruntime.dll"]) {
        return Some(p);
    }
    // 尝试探测本机 Python site-packages 中的 onnxruntime.dll
    if let Ok(out) = std::process::Command::new("python")
        .args(["-c", "import onnxruntime, os; print(os.path.join(os.path.dirname(onnxruntime.__file__), 'capi', 'onnxruntime.dll'))"])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let pb = PathBuf::from(s);
            if pb.is_file() {
                return Some(pb);
            }
        }
    }
    None
}

fn init_engine() -> Option<OrientEngine> {
    let model_path = find_file_in_candidates(&[
        "models/orientation_v2.onnx",
        "orientation_v2.onnx",
    ])?;

    let (session, provider) = build_session(&model_path)?;
    Some(OrientEngine {
        session: Mutex::new(session),
        provider,
    })
}

fn heuristic_orientation(img: &RgbImage) -> i32 {
    let (w, h) = img.dimensions();
    let half = h / 2;
    if w == 0 || half == 0 {
        return 0;
    }
    let raw = img.as_raw();
    let mut top_sum = 0u64;
    let mut bot_sum = 0u64;
    let mut top_cnt = 0u64;
    let mut bot_cnt = 0u64;
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let i = ((y * w + x) * 3) as usize;
            let lum = (77 * raw[i] as u64 + 150 * raw[i + 1] as u64 + 29 * raw[i + 2] as u64) >> 8;
            if y < half {
                top_sum += lum;
                top_cnt += 1;
            } else {
                bot_sum += lum;
                bot_cnt += 1;
            }
        }
    }
    let mean_top = top_sum as f64 / top_cnt.max(1) as f64;
    let mean_bot = bot_sum as f64 / bot_cnt.max(1) as f64;
    if mean_bot - mean_top > 45.0 {
        180
    } else {
        0
    }
}

/// 批量预测裁剪图朝向（优先使用 98.82% 精度 orientation_v2.onnx，单次批推理；不可用时回退启发式）
pub fn predict_orientations_batch(crops: &[RgbImage]) -> Vec<i32> {
    if crops.is_empty() {
        return Vec::new();
    }
    let engine = ENGINE.get_or_init(init_engine);
    if let Some(eng) = engine {
        let n = crops.len();
        let mean = [0.485f32, 0.456f32, 0.406f32];
        let std = [0.229f32, 0.224f32, 0.225f32];
        let plane = 384 * 384;
        let stride = 3 * plane;
        let mut flat = vec![0.0f32; n * stride];
        flat.par_chunks_mut(stride).enumerate().for_each(|(bi, chunk)| {
            let resized = image::imageops::resize(&crops[bi], 384, 384, FilterType::Triangle);
            let raw = resized.as_raw();
            for p in 0..plane {
                let r = raw[p * 3] as f32 / 255.0;
                let g = raw[p * 3 + 1] as f32 / 255.0;
                let b = raw[p * 3 + 2] as f32 / 255.0;
                chunk[p] = (r - mean[0]) / std[0];
                chunk[plane + p] = (g - mean[1]) / std[1];
                chunk[2 * plane + p] = (b - mean[2]) / std[2];
            }
        });

        if let Ok(mut sess) = eng.session.lock() {
            if let Ok(input_val) = ort::value::Tensor::from_array(([n, 3, 384, 384], flat)) {
                if let Ok(outputs) = sess.run(ort::inputs![input_val]) {
                    if let Ok((shape, data)) = outputs[0].try_extract_tensor::<f32>() {
                        if shape.len() == 2 && shape[0] as usize == n && shape[1] == 4 && data.len() == n * 4 {
                            let cls_to_deg = [0, 90, 180, 270];
                            let mut res = Vec::with_capacity(n);
                            for bi in 0..n {
                                let row = &data[bi * 4..(bi + 1) * 4];
                                let mut best_c = 0usize;
                                let mut best_v = f32::NEG_INFINITY;
                                for (c, &v) in row.iter().enumerate() {
                                    if v > best_v {
                                        best_v = v;
                                        best_c = c;
                                    }
                                }
                                res.push(cls_to_deg[best_c]);
                            }
                            return res;
                        }
                    }
                }
            }
        }
    }

    crops.iter().map(heuristic_orientation).collect()
}

pub fn engine_status() -> String {
    match ENGINE.get_or_init(init_engine) {
        Some(eng) => format!("orientation_v2.onnx ({})", eng.provider),
        None => "heuristic fallback".to_string(),
    }
}

pub fn copy_runtime_dll_next_to(dst_dir: &Path) {
    if let Some(src) = find_ort_dll() {
        let dst = dst_dir.join("onnxruntime.dll");
        if !dst.exists() {
            let _ = std::fs::copy(src, dst);
        }
    }
}
