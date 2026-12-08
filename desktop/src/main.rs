#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cropper;
mod obb;
mod orient;
mod server;

use std::path::Path;
use std::time::Instant;
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::WindowBuilder,
};
use wry::WebViewBuilder;

/// CLI 基准测试模式：AutoCropper.exe --bench <图片目录>
fn run_cli_bench(dir: &str) {
    println!(
        "Rust Native Engine Bench | OBB: {} | Orient: {}",
        obb::engine_status(),
        orient::engine_status()
    );
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .expect("读取目录失败")
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| {
            p.extension()
                .and_then(|s| s.to_str())
                .map(|s| matches!(s.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png"))
                .unwrap_or(false)
        })
        .collect();
    paths.sort();

    let mut total_rects = 0usize;
    let mut total_ms = 0.0f64;
    for (idx, p) in paths.iter().enumerate() {
        let t0 = Instant::now();
        let bytes = std::fs::read(p).unwrap();
        let orig = cropper::decode_rgb(&bytes).unwrap();
        let t_dec = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let (prev, _) = cropper::resize_to_limit(&orig, 1600);
        let (mut rects, th) = if let Some(obb_rects) = obb::detect_obb_rects(&prev, 5, 0.25, 80.0) {
            (obb_rects, 0)
        } else {
            let gray = cropper::rgb_to_gray(&prev);
            let th = cropper::estimate_best_threshold(&gray, "light");
            let (blurred, mask, used_th) =
                cropper::process_preview(&gray, 3, th, "light", "fixed", 0, Some(&prev));
            let (rects, _) =
                cropper::detect_rects(&mask, 0.25, 80.0, 5, Some(&blurred), "light", used_th);
            (rects, th)
        };
        let t_det = t1.elapsed().as_secs_f64() * 1000.0;

        let t2 = Instant::now();
        let crops: Vec<_> = rects
            .iter()
            .filter_map(|r| cropper::extract_crop(&prev, r, 1.0, 1.0, true, "light"))
            .collect();
        let degs = orient::predict_orientations_batch(&crops);
        for (r, d) in rects.iter_mut().zip(degs.into_iter()) {
            r.orient = d;
        }
        let t_ori = t2.elapsed().as_secs_f64() * 1000.0;

        total_rects += rects.len();
        total_ms += t_det + t_ori;
        let oris: Vec<i32> = rects.iter().map(|r| r.orient).collect();
        println!(
            "#{}: rects={:2} th={:3} decode={:.1}ms det={:.1}ms ori={:.1}ms oris={:?}",
            idx + 1,
            rects.len(),
            th,
            t_dec,
            t_det,
            t_ori,
            oris
        );
    }
    println!(
        "TOTAL ({} images): rects={} det+ori={:.1}ms",
        paths.len(),
        total_rects,
        total_ms
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "--bench" {
        run_cli_bench(&args[2]);
        return;
    }

    // 启动内嵌多线程内存服务，零临时文件落盘
    let port = server::start_embedded_server();
    let url = format!("http://127.0.0.1:{}/", port);

    // 后台预热 ONNX 引擎，不阻塞窗口秒开
    std::thread::spawn(|| {
        let _ = obb::engine_status();
        let _ = orient::engine_status();
    });

    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title("AutoCropper - 智能图像批量裁剪工作台")
        .with_inner_size(LogicalSize::new(1360.0, 860.0))
        .with_min_inner_size(LogicalSize::new(960.0, 640.0))
        .build(&event_loop)
        .expect("创建桌面窗口失败");

    let _webview = WebViewBuilder::new()
        .with_url(&url)
        .build(&window)
        .expect("初始化 WebView2 失败（请确认系统已安装 Edge WebView2 运行时）");

    // 如 exe 所在目录缺少 onnxruntime.dll，静默尝试同步
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir != Path::new("") {
                orient::copy_runtime_dll_next_to(dir);
            }
        }
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            *control_flow = ControlFlow::Exit;
        }
    });
}
