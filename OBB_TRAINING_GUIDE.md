# AutoCropper OBB 模型训练与项目交接指南

本文档面向后续接手训练与集成的开发者或 AI，涵盖项目当前双端架构、旋转框模型（`models/photo_obb.onnx`）的数据合成与训练导出契约、模型接入步骤、打包方式及关键避坑约束。

## 项目现状与双端架构

仓库包含两套共享前端与同一套检测思路的实现，前端静态资源（`templates/index.html`、`static/css/style.css`、`static/js/app.js`）由两者共同使用：

- **Rust 独立桌面版（主交付形态）**：位于 `desktop/`，基于 `tao` 与 `wry` 调用 Windows 系统自带 WebView2，不弹外部浏览器，前端资源编译内嵌进可执行文件，原图与预览图全程驻留内存无磁盘临时目录。推理基于 `ort`（`load-dynamic` + `directml`），默认优先走 Windows DirectML GPU，不可用时回退 CPU。执行 `desktop/build_desktop.ps1` 构建并产出 `dist/AutoCropper/AutoCropper.exe`。
- **Python 服务与测试基线**：位于 `app.py`、`cropper.py` 与 `tests/`，用于算法快速验证与回归测试，验证命令为 `python -m pytest -q -p no:cacheprovider`。
- **已接入的朝向模型**：`models/orientation_v2.onnx`（来源 HuggingFace `DuarteBarbosa/deep-image-orientation-detection` 的 `orientation_model_v2_0.9882.onnx`），输入动态 batch `[N, 3, 384, 384]` RGB（ImageNet 均值 `[0.485, 0.456, 0.406]`、标准差 `[0.229, 0.224, 0.225]`），输出 `[N, 4]` 对应需要旋转 `0° / 90° / 180° / 270°`。该权重体积较大已被 `.gitignore` 忽略，新环境需自行下载放入 `models/`。

## 目标与必须解决的困难场景

现有双阈值核心间隙直切已解决大部分常规扫描页，但在物理零缝隙场景仍有上限，OBB 模型须重点覆盖：

- 无缝隙砖墙拼贴：多张老照片紧贴摆放且上下错位，白边连通，不存在全局直通背景缝隙。
- 高密度小寸照紧贴：单页 15~25 张混排，局部 2~4 张零缝隙相邻。
- 高亮天空与锯齿白边：照片顶部或边缘接近扫描盖板亮度，要求完整包入白边且不劈裂。
- 低对比度泛黄老照片：整体偏白发灰，与 `225~245` 扫描盖板反差极弱。
- 任意倾斜角：单张照片倾斜 `-45° ~ +45°`，要求旋转框贴合四条物理纸边。

## 模型选型与张量契约

- 基座模型：Ultralytics `yolo11n-obb.pt`（单类别 `0: photo`），导出体积约 6 MB。
- 输入规格：名称 `images`，固定形状 `[1, 3, 1024, 1024]`，`float32`，RGB 通道顺序，像素除以 `255.0`，等比 letterbox 缩放，空白边缘填充 `114`。
- 输出规格：标准 Ultralytics OBB 输出 `[1, 6, 21504]`（顺序 `cx, cy, w, h, conf, angle_rad`）。
- 落盘路径：`models/photo_obb.onnx`（已被 `.gitignore` 忽略，不提交进 Git）。

## 零人工标注合成数据规范

编写脚本合成 `8,000 ~ 12,000` 张训练集与 `1,000` 张验证集扫描页（建议基础分辨率 `1200 x 1600`）：

1. 底板分布：60% 均匀浅灰或纯白扫描盖板（亮度 `224~252`，叠加 `std=1~5` 纸纹噪点与弱边角渐变阴影）；25% 泛黄旧相册底纸（带纹理、中缝竖影、折痕）；15% 深色底板或杂色桌面。
2. 子图增强：取公开自然照片集并随机施加黑白与泛黄老照片滤镜；70% 添加 `2%~8%` 白边或泛黄边（其中 30% 做锯齿或花边裁剪）；40% 在顶部或单侧合成亮度 `205~240` 的高亮天空渐变；20% 做低对比度褪色处理；随机加入折痕与 JPEG 压缩伪影。
3. 排版分布：30% 规整网格（2x2 至 4x4，随机偏斜 `±4°`）；30% 无缝砖墙拼贴（4~10 张边贴边错位摆放，交界处可叠加 `1~2px` 微弱纸边阴影）；25% 高密度混合小照（12~25 张紧凑混排，局部 2~4 张贴边，部分倾斜 `±15°`）；15% 自由散落大倾角（3~8 张旋转 `±45°`）。
4. 标签格式：采用 Ultralytics OBB 归一化四顶点格式 `0 x1 y1 x2 y2 x3 y3 x4 y4`，顶点须包覆含白边在内的完整照片物理边界。

## 训练与导出命令

在 CUDA GPU 环境下运行（RTX 2070 SUPER 8GB 约 20~40 分钟）：

```bash
pip install ultralytics onnx onnxslim
```

```python
from ultralytics import YOLO

model = YOLO("yolo11n-obb.pt")
model.train(
    data="dataset_obb.yaml",
    epochs=80,
    imgsz=1024,
    batch=8,
    device=0,
    degrees=15.0,
    mosaic=0.5,
    mixup=0.0,
    hsv_s=0.5,
    hsv_v=0.4,
    close_mosaic=15,
    project="runs/obb",
    name="photo_obb_v1",
)

best = YOLO("runs/obb/photo_obb_v1/weights/best.pt")
best.export(
    format="onnx",
    imgsz=1024,
    opset=17,
    simplify=True,
    dynamic=False,
)
```

导出后将 `best.onnx` 复制为 `models/photo_obb.onnx`。

## 模型训练完成后的代码接入步骤

后续 AI 拿到 `models/photo_obb.onnx` 后，按以下顺序接入两端：

1. **Rust 桌面端接入**：
   - 在 `desktop/src/orient.rs` 同级新增 OBB 推理模块（或在 `orient.rs` 中复用已初始化的 DirectML `Environment`），检测 `models/photo_obb.onnx` 存在时创建独立 `Session`。
   - 前处理：将预览图 RGB 等比 letterbox 至 `1024x1024`（填充 `114`），归一化 `[0, 1]` 排成 NCHW `float32`。
   - 后处理：解析 `[1, 6, 21504]`，过滤 `conf < 0.35`，执行 Rotated NMS（IoU 阈值 `0.45`），反算 letterbox 偏移与缩放映射回预览图坐标，转换为 `desktop/src/cropper.rs` 的 `RectItem`。
   - 调度入口：在 `desktop/src/server.rs` 的 `/api/preview` 与 `desktop/src/main.rs` 的 `--bench` 中，当 `models/photo_obb.onnx` 可用且模式为自动检测时优先走 OBB 路径，不可用或手动固定阈值微调时保留现有 `detect_rects` 路径。
   - 打包同步：在 `desktop/build_desktop.ps1` 中补充将 `models/photo_obb.onnx` 复制到 `dist/AutoCropper/models/`。
2. **Python 端同步接入**：
   - 在 `cropper.py` 中参照 `orientation_v2.onnx` 的懒加载方式接入 `models/photo_obb.onnx`（优先 `DmlExecutionProvider`），保持 `tests/` 下全部现有测试通过。

## 关键设计约束与避坑清单

- **禁止强行放倒竖版照片**：OBB 输出角度与 `extract_crop` 旋转纠偏都必须将角度归一化到 `[-45°, 45°]`（超出时加减 90° 并互换宽高），不得按 `rw < rh` 强行旋转 90°，否则会导致竖版照片被放倒并引发朝向模型误判。
- **Windows GNU 工具链约束**：本机 Rust 默认目标为 `stable-x86_64-pc-windows-gnu`，未安装 MSVC Build Tools。新增 Rust 依赖须避免强绑定 MSVC 静态库；`ort` 继续保持 `load-dynamic` 与 `directml` 特性。
- **DirectML GPU 运行依赖**：桌面端打包分发时，`dist/AutoCropper/` 目录须同时包含 `AutoCropper.exe`、`WebView2Loader.dll` 与 DirectML 版 `onnxruntime.dll`（由 `pip install onnxruntime-directml` 提供），缺失 DirectML 支持时引擎会自动回退 CPU。
- **扫描盖板亮度特性**：真实扫描盖板常见灰度在 `225~235` 而非 `255`，传统兜底路径依赖四边背景峰建模，勿改回固定 `190` 上限。
- **隐私与仓库卫生**：禁止将用户真实扫描素材、本机隐私路径或大体积 `.onnx` 模型权重提交进 Git；临时验证脚本勿放入仓库根目录。

## 验收门槛与验证命令

- 验证集指标：`mAP50 >= 0.98`，`mAP50-95 >= 0.90`。
- 真实扫描页验收：无缝砖墙拼贴与高密度小照场景下召回率 `>= 98%`，零跨图误粘连、零高亮天空切裂、重叠框对为 `0`。
- 性能指标：DirectML GPU 单页 `1024x1024` 推理耗时 `< 25 ms`。
- 回归与实测命令：
  - Python 回归：`python -m pytest -q -p no:cacheprovider`
  - 桌面端打包：`pwsh -NoProfile -File desktop/build_desktop.ps1`
  - 桌面端批测：`dist/AutoCropper/AutoCropper.exe --bench <图片目录>`
