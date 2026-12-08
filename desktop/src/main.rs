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
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{PageLoadEvent, WebViewBuilder};

enum UserEvent {
    ShowWindow,
}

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
        let Some(mut rects) = obb::detect_obb_rects(&prev, 5) else {
            eprintln!("#{}: OBB 模型不可用，跳过检测", idx + 1);
            continue;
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
            "#{}: rects={:2} decode={:.1}ms det={:.1}ms ori={:.1}ms oris={:?}",
            idx + 1,
            rects.len(),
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

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title("AutoCropper - 智能图像批量裁剪工作台")
        .with_inner_size(LogicalSize::new(1520.0, 960.0))
        .with_min_inner_size(LogicalSize::new(960.0, 640.0))
        .with_maximized(true)
        .with_visible(false)
        .build(&event_loop)
        .expect("创建桌面窗口失败");

    let page_proxy = proxy.clone();
    let _webview = WebViewBuilder::new()
        .with_url(&url)
        .with_background_color((30, 30, 30, 255))
        .with_on_page_load_handler(move |event, _url| {
            if matches!(event, PageLoadEvent::Finished) {
                let _ = page_proxy.send_event(UserEvent::ShowWindow);
            }
        })
        .build(&window)
        .expect("初始化 WebView2 失败（请确认系统已安装 Edge WebView2 运行时）");

    // 兜底：若页面加载回调延迟，最多 1.5s 后自动显示窗口
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let _ = proxy.send_event(UserEvent::ShowWindow);
    });

    // 如 exe 所在目录缺少 onnxruntime.dll，静默尝试同步
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir != Path::new("") {
                orient::copy_runtime_dll_next_to(dir);
            }
        }
    }

    let mut window_shown = false;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::ShowWindow) if !window_shown => {
                window_shown = true;
                window.set_visible(true);
                window.set_focus();
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
